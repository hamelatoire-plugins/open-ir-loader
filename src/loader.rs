//! Loads the chosen file, shapes it with Start, Length and Normalize, and posts a new engine to
//! the audio thread. Runs on the background thread, or on the host's thread in `activate()`
//! (ADR 0004).

use crate::engine::{block_for, Engine, Mailbox};
use crate::ir::{self, Ir, MAX_LENGTH_MS, MAX_START_MS};
use crate::IrLoaderParams;
use nice_plug::prelude::AtomicF32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Points per second in the waveform display's peaks, enough to zoom into a short cabinet.
pub const PEAKS_PER_SECOND: f32 = 10_000.0;
/// Points in the frequency response display.
pub const RESPONSE_POINTS: usize = 240;

/// What the editor shows about the loaded file. Only the loader and the editor lock it, never
/// the audio thread.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The file's name, or empty when none is loaded.
    pub name: String,
    /// Why the last file couldn't be loaded.
    pub error: Option<String>,
    pub file_channels: usize,
    pub file_sample_rate: f32,
    /// How much of the file was read, at most Start's and Length's maximum.
    pub file_seconds: f32,
    /// Whether the file is longer than what was read.
    pub file_truncated: bool,
    /// How much of it the engine convolves, after Start and Length.
    pub used_seconds: f32,
    /// The peaks of what was read, [`PEAKS_PER_SECOND`] of them per second.
    pub peaks: Vec<f32>,
    /// The shaped response's magnitude in dB at [`ir::response_frequency`]'s points.
    pub response: Vec<f32>,
}

/// The file as read and resampled to the current rate, so Start, Length and Normalize can be
/// changed without reading it again.
struct Cached {
    path: PathBuf,
    sample_rate: f32,
    ir: Ir,
    file_channels: usize,
    file_sample_rate: f32,
    truncated: bool,
}

pub struct Loader {
    params: Arc<IrLoaderParams>,
    pub mailbox: Mailbox,
    pub status: Mutex<Status>,
    pub sample_rate: AtomicF32,
    pub bus_channels: AtomicUsize,
    cache: Mutex<Option<Cached>>,
    /// Bumped by every request, so a load that started before a change runs again.
    requested: AtomicU32,
    /// A load is queued or running.
    busy: AtomicBool,
}

impl Loader {
    pub fn new(params: Arc<IrLoaderParams>) -> Self {
        Self {
            params,
            mailbox: Mailbox::default(),
            status: Mutex::new(Status::default()),
            sample_rate: AtomicF32::new(48_000.0),
            bus_channels: AtomicUsize::new(2),
            cache: Mutex::new(None),
            requested: AtomicU32::new(0),
            busy: AtomicBool::new(false),
        }
    }

    /// Asks for the engine to be rebuilt. `schedule` queues [`run`](Self::run) on the
    /// background thread, and is only called when no load is already queued or running, so a
    /// knob being turned doesn't pile loads up. Real-time safe.
    pub fn request(&self, schedule: impl FnOnce()) {
        self.requested.fetch_add(1, Ordering::AcqRel);
        if !self.busy.swap(true, Ordering::AcqRel) {
            schedule();
        }
    }

    /// The background task: rebuilds until no request arrived while it was building.
    pub fn run(&self) {
        loop {
            let seen = self.requested.load(Ordering::Acquire);
            self.build();
            if self.requested.load(Ordering::Acquire) == seen {
                self.busy.store(false, Ordering::Release);
                // A request between the check and the store saw `busy` and scheduled nothing.
                if self.requested.load(Ordering::Acquire) == seen || self.busy.swap(true, Ordering::AcqRel) {
                    return;
                }
            }
        }
    }

    /// Reads the file if it changed, shapes it and posts the engine. Not for the audio thread.
    pub fn build(&self) {
        self.mailbox.collect();
        let path = self.params.ir_path.lock().map(|p| p.clone()).unwrap_or_default();
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);
        let bus_channels = self.bus_channels.load(Ordering::Relaxed);
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());

        if path.is_empty() {
            *cache = None;
            *self.status.lock().unwrap_or_else(|e| e.into_inner()) = Status::default();
            self.mailbox.post(Box::new(Engine::empty()));
            return;
        }
        let path = PathBuf::from(path);
        let fresh = cache.as_ref().is_none_or(|c| c.path != path || c.sample_rate != sample_rate);
        if fresh {
            match read(&path, sample_rate) {
                Ok(c) => *cache = Some(c),
                Err(error) => {
                    // Keep playing what's loaded, and say why the new file isn't.
                    let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
                    status.name = file_name(&path);
                    status.error = Some(error);
                    return;
                }
            }
        }
        let Some(c) = cache.as_ref() else { return };

        let start = self.params.start.value();
        let length = self.params.length.value();
        let normalize = self.params.normalize.value();
        let shaped = ir::shape(&c.ir, start, length, normalize);
        let engine = Engine::new(&shaped, bus_channels, block_for(sample_rate));

        let status = Status {
            name: file_name(&path),
            error: None,
            file_channels: c.file_channels,
            file_sample_rate: c.file_sample_rate,
            file_seconds: c.ir.seconds(),
            file_truncated: c.truncated,
            used_seconds: shaped.first().map_or(0, Vec::len) as f32 / sample_rate,
            peaks: if fresh { ir::peaks(&c.ir.channels, (c.ir.seconds() * PEAKS_PER_SECOND).ceil().max(1.0) as usize) } else { Vec::new() },
            response: ir::response(&shaped, sample_rate, RESPONSE_POINTS),
        };
        self.mailbox.post(Box::new(engine));
        let mut current = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let peaks = if fresh { status.peaks.clone() } else { std::mem::take(&mut current.peaks) };
        *current = Status { peaks, ..status };
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn read(path: &Path, sample_rate: f32) -> Result<Cached, String> {
    // A little more than the most Start and Length can use, so long files load quickly.
    let max_seconds = (MAX_START_MS + MAX_LENGTH_MS) / 1000.0 + 0.05;
    let file = ir::read_wav(path, max_seconds + 0.01)?;
    let truncated = file.seconds() > max_seconds;
    let channels = file
        .channels
        .iter()
        .map(|c| {
            let keep = ((max_seconds * file.sample_rate) as usize).min(c.len());
            ir::resample(&c[..keep], file.sample_rate, sample_rate)
        })
        .collect();
    Ok(Cached {
        path: path.to_owned(),
        sample_rate,
        ir: Ir { channels, sample_rate },
        file_channels: file.channels.len(),
        file_sample_rate: file.sample_rate,
        truncated,
    })
}
