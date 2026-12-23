# Validation

What was checked, newest first. Each part describes the application of its date:
names, paths and commands in the older ones are those of the time.

## Live subtitles · 2026-12-23

Checked:

- Tests: 75 pass on Windows and 76 on Ubuntu 24.04. A made-up game, Whisper and
  account go through the whole service: lines translated while listening goes on,
  music that leaves nothing behind, an account that fails, one that is missing,
  a Whisper that keeps failing, and a pause.
- Lint without warnings on Windows and Ubuntu, and for macOS from Ubuntu, which
  runs nothing.
- `--rehearse` over 14 recordings of a game put end to end, 160 seconds, on an
  RTX 4080 with a copy of an older Turbo package: 38 lines kept, the words of
  each shown about once a second while it was said, and a line transcribed about
  0.2 second after its pause. The same with music added under the voices. 30
  seconds of music alone left no line, where Whisper invented one three times
  before the filter knew it.
- On screen for some seconds, without a chime: the shortcuts are taken, the bar
  opens by itself and says that Whisper loads, then that it listens. The window
  in front stayed in front, and the engine left the graphics card at the end.
- Pictures of the bar before a line, during a translation, after it and without
  a sign-in, and of the home page.

One quiet line in the rehearsal, 站得高 声音就传得远, was right while it was
said and wrong once whole: the sound after it misled Whisper.

Not checked:

- A translation by ChatGPT: the tests stand in for the account, and none was
  asked of it.
- Lines heard from the sound card rather than from a file, and headphones
  unplugged meanwhile.
- A long session, its cost to a game being played, and the package the Console
  publishes now.

## Windows, macOS and Linux, with updates and releases · 2026-12-23

The engine follows Metabolic at `189358f72`, with the Burn it names.

Checked:

- Tests of the application, `domain` and `xtask`: 61 pass on Windows and 62 on
  Ubuntu 24.04. They cover an update that replaces a running program and starts
  it again, and one whose new version fails and gives its place back.
- Lint without warnings on Windows and Ubuntu, and for macOS from Ubuntu, which
  checks every type but links and runs nothing.
- Pictures of the About card and of the update page, and on Ubuntu of the bar and
  the home page.
- The lock files against clean checkouts of the revisions the workflows name.
- The engine's 9 tests, optimized, on Windows.
- `xtask package` on Windows: 319 MB, 114 MB once zipped. Unpacked by the tool
  the update uses, it is the same to the byte, its application draws the settings
  page and its engine starts.

Not checked:

- **macOS: nothing has run there**, neither the application, the recording, the
  panel, the shortcuts nor the tray. The same goes for the engine on Metal.
- Linux: the bar on a real desktop, on Wayland or X11, the shortcuts, the tray,
  the recording and the engine.
- The workflows on GitHub, the installers, signing, and an update from a real
  release: nothing is published yet.

## Iced, a separate engine and a new interface · 2026-12-23

Version 0.2.0: Ueye 0.23.4 on Iced, Metabolic and Burn at the revisions in
`engine/Cargo.lock`, the names `gachascribe` and `GACHASCRIBE_DATA_DIR`, and
Windows only.

Checked:

- Tests: 47 of the application, with the one that plays and records a tone
  through the sound card, 2 of `xtask`, 2 of the browser reader and 9 of
  the engine. Format, lint without warnings and typos in the four.
- `cargo audit` finds no vulnerability in any of the three lock files, after
  updating `serde_json`, `url` and `pulldown-cmark`. Unmaintained and yanked
  crates remain as warnings.
- Pictures of every page and of the bar, drawn by `--preview` in the states a
  player meets: recording, long phrase, error, Whisper to install, sign-in and
  download, at window widths from 860 to 1500.
- The browser reader on the example phrases, in a headless Edge.
- The move from `Eclats` on a copy of the real folder, without the ChatGPT
  sign-in: 74 files verified, 14 recordings kept, and a second run changed nothing.
- The engine starts, says that its model is missing and leaves when its input
  closes.
- Drawing the bar takes 6 ms of one processor core at 100 %, 13 ms at 150 % and
  22 ms at 200 %, in a development build. It is drawn only when something on it
  changes, fifteen times a second while recording.

On screen, over a game that was being played, with a development build on a
copy of the data and mouse messages posted to the bar:

- The bar is transparent over the game, and the game kept the keyboard
  throughout. Its opacity panel opens, it moves to the bottom and back, and it
  opens the main window.
- The main window draws, hides when closed, and a second launch shows it again
  in the instance already running.
- A capture of the game: 9.6 s recorded with a peak of 0.71, at 14 % of one
  processor core with the bar moving.

It found two faults, both corrected:

- A capture ended by itself on "A buffer underrun or overrun occurred". The
  audio library now also reports gaps after which its stream goes on; only the
  errors that end the stream end a capture.
- The bar took a click where the pointer had last moved, not where it was
  pressed.

Not checked yet:

- The global shortcuts pressed for real (Windows accepted both), the tray icon
  as Windows shows it, and the chimes by ear.
- Continuous listening, which needs Whisper installed.
- Signing in to Tracel Console, downloading Whisper and transcribing with it.
- A translation through ChatGPT with the sign-in moved from `Eclats`.

The application and the browser reader now build on the local Ueye clone, `main`
at `638e7d4f3` (0.23.4). That release has the correction made from here:
`HostContext` was left out of browser builds, so the egui backend did not compile
for `wasm32-unknown-unknown`.

The artwork is now the quill of `src/quill.rs`: triangles worked out from the
time, drawn alike by the application, the browser reader and `xtask icons`.
Previews get it already painted, because on the processor a canvas draws a mesh
one triangle after the other.

Seen on screen in the optimized application: the quill floats and the star goes
round it at 30 pictures a second, for 8 % of one processor core, and nothing
once the window is hidden. The browser reader was opened on the example phrases
in a real browser, without an error in its console.

## SQL, SPA and continuous transcription · 2026-10-30

The current implementation uses native embedded Turso 0.8.3 as the source of
truth. domain/ shares read models; database.rs/schema.sql own transactions,
constraints and checksummed migrations. WAVs/models remain files; HTML remains
import/export with original markup and uncertainty preserved. migration.rs
publishes a resumable verified copy, honors ECLATS_DATA_DIR and protects live
locks, external paths, host_id and opaque DPAPI credentials.

library_server.rs binds only 127.0.0.1 on a random port, using a per-session
capability and same-origin checks. web/src/reader.rs is a real portable Ueye
Program on the egui/WASM host, with browser fetch and explicit speech controls.
The browser never opens the native database directly.

Actual migration completed while GachaScribe was closed:

- New root: C:\Users\Sylvain\AppData\Local\GachaScribe.
  C:\Users\Sylvain\AppData\Local\Eclats is retained intact.
- All 79 original files have identical SHA-256 values in both roots, including
  audio, HTML, JSON and encrypted credentials. Capture IDs, raw/normalized text,
  translations, word groups, dictionary IDs/contexts and host_id were checked.
- Final DB version 2: 15 captures; 33 phrases, translations and notebook entries;
  142 word groups; 225 vocabulary items; 14 dictionary entries and source contexts.
  Migration 2 restored membership for 13 Ready captures absent from the old HTML,
  without rewriting that HTML or duplicating phrases.
- Native Turso integrity_check and foreign_key_check passed, also inspected via
  read-only SQLite. Two migration-only reopens were idempotent. The standalone
  gachascribe.v1-backup.db was independently checked (version 1, 15 captures).
- Production loopback API returned 33 phrases and 14 dictionary entries; 11
  phrases have supplied alignment. This read-only server stopped after 20 s.
  No production dictionary item, capture or enrichment was created by QA.
- Detailed inventories/results: gachascribe-migration-before.json and
  gachascribe-migration-report.json in the executor task directory.

Verification passed:

- xtask validate: format, lint, typos, audit and tests; 38 application, 2 browser
  reader and 1 xtask tests passed. No separate integration targets exist.
- xtask build: native debug binary with default Metabolic/Burn features.
- xtask web check, xtask web lint and xtask web build --release passed.
  Optimized WASM is 41,052,750 bytes, including Noto Sans SC and Phosphor.
- Three ignored native tests passed individually, each in its own process:
  mini startup, persisted startup and minimize/restore/hide/dock/opacity/tray/quit.
  All use isolated data and non-activating silent windows. The audio hardware
  test remains intentionally unrun.
- Actual browser QA on isolated fixtures covered notebook routing, paired
  hanzi/pinyin, missing-alignment fallback, exact word meanings, dictionary
  additions/repeat clicks/reload persistence, French/English sense separation,
  accent-insensitive search and contexts. No console errors/warnings. A real
  font variation defect found visually was fixed through Ueye registration.
- Final native images inspected: gachascribe-realtime-dashboard.png and
  gachascribe-realtime-bar.png in the executor task directory. Their logs confirm
  foreground_activated=false. DIRECT and pending text are fixture states; no
  recording device or fabricated waveform input was used.
- Original HTML SHA-256 remains
  516ec14cf422fae1d3a4a3d7b71e47c6db8637ed87f7251aee8263516fb6a80c.
  Reference identity libfile_e7eb62139d448191b588577a908531c2 version 18 is retained.

Continuous mode is implemented in capture.rs/realtime.rs, inference.rs/service.rs
and native Ueye views. The private Metabolic child keeps its model across completed
segments; PrefixScope::Shared is explicit for its serialized speech handle.
Manual capture and hotkeys remain. No persisted preference is needed: continuous
capture is transient opt-in, never resumed at launch/restart.

Limits and checks still requiring a user-arranged session:

- The actual Metabolic API takes complete TranscriptionRequest clips. Its
  Started/Window/Ended events carry timing, without provisional text or appendable
  PCM. Continuous mode produces finalized segments after a pause or about 12 s,
  plus loading/inference latency. Its energy gate is not a speech detector; music
  can force a duration boundary and a sentence may cross clips. Audio is retained.
- Eight queued untranscribed clips or four hours stop listening safely. Local
  recognition has priority; translation/enrichment starts after stopping. No
  provisional text is persisted or sent remotely; no paid API fallback was added.
- No new live capture, audible playback, real-time GPU latency run or remote
  enrichment/account consent was performed. The older real-game clip remains
  preserved; it does not validate the new continuous mode.
- Browser speech controls compile. Edge was unavailable to the controller;
  audible TTS and installed Mandarin voice quality remain unverified.
- Native release was not rebuilt for this milestone. The verified artifact is
  target/debug/learn-chinese-with-gacha.exe. Use xtask run --release -- --mini for
  an optimized build/run, or launch the verified debug executable from Explorer
  for persistent ordinary desktop use.
- No app is left running, screen control held or approval pending. No sibling
  source changed for this milestone; no commit or push was made.

Latest task-directory logs: gachascribe-final-validate.log,
gachascribe-final-build.log, gachascribe-web-lint.log, gachascribe-web-release.log,
gachascribe-real-migration-v2.log and gachascribe-native-lifecycle.log.

## Previous milestones

Application source and lockfile were created in this project. No commit or push.
The final refinement adds the targeted Ueye text-outline support documented below.
The local Metabolic repository was not modified by this task.

## Real game capture

The user started and stopped system loopback with Ctrl+Shift+F9 while the game
was running. The log contains two HOTKEY_PRESSED events, CAPTURE_STARTED and
CAPTURE_STOPPED. This is the actual completed replay; earlier absent files
before the user acted were not a failed recognition test.

- Capture ID: `efdcf25d-9c5b-4cb1-ad49-79adb16783a0`.
- Original WAV: `%LOCALAPPDATA%\Eclats\captures\efdcf25d-9c5b-4cb1-ad49-79adb16783a0.wav`.
- 18.16 seconds, 48,000 Hz, one channel, float32, 871,680 samples.
- File size: 3,486,788 bytes. Peak absolute sample: 0.4166824.
- Original WAV SHA-256:
  `1b470bc223160f22215193a29fe4e9533570252fad0d47d619bfc29104fba698`.
- Local model: installed Whisper large-v3-turbo, direct Metabolic/Burn,
  Vulkan device 0. No Tracel Console sign-in was used for local loading.
- After load: 1,617,756,160 bytes in use, 1,717,387,136 bytes reserved across
  engine pools. These are observed post-load values, not a promised peak.

Raw transcription, preserved without correction:

> 那个没想到小姑娘你早上会为我说话我本以为大家都挺不喜欢我的谢谢了啊

The user confirmed that the French meaning matched the dialogue. This is
semantic confirmation, not an independent character-by-character subtitle
comparison. The original audio and transcript JSON remain together.

The capture ends in a visible enrichment error because no ChatGPT connection
and model have been selected. The transcript is retained and can be retried.
No audio was transmitted; plan-backed text inference has not yet been run.

## Other checks

- Full default Windows build includes local Metabolic and Burn.
- Final recorded results: build exit 0, format exit 0, tests exit 0;
  13 passed, 0 failed, 4 deliberate native/hardware tests ignored in the routine suite.
- The original nine application regressions cover incomplete response streams, silence/tone
  rejection, soft chime envelope/level/mute, Windows DPAPI round trip,
  interrupted-state recovery, notebook escaping/deduplication, complete
  historical-reference preservation, notebook/language selection preservation,
  and cancel/retry/enrichment-failure preservation.
- Recovery also ignores the worker's auxiliary `*.transcript.json` strings
  instead of mistaking them for capture records; the regression is covered.
- Clippy checked the application and all its targets with `--no-deps -D warnings`.
  Existing dependency warnings in Ueye's vendored glow and Metabolic remain.
- A deliberate hardware loopback test passed before the chime refinement:
  43,200 samples, peak 0.025408775, 440 Hz test tone relative to the old
  notification-frequency power exceeded 147,000. It validates the actual
  render endpoint, not a microphone or a mock.
- Whisper's compute smoke test on that tone produced an ungrounded phrase;
  it was not treated as accurate recognition or inserted into a notebook.
  The app now rejects obvious pure tones and always retains an uncertainty
  note on automatically generated entries.
- The current soft chimes were checked numerically without playing them
  during the call. Their exact subjective loudness has not been auditioned
  after the user requested quieter sounds.
- Native renderer PNGs are generated for dashboard, compact layout and
  settings. They contain only the app's own framebuffer and use isolated data.
- Silent native lifecycle test explicitly passed: minimize, restore without
  activation, close-to-tray and quit. It used its own HWND from CreationContext,
  temporary data, a menu-free QA tray icon, disabled UI actions, no global
  shortcut, no capture, no sound and no authentication.
- Native shortcut registration/reconfiguration/drop/re-registration passed on
  isolated Ctrl+Alt+Shift+F23/F24 bindings. Invalid configuration preserved the
  active binding. No key injection or capture service was involved. The Windows
  dependency registers with MOD_NOREPEAT; physical prolonged-key acceptance
  remains unrun during the user's game/login to avoid interfering with input.
- Edge 156.0.4314.50, fresh headless profile: silent inspection found the speech
  API, 20 historic phrase cards, 46 audio buttons, 23 slow buttons, 140 vocabulary
  tokens and Chinese voices including Xiaoxiao/Yunxi. These Chinese voices are
  marked online by Edge; enumeration does not establish offline playback or
  subjective audio quality. No speech was requested. The original HTML was
  copied into a temporary probe and preserved unchanged.

## Mini overlay extension · 2026-10-29

- Portable Ueye mini view in the existing native egui host, default 360 × 130
  logical pixels; collapsed status mode 360 × 48. Resizable expanded bounds
  300 × 120 through 520 × 160. It is distinct from the older 680-pixel compact
  dashboard. The original app icon and full-view artwork are preserved.
- Mini/full geometry, text visibility and pin preference roundtrip through
  a separate `desktop.json`; a repeated-toggle regression verifies capture
  settings remain byte-identical. Position sanitization covers invalid numbers,
  negative monitor coordinates, off-screen positions and small edge snapping.
- The explicit native lifecycle test now also checks actual client dimensions,
  topmost on/off/on via WS_EX_TOPMOST, off-screen movement and correction,
  resize, collapse, expanded-size restoration and repeated mode toggles.
  It checks the test window never becomes the foreground window.
- Background threads update simulated transcription and enrichment; the test
  verifies the live Program observes Chinese text and phase transitions. It
  also checks recording/error state, mini close-to-tray, tray visibility restore,
  full-view restore, close-to-tray and complete quit. No keyboard injection,
  audio capture/playback, network inference or browser consent occurs.
- Status also surfaces capture/storage failures that occur before a clip can
  be created, and unavailable-hotkey errors. Missing pinyin/translation remain
  explicit pending values. Text preview uses the capture's own target language.
- Native framebuffer screenshots inspect empty, ready, enriching, error,
  recording/collapsed and long/narrow layouts. The fixtures are synthetic QA
  content, never real ChatGPT inference or inserted notebook entries.
- Screenshot iteration corrected a constrained dashboard header after adding
  the mini entry point: identity and actions now stack below 780 points.
  A missing decorative glyph became a code-native faceted crystal. Long mini
  text now uses exactly one Chinese line, one pinyin line and one translation
  line, with ellipsis and full-text tooltips rather than growing the window.
- The first extended test failed because its ready fixture still advertised
  processing paused; the fixture was corrected. The repeated test passed.
- Requested always-on-top recheck: behavior was already correct; no functional
  pinning fix was needed. The shared native viewport builder was extracted so
  tests use the production startup configuration. Two additional native tests
  inspect WS_EX_TOPMOST before Shell can issue commands and after startup:
  fresh mini selection (the --mini path) and an Application recreated from
  saved mini preferences. Neither window may become the foreground window.
  The defaults/missing-field regression confirms topmost=true; only an explicit
  pin-button off choice persists false, visibly labelled LIBRE.
- Hands-on mouse dragging/resizing over a live game, mixed-DPI monitor travel,
  and exclusive-fullscreen visibility were not exercised. Native geometry and
  topmost were tested through this test host's own window handle. Actual
  ChatGPT enrichment still awaits the user's dedicated authorization.

## Conventional xtask workflow · 2026-10-29

- Read the installed `xtask +skill` guide, current wrapper help and the local
  Ueye/Metabolic task implementations. Use the standard root workspace and
  `xtask` package with `tracel-xtask = 5.3.0`; base commands are supplied by
  dependency features and `#[macros::base_commands]`, not reimplemented.
- Added the conventional `cargo xtask` alias, `AGENTS.md` and
  documented build/run/check/fix/test/validate workflows. `run` is the only
  application command. The application uses debug by default and `--release`
  explicitly; application arguments follow `--`. The wrapper's own optimized
  build is separate from the application profile.
- This folder had no Git metadata, so the installed wrapper could not discover
  it. Initialized an empty local Git repository only; no remote, commit or push.
- Standard `test unit` initially skipped the binary-only application because it
  selects `--lib --bins --examples`. Moved the existing application into
  `src/lib.rs` and kept `src/main.rs` as the original error-handling entry point.
  The same standard command now executes all 13 existing tests plus the xtask
  argument-forwarding test. Four manual native/audio tests remain ignored in
  the routine suite.
- The offline dependency addition proposed unrelated platform-version
  downgrades. Restored all twelve original versions with precise Cargo updates;
  application dependency declarations and sibling workspaces were preserved.
- Typos initially interpreted French UI words and pinyin as English mistakes.
  `_typos.toml` documents the valid French vocabulary and excludes the HTML
  language-data/templates. It preserves the reference wording and uncertainty
  notes. The configured standard check passes without changing that data.
- The standard audit passes with seven allowed dependency warnings. No audit
  exclusions or ignore flags were added. These existing transitive dependency
  warnings are not a claim of a warning-free dependency tree.
- `xtask build` and `xtask validate` pass with the full default Metabolic/Burn
  feature set. The standard unit phase executes 13 application tests and one
  xtask test; four manually selected native/audio tests remain ignored.
  The integration phase reports no separate integration-test targets. The
  earlier binary-only skip is not counted as successful test execution.
- The seven allowed audit warnings name paste, proc-macro-error, ttf-parser,
  zbus_names, zvariant, zvariant_derive (unmaintained) and glib (unsound).
  No audit ignore list was introduced.
- Actual `xtask run -- --preview ...` launches succeeded for GachaScribe's full
  dashboard, mini dialogue, collapsed recording and narrow/long-text layouts.
  Inspected all four native framebuffer PNGs. Dialogue/enrichment content in
  these previews is explicitly simulated QA data. The `cargo xtask --help`
  fallback alias also compiled and exposed the same task command surface.
- Re-ran the three selected native diagnostics after the library split and
  rename: initial mini topmost, restored mini topmost, and minimize/resize/
  collapse/mode-switch/close-to-tray/quit all passed without activation.
  No sound or live audio capture was requested.
- The complete application build verified here is development/debug with the
  real default Metabolic feature set. A full optimized application build was
  not run; release argument placement is covered by the xtask test and help.
  `clean`, the audible hardware diagnostic and account consent were not run as
  routine maintenance. No separate integration-test targets currently exist.

### Build-speed diagnosis

The initial repository-wide `jobs = 2` cap was agent-imposed to leave room for
gaming, not requested by the user. It unnecessarily restricted parallel Cargo
work on this 20-logical-processor machine. Removed only that repository override;
global user configuration is unchanged. Future invocations use ordinary Cargo
parallelism. Active Cargo processes are not restarted or reconfigured.

A ten-second sample of the user's ongoing release build measured
`metabolic_extension` consuming 9.86 CPU seconds (0.99 effective core), Normal
priority and an affinity mask covering all 20 logical processors. At that sample
the machine had 13,160 MB available memory, 53% commit use, no page reads/writes,
and no disk queue. Current rustc commands used opt-level=3, without an explicit
LTO or codegen-units=1 override. These observations point to compiler CPU work
and constrained parallelism, not observed paging or disk saturation. They do
not establish the total speedup obtainable from extra jobs or prove that the
entire elapsed build duration is normal.

The additional agent-owned workspace validation was waiting on Cargo's build
lock. It was cancelled by stopping only its verified Cargo PID40584; the user's
compiler processes were left alone. Concurrent user invocations were not killed.

## GachaScribe display name

The user selected GachaScribe. Full/mini headers, native window title, tray/menu,
tooltips, error-dialog title, OAuth callback completion text, generated empty
notebook template, package description and documentation use the new name.
The existing icon and original artwork are retained. The repository path,
package/binary filename, `%LOCALAPPDATA%\Eclats`, `ECLATS_DATA_DIR`, credential
file and OAuth client protocol identifiers remain compatible. Existing files
are not migrated or rewritten for branding; the canonical reference asset and
real capture remain byte-identical.

## Preserved reference

`assets/vocabulaire_chinois_NTE.html`: 20 historic entries, 50,570 bytes,
SHA-256 `516ec14cf422fae1d3a4a3d7b71e47c6db8637ed87f7251aee8263516fb6a80c`.
Library identity and version 18 are retained in `reference.json`.
The user supplied the local asset, superseding the blocked Library-helper
transfer. No helper was installed or used. Working notebooks start as copies;
the original asset and all uncertainty notes remain unchanged.

## Pending human and integration checks

Open **Réglages**, scroll to the ChatGPT section, click
**Continue with ChatGPT**, then review and complete the browser authorization.
The official open-source flow dynamically issues this app's client ID; the
implementation needs no partner secret or copied Codex credential.
After consent, select a returned model, then retry the saved clip.
Only a completed inference request will establish account/model eligibility.

The app never accepts an API key or falls back to paid API billing.
Authentication, refresh and real text enrichment remain untested until this
explicit authorization. Audible browser speech, hover behavior of newly
generated entries and prolonged physical held-key input still need user-level
acceptance testing; silent inspection and native lifecycle tests are not
substitutes for those specific checks.

Launch from Explorer for persistent use. A supervised executor instance is
not a persistent installation and can end with the supervising task.


## Compact mini and GachaScribe · final refinement 2026-10-29

The new mini defaults to 360 × 130 logical points, exactly half its previous
height. The collapsed strip is 360 × 48. Expanded resize bounds are 300 × 120
to 520 × 160. Loading a legacy taller preference resets its height to 130;
position, full-window geometry, pin preference and capture settings are retained.

One row holds the draggable original crystal, red record circle / gray stop
square, short status, real Ueye recording spectrum, true thumbtack, text toggle,
expand, hide and resize grip. Below it, Chinese (18 pt), pinyin (12 pt) and
translation (13 pt) each have one line, ellipsis and a tooltip. Pressable controls
have accessible labels and hover/pressed feedback. The pin's gold/gray state and
tooltip distinguish always-on-top on/off. All presentation uses portable Ueye.

`AudioSpectrum::recording` is fed by Ueye's 1024-point FFT analyzer with 24 bands
from the actual captured mono PCM. Analysis runs on the capture worker, outside
the device callback. Frames publish at most every 40 ms; absent packets clear
the spectrum after 150 ms. The spectrum clears on capture start/stop and silence
stays flat. Repainting is 25 Hz while recording, 5 Hz otherwise. No invented
sinusoidal visual signal is used. The silent `--preview-audio` option reads an
existing mono float WAV only when `--preview` is also present.

Passed after these changes:
- `xtask check lint`, full default Metabolic features.
- `xtask test unit`: 14 application tests plus 1 xtask test passed; 4 native/audio
  tests ignored by default. New tests cover PCM-driven spectrum versus silence
  without playback/capture, and migration of the former tall mini preference.
- `cargo xtask build`: complete default-feature debug application built.
- Three explicitly selected native tests, each in its own process: CLI mini
  startup, restored startup, and full lifecycle. Actual client dimensions,
  WS_EX_TOPMOST on/off/on, movement/edge correction, resize to 400 × 140,
  collapse to 48, restore, repeated mode switches, background text updates,
  close-to-tray and quit passed without the QA window becoming foreground.

Native framebuffer images were inspected: `gachascribe-mini.png` (360 × 130),
`gachascribe-mini-recording.png` (360 × 130), `gachascribe-mini-narrow.png`
(300 × 120), `gachascribe-mini-collapsed.png` (360 × 48), and
`gachascribe-dashboard.png` (1060 × 860), in the executor task directory.
Text enrichment in these screenshots is an explicitly synthetic render fixture.
The recording spectrum screenshot uses the preserved game WAV silently; it is
a static frame from saved PCM, not a newly tested live capture or live inference.
The hardware audio test was not rerun, and no sounds were played.

The installed wrapper's rebuild hit Windows error 5 replacing its cached
`xtask.exe`, held by an existing user launch. No process was interrupted.
The conventional `cargo xtask` alias successfully completed the build through
its separate target directory. The current user release process and its older
release binary were not overwritten/restarted; rebuild and restart are needed
to see the new overlay. No release build was launched by this refinement.

Branding is now GachaScribe throughout application, tray, window titles, task
help/errors, metadata and new empty notebooks. Existing storage, OAuth protocol
identity, executable filename, liked icon, original HTML and real capture stay
compatible. No sibling repository was edited for this refinement.

Final aggregate `cargo xtask validate` passed at 03:23 UTC, including dependency
audit, formatting, spelling, Clippy and unit checks. Existing upstream audit
warnings remain; no audit exceptions were added. There are no separate Cargo
integration-test targets, which the standard task reports as a warning.
The reference HTML and real game WAV SHA-256 values were rechecked and match
the preserved hashes above. The repository has no Cargo jobs override.


## Mini barre and visual refinement · 2026-10-29 04:22 UTC

This section supersedes the former 360 × 130 corner-window acceptance criteria.
The user requested a full-width subtitle bar instead.

- Marketing headings and editorial filler were removed from the dashboard,
  settings, empty/history states and new notebook template. Operational labels,
  errors, uncertainty notes and accessible help remain. Settings use two columns
  when space allows. Initial full-view size is 980 × 720; existing saved full
  geometry is retained. The original crystal artwork and app icon remain.
- All functional glyphs use embedded Phosphor Regular 2.1.1 (MIT license included),
  registered through Ueye's FontLibrary. Every mapped glyph has a real outline
  and a uniform em advance, verified by the font coverage test and native images.
  The red recording circle and gray stop square retain their explicit shapes.
- Ctrl+F9 shows/hides the mini barre independently of Ctrl+Shift+F9 recording.
  A reserved-key collision cannot replace the capture shortcut. The native
  registration test uses unused F22/F23/F24 combinations, not the user's keys.
- The bar uses the active monitor's full physical width converted at the current
  DPI, with top/bottom work-area docking and default topmost. It does not request
  focus when shown or updated. Close hides the bar and preserves the session.
  Dock and background opacity persist separately from captures/notebooks/auth.
- The half-filled drop opens a Ueye opacity popover. Only the background fades.
  Its temporary transparent host expansion is 110 points; normal bar height is
  112. Native screenshots measured 3440 × 112, and 3440 × 222 with the popover.
- Hanzi/pinyin groups share measured columns; no syllable count or guessed spaces
  determine alignment. New optional segments preserve old serialized captures.
  Proposed Chinese segments must concatenate exactly to the transcript and
  contain pronunciation for text. Missing alignment uses a plain transcript and
  full pinyin fallback. Exhaustive grouping and invalid/missing groups are tested.
  Long grouped text scrolls within its reserved area; translation is ellipsized.
- A targeted Ueye change adds Label::outline(width, color) and egui glyph contours
  without changing measurement/accessibility. Label identity comparisons in
  Dioxus and Ratatui include the new optional property; those hosts may omit the
  contour and were not runtime-tested. No Metabolic source was modified.

Passed: default-feature Metabolic build; xtask check lint; xtask validate
(format, spelling, dependency audit, Clippy, unit tests). 17 application unit
checks plus 1 xtask check passed; 4 native/audio tests remain ignored by the
ordinary unit command. Existing upstream audit warnings remain unchanged.
No separate Cargo integration-test targets exist. No jobs cap was added.

The revised native lifecycle test passed, checking actual monitor width,
112/222-point height, top/bottom docking, pin off/on, opacity storage, hide
without cancelling capture state, hotkey visibility request without activation,
full-window geometry restore, minimize, tray close/restore and quit.
The native CLI and restored startup cases are selected separately in their own
processes. No key injection, audio capture/playback, consent or inference occurs.

Native framebuffer images were inspected in the task directory:
gachascribe-bar-bottom.png, gachascribe-bar-top.png, gachascribe-bar-clear.png,
gachascribe-bar-opaque.png, gachascribe-bar-opacity-popup.png,
gachascribe-bar-long.png, gachascribe-bar-fallback.png,
gachascribe-bar-recording.png, gachascribe-refined-dashboard.png and
gachascribe-refined-settings.png. Earlier glyph QA additionally inspected
hover/active controls and disabled authentication buttons. Fixture Chinese,
alignment and translations are simulated QA content. The recording spectrum
uses the existing saved WAV silently and is not a new live-game capture.

Direct PNG inspection verified background alpha 0 versus 255 at opacity 0/1,
3,139 identical fully opaque foreground pixels across the two settings, and
3,298 dark opaque outline pixels with the background transparent. Controls
remain outside the long subtitle scrolling area; the close icon stays at the
far end. The source reference HTML and real capture hashes still match above.

The running user release process was left intact. This task built debug and
rendered isolated previews, not a replacement release or installation. Quit the
old app normally, then use xtask run --release -- --mini-bar (or Ctrl+F9 after
launch). Prolonged real-game ergonomics, physical Ctrl+F9 delivery and mixed-DPI
movement across actual monitors still require a hands-on acceptance check.
No new account/model request was made; screenshots do not prove live enrichment.

Final native startup checks passed separately at 04:25 UTC, including restored
upper docking and opacity preferences, actual client width/height, topmost and
no foreground activation. The final native lifecycle rerun also passed.
Ueye changes are limited to 43 added lines across four existing files (15 UI,
22 egui, 3 Dioxus identity, 3 Ratatui identity). Original LF endings were retained;
no sibling workspace formatting was run. The final edit there was whitespace only.

At the final process check a rustc process was active; no further build was
started and no process was interrupted. Screenshot artifacts remain local to
the executor task directory and were displayed inline; no Library upload was
performed. All current validation results above concern the debug/test build.


## Word definitions and dictionary · 2026-10-29

New functionality is in src/dictionary.rs with portable Ueye views and app-owned
atomic persistence. AlignedWord accepts an optional/default-empty translation
field, preserving old capture JSON. New text enrichment asks for an exact target-
language definition per group. Hover uses that field or an exact vocabulary
match with the same pronunciation. It never substitutes sentence translation.
Unsegmented transcripts remain noninteractive; punctuation is not saved. Missing
word meanings are explicitly unavailable and do not create invented entries.

Clicking hanzi or pinyin saves the same measured group, language, definition and
source sentence/audio/uncertainty context. Repeated clicks do not duplicate it;
new contexts merge, while different meanings/languages remain distinct. The
saved group turns mint green, with short added/already-added feedback. Recording
status takes priority. The main Dictionary view supports accent/tone-insensitive
search, source context, explicit empty results, and reload. It renders at most
200 matches while searching all saved entries. A cached membership index avoids
scanning the dictionary per word on every bar frame.

File: dictionary.json under the compatible application data directory. Atomic
writes update memory only after success. Invalid/unknown-version JSON is kept
untouched and blocks overwriting. A SHA-256 snapshot guard rejects external
changes until reload. Capture settings, notebook HTML and credentials are not
written by dictionary actions.

Passed: xtask build with full default Metabolic features, check format, check
lint and validate. Unit result: 21 application tests plus 1 xtask test passed;
4 native/audio tests ignored by the standard unit command. Four dictionary
checks cover restart through Application::new, duplicate clicks, language/sense
separation, source merging, search, missing meanings, historical vocabulary,
corrupt data, failed writes and preserving external edits. No new dependencies.

All three ignored native window tests were individually selected and passed:
initial mini-bar startup, restored startup, and lifecycle (pin, dock, opacity,
hide/restore, full-view geometry and tray). No physical keyboard injection or
new capture/playback/inference occurred.

Actual Ueye/egui widget pointer events were injected into isolated native preview
contexts. Clicking hanzi and pinyin each worked; repeating the click logged one
word then already-added, retaining exactly one dictionary entry. Every preview
reported foreground_activated=false. Real disk persistence/restart is tested in
temporary directories, not simulated by a mock storage layer.

Inspected images in the executor task directory:
- gachascribe-dictionary.png: five compact entries with pronunciation, definition,
  language and source context.
- gachascribe-dictionary-search.png: ASCII nihao correctly finds Nǐ hǎo.
- gachascribe-dictionary-empty.png: no-match result.
- gachascribe-word-tooltip-clear-top.png and word-tooltip-opaque-bottom.png:
  readable definition tooltip at both docking/opacity extremes.
- gachascribe-word-click-final.png: repeated pinyin click, saved color/feedback.
- gachascribe-word-historical.png: exact older vocabulary definition fallback.
- gachascribe-word-missing.png: unavailable definition, zero saved words.
- gachascribe-word-scroll.png: native horizontal wheel scroll with controls kept
  outside the text viewport and paired hanzi/pinyin still aligned.
- gachascribe-word-edge-final.png: tooltip entirely inside the right viewport
  boundary on a long phrase. The QA clock now waits after the actual hover;
  earlier captures taken too early were not evidence of a production tooltip bug.

These definitions and phrases are explicitly render fixtures. No live remote
response with the extended schema or physical in-game click was tested. The
production instance/build was not interrupted. No sibling repository source
changed for this dictionary task, and no release build was started. The original
reference HTML and real saved WAV hashes were rechecked and remain unchanged.
The transient executor connection failure recovered; no approval is pending.

Quit the prior instance normally and restart with:
xtask run --release -- --mini-bar

### Chinese script preference (2026-10-29)

Implemented a persisted Simplifié / Traditionnel selector in Whisper local.
Simplified is the backward-compatible settings/capture default. Each new clip
snapshots the preference; Configure and Retry never retarget older queued clips.
Ferrous OpenCC 0.4.0 performs local phrase conversion before enrichment, using
embedded t2s/s2t dictionaries, cached per direction. No GPU or network conversion.
The engine's `language: zh` remains unchanged; it is not treated as a script
guarantee. Exact original recognition is retained in raw_transcript and in the
worker sidecar; notebook source details show it. Enrichment is instructed to keep
the chosen script and validated against the normalized transcript before word
alignment/dictionary/notebook use. No aligned surfaces are converted afterward.
Already enriched historic records and dictionary/notebook files are not migrated.

Verification completed:

- `cargo xtask test unit`: 24 application + 1 xtask tests passed; four native/audio
  tests remain ignored in routine maintenance.
- `cargo xtask check lint`, `cargo xtask build` (debug, default Metabolic feature),
  and final `cargo xtask validate`: passed. Existing warnings from sibling vendor
  Glow/Metabolic remain; their source files were not changed.
- New cases cover old JSON defaults, Traditional setting persistence, phrase
  ambiguities (皇后/後面, 理髮/發現, 乾淨), mixed-script normalization and idempotence,
  raw-text preservation, interrupted/retried processing after preference changes,
  historical immutability, exact aligned-group validation, dictionary deduplication
  and notebook script/raw-source rendering for both choices. No remote fixture
  is presented as a real enrichment response.
- Silent native previews: settings default and Traditional, a real selector click
  via the preview host's pointer events, and a Traditional mini barre with paired
  我們 / wǒmen and 見面 / jiànmiàn. Preview logs report foreground_activated=false;
  selector click reports PREVIEW_SCRIPT zh-Hant. PNGs in the task directory:
  gachascribe-script-settings.png, gachascribe-script-traditional-settings.png,
  gachascribe-script-click-traditional.png, gachascribe-script-traditional-bar.png.
- Reference HTML and saved real-game WAV SHA256 values match the earlier record.
  The user's existing release process was left running. No paid/API call, account
  consent, sound playback or fresh capture was used. No release build was started.

The installed xtask wrapper could not replace its cached executable while the
user's existing launcher held it open (Windows error 5). The documented
`cargo xtask` fallback completed all checks; no user process was interrupted and
there is no pending approval. No persistent jobs cap was added. A Ueye Label API
mismatch and a needless-reference lint found during development were corrected;
the final checks above passed.

Limitations: OpenCC dictionary conversion is not linguistic disambiguation of
every proper name or unusual phrase; original text/audio remain authoritative.
Traditional is general OpenCC s2t, not regional vocabulary localization. Older
dictionary surfaces remain separate rather than being merged through lossy
simplification. No fresh audio recognition or live remote enrichment was tested.
To use this version, quit the old instance normally, then launch with
`xtask run --release -- --mini-bar` (or the documented cargo xtask fallback).
