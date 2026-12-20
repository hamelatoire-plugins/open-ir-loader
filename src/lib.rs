use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::{Arc, Mutex};

pub mod convolver;
mod accessibility;
mod cabinet;
mod editor;
pub mod engine;
pub mod filters;
pub mod ir;
pub mod loader;
mod tone;
mod update_check;
#[cfg(test)]
mod host_tests;

use cabinet::{Mic, Speaker};
use engine::{Engine, MAX_CHANNELS};
use filters::{HIGH_CUT_MAX_HZ, HIGH_CUT_MIN_HZ, LOW_CUT_MAX_HZ, LOW_CUT_MIN_HZ};
use ir::{MAX_LENGTH_MS, MAX_START_MS, MIN_LENGTH_MS};
use loader::Loader;
use tone::{Tone, FILTER_UPDATE};

/// How long a new response crossfades with the old one, in seconds.
const CROSSFADE_SECONDS: f32 = 0.03;

/// The built-in cabinet's speaker, played when no impulse response is loaded. Off passes the
/// sound straight through, as the plugin always did.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabinetParam {
    #[id = "off"]
    #[name = "Off"]
    Off,
    #[id = "1x12"]
    #[name = "1x12 combo"]
    OneTwelve,
    #[id = "2x12"]
    #[name = "2x12"]
    TwoTwelve,
    #[id = "4x12"]
    #[name = "4x12"]
    FourTwelve,
    #[id = "4x10"]
    #[name = "4x10 bass"]
    FourTen,
}

impl CabinetParam {
    fn speaker(self) -> Option<Speaker> {
        match self {
            Self::Off => None,
            Self::OneTwelve => Some(Speaker::OneTwelve),
            Self::TwoTwelve => Some(Speaker::TwoTwelve),
            Self::FourTwelve => Some(Speaker::FourTwelve),
            Self::FourTen => Some(Speaker::FourTen),
        }
    }
}

/// Where the built-in cabinet's mic is.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicParam {
    #[id = "centre"]
    #[name = "Centre"]
    Centre,
    #[id = "edge"]
    #[name = "Edge"]
    Edge,
}

impl MicParam {
    fn mic(self) -> Mic {
        match self {
            Self::Centre => Mic::Centre,
            Self::Edge => Mic::Edge,
        }
    }
}

/// The plugin's only background task: rebuild the engine from the file and the parameters.
#[derive(Clone, Copy, Debug)]
pub enum Task {
    Load,
}

#[derive(Params)]
pub struct IrLoaderParams {
    /// The impulse response file, saved with the session and loaded again when it opens.
    #[persist = "ir-path"]
    pub ir_path: Mutex<String>,

    /// The convolved sound over the dry one.
    #[id = "mix"]
    pub mix: FloatParam,
    /// The gain after everything else.
    #[id = "output"]
    pub output: FloatParam,
    /// A high-pass filter on the convolved sound.
    #[id = "lowcut"]
    pub low_cut: FloatParam,
    /// A low-pass filter on the convolved sound.
    #[id = "highcut"]
    pub high_cut: FloatParam,
    /// How much of the response's start to skip.
    #[id = "start"]
    pub start: FloatParam,
    /// How much of the response to keep after Start.
    #[id = "length"]
    pub length: FloatParam,
    /// Scale the response to unit energy, so noise comes out at the level it went in.
    #[id = "normalize"]
    pub normalize: BoolParam,
    /// The built-in cabinet, played when no impulse response is loaded. Off by default, so a
    /// session saved before it existed sounds as it did.
    #[id = "cabinet"]
    pub cabinet: EnumParam<CabinetParam>,
    /// Where the built-in cabinet's mic is.
    #[id = "cabinet-mic"]
    pub cabinet_mic: EnumParam<MicParam>,
}

fn hertz(name: &str, default: f32, min: f32, max: f32, off_at: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-1.0) })
        .with_smoother(SmoothingStyle::Logarithmic(30.0))
        .with_value_to_string(Arc::new(move |v| {
            if v == off_at {
                "Off".to_owned()
            } else if v >= 1000.0 {
                format!("{:.1} kHz", v / 1000.0)
            } else {
                format!("{v:.0} Hz")
            }
        }))
        .with_string_to_value(Arc::new(move |s| {
            let s = s.trim().trim_end_matches("Hz").trim();
            if s.eq_ignore_ascii_case("off") {
                return Some(off_at);
            }
            let s = s.trim_end_matches(['h', 'H', 'z', 'Z']).trim();
            match s.strip_suffix(['k', 'K']) {
                Some(k) => k.trim().parse::<f32>().ok().map(|v| v * 1000.0),
                None => s.parse().ok(),
            }
        }))
}

impl Default for IrLoaderParams {
    fn default() -> Self {
        Self {
            ir_path: Mutex::new(String::new()),
            mix: FloatParam::new("Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            output: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-24.0),
                    max: util::db_to_gain(24.0),
                    factor: FloatRange::gain_skew_factor(-24.0, 24.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            low_cut: hertz("Low cut", LOW_CUT_MIN_HZ, LOW_CUT_MIN_HZ, LOW_CUT_MAX_HZ, LOW_CUT_MIN_HZ),
            high_cut: hertz("High cut", HIGH_CUT_MAX_HZ, HIGH_CUT_MIN_HZ, HIGH_CUT_MAX_HZ, HIGH_CUT_MAX_HZ),
            start: FloatParam::new(
                "Start",
                0.0,
                FloatRange::Skewed { min: 0.0, max: MAX_START_MS, factor: FloatRange::skew_factor(-1.5) },
            )
            .with_unit(" ms")
            .with_value_to_string(Arc::new(|v| format!("{v:.1}"))),
            length: FloatParam::new(
                "Length",
                MAX_LENGTH_MS,
                FloatRange::Skewed { min: MIN_LENGTH_MS, max: MAX_LENGTH_MS, factor: FloatRange::skew_factor(-1.5) },
            )
            .with_unit(" ms")
            .with_value_to_string(Arc::new(|v| format!("{v:.0}"))),
            normalize: BoolParam::new("Normalize", true),
            cabinet: EnumParam::new("Built-in cabinet", CabinetParam::Off),
            cabinet_mic: EnumParam::new("Cabinet mic", MicParam::Centre),
        }
    }
}

pub struct IrLoader {
    params: Arc<IrLoaderParams>,
    editor_state: Arc<EguiEditorState>,
    loader: Arc<Loader>,
    sample_rate: f32,
    /// The engine playing, and the one it replaced while they crossfade.
    engine: Option<Box<Engine>>,
    fading: Option<Box<Engine>>,
    fade_pos: usize,
    fade_len: usize,
    /// An engine done with, waiting for the mailbox's retired slot to be free.
    to_retire: Option<Box<Engine>>,
    /// Start, Length and Normalize as last seen, to notice when the engine needs rebuilding.
    shape: (f32, f32, bool),
    /// Low cut, High cut and the built-in cabinet.
    tone: Tone,
}

impl Default for IrLoader {
    fn default() -> Self {
        let params = Arc::new(IrLoaderParams::default());
        Self {
            loader: Arc::new(Loader::new(params.clone())),
            params,
            editor_state: editor::default_state(),
            sample_rate: 48_000.0,
            engine: None,
            fading: None,
            fade_pos: 0,
            fade_len: 1,
            to_retire: None,
            shape: (0.0, MAX_LENGTH_MS, true),
            tone: Tone::new(48_000.0),
        }
    }
}

impl IrLoader {
    fn current_shape(&self) -> (f32, f32, bool) {
        (self.params.start.value(), self.params.length.value(), self.params.normalize.value())
    }

    /// The built-in cabinet the parameters choose, if any.
    fn cabinet_choice(&self) -> Option<(Speaker, Mic)> {
        Some((self.params.cabinet.value().speaker()?, self.params.cabinet_mic.value().mic()))
    }

    /// Hands a finished engine back to the loader, or keeps it until the mailbox has room.
    fn retire(&mut self, engine: Box<Engine>) {
        if let Err(engine) = self.loader.mailbox.retire(engine) {
            self.to_retire = Some(engine);
        }
    }

    /// Picks up a new engine, unless one is still fading out or waiting to be retired.
    fn swap_engine(&mut self) {
        if let Some(engine) = self.to_retire.take() {
            self.retire(engine);
        }
        if self.fading.is_some() || self.to_retire.is_some() {
            return;
        }
        if let Some(new) = self.loader.mailbox.take() {
            if let Some(old) = self.engine.replace(new) {
                self.fading = Some(old);
                self.fade_pos = 0;
            }
        }
    }
}

impl Plugin for IrLoader {
    const NAME: &'static str = "Open IR Loader";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let loader = self.loader.clone();
        Box::new(move |task| match task {
            Task::Load => loader.run(),
        })
    }

    fn editor(&mut self, async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.editor_state.clone(), self.params.clone(), self.loader.clone(), async_executor)
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        self.fade_len = ((CROSSFADE_SECONDS * self.sample_rate) as usize).max(1);
        let channels = audio_io_layout.main_output_channels.map_or(2, NonZeroU32::get) as usize;
        self.loader.sample_rate.store(self.sample_rate, std::sync::atomic::Ordering::Relaxed);
        self.loader.bus_channels.store(channels, std::sync::atomic::Ordering::Relaxed);
        // Not on the audio thread, so build the engine here and start with it: a session that's
        // opening (whose state was restored before this) plays its response from the first block.
        self.loader.build();
        self.shape = self.current_shape();
        if let Some(engine) = self.loader.mailbox.take() {
            self.engine = Some(engine);
        }
        self.fading = None;
        self.to_retire = None;
        self.loader.mailbox.collect();
        self.params.low_cut.smoothed.reset(self.params.low_cut.value());
        self.params.high_cut.smoothed.reset(self.params.high_cut.value());
        self.tone = Tone::new(self.sample_rate);
        self.tone.set(self.params.low_cut.value(), self.params.high_cut.value(), self.cabinet_choice());
        true
    }

    fn reset(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.reset();
        }
        if let Some(old) = self.fading.take() {
            self.retire(old);
        }
        self.tone.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let shape = self.current_shape();
        if shape != self.shape {
            self.shape = shape;
            self.loader.request(|| context.execute_background(Task::Load));
        }
        self.swap_engine();
        let Some(mut engine) = self.engine.take() else {
            return ProcessStatus::Normal;
        };
        let mut fading = self.fading.take();

        for mut samples in buffer.iter_samples() {
            // Counted over the stream, not the block, so the smoothers step the same whatever
            // the host's block size (ADR 0013).
            if self.tone.update_due() {
                let low = self.params.low_cut.smoothed.next_step(FILTER_UPDATE as u32);
                let high = self.params.high_cut.smoothed.next_step(FILTER_UPDATE as u32);
                let cabinet = self.cabinet_choice();
                self.tone.set(low, high, cabinet);
            }
            let mix = self.params.mix.smoothed.next();
            let gain = self.params.output.smoothed.next();
            let fade = if fading.is_some() {
                self.fade_pos += 1;
                self.fade_pos as f32 / self.fade_len as f32
            } else {
                1.0
            };
            let channels = samples.len().min(MAX_CHANNELS);
            for c in 0..channels {
                let Some(sample) = samples.get_mut(c) else { continue };
                let dry = *sample;
                // With no impulse response, the built-in cabinet (if one is chosen) plays instead.
                let built = self.tone.cabinet(c, dry);
                let mut wet = if engine.is_empty() { built } else { engine.process(c, dry) };
                if let Some(old) = fading.as_mut() {
                    let old_wet = if old.is_empty() { built } else { old.process(c, dry) };
                    wet = old_wet + (wet - old_wet) * fade;
                }
                if !engine.is_empty() || self.tone.cabinet_on() {
                    wet = self.tone.filter(c, wet);
                }
                *sample = (dry + (wet - dry) * mix) * gain;
            }
            if self.fade_pos >= self.fade_len {
                if let Some(old) = fading.take() {
                    self.retire(old);
                }
                self.fade_pos = 0;
            }
        }

        let tail = engine.tail() as u32;
        self.engine = Some(engine);
        self.fading = fading;
        if tail > 0 {
            ProcessStatus::Tail(tail)
        } else {
            ProcessStatus::Normal
        }
    }
}

impl ClapPlugin for IrLoader {
    const CLAP_ID: &'static str = "com.hamelatoire.ir-loader";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Loads impulse responses of guitar and bass cabinets or short reverbs, with zero latency");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Reverb,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for IrLoader {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireIRLdr";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Reverb];
}

nice_export_clap!(IrLoader);
nice_export_vst3!(IrLoader);

#[cfg(test)]
mod tests {
    use super::convolver::{Convolver, Kernel};
    use super::engine::{block_for, Engine, Mailbox};
    use super::filters::{Biquad, Coefficients};

    fn noise(len: usize) -> Vec<f32> {
        let mut state = 0x1234_5678u32;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect()
    }

    /// Everything the audio thread does, under the allocator check: convolving with a long and a
    /// short response, filtering, swapping engines through the mailbox and retiring the old one.
    #[test]
    fn processing_never_allocates() {
        let sr = 48_000.0;
        let long = noise(96_000);
        let input = noise(20_000);
        let block = block_for(sr);
        let mailbox = Mailbox::default();
        let mut engine = Box::new(Engine::new(&[long.clone(), long.clone()], 2, block));
        mailbox.post(Box::new(Engine::new(&[vec![1.0]], 2, block)));
        let kernel = Kernel::new(&long[..3000], block);
        let mut convolver = Convolver::new(&kernel);
        let coefficients = Coefficients::low_cut(100.0, sr);
        let mut biquad = Biquad::default();
        let mut sum = 0.0;

        nice_assert_no_alloc::assert_no_alloc(|| {
            for &x in &input {
                sum += engine.process(0, x) + engine.process(1, x);
                sum += biquad.process(&coefficients, convolver.process(&kernel, x));
            }
            let new = mailbox.take().expect("posted");
            let old = std::mem::replace(&mut engine, new);
            assert!(mailbox.retire(old).is_ok());
            for &x in &input[..1000] {
                sum += engine.process(0, x);
            }
            engine.reset();
        });
        assert!(sum.is_finite());
    }
}
