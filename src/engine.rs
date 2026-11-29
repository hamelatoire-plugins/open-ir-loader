//! The convolution engine for one loaded response, and the lock-free handover from the loader to
//! the audio thread (ADR 0004).

use crate::convolver::{Convolver, Kernel};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

pub const MAX_CHANNELS: usize = 2;

/// The partition size for a sample rate: 128 samples at 44.1 and 48 kHz, doubled for each
/// doubling of the rate, so the tail's cost per second stays about the same (ADR 0003).
pub fn block_for(sample_rate: f32) -> usize {
    128 * ((sample_rate / 48_000.0).ceil().max(1.0) as usize).next_power_of_two()
}

/// Everything the audio thread needs to convolve with one response, built off the audio thread.
/// An engine with no kernels passes the input through, for when no response is loaded.
pub struct Engine {
    kernels: Vec<Kernel>,
    convolvers: Vec<Convolver>,
    /// The kernel each channel uses.
    map: [usize; MAX_CHANNELS],
    tail: usize,
}

impl Engine {
    /// An engine that passes the input through.
    pub fn empty() -> Self {
        Self { kernels: Vec::new(), convolvers: Vec::new(), map: [0; MAX_CHANNELS], tail: 0 }
    }

    /// An engine for `bus_channels` channels of audio. A mono response serves both channels. A
    /// stereo response convolves the left channel with its left and the right with its right, or
    /// a mono bus with the two averaged.
    pub fn new(response: &[Vec<f32>], bus_channels: usize, block: usize) -> Self {
        let bus_channels = bus_channels.clamp(1, MAX_CHANNELS);
        let kernels: Vec<Kernel> = match (response.len(), bus_channels) {
            (0, _) => return Self::empty(),
            (1, _) => vec![Kernel::new(&response[0], block)],
            (_, 1) => {
                let mid: Vec<f32> = response[0].iter().zip(&response[1]).map(|(l, r)| 0.5 * (l + r)).collect();
                vec![Kernel::new(&mid, block)]
            }
            _ => vec![Kernel::new(&response[0], block), Kernel::new(&response[1], block)],
        };
        let map = [0, kernels.len() - 1];
        let convolvers = (0..MAX_CHANNELS).map(|c| Convolver::new(&kernels[map[c]])).collect();
        let tail = kernels.iter().map(Kernel::len).max().unwrap_or(0);
        Self { kernels, convolvers, map, tail }
    }

    /// How long the output rings after the input stops, in samples.
    pub fn tail(&self) -> usize {
        self.tail
    }

    pub fn is_empty(&self) -> bool {
        self.kernels.is_empty()
    }

    pub fn reset(&mut self) {
        for c in &mut self.convolvers {
            c.reset();
        }
    }

    /// Convolves one sample of `channel`.
    #[inline]
    pub fn process(&mut self, channel: usize, x: f32) -> f32 {
        if self.kernels.is_empty() {
            return x;
        }
        let channel = channel.min(MAX_CHANNELS - 1);
        self.convolvers[channel].process(&self.kernels[self.map[channel]], x)
    }
}

/// Hands engines from the loader to the audio thread and back without locks or allocation on
/// the audio thread. The loader [`post`](Self::post)s a new engine. The audio thread
/// [`take`](Self::take)s it and later [`retire`](Self::retire)s the one it replaced, which the
/// loader or the editor frees with [`collect`](Self::collect), so the audio thread never frees
/// memory either.
pub struct Mailbox {
    incoming: AtomicPtr<Engine>,
    retired: AtomicPtr<Engine>,
}

impl Default for Mailbox {
    fn default() -> Self {
        Self { incoming: AtomicPtr::new(ptr::null_mut()), retired: AtomicPtr::new(ptr::null_mut()) }
    }
}

impl Mailbox {
    /// Offers a new engine, replacing one the audio thread hasn't taken yet. Not for the audio
    /// thread, since it may free that one.
    pub fn post(&self, engine: Box<Engine>) {
        let old = self.incoming.swap(Box::into_raw(engine), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: only `post` and `take` swap pointers out of `incoming`, and each pointer
            // came from `Box::into_raw`, so whoever swaps it out owns it.
            drop(unsafe { Box::from_raw(old) });
        }
        self.collect();
    }

    /// The newest posted engine, if there's one. Real-time safe.
    pub fn take(&self) -> Option<Box<Engine>> {
        let engine = self.incoming.swap(ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: as in `post`.
        (!engine.is_null()).then(|| unsafe { Box::from_raw(engine) })
    }

    /// Hands back an engine the audio thread is done with. Real-time safe. Gives it back if the
    /// last one hasn't been collected yet, so the caller can try again later.
    pub fn retire(&self, engine: Box<Engine>) -> Result<(), Box<Engine>> {
        let raw = Box::into_raw(engine);
        match self.retired.compare_exchange(ptr::null_mut(), raw, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(()),
            // SAFETY: the exchange failed, so `raw` is still only ours.
            Err(_) => Err(unsafe { Box::from_raw(raw) }),
        }
    }

    /// Frees a retired engine. Not for the audio thread.
    pub fn collect(&self) {
        let old = self.retired.swap(ptr::null_mut(), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: only `collect` swaps pointers out of `retired`.
            drop(unsafe { Box::from_raw(old) });
        }
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        drop(self.take());
        self.collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_size_follows_the_sample_rate() {
        assert_eq!(block_for(44_100.0), 128);
        assert_eq!(block_for(48_000.0), 128);
        assert_eq!(block_for(96_000.0), 256);
        assert_eq!(block_for(192_000.0), 512);
    }

    #[test]
    fn empty_engine_passes_the_input_through() {
        let mut e = Engine::empty();
        assert_eq!(e.process(0, 0.3), 0.3);
        assert_eq!(e.process(1, -0.7), -0.7);
    }

    #[test]
    fn stereo_response_keeps_the_channels_apart() {
        let mut e = Engine::new(&[vec![1.0], vec![0.5]], 2, 128);
        assert_eq!(e.process(0, 1.0), 1.0);
        assert_eq!(e.process(1, 1.0), 0.5);
        let mut mono = Engine::new(&[vec![1.0], vec![0.5]], 1, 128);
        assert_eq!(mono.process(0, 1.0), 0.75);
        let mut shared = Engine::new(&[vec![0.25]], 2, 128);
        assert_eq!(shared.process(1, 1.0), 0.25);
    }

    #[test]
    fn mailbox_hands_over_the_newest_engine_and_takes_back_the_old() {
        let mailbox = Mailbox::default();
        assert!(mailbox.take().is_none());
        mailbox.post(Box::new(Engine::new(&[vec![1.0]], 1, 128)));
        mailbox.post(Box::new(Engine::new(&[vec![0.5]], 1, 128)));
        let mut newest = mailbox.take().unwrap();
        assert_eq!(newest.process(0, 1.0), 0.5);
        assert!(mailbox.take().is_none());

        assert!(mailbox.retire(newest).is_ok());
        let second = mailbox.retire(Box::new(Engine::empty()));
        assert!(second.is_err(), "the slot is full until it's collected");
        mailbox.collect();
        assert!(mailbox.retire(second.unwrap_err()).is_ok());
    }

    /// How much of one core a two-second stereo response takes at 48 kHz. Run with
    /// `cargo test --release --lib -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cpu_use_of_the_longest_response() {
        let sr = 48_000.0;
        let ir: Vec<f32> = (0..96_000).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
        let mut e = Engine::new(&[ir.clone(), ir], 2, block_for(sr));
        let seconds = 10;
        let start = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..seconds * sr as usize {
            let x = (i % 100) as f32 / 100.0;
            sum += e.process(0, x) + e.process(1, x);
        }
        let used = start.elapsed().as_secs_f32() / seconds as f32;
        println!("{:.1}% of a core ({sum})", used * 100.0);
    }
}

