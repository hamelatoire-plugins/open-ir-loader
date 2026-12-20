//! Host compatibility checks (ADR 0013): the output must not depend on how the host cuts the
//! audio into blocks. Test-only.
//!
//! Each run drives the same pieces the plugin's `process` does, per sample frame: the settings
//! are taken on the frames `Tone::update_due` names, then the convolution, the built-in cabinet
//! and the filters. The host's block size only decides where the calls are split, as it does in
//! `process`. The plugin's `process` itself needs a host, so it isn't driven here.

use crate::cabinet::{Mic, Speaker};
use crate::engine::{block_for, Engine, MAX_CHANNELS};
use crate::tone::Tone;

const SR: f32 = 48_000.0;
/// The host block sizes a DAW or an offline bounce may use.
const BLOCKS: [usize; 9] = [1, 7, 64, 100, 441, 480, 512, 1024, 4096];
/// The output must match to rounding, since nothing in the chain depends on the block.
const TOLERANCE: f32 = 1e-6;

/// A decaying bass-like pluck, the right channel a little different.
fn input(frames: usize, sample_rate: f32) -> Vec<[f32; 2]> {
    use std::f32::consts::TAU;
    (0..frames)
        .map(|n| {
            let t = n as f32 / sample_rate;
            let env = 0.5 * (-t / 0.4).exp();
            let l = env * ((TAU * 55.0 * t).sin() + 0.4 * (TAU * 110.0 * t).sin());
            let r = env * (0.8 * (TAU * 55.0 * t).sin() + 0.5 * (TAU * 110.0 * t + 0.3).sin());
            [l, r]
        })
        .collect()
}

/// A short stereo response: decaying noise, so the convolution has a tail to get right.
fn response(len: usize) -> Vec<Vec<f32>> {
    let mut state = 0x9e37_79b9u32;
    let mut channel = || {
        (0..len)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let noise = state as f32 / u32::MAX as f32 * 2.0 - 1.0;
                noise * (-(i as f32) / (len as f32 / 6.0)).exp() * 0.5
            })
            .collect()
    };
    vec![channel(), channel()]
}

/// What the plugin takes for one run: an IR (or none), a cabinet and the cutoffs.
#[derive(Clone, Copy)]
struct Setup {
    with_ir: bool,
    cabinet: Option<(Speaker, Mic)>,
    low_hz: f32,
    high_hz: f32,
}

/// Runs `audio` in host blocks of `host_block` frames.
fn run(audio: &[[f32; 2]], setup: Setup, host_block: usize) -> Vec<[f32; 2]> {
    let mut engine = if setup.with_ir {
        Engine::new(&response(3_000), MAX_CHANNELS, block_for(SR))
    } else {
        Engine::empty()
    };
    let mut tone = Tone::new(SR);
    let mut out = Vec::with_capacity(audio.len());
    for block in audio.chunks(host_block) {
        for frame in block {
            if tone.update_due() {
                tone.set(setup.low_hz, setup.high_hz, setup.cabinet);
            }
            let mut o = [0.0; MAX_CHANNELS];
            for (c, slot) in o.iter_mut().enumerate() {
                let dry = frame[c];
                let built = tone.cabinet(c, dry);
                let mut wet = if engine.is_empty() { built } else { engine.process(c, dry) };
                if !engine.is_empty() || tone.cabinet_on() {
                    wet = tone.filter(c, wet);
                }
                *slot = wet;
            }
            out.push(o);
        }
    }
    out
}

fn max_diff(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    a.iter().zip(b).flat_map(|(x, y)| (0..MAX_CHANNELS).map(move |c| (x[c] - y[c]).abs())).fold(0.0, f32::max)
}

fn assert_block_invariant(setup: Setup, name: &str) {
    let audio = input(SR as usize / 2, SR);
    let reference = run(&audio, setup, audio.len());
    for block in BLOCKS {
        let out = run(&audio, setup, block);
        let d = max_diff(&reference, &out);
        assert!(d < TOLERANCE, "{name}, host block {block}: max |diff| {d:e}");
    }
}

/// The convolution with both cutoffs on, the way a loaded IR plays.
#[test]
fn block_size_does_not_change_a_loaded_ir() {
    assert_block_invariant(Setup { with_ir: true, cabinet: None, low_hz: 80.0, high_hz: 6_000.0 }, "ir");
}

/// The built-in cabinet with no IR, each speaker and mic, since the cabinet keeps state per frame.
#[test]
fn block_size_does_not_change_the_built_in_cabinet() {
    for speaker in [Speaker::OneTwelve, Speaker::TwoTwelve, Speaker::FourTwelve, Speaker::FourTen] {
        for mic in [Mic::Centre, Mic::Edge] {
            let setup = Setup { with_ir: false, cabinet: Some((speaker, mic)), low_hz: 20.0, high_hz: 20_000.0 };
            assert_block_invariant(setup, &format!("{speaker:?} {mic:?}"));
        }
    }
}

/// Cutoffs that move from block to block are taken on the stream's frames, so a host that cuts
/// its blocks differently still gets the same smoothing (the fault fixed here).
#[test]
fn block_size_does_not_change_the_cutoffs_being_taken() {
    let audio = input(SR as usize / 4, SR);
    let reference = run(&audio, Setup { with_ir: true, cabinet: None, low_hz: 120.0, high_hz: 9_000.0 }, audio.len());
    for block in [1usize, 15, 17, 100, 480] {
        let out = run(&audio, Setup { with_ir: true, cabinet: None, low_hz: 120.0, high_hz: 9_000.0 }, block);
        assert!(max_diff(&reference, &out) < TOLERANCE, "host block {block}");
    }
}

/// With nothing chosen and no IR, the sound passes through unchanged at any block size.
#[test]
fn nothing_chosen_passes_the_sound_through() {
    let audio = input(4_800, SR);
    let out = run(&audio, Setup { with_ir: false, cabinet: None, low_hz: 20.0, high_hz: 20_000.0 }, 512);
    assert_eq!(out, audio);
}

/// Every common host sample rate gives a finite, audible sound with the cabinet on.
#[test]
fn every_common_sample_rate_gives_a_finite_sound() {
    for sr in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        let audio = input(sr as usize / 4, sr);
        let mut tone = Tone::new(sr);
        let mut peak = 0.0f32;
        for block in audio.chunks(512) {
            for frame in block {
                if tone.update_due() {
                    tone.set(20.0, 20_000.0, Some((Speaker::FourTen, Mic::Centre)));
                }
                let y = tone.cabinet(0, frame[0]);
                assert!(y.is_finite(), "{sr} Hz");
                peak = peak.max(y.abs());
            }
        }
        assert!(peak > 0.0, "{sr} Hz: silent");
    }
}
