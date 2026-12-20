---
status: accepted (built)
---

# A built-in cabinet for when no impulse response is loaded

Ported from Open Bass Pedalboard's ADR 0040, voiced for guitar and bass rather than bass alone. The cabinet, Mix, Low cut, High cut and Level are in ADR 0021 of the pedalboard; the plugin already had the last four, so only the cabinet is new here.

## What was already here

- **Mix**, **Output** (the level after everything else), **Low cut** and **High cut** act on the convolved sound, as ADR 0021 asks.
- A mono response plays both channels, and a stereo one plays each channel with its own side (ADR 0003 and `src/engine.rs`). The pedalboard's `convolver.rs` and `ir.rs` are the same code as here, so a fix to either applies to both.

## What was built

- **Built-in cabinet:** when no impulse response is loaded and a cabinet is chosen, the sound goes through it instead of passing through. Four speakers: **1x12 combo**, **2x12**, **4x12** and **4x10 bass** (ported). Each is a set of biquads (`src/cabinet.rs`): the enclosure's low end (a sealed high-pass, or for the ported 4x10 a fourth-order high-pass at its tuning and the port's bump), the speaker's cone peak, the top roll-off, and the mic.
- **Mic:** **Centre** (on the cone's axis and close, with a low-shelf lift) or **Edge** (off the cone's edge, with the top rolled off).
- **Parameters:** `cabinet` (Off, 1x12 combo, 2x12, 4x12, 4x10 bass) and `cabinet-mic` (Centre, Edge), both new ids. The editor's cabinet control sits under the Normalize switch; its curve is drawn in the response panel when no response is loaded.
- **Low cut and High cut** apply to the cabinet's output too.
- A loaded response takes over from the built-in cabinet. A response that fails to load keeps the cabinet, as it keeps the last good response.

## Decisions

1. **Off by default.** The pedalboard's ADR made the cabinet the default for a bass pedal. Here the plugin is an impulse response loader, and a session saved with no file passes the sound through. Making the cabinet on by default would change how every such session sounds when it's opened. The user can choose a cabinet at any time, and a later ADR can change the default.
2. **Four speakers rather than eight.** The pedalboard's 8x10, 1x15 and mic positions were bass-specific. These four cover a guitar combo, a stack and a bass cabinet.
3. **No measured targets.** The values are design values from the pedalboard's ADR, not measured from a real cabinet, and they're not tuned by ear here.

## Consequences

- `Tone` (`src/tone.rs`) holds Low cut, High cut and the cabinet, and is the one place that takes their settings. The plugin's `process` loop calls it.
- The cabinet's state is allocation-free and is rebuilt only when the choice changes.
- Switching the cabinet off is instant, so it can click. A short crossfade would avoid that; it isn't built.
- Checked by tests (`src/cabinet.rs`, `src/host_tests.rs`) and by reading. Not listened to on real material: that's still to do.
