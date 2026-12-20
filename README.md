# Open IR Loader

An impulse response loader for guitar and bass cabinets and short reverbs, in VST3 and CLAP
formats (plus Audio Unit on macOS), written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui.

<img src="docs/screenshots/plugin.png" alt="Open IR Loader with a closed-back 4x12 cabinet response loaded: the file's name and details, its waveform on a dB scale with Start and End markers, its frequency response with the Low cut and High cut drawn in, and the Start, Length, Low cut, High cut, Mix and Output knobs beside the Normalize switch" width="720">

- Load any **WAV** impulse response (mono or stereo, 8 to 32-bit integer or 32-bit float, any
  sample rate) with **Load IR…**, and step through the other files in its folder with **◀** and
  **▶**. It's resampled to your session's rate.
- **Zero latency:** the start of the response is convolved directly and the rest by FFT, so
  nothing you play through it is delayed.
- **Start** skips silence at the beginning, and **Length** (10 ms to 2 s) cuts a long response
  short, with a short fade.
- **Normalize** levels responses to each other, so noise comes out as loud as it went in.
  Turn it off to play a file at its own level.
- **Low cut** and **High cut** (12 dB per octave) on the convolved sound, **Mix** with the dry
  sound, and **Output** level.
- The file's waveform, with what Start and Length keep, and its frequency response with the
  filters applied.
- A stereo response keeps its channels apart: left through left, right through right. A mono
  response serves both channels.
- The session saves the file's path and loads it again when it opens. With no file loaded, the
  sound passes through unchanged, or through the **built-in cabinet** if you choose one: 1x12
  combo, 2x12, 4x12 or 4x10 bass, with a **Centre** or **Edge** mic. It's off by default.
- **Updates** in the header can tell you when a newer release is out. It's off until you turn
  on **Check for updates**. When it's on, the plugin asks GitHub for the latest release at most
  once a day, sending your IP address and the plugin's version, and it only opens the release
  page; it never downloads or installs anything.
- Drag the corner to resize the window. Drag a knob up or down to turn it, hold Shift for fine
  steps, and double-click to reset it.

## How it works

`src/convolver.rs` convolves the first 128 samples of the response directly and the rest with
uniform partitioned FFT convolution, whose one block of delay the direct part covers exactly.
`src/loader.rs` reads, resamples and prepares the response on a background thread and hands it
to the audio thread without locks, crossfading from the previous one, so the audio thread never
allocates, frees or waits.

Decisions behind the design, and the alternatives that were turned down, are recorded in
[`docs/adr/`](docs/adr). Check there before changing how something works. An ADR marked
`proposed` isn't built on `main` yet.

## Building

```sh
cargo xtask bundle ir_loader --release
```

This writes `target/bundled/IRLoader.vst3` and `IRLoader.clap`. On Windows, copy them to
`C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or use the
installer below.

Every push to `main` and every pull request is built for Windows, Linux and macOS (universal:
Apple Silicon and Intel) by `.github/workflows/build.yml`. The bundles are attached to each run
as artifacts. A pull request that only changes the website or documentation (`site/`, `docs/`,
`.claude/`, `.github/workflows/pages.yml` or any `.md` file) skips the build steps, so its
required checks pass at once.

The macOS build also has `IRLoader.component`, an Audio Unit for Logic, GarageBand and other
hosts that only load Audio Units. It's the CLAP wrapped with
[clap-wrapper](https://github.com/free-audio/clap-wrapper), with the CLAP inside it, so it works
on its own. To build it on a Mac, run `./au/build.sh` after
`cargo xtask bundle-universal ir_loader --release`. CI checks it with Apple's `auval`.

It also has `IRLoader AUv3.app`, an AUv3 for hosts that load only AUv3 extensions. Open it once
so macOS lists the extension. It's built with `./au/build-auv3.sh` and needs Xcode.

The macOS builds aren't signed, so macOS blocks them at first. After copying them to
`~/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/CLAP` and
`~/Library/Audio/Plug-Ins/Components`, clear the quarantine flag with
`xattr -dr com.apple.quarantine` on each bundle.

There's also a standalone app:

```sh
cargo run --release --bin ir-loader-standalone -- --input-device ""
```

An empty `--input-device` lists the available inputs. Pass one of the names to play through it.
If WASAPI complains about the buffer size, pass `--sample-rate` and `--period-size` to match the
interface, such as `--sample-rate 44100 --period-size 1024`.

On Linux, the file dialog uses the XDG desktop portal, which GNOME, KDE and most other desktops
provide.

### Installing on Windows with the wizard

Download `open-ir-loader-<version>-windows-setup.exe` from the
[latest release](https://github.com/hamelatoire-plugins/open-ir-loader/releases/latest) and run
it. It asks for administrator rights, then has a checkbox for each format: VST3 goes to
`C:\Program Files\Common Files\VST3` and CLAP to `C:\Program Files\Common Files\CLAP`. Run it
again to update. The installer isn't signed, so SmartScreen may warn about it. Choose
"More info", then "Run anyway".

To build the installer yourself, install [Inno Setup](https://jrsoftware.org/isinfo.php) 6,
bundle the plugin, then run `installer/windows/build.ps1`:

```powershell
cargo xtask bundle ir_loader --release
./installer/windows/build.ps1
```

It writes the installer to `target/installer/`.

### Installing on macOS with the installer

Download `open-ir-loader-<version>-macos.pkg` from the
[latest release](https://github.com/hamelatoire-plugins/open-ir-loader/releases/latest) and open it.
Choose **Customize** to untick formats. The plugin (universal: Apple Silicon and Intel) goes to
`/Library/Audio/Plug-Ins/VST3`, `.../CLAP` and `.../Components` (the Audio Unit),
so the installer asks for an administrator password. Open a newer one to update.

The package isn't signed or notarized yet, so macOS refuses to open it at first:

- **macOS 15 Sequoia and later:** click **Done**, open **System Settings → Privacy & Security**,
  scroll down to the message about the package and click **Open Anyway**, then confirm with your
  password.
- **macOS 14 and earlier:** Control-click (or right-click) the package in Finder, choose
  **Open**, then **Open** again in the dialog.

Plugins installed by the package aren't quarantined, so they load without the `xattr` step the
zip needs. If you copied the plugin to `~/Library/Audio/Plug-Ins` before, delete that copy so
your host doesn't list it twice. macOS has no uninstaller for packages: to remove the plugin,
delete its bundles from the folders above, then forget its receipts:

```sh
pkgutil --pkgs | grep com.hamelatoire.open-ir-loader
sudo pkgutil --forget com.hamelatoire.open-ir-loader.vst3   # and .clap, .au
```

To build the package yourself on a Mac, bundle the plugin and the Audio Unit as above, then run
`./installer/macos/build.sh`. It writes the package to `target/installer/`. See
[ADR 0010](docs/adr/0010-macos-installer-with-pkgbuild.md).

### Installing on Linux with a package

Each release has a package for each distribution family, from the
[latest release](https://github.com/hamelatoire-plugins/open-ir-loader/releases/latest):

- Debian and Ubuntu: `open-ir-loader-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-ir-loader-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-ir-loader-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

The plugins go to `/usr/lib/vst3/IRLoader.vst3` and `/usr/lib/clap/IRLoader.clap`, where hosts
look by default. Installing needs root. Remove the plugin with the same package manager:
`sudo apt remove open-ir-loader`, `sudo dnf remove open-ir-loader` or `sudo pacman -R open-ir-loader`.

Without root, copy the bundles into `~/.vst3` and `~/.clap` from the zip instead. Then your host
may list the plugin twice if the package is installed too.

To build the packages yourself, bundle the plugin, then run `./installer/linux/build.sh`. It
builds whichever of `dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to
`target/installer/`. Run `makepkg` as a normal user. See
[ADR 0011](docs/adr/0011-linux-packages.md).

## Tests

```sh
cargo test --lib
```

The tests check the convolution against direct convolution for responses shorter than, as long
as and longer than a partition, that a unit impulse passes the input through exactly and a
delayed one delays it, the resampler's pitch, level and length, reading a WAV file, Start,
Length and Normalize, the filters' cutoffs, the built-in cabinet, the update notice's version
and file rules, the host block size (the output must not depend on it), the contrast of the text,
the hand-over of engines between threads, and that processing never allocates. `cargo test --release --lib -- --ignored --nocapture` measures the
CPU use of a two-second stereo response.

## Releases

To publish a [release](https://github.com/hamelatoire-plugins/open-ir-loader/releases), add a
label to the pull request before merging it:

| Label           | Example         |
| --------------- | --------------- |
| `release:patch` | 0.1.4 → 0.1.5   |
| `release:minor` | 0.1.4 → 0.2.0   |
| `release:major` | 0.1.4 → 1.0.0   |

A merge without one of these labels publishes nothing. The release has the VST3 and CLAP
bundles for Windows, Linux and macOS attached, the Audio Unit in the macOS zip, the Windows and macOS
installers, and the Linux packages (.deb, .rpm and Arch). To publish a specific version, push a tag such as `v0.2.0`. See
[ADR 0007](docs/adr/0007-release-label-on-the-pull-request.md).

After a release, run `/update-website` in Claude Code. The skill in
`.claude/skills/update-website/` compares the site in `site/` with what the release contains,
then opens a pull request for whatever is out of date.

## Licence

GPL-3.0-or-later; see `COPYING`.
