---
status: accepted (built)
---

# Zero-latency partitioned convolution

A cabinet impulse response is played live, so the plugin should add no latency, and a two-second reverb response at 96 kHz has to fit in a small share of one core. `src/convolver.rs` splits the response at one partition of `B` samples:

- **The head, `h[0..B]`, is convolved directly**, one sample at a time. That's `B` multiplies per sample, cheap for `B` = 128.
- **The tail, `h[B..]`, uses uniform partitioned overlap-save** with FFTs of `2B`: every `B` input samples, one forward FFT goes into a frequency-domain delay line, each partition's spectrum multiplies the input spectrum from that many blocks ago, and one inverse FFT gives the tail's next `B` samples. Since the tail starts `B` samples into the response, that one block of delay is exactly what it needs.

The sum has no latency, so the plugin reports none. `B` is 128 at 44.1 and 48 kHz and doubles with each doubling of the rate (`engine::block_for`), which keeps the tail's cost per second about the same. A two-second stereo response at 48 kHz takes about 4% of one core in a release build (`cpu_use_of_the_longest_response`, an ignored test). The FFTs come from realfft (on rustfft), with the inverse transform's scale folded into the stored spectra.

## Considered Options

- **Plain FFT overlap-add with one large block:** simple and the cheapest per sample, but its latency is the whole block, which is too much for a guitarist playing through it.
- **Uniform partitions with a latency of `B`, no direct head:** simpler, but 2.7 ms of latency for nothing when the head costs so little.
- **Non-uniform partitions (small blocks first, then larger ones):** cheaper for long reverbs, but the large blocks need their work spread over several callbacks, or a worker thread, to avoid a spike. The responses this plugin is for are short, so it isn't worth that yet.

## Consequences

- The FFT work happens once every `B` samples, so CPU use per host buffer is uneven when the buffer is smaller than `B`.
- Responses are capped at two seconds after Start ([ADR 0004](0004-loading-off-the-audio-thread.md)). Longer reverbs would want non-uniform partitions first.
- `matches_direct_convolution`, `unit_impulse_passes_the_input_through` and `a_delayed_impulse_delays_the_input` check the convolver against direct convolution for responses shorter than, equal to and longer than a partition. A change to the partitioning must keep them passing.
