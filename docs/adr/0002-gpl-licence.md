---
status: accepted (built)
---

# GPL-3.0-or-later licence

The project is GPL-3.0-or-later, like every plugin in the family. nice-plug's VST3 bindings are MIT/Apache-2.0, so the framework no longer forces the GPL; it's a choice, made so that the plugins and the code they share (the editor's knobs and colours, the build and installer scripts) stay free together. The FFT crates (realfft and rustfft), the WAV reader (hound) and the file dialog (rfd) are MIT or Apache-2.0, which the GPL accepts.

## Consequences

- Every new dependency needs a GPL-compatible licence.
- Code copied from the other plugins can move freely, since they share the licence.
