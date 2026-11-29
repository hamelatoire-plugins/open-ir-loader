---
status: accepted (built)
---

# The session saves the response's file path

The plugin saves the chosen file's path in its state (`#[persist = "ir-path"]`), not the samples. nice-plug restores state before it calls `activate()`, and `activate()` builds the engine on the spot, so a session that opens plays its response from the first block. A change of sample rate goes through `activate()` too, which resamples the file.

The editor picks the file with rfd's native dialog. On Windows and Linux the dialog runs on its own thread, so the host isn't blocked while it's open. macOS only allows dialogs on the main thread, which is where the editor runs there. The ◀ and ▶ buttons load the previous or next WAV file in the same folder, for auditioning cabinets quickly.

## Considered Options

- **Saving the samples in the state:** a session would open on any computer, but nice-plug saves state as JSON, so a two-second stereo response would add several megabytes to every session and preset.
- **Drag and drop onto the editor:** baseview doesn't hand file drops to egui yet.

## Consequences

- Moving or renaming the file, or opening the session on another computer, leaves the plugin passing the sound through, with "Couldn't load it" and the reason in the editor. Loading the file again fixes it.
- `ir-path` is a saved identity like the parameter IDs: renaming it loses the response in every saved session.
