---
status: accepted (built)
---

# Host compatibility: block-size tests, a non-blocking validator job, and no latency change

Ported from Open Bass Pedalboard's ADRs 0069 and 0078.

## Block size

The output must not depend on how the host cuts its audio into blocks. Offline bounces and real-time playback use different sizes.

- The filters' cutoffs are smoothed and taken every 16 frames. They were taken every 16 frames of each host block, so a block whose length wasn't a multiple of 16 advanced the smoothers by a different amount, and the output changed with the block size. The cutoffs are now taken on the frames of the stream (`Tone::update_due`), counted from playback's start.
- `src/host_tests.rs` checks the convolution, the built-in cabinet and the filters at host block sizes from 1 to 4096, at each speaker and mic, and that the cutoffs taken don't depend on the block. The tests drive the same per-frame pieces `process` calls; the nice-plug `process` itself needs a host and isn't driven here.

## Latency

The plugin reports no latency and changes none. The convolution is zero-latency by design (ADR 0003), and the built-in cabinet, the filters and the mix add none. So nothing needs reporting from `activate()`, and nothing reports from a parameter or footswitch (CLAP 1.2 allows a latency change only in `activate`, ADR 0078 in the pedalboard). A later change that adds latency must report it from `activate()` and must not follow a parameter.

## Validators

`build.yml` has a `validate` job: `clap-validator` on the CLAP for Windows and Linux, and `pluginval` on the VST3 for Windows, both at pinned versions. It is not in the ruleset, so a failure shows on the pull request without blocking a merge. It unpacks with `7z` on Windows, since the Windows runner has no `unzip`.

## Consequences

- `cargo test --lib` runs the host tests on every platform.
- A validator failure is read from its log, and named in the pull request, rather than guessed at.
