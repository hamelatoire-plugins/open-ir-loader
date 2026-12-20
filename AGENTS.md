# Open IR Loader

An impulse response loader for guitar and bass cabinets and short reverbs (VST3 and CLAP, plus an Audio Unit on macOS) in Rust, built with nice-plug and egui. `README.md` covers the features, how to build it and the release process. `docs/adr/` records why things are the way they are: read the ADR before changing what it covers. An ADR marked `proposed` isn't built on `main`.

## Commands

```sh
cargo test --lib                                      # convolution, loading, filters and allocation tests
cargo test --release --lib -- --ignored --nocapture   # CPU use of the longest response
cargo xtask bundle ir_loader --release                # target/bundled/IRLoader.vst3 and .clap
cargo run --release --bin ir-loader-standalone -- --input-device ""
```

Check changes to the editor in a host or the standalone, since the tests only cover the processing. Listen to changes to the convolution or the loading on real material through real cabinet and reverb files: the tests check the numbers, not the sound.

## Where things are

- `src/convolver.rs`: the zero-latency partitioned convolution (ADR 0003).
- `src/engine.rs`: an `Engine` per loaded response, the partition size, and the `Mailbox` that hands engines to the audio thread and back (ADR 0004).
- `src/loader.rs`: reads the file, caches it, applies Start, Length and Normalize, posts the engine and fills the editor's `Status` (ADR 0004). `src/ir.rs`: WAV reading, resampling, shaping, peaks and frequency response.
- `src/filters.rs`: Low cut and High cut, and the biquad shapes the built-in cabinet uses. `src/cabinet.rs`: the built-in cabinet (ADR 0016). `src/tone.rs`: the filters and the cabinet, taken on the stream's frames (ADR 0013). `src/lib.rs`: parameters, the saved file path (ADR 0005), the engine swap and crossfade, and `process`. `src/editor.rs`: the window and the file dialog. `src/update_check.rs`: the opt-in update notice (ADR 0012). `src/accessibility.rs`: keyboard steps and contrast (ADR 0015). `src/host_tests.rs`: block-size tests (ADR 0013).
- `installer/`: the Windows installer (`windows/`, ADR 0008), the macOS package (`macos/`, ADR 0010) and the Linux packages (`linux/build.sh`: .deb, .rpm and Arch, system-wide, ADR 0011).

## Rules the code depends on

- **Real-time safe `process`:** never allocate, free or lock on the audio thread. Engines are built by the loader and handed over through the `Mailbox`; the audio thread retires old ones instead of dropping them. `assert_process_allocs` fails debug builds that allocate in `process`, and `processing_never_allocates` makes the same check in the tests; keep it passing.
- **No latency:** the direct head covers exactly the one block of delay the FFT tail needs (ADR 0003). Changing the split or the partition size means keeping `matches_direct_convolution` and `unit_impulse_passes_the_input_through` passing; if a change adds latency, report it to the host with `set_latency_samples`.
- **Only the loader and the editor lock `Status` and the file cache.** The audio thread reads parameters and the mailbox, nothing else that's shared.
- **Saved identities are permanent:** hosts save the parameter `#[id]`s (including `cabinet` and `cabinet-mic`), the enum variants' `#[id]`s, the `ir-path` persisted field, `CLAP_ID`, `VST3_CLASS_ID`, the AU's manufacturer and subtype codes in `au/CMakeLists.txt` (ADR 0009) and the AUv3's subtype `Irl3` and bundle identifiers there (ADR 0014), the installer's `AppId` (ADR 0008), the macOS package identifiers (ADR 0010) and the Linux package names (ADR 0011). Renaming one breaks every saved session or install, so add new ones beside the old ones. The family's registry of them is ADR 0008 in hamelatoire-plugins/open-plugins-bundle.
- **GPL-3.0-or-later:** the project's licence (ADR 0002). A new dependency needs a GPL-compatible licence.

## Pull requests

- `main` only accepts pull requests, and a ruleset requires the checks `Build windows`, `Build linux` and `Build macos-universal` by name. Renaming the build job in `.github/workflows/build.yml` means updating the ruleset. Auto-merge is on, so a pull request can be set to merge once those checks pass.
- A merged pull request publishes a release only when it has a `release:patch`, `release:minor` or `release:major` label (ADR 0007). Leave the label to the user unless they name one.
- Commit with the GitHub noreply address. The repository is public, so personal email addresses, local paths and credentials stay out of commits.
- Stage files by exact path.
- Show visible changes with screenshots in the pull request description. For changes with nothing visible, say so instead.
- After a release, `/update-website` brings `site/` up to date with it.
