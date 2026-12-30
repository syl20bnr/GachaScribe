# Working on GachaScribe

Install Git LFS, then run `git lfs install` before cloning. In an existing checkout, run
`git lfs pull` to download the fonts and application icons used by the build.

Keep checkouts of Metabolic, for the engine, and of Ueye beside this one:

```text
github/syl20bnr/learn-chinese-with-gacha
github/tracel/metabolic
github/tracel/ueye
```

The application and the browser reader build on whatever that Ueye checkout
holds; a release builds on the revisions named in
`.github/actions/setup/action.yml`. `rust-toolchain.toml` names the Rust version.
Windows needs the MSVC build tools, macOS those of Xcode, and Ubuntu or Debian:

```sh
sudo apt-get install pkg-config libasound2-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev
```

```powershell
xtask run                     # build and run, engine included
xtask run -- --mini
xtask run --without-engine    # the engine's first build is long
xtask check format
xtask check lint
xtask test unit
xtask validate                # audit, format, lint, typos and tests
xtask icons                   # draw the icons again from src/quill.rs and assets/brand
xtask web build --release     # the browser reader, into web/dist
xtask bundle                  # the optimized application, in target/GachaScribe
xtask package                 # what a release ships for this system, in dist
```

Without the installed `xtask` wrapper, `cargo xtask` takes the same arguments.

Three Cargo workspaces share this repository, because each selects what the
others must not:

| | |
| --- | --- |
| `.` | The application, `domain` (what the browser reader shares) and `xtask` |
| `engine` | Metabolic and Burn, at their own versions; always built optimized |
| `web` | The browser reader, on Ueye's egui backend: Iced does not run there |

The engine's tests are run from its folder: `cargo test --release`.
`web build` needs the `wasm32-unknown-unknown` target and `wasm-bindgen` 0.2.129,
in `target/web-tools/bin` or on the `PATH`. `GACHASCRIBE_WEB_DIR` names another
bundle to serve.

## Look without opening a window

`--preview` draws a window on the processor and saves it as a PNG. Nothing opens
or plays, no shortcut is taken, and the data is a fixture in a temporary folder:

```powershell
xtask run --without-engine -- --preview C:\Temp\home.png --preview-state ready
xtask run --without-engine -- --preview C:\Temp\bar.png --mini --preview-state ready
```

| | |
| --- | --- |
| `--preview-page` | `home`, `phrases`, `dictionary`, `settings` or `about` |
| `--preview-section` | The tab of the settings: `capture`, `transcription`, `translation`, `subtitles` or `notebook` |
| `--preview-update` | `checking`, `current`, `available`, `obstacle`, `installing` or `failed` |
| `--preview-state` | `idle`, `recording`, `realtime`, `realtime-loading`, `realtime-draft`, `realtime-line`, `realtime-signed-out`, `transcribing`, `enriching`, `ready`, `long`, `aligned-long`, `historical`, `missing-meaning` or `error` |
| `--preview-whisper` | `missing`, `sign-in`, `download`, `loading` or `ready` |
| `--preview-size 1180x780`, `--preview-scale 1.5` | The window, or the display the bar stands on |
| `--preview-hover X Y`, `--preview-click X Y`, `--preview-scroll Y` | What the pointer does first |
| `--bar-top`, `--preview-bar-opacity 0.3`, `--preview-opacity-open` | The bar |
| `--preview-words`, `--preview-dictionary-query nihao` | The dictionary |
| `--preview-audio SAVED.wav` | The spectrum of an existing mono recording |

## Live subtitles over a recording

`--rehearse SAVED.wav` runs live subtitles over a mono `f32` WAV, at the pace it
was recorded, and prints each step with its time. It plays nothing, records
nothing, translates nothing and keeps nothing; it does load Whisper on the
graphics card, the one of the data folder.

```powershell
xtask run -- --rehearse C:\Temp\dialogue.wav
```

## One part, three systems

| | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Sound of the computer | WASAPI loopback | Core Audio tap, 14.6 or later | The monitor of the PulseAudio or PipeWire output |
| Subtitle bar | Layered window | Floating panel | Layer shell on Wayland, else an X11 window |
| Shortcuts | `global-hotkey` | `global-hotkey` | `global-hotkey` on X11, the desktop portal on Wayland |
| Sign-ins | DPAPI | A file only you can read | A file only you can read |
| Graphics card | Vulkan | Metal | Vulkan |

## Other tools

- `--transcribe AUDIO.wav` prints what the installed Whisper hears. It uses the
  graphics card.
- `--record OUTPUT.wav` records the sound the computer plays until `OUTPUT.stop`
  exists, for at most 90 seconds.
- `--serve-library --library-fixture` serves two example phrases to the browser.

One test plays a quiet tone and records it back. It is ignored unless named:

```powershell
cargo test --locked loopback_records -- --ignored --nocapture
```

[AGENTS.md](../AGENTS.md) holds the rules for working here,
[VALIDATION.md](../VALIDATION.md) what was checked and when, and
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) the licenses of what is embedded.
The first notebook is a copy of `assets/vocabulaire_chinois_NTE.html`, described
in `reference.json`; the original is never changed.
