//! The built-in cabinet (ADR 0016): what plays when no impulse response is loaded and a cabinet
//! is chosen. It's written as biquads: the enclosure's low end, the speaker's peak and top
//! roll-off, and the mic's position. The design values are the ADR's, not measured from a real
//! cabinet. Everything here is allocation-free, so the audio thread can run it.

use crate::filters::{Biquad, Coefficients};
use crate::engine::MAX_CHANNELS;

/// The most biquads a cabinet takes: a ported box (3), a speaker's peak (1), its top roll-off (1)
/// and the mic (1).
pub const MAX_STAGES: usize = 6;

/// The sample rate the editor's response curve is drawn at.
pub const DISPLAY_SAMPLE_RATE: f32 = 48_000.0;

/// The speaker cabinets, from a combo's single 12 to a bass 4x10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    OneTwelve,
    TwoTwelve,
    FourTwelve,
    FourTen,
}

/// Where the mic is: on the cone's axis and close, or off the axis at the edge of the cone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mic {
    Centre,
    Edge,
}

/// One speaker's design values, in Hz and dB.
struct Spec {
    /// A ported box is a fourth-order high-pass at its tuning, with the port's bump above it.
    ported: bool,
    /// The box's -3 dB point (sealed) or its tuning (ported).
    box_hz: f32,
    /// The cone's peak (breakup), its gain and its width.
    cone_hz: f32,
    cone_db: f32,
    cone_q: f32,
    /// Where the speaker rolls off above the cone.
    top_hz: f32,
}

fn spec(speaker: Speaker) -> Spec {
    match speaker {
        Speaker::OneTwelve => Spec { ported: false, box_hz: 70.0, cone_hz: 2_500.0, cone_db: 3.0, cone_q: 1.2, top_hz: 5_500.0 },
        Speaker::TwoTwelve => Spec { ported: false, box_hz: 75.0, cone_hz: 2_200.0, cone_db: 2.5, cone_q: 1.3, top_hz: 5_000.0 },
        Speaker::FourTwelve => Spec { ported: false, box_hz: 80.0, cone_hz: 2_000.0, cone_db: 3.0, cone_q: 1.2, top_hz: 4_500.0 },
        Speaker::FourTen => Spec { ported: true, box_hz: 50.0, cone_hz: 3_200.0, cone_db: 3.0, cone_q: 1.5, top_hz: 5_500.0 },
    }
}

/// The stages of one cabinet, in order, and how many of them are in use.
pub fn stages(speaker: Speaker, mic: Mic, sr: f32) -> ([Coefficients; MAX_STAGES], usize) {
    let s = spec(speaker);
    let mut out = [Coefficients::IDENTITY; MAX_STAGES];
    let mut n = if s.ported {
        // Butterworth's two sections for a fourth-order high-pass, then the port's bump.
        out[0] = Coefficients::highpass(s.box_hz, 0.541, sr);
        out[1] = Coefficients::highpass(s.box_hz, 1.307, sr);
        out[2] = Coefficients::peaking(s.box_hz * 1.2, 1.5, 3.0, sr);
        3
    } else {
        out[0] = Coefficients::highpass(s.box_hz, std::f32::consts::FRAC_1_SQRT_2, sr);
        1
    };
    out[n] = Coefficients::peaking(s.cone_hz, s.cone_q, s.cone_db, sr);
    n += 1;
    out[n] = Coefficients::lowpass(s.top_hz, std::f32::consts::FRAC_1_SQRT_2, sr);
    n += 1;
    out[n] = match mic {
        // Close to the grille the air moves most in the low end: a proximity lift.
        Mic::Centre => Coefficients::low_shelf(110.0, 4.0, sr),
        // Off the edge the top rolls off.
        Mic::Edge => Coefficients::lowpass(3_000.0, std::f32::consts::FRAC_1_SQRT_2, sr),
    };
    n += 1;
    (out, n)
}

/// The cabinet's gain at `hz`, in dB, for the editor's response curve.
pub fn response_db(speaker: Speaker, mic: Mic, hz: f32) -> f32 {
    let (out, n) = stages(speaker, mic, DISPLAY_SAMPLE_RATE);
    out[..n].iter().map(|c| c.gain_db(hz.max(1.0), DISPLAY_SAMPLE_RATE)).sum()
}

/// The cabinet running on the audio thread: its stages per channel, rebuilt only when the speaker
/// or the mic changes.
#[derive(Clone, Debug)]
pub struct Cabinet {
    shape: Option<(Speaker, Mic)>,
    sample_rate: f32,
    coefficients: [Coefficients; MAX_STAGES],
    stages: usize,
    state: [[Biquad; MAX_STAGES]; MAX_CHANNELS],
}

impl Cabinet {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            shape: None,
            sample_rate,
            coefficients: [Coefficients::IDENTITY; MAX_STAGES],
            stages: 0,
            state: [[Biquad::default(); MAX_STAGES]; MAX_CHANNELS],
        }
    }

    /// Chooses the cabinet, or none. Rebuilds the stages only if the choice changed.
    pub fn configure(&mut self, shape: Option<(Speaker, Mic)>) {
        if shape == self.shape {
            return;
        }
        self.shape = shape;
        if let Some((speaker, mic)) = shape {
            let (coefficients, stages) = stages(speaker, mic, self.sample_rate);
            self.coefficients = coefficients;
            self.stages = stages;
        }
    }

    pub fn is_on(&self) -> bool {
        self.shape.is_some()
    }

    /// Runs one sample of `channel` through the cabinet. With no cabinet chosen, the input passes.
    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        if self.shape.is_none() {
            return x;
        }
        let mut y = x;
        for (stage, c) in self.state[channel].iter_mut().zip(&self.coefficients).take(self.stages) {
            y = stage.process(c, y);
        }
        y
    }

    pub fn reset(&mut self) {
        self.state = [[Biquad::default(); MAX_STAGES]; MAX_CHANNELS];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn gain_at(speaker: Speaker, mic: Mic, hz: f32) -> f32 {
        response_db(speaker, mic, hz)
    }

    #[test]
    fn every_cabinet_and_mic_fits_its_stages_and_is_finite() {
        for speaker in [Speaker::OneTwelve, Speaker::TwoTwelve, Speaker::FourTwelve, Speaker::FourTen] {
            for mic in [Mic::Centre, Mic::Edge] {
                let (out, n) = stages(speaker, mic, SR);
                assert!((3..=MAX_STAGES).contains(&n), "{speaker:?} {mic:?}: {n}");
                for hz in [30.0f32, 1_000.0, 20_000.0] {
                    assert!(gain_at(speaker, mic, hz).is_finite());
                }
                assert!(out[..n].iter().all(|c| c.gain_db(1_000.0, SR).is_finite()));
            }
        }
    }

    #[test]
    fn a_ported_bass_box_falls_away_faster_below_its_tuning() {
        // The 4x10 is ported: a fourth-order high-pass at 50 Hz against the sealed 4x12's second
        // order at 80 Hz, so well below both tunings the ported box is much quieter (at 30 Hz they
        // are level, at 20 Hz the ported box is about 15 dB quieter).
        let ported = gain_at(Speaker::FourTen, Mic::Centre, 20.0);
        let sealed = gain_at(Speaker::FourTwelve, Mic::Centre, 20.0);
        assert!(ported < sealed - 4.0, "ported {ported} dB, sealed {sealed} dB at 20 Hz");
    }

    #[test]
    fn the_cabinets_differ_and_the_edge_mic_darkens_the_top() {
        assert!((gain_at(Speaker::OneTwelve, Mic::Centre, 2_000.0) - gain_at(Speaker::FourTwelve, Mic::Centre, 2_000.0)).abs() > 0.5);
        assert!(gain_at(Speaker::FourTwelve, Mic::Edge, 6_000.0) < gain_at(Speaker::FourTwelve, Mic::Centre, 6_000.0) - 3.0);
    }

    #[test]
    fn no_cabinet_passes_the_input_and_a_chosen_one_colours_it() {
        let mut cab = Cabinet::new(SR);
        assert_eq!(cab.process(0, 0.5), 0.5);
        cab.configure(Some((Speaker::FourTwelve, Mic::Centre)));
        assert!(cab.is_on());
        // A low sine is cut by the enclosure: its output is quieter than its input once settled.
        let mut peak = 0.0f32;
        for n in 0..SR as usize {
            let x = (std::f32::consts::TAU * 40.0 * n as f32 / SR).sin();
            let y = cab.process(0, x);
            assert!(y.is_finite());
            if n > SR as usize / 2 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 0.5, "peak {peak}");
    }

    #[test]
    fn configure_rebuilds_only_when_the_choice_changes() {
        let mut cab = Cabinet::new(SR);
        cab.configure(Some((Speaker::OneTwelve, Mic::Edge)));
        let first = cab.coefficients;
        cab.configure(Some((Speaker::OneTwelve, Mic::Edge)));
        assert_eq!(cab.coefficients, first);
        cab.configure(Some((Speaker::FourTen, Mic::Edge)));
        assert_ne!(cab.coefficients, first);
    }
}
