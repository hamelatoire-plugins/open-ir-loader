//! Low cut and High cut: 12 dB per octave Butterworth filters on the convolved sound.

use std::f32::consts::PI;

pub const LOW_CUT_MIN_HZ: f32 = 20.0;
pub const LOW_CUT_MAX_HZ: f32 = 500.0;
pub const HIGH_CUT_MIN_HZ: f32 = 1_000.0;
pub const HIGH_CUT_MAX_HZ: f32 = 20_000.0;
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A biquad's coefficients, normalised so `a0` is 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefficients {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coefficients {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// Low cut at `hz`, or nothing at the bottom of its range, where it reads "Off".
    pub fn low_cut(hz: f32, sample_rate: f32) -> Self {
        if hz <= LOW_CUT_MIN_HZ {
            return Self::IDENTITY;
        }
        let (cos, alpha) = Self::prewarp(hz, sample_rate);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            b2: (1.0 + cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// High cut at `hz`, or nothing at the top of its range, where it reads "Off".
    pub fn high_cut(hz: f32, sample_rate: f32) -> Self {
        if hz >= HIGH_CUT_MAX_HZ {
            return Self::IDENTITY;
        }
        let (cos, alpha) = Self::prewarp(hz.min(sample_rate * 0.45), sample_rate);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// A second-order high-pass with quality `q` (the RBJ cookbook shape).
    pub fn highpass(hz: f32, q: f32, sample_rate: f32) -> Self {
        let (cos, alpha) = Self::prewarp_q(hz, q, sample_rate);
        let a0 = 1.0 + alpha;
        Self::normalised((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, a0, -2.0 * cos, 1.0 - alpha)
    }

    /// A second-order low-pass with quality `q`.
    pub fn lowpass(hz: f32, q: f32, sample_rate: f32) -> Self {
        let (cos, alpha) = Self::prewarp_q(hz, q, sample_rate);
        let a0 = 1.0 + alpha;
        Self::normalised((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, a0, -2.0 * cos, 1.0 - alpha)
    }

    /// A bell of `db` gain at `hz`, width `q`.
    pub fn peaking(hz: f32, q: f32, db: f32, sample_rate: f32) -> Self {
        let amp = 10f32.powf(db / 40.0);
        let (cos, alpha) = Self::prewarp_q(hz, q, sample_rate);
        Self::normalised(1.0 + alpha * amp, -2.0 * cos, 1.0 - alpha * amp, 1.0 + alpha / amp, -2.0 * cos, 1.0 - alpha / amp)
    }

    /// A shelf of `db` gain below `hz`, with a slope of one (the RBJ cookbook's low shelf).
    pub fn low_shelf(hz: f32, db: f32, sample_rate: f32) -> Self {
        let amp = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * hz / sample_rate;
        let (cos, sin) = (w.cos(), w.sin());
        // Slope S = 1, so alpha = sin(w) / 2 * sqrt(2).
        let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
        let sq = 2.0 * amp.sqrt() * alpha;
        Self::normalised(
            amp * ((amp + 1.0) - (amp - 1.0) * cos + sq),
            2.0 * amp * ((amp - 1.0) - (amp + 1.0) * cos),
            amp * ((amp + 1.0) - (amp - 1.0) * cos - sq),
            (amp + 1.0) + (amp - 1.0) * cos + sq,
            -2.0 * ((amp - 1.0) + (amp + 1.0) * cos),
            (amp + 1.0) + (amp - 1.0) * cos - sq,
        )
    }

    fn normalised(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    fn prewarp(hz: f32, sample_rate: f32) -> (f32, f32) {
        Self::prewarp_q(hz, Q, sample_rate)
    }

    fn prewarp_q(hz: f32, q: f32, sample_rate: f32) -> (f32, f32) {
        let w = 2.0 * PI * hz / sample_rate;
        (w.cos(), w.sin() / (2.0 * q))
    }

    /// The gain in dB at `hz`, for the editor's response display.
    pub fn gain_db(&self, hz: f32, sample_rate: f32) -> f32 {
        let w = 2.0 * PI * hz / sample_rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let num = ((self.b0 + self.b1 * c1 + self.b2 * c2).powi(2) + (self.b1 * s1 + self.b2 * s2).powi(2)).sqrt();
        let den = ((1.0 + self.a1 * c1 + self.a2 * c2).powi(2) + (self.a1 * s1 + self.a2 * s2).powi(2)).sqrt();
        20.0 * (num / den).max(1e-6).log10()
    }
}

/// One channel of a biquad, in transposed direct form II.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    s1: f32,
    s2: f32,
}

impl Biquad {
    #[inline]
    pub fn process(&mut self, c: &Coefficients, x: f32) -> f32 {
        let y = c.b0 * x + self.s1;
        self.s1 = c.b1 * x - c.a1 * y + self.s2;
        self.s2 = c.b2 * x - c.a2 * y;
        y
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoffs_are_three_db_down() {
        let sr = 48_000.0;
        let low = Coefficients::low_cut(100.0, sr);
        assert!((low.gain_db(100.0, sr) + 3.01).abs() < 0.05);
        assert!(low.gain_db(5_000.0, sr).abs() < 0.01);
        let high = Coefficients::high_cut(5_000.0, sr);
        assert!((high.gain_db(5_000.0, sr) + 3.01).abs() < 0.05);
        assert!(high.gain_db(100.0, sr).abs() < 0.01);
    }

    #[test]
    fn cabinet_shapes_have_their_gains() {
        let sr = 48_000.0;
        // A Butterworth high-pass and low-pass are 3 dB down at their corner.
        assert!((Coefficients::highpass(80.0, Q, sr).gain_db(80.0, sr) + 3.01).abs() < 0.05);
        assert!((Coefficients::lowpass(4_000.0, Q, sr).gain_db(4_000.0, sr) + 3.01).abs() < 0.05);
        // A bell has its gain at its centre, and is flat well away from it.
        let bell = Coefficients::peaking(2_000.0, 1.2, 3.0, sr);
        assert!((bell.gain_db(2_000.0, sr) - 3.0).abs() < 0.05);
        assert!(bell.gain_db(20.0, sr).abs() < 0.2);
        // A low shelf has its full gain at DC and none at the top.
        let shelf = Coefficients::low_shelf(110.0, 4.0, sr);
        assert!((shelf.gain_db(20.0, sr) - 4.0).abs() < 0.1);
        assert!(shelf.gain_db(10_000.0, sr).abs() < 0.1);
    }

    #[test]
    fn ends_of_the_range_are_off() {
        assert_eq!(Coefficients::low_cut(LOW_CUT_MIN_HZ, 48_000.0), Coefficients::IDENTITY);
        assert_eq!(Coefficients::high_cut(HIGH_CUT_MAX_HZ, 48_000.0), Coefficients::IDENTITY);
    }

    #[test]
    fn filters_the_signal_like_its_response() {
        let sr = 48_000.0;
        let c = Coefficients::low_cut(200.0, sr);
        let mut f = Biquad::default();
        let x: Vec<f32> = (0..48_000).map(|i| (2.0 * PI * 50.0 * i as f32 / sr).sin()).collect();
        let y: Vec<f32> = x.iter().map(|&v| f.process(&c, v)).collect();
        let peak = y[24_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let expected = 10f32.powf(c.gain_db(50.0, sr) / 20.0);
        assert!((peak - expected).abs() < 0.01, "{peak} against {expected}");
    }
}
