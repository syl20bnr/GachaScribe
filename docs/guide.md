# GachaScribe guide

How each part behaves, and where your data is.

## Install it

Take the file for your system from
[the releases](https://github.com/syl20bnr/learn-chinese-with-gacha/releases):

| | |
| --- | --- |
| Windows 10 or 11, x64 | `GachaScribe-windows-x86_64-setup.exe`, or the `.zip` to unpack where you like |
| macOS 14.6 or later, Apple silicon | `GachaScribe-macos-arm64.dmg` |
| Debian or Ubuntu 24.04, x64 | `GachaScribe-linux-x86_64.deb` |
| Arch, x64 | `GachaScribe-linux-x86_64.pkg.tar.zst` |
| Other Linux, x64 | `GachaScribe-linux-x86_64.tar.gz` |

**À propos** names the version and looks for another. GachaScribe also
looks by itself every four hours and says so at the foot of the window. Nothing is
downloaded until you choose **Mettre à jour et redémarrer**: the new version is
checked against its published SHA-256, takes the place of the old one and starts.
If it does not start, the old one comes back. Your data is not touched.

## Use it

```powershell
xtask bundle
```

builds `target/GachaScribe` from the sources instead: `gachascribe` and the
engine it starts, `gachascribe-engine`. Keep the two together. Nothing starts
with the computer. Opening GachaScribe again brings the running one forward.

| | |
| --- | --- |
| **Ctrl+Shift+F9** | Start, then stop, a recording. Change it in the settings. |
| **Ctrl+F9** | Show or hide the subtitle bar. |
| **Ctrl+F10** | Start, then stop, live subtitles. |
| Tray icon | Click to open the window. Its menu has the bar, the capture and Quit. |

Closing the window leaves GachaScribe in the tray. The tray icon carries a red
dot while it records.

The first time, **Installer Whisper** asks for a sign-in to Tracel Console: it
shows a code, you confirm it on the Console's page. The model is then downloaded
once (1.6 GB for Turbo).

`--mini` opens on the subtitle bar and `--background` in the tray.
`--toggle-capture`, `--toggle-bar` and `--toggle-live` tell the running
GachaScribe to do what the three shortcuts do.

### On macOS

macOS asks once to let GachaScribe record the sound of the system. Without a
paid Apple certificate, macOS also blocks the first launch: allow it in **System
Settings → Privacy & Security**.

### On Linux

- On X11 the shortcuts work as they are. On Wayland the desktop asks you to
  confirm them. Where it offers none, bind a key in its settings to
  `gachascribe --toggle-capture`, and others to `gachascribe --toggle-bar` and
  `gachascribe --toggle-live`.
- The bar stands over games on KDE Plasma, Sway, Hyprland and other desktops with
  the layer shell. GNOME has none: the bar is then an X11 window, which GNOME may
  keep under a full-screen game.
- Sound is recorded through PulseAudio or PipeWire.

## Capture

- The default sound **output** is recorded, never a microphone: everything the
  computer plays, other applications included.
- The start chime ends before the recording begins and the recording ends before
  the stop chime. The volume at zero mutes both.
- A recording lasts at most 90 seconds. It is written as it comes to a mono WAV,
  and samples lost to a busy computer are reported, never hidden.

## Live subtitles

**Sous-titres en direct**, or **Ctrl+F10**, listens to the game until it is
stopped and opens the bar. It never starts by itself.

- The words of the line being said appear at the top of the bar, about once a
  second. When the line ends it is transcribed whole, then translated while
  listening goes on. A line stays in the bar until the next one has a meaning.
- A line ends at a pause of 0.8 second, 0.45 once it lasts more than five. The
  pause is measured against the line's own background, so music does not hide
  it. A line nobody pauses in is cut before 12 seconds, where it is quietest,
  and a sentence may then straddle two lines.
- Three lines are translated at once, the latest first. Each costs one request
  to the ChatGPT account and is added to the notebook, once however often it is
  said.
- Without a ChatGPT sign-in the lines are still written. They wait, and are
  translated after the sign-in. A network or account failure makes them wait
  too, and listening goes on.
- A part in which Whisper recognizes no Chinese is not kept, nor its sound. The
  lines that have words keep theirs, as any recording does.
- When the sound output goes away, as when headphones are unplugged, listening
  goes on with the next one. It ends after four hours, on a pause, or when
  Whisper fails three times in a row.
- Whisper stays on the graphics card all along. The first start on a computer
  prepares it, which can take several minutes; what is said meanwhile is written
  afterwards. The next starts take a few seconds.

## Transcription

- The engine is a process of its own, at below normal priority. It loads Whisper
  when a recording needs it and ends when none waits, which gives the graphics
  card its memory back whole. **Pause** ends it at once and keeps the queue.
- The models are the ones Metabolic publishes: Turbo (default), Small, Base and
  Tiny. The engine keeps them in its own folder, and reads those the Metabolic
  application pulled. A package in the format from before the Console cannot be
  loaded any more.
- Whisper can invent words on music or noise. Silence, very short recordings and
  steady tones are refused before it runs; this is not a measure of confidence,
  and every automatic transcript keeps a note asking to listen again.
- Simplified or traditional characters are chosen per capture, converted locally
  by OpenCC. The text as recognized is kept beside the converted one.

## Subtitle bar

- Drawn on the processor in a window that never takes the focus: it costs the
  game no graphics memory. A click where it is transparent reaches the game.
- It opens on the display of the window in use, at the bottom or the top. Games
  must run windowed or borderless: nothing can stand over exclusive full screen.
- Words are grouped only when the translation gave groups that match the text
  exactly. Otherwise the phrase and its pinyin stay whole.
- Point at a word for its meaning, click to keep it in the dictionary. Kept words
  are green.

## Translation

GachaScribe uses the official
[Sign in with ChatGPT](https://developers.openai.com/siwc) flow with your own
plan. Only the transcribed text is sent; the sound never leaves the computer.
There is no API key and no paid fallback. Requests use `store:false`, and an
answer that is cut short or changes the original text is refused. **Déconnecter**
deletes the sign-in from this computer; access is revoked in ChatGPT's settings.

## Notebooks and dictionary

- Each capture keeps the notebook and the language it was made for. A phrase
  enters the database first, then its HTML notebook, which is backed up before
  each change and never rewritten over someone else's edit.
- **Lire dans le navigateur** serves the notebooks to your browser from
  `127.0.0.1`, for as long as GachaScribe runs. The page cannot be reached
  without the key in its address.
- The dictionary keeps a word with its pronunciation, its meaning, its language
  and the phrases it came from. Different meanings stay apart.

## Your data

Everything is in one folder, or in the one `GACHASCRIBE_DATA_DIR` names:

| | |
| --- | --- |
| Windows | `%LOCALAPPDATA%\GachaScribe` |
| macOS | `~/Library/Application Support/GachaScribe` |
| Linux | `~/.local/share/gachascribe` |

It holds:

| | |
| --- | --- |
| `gachascribe.db` | Settings, captures, phrases, notebooks and dictionary (Turso, local only) |
| `captures`, `notebooks` | Recordings and HTML notebooks |
| `chatgpt-plan.dpapi` | The ChatGPT sign-in, encrypted for your Windows account. On macOS and Linux, `chatgpt-plan.json`: not encrypted, readable by your account alone |
| `engine` | Whisper models, compiled kernels, the Console sign-in (protected like the other) and the log |

On Windows the application was once called Eclats. On its first launch GachaScribe copies
`%LOCALAPPDATA%\Eclats`, checks every file against the original, then uses the
copy; the old folder stays as it was. It stops with a message rather than merge
two folders that differ. `--migrate-storage` does this and nothing else.

A missing database is an error, never a reason to start again from old files.
To back up, quit GachaScribe and copy the whole folder.
