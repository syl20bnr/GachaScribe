//! What the application holds and what each action does to it. Its windows
//! share one [`Application`]; none of them owns it.
use crate::{
    inference::{WhisperState, protocol::WHISPERS},
    notebook, plan,
    service::{Command, Service, Snapshot},
    settings_view::Section,
    storage::{self, Settings},
    update,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// What the main window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Phrases,
    Dictionary,
    Settings,
    /// Who made the application, and its new versions.
    About,
}
impl Page {
    pub const ALL: [Self; 5] = [
        Self::Home,
        Self::Phrases,
        Self::Dictionary,
        Self::Settings,
        Self::About,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Phrases => "phrases",
            Self::Dictionary => "dictionary",
            Self::Settings => "settings",
            Self::About => "about",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.key() == key)
    }
}
#[derive(Clone, Debug)]
pub enum Message {
    /// Something the window did not do changed: it shows it.
    Refresh,
    Go(Page),
    /// Opens the settings on a tab.
    Settings(Section),
    Toggle,
    Realtime,
    Pause,
    Retry(String),
    Cancel(String),
    OpenNotebook,
    ExportNotebook,
    OpenAudio(PathBuf),
    NewNotebook,
    NotebookNamed(PathBuf),
    ImportNotebook,
    NotebookChosen(PathBuf),
    Activate(PathBuf),
    Language(String),
    ChineseScript(crate::script::ChineseScript),
    Hotkey(String),
    CueVolume(f64),
    SaveSettings,
    Whisper(String),
    InstallWhisper,
    CancelInstall,
    OpenLink(String),
    CheckUpdate,
    InstallUpdate,
    DismissUpdate,
    SignIn,
    SignOut,
    RefreshModels,
    SelectModel(String),
    DictionarySearch(String),
    DictionaryReload,
    SaveGroup(String, usize),
    DismissNotice,
    /// The subtitle bar in place of the main window, or the reverse.
    MiniMode(bool),
    MiniTopmost,
    /// At the bottom of the screen rather than the top.
    BarDock(bool),
    BarOpacity(f64),
    BarOpacityOpen(bool),
    ToggleBar,
    HideWindow,
    OpenMain,
    CloseMain,
    Quit,
}
/// The shortcuts that are always the same.
pub const BAR_KEY: &str = "Ctrl+F9";
pub const LIVE_KEY: &str = "Ctrl+F10";

pub struct Application {
    library_server: Option<crate::library_server::Server>,
    dictionary_refresh: Instant,
    pub service: Service,
    pub root: PathBuf,
    pub config: Settings,
    pub state: Snapshot,
    pub page: Page,
    /// The tab the settings are on.
    pub section: Section,
    pub dictionary: crate::dictionary::Dictionary,
    pub dictionary_query: String,
    pub dictionary_error: Option<String>,
    pub dictionary_feedback: Option<(String, Instant)>,
    pub read_only: bool,
    pub opacity_open: bool,
    /// How the animated artwork reaches the screen.
    pub painter: crate::art::Painter,
    pub desktop: crate::mini::DesktopPreferences,
    /// Whether the main window is wanted on screen, and how often it was
    /// asked for: each time brings it to the front again.
    pub main_shown: bool,
    pub main_calls: u64,
    pub bar_shown: bool,
    pub quitting: bool,
    pub hotkey_error: bool,
    pub notice: String,
    /// The shortcut the settings last applied; the typed one is `config.hotkey`.
    pub hotkey_requested: String,
    pub models: Vec<(String, String)>,
    pub updates: update::Updates,
    /// Whether ChatGPT is signed in, read when that can have changed.
    pub connected: bool,
    auth_rx: mpsc::Receiver<Result<Vec<(String, String)>, String>>,
    auth_tx: mpsc::Sender<Result<Vec<(String, String)>, String>>,
    pub(crate) auth_busy: bool,
    auth_cancel: Arc<AtomicBool>,
    /// What a dialog open on a thread of its own answered.
    dialog_rx: mpsc::Receiver<Message>,
    dialog_tx: mpsc::Sender<Message>,
}
impl Application {
    pub fn new(root: PathBuf, config: Settings) -> anyhow::Result<Self> {
        let service = Service::start(root.clone(), config.clone())?;
        let state = service.snapshot.lock().unwrap().clone();
        let (auth_tx, auth_rx) = mpsc::channel();
        let (dialog_tx, dialog_rx) = mpsc::channel();
        let mut desktop = storage::desktop(&root)?;
        let notice = crate::database::warnings(&root)?;
        desktop.sanitize();
        let (dictionary, dictionary_error) = match crate::dictionary::Dictionary::load(&root) {
            Ok(dictionary) => (dictionary, None),
            Err(error) => (Default::default(), Some(format!("{error:#}"))),
        };
        Ok(Self {
            library_server: None,
            updates: update::Updates::new(&root),
            dictionary_refresh: Instant::now(),
            hotkey_requested: config.hotkey.clone(),
            service,
            root,
            config,
            state,
            page: Page::Home,
            section: Section::default(),
            dictionary,
            dictionary_query: String::new(),
            dictionary_error,
            dictionary_feedback: None,
            read_only: false,
            opacity_open: false,
            painter: crate::art::LIVE,
            desktop,
            main_shown: false,
            main_calls: 0,
            bar_shown: false,
            quitting: false,
            hotkey_error: false,
            notice,
            models: vec![],
            connected: plan::connected(),
            auth_rx,
            auth_tx,
            auth_busy: false,
            auth_cancel: Arc::new(AtomicBool::new(false)),
            dialog_rx,
            dialog_tx,
        })
    }
    /// Takes in what happened outside the windows; true when it shows.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        if !self.read_only && self.dictionary_refresh.elapsed() > Duration::from_secs(3) {
            self.dictionary_refresh = Instant::now();
            match crate::dictionary::Dictionary::load(&self.root) {
                Ok(value) => {
                    changed |= value.revision != self.dictionary.revision
                        || self.dictionary_error.is_some();
                    self.dictionary = value;
                    self.dictionary_error = None;
                }
                Err(e) => {
                    let error = Some(format!("{e:#}"));
                    changed |= self.dictionary_error != error;
                    self.dictionary_error = error;
                }
            }
        }
        if self
            .dictionary_feedback
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() > *until)
        {
            self.dictionary_feedback = None;
            changed = true;
        }
        {
            let state = self.service.snapshot.lock().unwrap();
            if *state != self.state {
                // Subtitles are asked for to be seen.
                self.bar_shown |= state.realtime && !self.state.realtime;
                self.state = state.clone();
                changed = true;
            }
        }
        while let Ok(result) = self.auth_rx.try_recv() {
            changed = true;
            self.auth_busy = false;
            self.connected = plan::connected();
            match result {
                Ok(models) => {
                    if self.config.inference_model.is_empty()
                        && let Some((slug, _)) = models.first()
                    {
                        self.config.inference_model = slug.clone();
                    }
                    self.models = models;
                    self.notice = "Catalogue du compte chargé. L’accès sera confirmé par une requête terminée.".into();
                    self.persist();
                }
                Err(error) => self.notice = error,
            }
        }
        while let Ok(answer) = self.dialog_rx.try_recv() {
            changed = true;
            self.update(answer);
        }
        changed
    }
    /// Looks for a new version when it is time, and quits for the one that is
    /// ready: it starts once this one has ended.
    pub fn follow_updates(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let changed = self.updates.follow(Instant::now(), update::check);
        // A capture begun meanwhile goes to its end first.
        if self.updates.restart.is_some() && !self.capturing() {
            self.quitting = true;
        }
        changed || self.quitting
    }
    fn capturing(&self) -> bool {
        self.state.recording || self.state.starting
    }
    /// The system took the shortcut, or refused it and kept `active`.
    pub fn hotkey_answered(&mut self, result: Result<String, String>, active: String) {
        self.hotkey_error = result.is_err();
        let Err(error) = result else { return };
        if !active.is_empty() {
            self.config.hotkey = active.clone();
            self.hotkey_requested = active;
            self.persist();
        }
        self.notice = format!("Raccourci indisponible : {error}. Choisir une autre combinaison.");
    }
    pub(crate) fn persist(&mut self) {
        match storage::save_settings(&self.root, &self.config) {
            Ok(()) => self.service.send(Command::Configure(self.config.clone())),
            Err(e) => self.notice = format!("Paramètres non sauvegardés : {e:#}"),
        }
    }
    pub(crate) fn persist_desktop(&mut self) {
        if let Err(error) = storage::save_desktop(&self.root, &self.desktop) {
            self.notice = format!("Position non sauvegardée : {error:#}");
        }
    }
    /// Asks with `dialog` on a thread of its own: a dialog waits for a person,
    /// and the windows share this application meanwhile.
    fn ask(&self, dialog: impl FnOnce() -> Option<Message> + Send + 'static) {
        let answers = self.dialog_tx.clone();
        std::thread::spawn(move || {
            if let Some(answer) = dialog() {
                let _ = answers.send(answer);
            }
        });
    }
    fn open(&mut self, target: impl AsRef<std::ffi::OsStr>) {
        if let Err(error) = open::that_detached(target) {
            self.notice = error.to_string();
        }
    }
    pub fn update(&mut self, message: Message) {
        // A preview shows its fixture; nothing it is clicked on acts.
        if self.read_only
            && !matches!(
                message,
                Message::Go(_)
                    | Message::Settings(_)
                    | Message::DictionarySearch(_)
                    | Message::DictionaryReload
                    | Message::SaveGroup(..)
                    | Message::ChineseScript(..)
                    | Message::BarOpacityOpen(_)
                    | Message::DismissNotice
            )
        {
            return;
        }
        match message {
            Message::Refresh => {}
            Message::Go(page) => self.page = page,
            Message::Settings(section) => {
                self.page = Page::Settings;
                self.section = section;
            }
            Message::DismissNotice => self.notice.clear(),
            Message::DictionarySearch(value) => self.dictionary_query = value,
            Message::DictionaryReload => match crate::dictionary::Dictionary::load(&self.root) {
                Ok(dictionary) => {
                    self.dictionary = dictionary;
                    self.dictionary_error = None;
                }
                Err(error) => self.dictionary_error = Some(format!("{error:#}")),
            },
            Message::SaveGroup(id, index) => {
                let result = if self.dictionary_error.is_some() {
                    Err(anyhow::anyhow!("Dictionnaire indisponible"))
                } else if let Some(clip) = self.state.clips.iter().find(|clip| clip.id == id) {
                    self.dictionary.add(&self.root, clip, index)
                } else {
                    Err(anyhow::anyhow!("Réplique indisponible"))
                };
                let feedback = match result {
                    Ok(true) => "AJOUTÉ".to_string(),
                    Ok(false) => "DÉJÀ AJOUTÉ".into(),
                    Err(error) => format!("{error:#}"),
                };
                eprintln!(
                    "DICTIONARY_RESULT words={} result={feedback}",
                    self.dictionary.words.len()
                );
                self.dictionary_feedback =
                    Some((feedback, Instant::now() + Duration::from_secs(3)));
            }
            Message::BarDock(bottom) => {
                self.desktop.bar_bottom = bottom;
                self.persist_desktop();
            }
            Message::BarOpacity(value) => {
                self.desktop.bar_opacity = value.clamp(0.0, 1.0) as f32;
                self.persist_desktop();
            }
            Message::BarOpacityOpen(open) => self.opacity_open = open,
            Message::MiniMode(mini) => {
                self.bar_shown = mini;
                self.main_shown = !mini;
                self.main_calls += u64::from(!mini);
                self.opacity_open = false;
                self.desktop.mini = mini;
                self.persist_desktop();
            }
            Message::MiniTopmost => {
                self.desktop.topmost = !self.desktop.topmost;
                self.persist_desktop();
            }
            Message::ToggleBar => {
                self.bar_shown = !self.bar_shown;
                self.opacity_open = false;
            }
            Message::HideWindow => {
                self.bar_shown = false;
                self.opacity_open = false;
            }
            Message::OpenMain => {
                self.main_shown = true;
                self.main_calls += 1;
            }
            Message::CloseMain => self.main_shown = false,
            Message::Quit => self.quitting = true,
            Message::Toggle => self.service.send(Command::Toggle),
            Message::Realtime => self.service.send(Command::Realtime),
            Message::Pause => {
                self.config.paused = !self.state.paused;
                self.service.send(Command::Pause(self.config.paused));
                self.persist();
            }
            Message::Retry(id) => self.service.send(Command::Retry(id)),
            Message::Cancel(id) => self.service.send(Command::Cancel(id)),
            Message::Hotkey(value) => self.config.hotkey = value,
            Message::CueVolume(value) => {
                self.config.cue_volume = value.clamp(0.0, 1.0) as f32;
                self.persist();
            }
            Message::Whisper(name) => {
                if WHISPERS.contains(&name.as_str()) {
                    self.config.preset = name;
                    self.persist();
                }
            }
            Message::InstallWhisper => self.service.send(Command::InstallWhisper),
            Message::CancelInstall => self.service.send(Command::CancelInstall),
            Message::OpenLink(url) => self.open(url),
            Message::CheckUpdate => {
                self.page = Page::About;
                self.updates.ask(update::check);
            }
            Message::InstallUpdate => {
                if self.capturing() {
                    self.notice = "Arrêter la capture avant de mettre à jour.".into();
                } else {
                    self.updates.install();
                }
            }
            Message::DismissUpdate => {
                self.updates.dismiss();
            }
            Message::SaveSettings => {
                if self
                    .config
                    .hotkey
                    .parse::<global_hotkey::hotkey::HotKey>()
                    .is_err()
                {
                    self.notice = "Raccourci invalide. Exemple : Ctrl+Shift+F9".into();
                    return;
                }
                self.hotkey_requested = self.config.hotkey.clone();
                self.persist();
                self.notice = "Paramètres enregistrés.".into();
            }
            Message::Language(language) => {
                self.config.language = language;
                self.persist();
            }
            Message::ChineseScript(script) => {
                self.config.chinese_script = script;
                self.persist();
                if self.read_only {
                    eprintln!("PREVIEW_SCRIPT {}", script.tag());
                }
            }
            Message::SelectModel(model) => {
                self.config.inference_model = model;
                self.persist();
            }
            Message::Activate(path) => {
                self.config.notebook = path;
                self.persist();
            }
            Message::OpenNotebook => {
                if self.library_server.is_none() {
                    match crate::library_server::Server::start(self.root.clone()) {
                        Ok(server) => self.library_server = Some(server),
                        Err(e) => {
                            self.notice = format!("{e:#}");
                            return;
                        }
                    }
                }
                if let Some(url) = self
                    .library_server
                    .as_ref()
                    .map(|server| server.url.clone())
                {
                    self.open(url);
                }
            }
            Message::ExportNotebook => {
                match crate::database::with(&self.root, |s| s.export(&self.config.notebook)) {
                    Ok(()) => self.open(self.config.notebook.clone()),
                    Err(e) => self.notice = format!("Export impossible : {e:#}"),
                }
            }
            Message::OpenAudio(path) => self.open(path),
            Message::NewNotebook => {
                let folder = self.root.join("notebooks");
                self.ask(move || {
                    rfd::FileDialog::new()
                        .add_filter("HTML", &["html"])
                        .set_directory(folder)
                        .set_file_name("Nouveau carnet.html")
                        .save_file()
                        .map(Message::NotebookNamed)
                });
            }
            Message::NotebookNamed(path) => match notebook::ensure(&path) {
                Ok(()) => {
                    if !self.config.notebooks.contains(&path) {
                        self.config.notebooks.push(path.clone());
                    }
                    self.config.notebook = path;
                    self.persist();
                }
                Err(e) => self.notice = e.to_string(),
            },
            Message::ImportNotebook => self.ask(|| {
                rfd::FileDialog::new()
                    .add_filter("HTML", &["html"])
                    .pick_file()
                    .map(Message::NotebookChosen)
            }),
            Message::NotebookChosen(source) => {
                let destination = self.root.join("notebooks").join(format!(
                    "Import-{}-{}",
                    uuid::Uuid::new_v4().simple(),
                    source.file_name().unwrap_or_default().to_string_lossy()
                ));
                match notebook::import(&source, &destination) {
                    Ok(()) => {
                        self.config.notebooks.push(destination.clone());
                        self.config.notebook = destination;
                        self.persist();
                        self.notice = "Copie importée ; source préservée.".into();
                    }
                    Err(e) => self.notice = e.to_string(),
                }
            }
            Message::SignIn | Message::RefreshModels => {
                if self.auth_busy {
                    return;
                }
                self.auth_busy = true;
                self.notice = "Connexion ou chargement du catalogue en cours…".into();
                self.auth_cancel.store(false, Ordering::SeqCst);
                let tx = self.auth_tx.clone();
                let settings = self.config.clone();
                let cancel = self.auth_cancel.clone();
                let sign_in = matches!(message, Message::SignIn);
                std::thread::spawn(move || {
                    let result = if sign_in {
                        plan::sign_in(&settings, &cancel)
                    } else {
                        plan::list_models()
                    };
                    let _ = tx.send(result.map_err(|e| format!("{e:#}")));
                });
            }
            Message::SignOut => match plan::disconnect() {
                Ok(()) => {
                    self.connected = false;
                    self.models.clear();
                    self.config.inference_model.clear();
                    self.persist();
                    self.notice =
                        "Déconnecté. Révocation disponible dans les paramètres ChatGPT.".into();
                }
                Err(e) => self.notice = e.to_string(),
            },
        }
    }
    /// Whether transcribing waits for the person to install Whisper.
    pub fn whisper_missing(&self) -> bool {
        matches!(self.state.whisper, WhisperState::Missing { .. })
    }
}
impl Drop for Application {
    fn drop(&mut self) {
        self.auth_cancel.store(true, Ordering::SeqCst);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_preferences_roundtrip_without_changing_capture_settings() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        config.paused = true;
        let settings_path = root.path().join("settings.json");
        storage::save(&settings_path, &config).unwrap();
        let before = std::fs::read(&settings_path).unwrap();
        let mut app = Application::new(root.path().into(), config.clone()).unwrap();
        for _ in 0..20 {
            app.update(Message::MiniMode(true));
            app.update(Message::MiniMode(false));
        }
        app.update(Message::MiniMode(true));
        app.update(Message::MiniTopmost);
        app.update(Message::BarDock(false));
        app.update(Message::BarOpacity(0.3));
        app.persist_desktop();
        let expected = app.desktop.clone();
        drop(app);
        let restored = Application::new(root.path().into(), config).unwrap();
        assert_eq!(restored.desktop, expected);
        assert!(!restored.desktop.topmost);
        assert_eq!(std::fs::read(settings_path).unwrap(), before);
    }
    #[test]
    fn selections_persist_without_retargeting_queued_captures() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        config.paused = true;
        let clip = crate::storage::Clip::new(root.path(), &config);
        storage::save_clip(root.path(), &clip).unwrap();
        let destination = root.path().join("notebooks/second.html");
        notebook::ensure(&destination).unwrap();
        let mut app = Application::new(root.path().into(), config.clone()).unwrap();
        app.update(Message::Language("en".into()));
        app.update(Message::ChineseScript(
            crate::script::ChineseScript::Traditional,
        ));
        app.update(Message::Activate(destination.clone()));
        let saved: Settings = storage::settings(root.path()).unwrap();
        assert_eq!(saved.language, "en");
        assert_eq!(
            saved.chinese_script,
            crate::script::ChineseScript::Traditional
        );
        let next = crate::storage::Clip::new(root.path(), &saved);
        assert_eq!(
            next.chinese_script,
            crate::script::ChineseScript::Traditional
        );
        assert_eq!(saved.notebook, destination);
        let original: crate::storage::Clip = storage::load_clip(root.path(), &clip.id).unwrap();
        assert_eq!(original.language, "fr");
        assert_eq!(
            original.chinese_script,
            crate::script::ChineseScript::Simplified
        );
        assert_eq!(original.notebook, config.notebook);
        let active = app.hotkey_requested.clone();
        app.update(Message::Hotkey("not-a-valid-shortcut".into()));
        app.update(Message::SaveSettings);
        assert_eq!(app.hotkey_requested, active);
        assert!(app.notice.contains("invalide"));
    }
    #[test]
    fn the_bar_and_the_main_window_replace_or_join_each_other() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        config.paused = true;
        let mut app = Application::new(root.path().into(), config).unwrap();
        let shown = |app: &Application| (app.main_shown, app.bar_shown);
        app.update(Message::OpenMain);
        assert_eq!(shown(&app), (true, false));
        // The shortcut only ever adds or removes the bar.
        app.update(Message::ToggleBar);
        assert_eq!(shown(&app), (true, true));
        app.update(Message::MiniMode(true));
        assert_eq!(shown(&app), (false, true));
        assert!(storage::desktop(root.path()).unwrap().mini);
        app.update(Message::MiniMode(false));
        assert_eq!(shown(&app), (true, false));
        // Asked for again, it comes to the front again.
        let calls = app.main_calls;
        app.update(Message::OpenMain);
        assert_eq!(app.main_calls, calls + 1);
        app.update(Message::CloseMain);
        assert_eq!(shown(&app), (false, false));
        assert!(!app.quitting);
    }
}
