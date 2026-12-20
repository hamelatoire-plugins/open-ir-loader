---
status: accepted (built)
---

# Telling the user a newer version is out: an opt-in check and a release file

Ported from Open Bass Pedalboard's ADR 0051, the same design across the `open-*` family.

Nothing tells a user that a newer version exists. The plugin now offers an opt-in check, off by default, in an **Updates** menu in the header.

- **Where the version comes from:** each release attaches `latest.json` (`version`, `tag`, `url`, `published`), written by `build.yml` from the release's own version. The plugin reads `releases/latest/download/latest.json`, which GitHub redirects to the newest release's copy. This is not the REST API, so it doesn't count against the 60-per-hour limit for unauthenticated requests. The REST API is tried only if that file is missing (a release made before this change).
- **When:** at most once a day, on a background thread started when the editor opens, never in `initialize()` and never on the audio thread. A failed attempt counts too, so an offline machine doesn't retry on every window open.
- **How it fails:** silently. Offline, a timeout, a 404, a malformed or oversized file, or a version that doesn't parse all mean no notice.
- **What it sends:** a request to `github.com` with the User-Agent `OpenIRLoader/<version>`, and nothing else: no host, no OS, no install ID. The state file holds a timestamp, the last version seen, the skipped version and the enabled flag, and stays in the user's data folder (`dirs::data_dir()/open-ir-loader/update.json`). It is global, not per session, so it is not a host parameter and is not saved in sessions.
- **What it opens:** the release page, in the user's browser. The plugin never downloads or installs anything. The URL from the file is accepted only under `https://github.com/hamelatoire-plugins/open-ir-loader/`.
- **The menu:** **New version** when a newer release that isn't skipped exists, with **Open release page**, **Skip this version** and **Dismiss** (this window only), and the **Check for updates** setting with a note of what is sent.

## Consequences

- Users who don't turn it on see no change and make no request.
- `ureq` 3 is added (MIT OR Apache-2.0, GPL-compatible), with its default rustls. `serde`, `serde_json` and `dirs` (MIT OR Apache-2.0) read and write the state file.
- The plugin's first network call is therefore a choice the user makes. The README says so.
- Sandboxed hosts that refuse the network see no notice; the plugin doesn't request an entitlement for it. The AUv3 is sandboxed and so carries `com.apple.security.network.client` (ADR 0014).

## Not verified

- The `releases/latest/download/latest.json` redirect against a real release. The first release with this change has to confirm it.
- The binary-size cost of `ureq`. Not measured here.
- The menu at the minimum window size, which is checked in the standalone (see the pull request).
