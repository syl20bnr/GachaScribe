mod art;
mod audio;
mod capture;
mod credentials;
mod cues;
mod database;
#[cfg(test)]
mod database_tests;
mod design;
mod desktop;
mod dictionary;
mod hotkeys;
mod inference;
mod library_server;
mod main_view;
mod main_window;
mod migration;
mod mini;
mod mini_view;
mod notebook;
mod overlay;
mod plan;
mod preview;
mod quill;
mod realtime;
mod script;
mod service;
mod settings_view;
mod shared;
mod storage;
mod subtitles;
mod tray;
mod ui;

use anyhow::{Context as _, Result};
use preview::Preview;
use shared::Shared;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use ui::Message;

/// The application's display name; persisted data and OAuth identities stay compatible.
pub const APP_NAME: &str = "GachaScribe";
/// What runs without a window: its errors are written, not shown.
const TOOLS: [&str; 5] = [
    "--record",
    "--transcribe",
    "--preview",
    "--migrate-storage",
    "--serve-library",
];

/// Whether `arguments` ask for a diagnostic rather than the application.
pub fn is_tool(arguments: &[String]) -> bool {
    arguments.iter().any(|a| TOOLS.contains(&a.as_str()))
}
/// Records what Windows plays into `output` until a file of the same name
/// ending in `.stop` appears.
fn record(output: &str) -> Result<()> {
    let path = PathBuf::from(output);
    let stop_file = path.with_extension("stop");
    if stop_file.exists() {
        anyhow::bail!("Le fichier d’arrêt existe déjà : {}", stop_file.display());
    }
    let (sender, events) = std::sync::mpsc::channel();
    let session = capture::Session::start(path.clone(), sender, 0.4);
    loop {
        if stop_file.exists() {
            session.stop();
        }
        match events.recv_timeout(Duration::from_millis(50)) {
            Ok(capture::Event::Started(device)) => eprintln!(
                "LIVE_CAPTURE_ACTIVE device={device} file={}",
                path.display()
            ),
            Ok(
                capture::Event::Analysis(_)
                | capture::Event::Segment(..)
                | capture::Event::Opened(_),
            ) => {}
            Ok(capture::Event::Finished(result)) => {
                let result = result.map_err(anyhow::Error::msg)?;
                eprintln!(
                    "LIVE_CAPTURE_SAVED samples={} peak={} file={}",
                    result.samples,
                    result.peak,
                    path.display()
                );
                return Ok(());
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => return Err(error.into()),
        }
    }
}
/// Transcribes a WAV with the Whisper of `settings` and prints the words.
fn transcribe(root: &Path, settings: &storage::Settings, audio: &str) -> Result<()> {
    let mut clip = storage::Clip::new(root, settings);
    clip.audio = audio.into();
    let text = inference::transcribe(
        &mut None,
        root,
        &clip,
        settings,
        &AtomicBool::new(false),
        &|state| eprintln!("WHISPER {state:?}"),
    )?;
    println!("{text}");
    Ok(())
}
/// Two phrases to read, in French and in English.
fn library_fixture(root: &Path) -> Result<()> {
    let mut settings = storage::settings(root)?;
    settings.notebook = root.join("notebooks/Test · alignement.html");
    settings.notebooks.push(settings.notebook.clone());
    settings.paused = true;
    storage::save_settings(root, &settings)?;
    for (language, meaning, translation) in
        [("fr", "bonjour", "Bonjour !"), ("en", "hello", "Hello!")]
    {
        let mut clip = storage::Clip::new(root, &settings);
        clip.language = language.into();
        clip.phase = storage::Phase::Ready;
        clip.transcript = "你好！".into();
        clip.raw_transcript = Some("你好！".into());
        clip.entry = Some(storage::Entry {
            chinese: "你好！".into(),
            pinyin: "nǐ hǎo!".into(),
            translation: translation.into(),
            segments: vec![
                storage::AlignedWord {
                    chinese: "你好".into(),
                    pinyin: "nǐ hǎo".into(),
                    translation: meaning.into(),
                },
                storage::AlignedWord {
                    chinese: "！".into(),
                    pinyin: String::new(),
                    translation: String::new(),
                },
            ],
            vocabulary: vec![],
            uncertainty: vec![
                "Fixture QA — aucune capture, inférence ou traduction distante.".into(),
            ],
        });
        notebook::append(root, &clip)?;
    }
    Ok(())
}
/// Serves the notebooks to the browser for `seconds`.
fn serve_library(root: PathBuf, seconds: u64) -> Result<()> {
    let server = library_server::Server::start(root)?;
    eprintln!("LIBRARY_URL {}", server.url);
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
/// Launch the application or the explicitly selected local diagnostic.
pub fn run(arguments: &[String]) -> Result<()> {
    let has = |flag: &str| arguments.iter().any(|argument| argument == flag);
    let value = |flag: &str| {
        let at = arguments.iter().position(|argument| argument == flag)?;
        arguments.get(at + 1)
    };
    if has("--record") {
        return record(value("--record").context("Usage : --record OUTPUT.wav")?);
    }
    let preview = Preview::asked(arguments);
    let fixture = has("--library-fixture");
    let root_guard = if preview.is_some() || fixture {
        migration::Root::isolated(
            std::env::temp_dir().join(format!("gachascribe-preview-{}", uuid::Uuid::new_v4())),
        )?
    } else {
        match migration::Root::prepare() {
            Err(_) if !is_tool(arguments) && overlay::open_running_instance() => return Ok(()),
            prepared => prepared?,
        }
    };
    let root = root_guard.path.clone();
    database::initialize(&root, None)?;
    if has("--migrate-storage") {
        database::with(&root, |s| s.check())?;
        eprintln!(
            "STORAGE_READY {} · {}",
            root.display(),
            database::warnings(&root)?
        );
        return Ok(());
    }
    if has("--serve-library") {
        if fixture {
            library_fixture(&root)?;
            eprintln!("LIBRARY_FIXTURE {}", root.display());
        }
        let seconds = value("--library-seconds").and_then(|seconds| seconds.parse().ok());
        return serve_library(root, seconds.unwrap_or(3600));
    }
    let mut config = storage::settings(&root)?;
    if has("--transcribe") {
        let audio = value("--transcribe").context("Usage : --transcribe AUDIO.wav")?;
        return transcribe(&root, &config, audio);
    }
    if let Some(preview) = preview {
        config.paused = true;
        if has("--preview-traditional") {
            config.chinese_script = script::ChineseScript::Traditional;
        }
        let drawn = preview.draw(ui::Application::new(root.clone(), config)?);
        drop(root_guard);
        let _ = std::fs::remove_dir_all(root);
        return drawn;
    }
    let app = ui::Application::new(root, config)?;
    open(app, has("--mini"), has("--background"))
}
/// Runs the application until it quits: the bar and the tray on a thread of
/// their own, the main window on this one.
fn open(mut app: ui::Application, mini: bool, background: bool) -> Result<()> {
    // SAFETY: before any window. Refused when already set, as by a manifest.
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if !background {
        app.bar_shown = mini || app.desktop.mini;
        app.main_shown = !app.bar_shown;
    }
    let (hotkey, commands) = (app.config.hotkey.clone(), app.service.tx.clone());
    let shared = Shared::new(app);
    let bar = shared.clone();
    let toggle = move || bar.act(None, Message::ToggleBar);
    let hotkeys =
        hotkeys::Hotkeys::new(hotkey, commands, Some(("Ctrl+F9".into(), Arc::new(toggle))))?;
    let overlay = overlay::start(shared.clone())?;
    let followed = shared.clone();
    let follow = std::thread::spawn(move || followed.follow(hotkeys));
    let ran = main_window::run(shared.clone());
    // However the main window ended, everything else ends with it.
    shared.act(None, Message::Quit);
    let _ = (overlay.join(), follow.join());
    // The windows may still hold the application: its end is not theirs.
    shared.lock().service.stop();
    ran
}
