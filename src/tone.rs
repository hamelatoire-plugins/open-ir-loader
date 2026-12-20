//! What happens to the sound after the convolution: Low cut, High cut, and the built-in cabinet
//! when no impulse response is loaded (ADR 0016).
//!
//! The cutoffs are taken every `FILTER_UPDATE` frames of the stream, counted from the start of
//! playback and not from the host's block, so the smoothers advance the same way however the host
//! cuts its audio into blocks (ADR 0013).

use crate::cabinet::{Cabinet, Mic, Speaker};
use crate::engine::MAX_CHANNELS;
use crate::filters::{Biquad, Coefficients};

/// How often the cutoffs and the cabinet choice are taken, in frames.
pub const FILTER_UPDATE: usize = 16;

pub struct Tone {
    low: [Biquad; MAX_CHANNELS],
    high: [Biquad; MAX_CHANNELS],
    low_coefficients: Coefficients,
    high_coefficients: Coefficients,
    sample_rate: f32,
    cabinet: Cabinet,
    /// Frames since playback started, so the updates fall on the same frames of the stream.
    clock: usize,
}

impl Tone {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            low: [Biquad::default(); MAX_CHANNELS],
            high: [Biquad::default(); MAX_CHANNELS],
            low_coefficients: Coefficients::IDENTITY,
            high_coefficients: Coefficients::IDENTITY,
            sample_rate,
            cabinet: Cabinet::new(sample_rate),
            clock: 0,
        }
    }

    /// Whether this frame takes new settings. Call once per frame, before [`set`](Self::set).
    #[inline]
    pub fn update_due(&mut self) -> bool {
        let due = self.clock % FILTER_UPDATE == 0;
        self.clock = self.clock.wrapping_add(1);
        due
    }

    /// Takes the cutoffs in Hz and the cabinet choice (`None` for no cabinet).
    pub fn set(&mut self, low_hz: f32, high_hz: f32, cabinet: Option<(Speaker, Mic)>) {
        self.low_coefficients = Coefficients::low_cut(low_hz, self.sample_rate);
        self.high_coefficients = Coefficients::high_cut(high_hz, self.sample_rate);
        self.cabinet.configure(cabinet);
    }

    /// Whether the built-in cabinet is chosen, so the sound is shaped with no impulse response.
    pub fn cabinet_on(&self) -> bool {
        self.cabinet.is_on()
    }

    /// The built-in cabinet's output for one sample of `channel`, or the input with none chosen.
    #[inline]
    pub fn cabinet(&mut self, channel: usize, x: f32) -> f32 {
        self.cabinet.process(channel, x)
    }

    /// Low cut, then High cut, on one sample of `channel`.
    #[inline]
    pub fn filter(&mut self, channel: usize, x: f32) -> f32 {
        let y = self.low[channel].process(&self.low_coefficients, x);
        self.high[channel].process(&self.high_coefficients, y)
    }

    /// Clears the filters' and the cabinet's memory, so nothing rings on into a new sound.
    pub fn reset(&mut self) {
        for f in self.low.iter_mut().chain(self.high.iter_mut()) {
            f.reset();
        }
        self.cabinet.reset();
    }
}
