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
mod instance;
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
mod update;
mod update_view;

use anyhow::{Context as _, Result};
use preview::Preview;
use shared::Shared;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};
use ui::Message;

/// The application's display name; persisted data and OAuth identities stay compatible.
pub const APP_NAME: &str = "GachaScribe";
/// The name desktops know it by, as its Linux desktop entry and macOS bundle do.
pub const APP_ID: &str = "io.github.syl20bnr.GachaScribe";
/// What runs without a window: its errors are written, not shown.
const TOOLS: [&str; 9] = [
    "--rehearse",
    "--record",
    "--transcribe",
    "--preview",
    "--migrate-storage",
    "--serve-library",
    "--toggle-capture",
    "--toggle-live",
    "--toggle-bar",
];

/// Whether `arguments` ask for a diagnostic rather than the application.
pub fn is_tool(arguments: &[String]) -> bool {
    arguments.iter().any(|a| TOOLS.contains(&a.as_str()))
}
/// Records what the computer plays into `output` until a file of the same name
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
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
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
    let ask = instance::Ask::of(arguments);
    if ask != instance::Ask::Open {
        anyhow::ensure!(instance::ask(ask), "{APP_NAME} n’est pas ouvert");
        return Ok(());
    }
    let preview = Preview::asked(arguments);
    let fixture = has("--library-fixture");
    let root_guard = if preview.is_some() || fixture {
        migration::Root::isolated(
            std::env::temp_dir().join(format!("gachascribe-preview-{}", uuid::Uuid::new_v4())),
        )?
    } else {
        match migration::Root::prepare() {
            Err(_) if !is_tool(arguments) && instance::ask(ask) => return Ok(()),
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
    if has("--rehearse") {
        let audio = value("--rehearse").context("Usage : --rehearse AUDIO.wav")?;
        return service::rehearse(root, &config, audio.into());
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
    let mut app = ui::Application::new(root, config)?;
    if has(update::FAILED) {
        app.updates.came_back();
        app.page = ui::Page::Update;
    }
    let restart = open(app, has("--mini"), has("--background"))?;
    // The new version takes the data over.
    drop(root_guard);
    restart.map_or(Ok(()), update::Restart::launch)
}
/// Runs the application until it quits: its main window on this thread, the bar
/// and the tray on one of their own where the system allows it. Answers with the
/// new version to start in its place, if one was installed.
fn open(mut app: ui::Application, mini: bool, background: bool) -> Result<Option<update::Restart>> {
    if !background {
        app.bar_shown = mini || app.desktop.mini;
        app.main_shown = !app.bar_shown;
    }
    let (hotkey, commands) = (app.config.hotkey.clone(), app.service.tx.clone());
    let shared = Shared::new(app);
    let fixed = |key: &str, title, name, message: Message| {
        let shared = shared.clone();
        hotkeys::Fixed {
            key: key.into(),
            title,
            name,
            act: Box::new(move || shared.act(None, message.clone())),
        }
    };
    let keys = vec![
        fixed(
            ui::BAR_KEY,
            "Afficher ou masquer les sous-titres",
            "subtitles",
            Message::ToggleBar,
        ),
        fixed(
            ui::LIVE_KEY,
            "Démarrer ou arrêter les sous-titres en direct",
            "live",
            Message::Realtime,
        ),
    ];
    #[cfg(unix)]
    let _listener = {
        let root = shared.lock().root.clone();
        instance::Listener::start(&root, shared.clone())
            .inspect_err(|error| eprintln!("INSTANCE_ERROR {error:#}"))
            .ok()
    };
    update::cleanup();
    let ran = run_windows(&shared, hotkey, commands, keys);
    // The windows may still hold the application: its end is not theirs.
    shared.act(None, Message::Quit);
    let mut app = shared.lock();
    app.service.stop();
    ran.map(|()| app.updates.restart.take())
}
/// Follows the shortcuts and the service until the application quits.
fn follow(shared: &Shared, hotkeys: hotkeys::Hotkeys) -> std::thread::JoinHandle<()> {
    let followed = shared.clone();
    std::thread::spawn(move || followed.follow(hotkeys))
}
#[cfg(not(target_os = "macos"))]
fn run_windows(
    shared: &Shared,
    hotkey: String,
    commands: std::sync::mpsc::Sender<service::Command>,
    keys: Vec<hotkeys::Fixed>,
) -> Result<()> {
    // SAFETY: before any window. Refused when already set, as by a manifest.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hotkeys = hotkeys::Hotkeys::new(hotkey, commands, keys)?;
    let overlay = overlay::start(shared.clone())?;
    let follow = follow(shared, hotkeys);
    let ran = main_window::run(shared.clone(), || {});
    // However the main window ended, everything else ends with it.
    shared.act(None, Message::Quit);
    let _ = (overlay.join(), follow.join());
    ran
}
#[cfg(target_os = "macos")]
fn run_windows(
    shared: &Shared,
    hotkey: String,
    commands: std::sync::mpsc::Sender<service::Command>,
    keys: Vec<hotkeys::Fixed>,
) -> Result<()> {
    let (hotkeys, take) = hotkeys::Hotkeys::new(hotkey, commands, keys);
    let follow = follow(shared, hotkeys);
    let running = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (held, with) = (running.clone(), shared.clone());
    let ran = main_window::run(shared.clone(), move || {
        match take().and_then(|shortcuts| overlay::start(with.clone(), shortcuts)) {
            Ok(started) => *held.borrow_mut() = Some(started),
            Err(error) => with.lock().notice = format!("{error:#}"),
        }
    });
    running.take();
    shared.act(None, Message::Quit);
    let _ = follow.join();
    ran
}
