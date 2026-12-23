use crate::{
    audio::NoSpeech,
    capture,
    inference::{self, WhisperState},
    notebook,
    plan::{self, Draft},
    storage::{self, Clip, Entry, Phase, Settings},
};
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

mod rehearsal;
pub use rehearsal::rehearse;

/// Lines translated at once. A translation takes longer than a line is said:
/// one at a time, subtitles would fall behind a dialogue.
const TRANSLATIONS: usize = 3;
/// Failures of Whisper in a row that end a continuous listening.
const STRIKES: u32 = 3;
/// How long translations wait after the account or the network failed: the
/// first time, and at most.
const HOLD: Duration = Duration::from_secs(10);
const LONGEST_HOLD: Duration = Duration::from_secs(300);
/// How often a missing sign-in is looked for again.
const SIGN_IN_CHECK: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Snapshot {
    /// Shared with each copy of the snapshot, which are many a second.
    pub clips: Arc<Vec<Clip>>,
    pub spectrum: ueye::audio::AudioFrame,
    pub recording: bool,
    pub starting: bool,
    /// Opt-in, runtime only. It never resumes capturing after a restart.
    pub realtime: bool,
    pub live: Live,
    /// The readings under way, by clip.
    pub drafts: Vec<(String, Draft)>,
    /// Why translations wait, when they do.
    pub waiting: Option<String>,
    pub device: String,
    pub message: String,
    pub error: Option<String>,
    pub busy: Option<String>,
    pub paused: bool,
    pub whisper: WhisperState,
}
/// The last continuous listening, under way or over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// The lines heard, oldest first, by clip. Those that said nothing are no
    /// longer among the clips.
    pub lines: Vec<String>,
    /// The words of the line being said.
    pub hearing: String,
}
impl PartialEq for Snapshot {
    /// The spectrum goes by its revision, which each new one changes.
    fn eq(&self, other: &Self) -> bool {
        self.spectrum.revision() == other.spectrum.revision()
            && (Arc::ptr_eq(&self.clips, &other.clips) || self.clips == other.clips)
            && self.recording == other.recording
            && self.starting == other.starting
            && self.realtime == other.realtime
            && self.live == other.live
            && self.drafts == other.drafts
            && self.waiting == other.waiting
            && self.device == other.device
            && self.message == other.message
            && self.error == other.error
            && self.busy == other.busy
            && self.paused == other.paused
            && self.whisper == other.whisper
    }
}
pub enum Command {
    Toggle,
    Realtime,
    Configure(Settings),
    Pause(bool),
    Cancel(String),
    Retry(String),
    /// Download the Whisper the settings name.
    InstallWhisper,
    CancelInstall,
    Shutdown,
}
/// What hears, transcribes and translates for the service.
trait Works: Send + Sync {
    /// Listens until stopped, each line written in `folder`.
    fn listen(
        &self,
        folder: PathBuf,
        events: mpsc::Sender<capture::Event>,
        volume: f32,
    ) -> capture::Session;
    /// Why nothing can be transcribed now, if so.
    fn can_transcribe(&self, settings: &Settings) -> Result<()>;
    fn warm(&self, settings: &Settings, cancel: &AtomicBool, report: Report) -> Result<()>;
    fn transcribe(
        &self,
        clip: &Clip,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String>;
    fn transcribe_growing(
        &self,
        line: &capture::Growing,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String>;
    /// Gives the graphics card its memory back; whether any was held.
    fn rest(&self) -> bool;
    /// Why nothing can be translated now, if so.
    fn can_translate(&self, settings: &Settings) -> Result<()>;
    fn translate(
        &self,
        clip: &Clip,
        settings: &Settings,
        cancel: &AtomicBool,
        draft: &dyn Fn(Draft),
    ) -> Result<Entry>;
}
type Report<'a> = &'a dyn Fn(WhisperState);
/// The computer's sound, Metabolic's Whisper and the ChatGPT account.
struct Real {
    root: PathBuf,
    recognizer: Mutex<Option<inference::Worker>>,
}
impl Works for Real {
    fn listen(
        &self,
        folder: PathBuf,
        events: mpsc::Sender<capture::Event>,
        volume: f32,
    ) -> capture::Session {
        capture::Session::listen(folder, events, volume)
    }
    fn can_transcribe(&self, settings: &Settings) -> Result<()> {
        inference::available(&self.root, settings)
    }
    fn warm(&self, settings: &Settings, cancel: &AtomicBool, report: Report) -> Result<()> {
        let pool = &mut self.recognizer.lock().unwrap();
        inference::warm(pool, &self.root, settings, cancel, report)
    }
    fn transcribe(
        &self,
        clip: &Clip,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String> {
        let pool = &mut self.recognizer.lock().unwrap();
        inference::transcribe(pool, &self.root, clip, settings, cancel, report)
    }
    fn transcribe_growing(
        &self,
        line: &capture::Growing,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String> {
        let pool = &mut self.recognizer.lock().unwrap();
        inference::transcribe_growing(pool, &self.root, line, settings, cancel, report)
    }
    fn rest(&self) -> bool {
        self.recognizer.lock().unwrap().take().is_some()
    }
    fn can_translate(&self, settings: &Settings) -> Result<()> {
        plan::ready(&settings.inference_model)
    }
    fn translate(
        &self,
        clip: &Clip,
        settings: &Settings,
        cancel: &AtomicBool,
        draft: &dyn Fn(Draft),
    ) -> Result<Entry> {
        plan::enrich(
            &clip.transcript,
            &clip.language,
            clip.chinese_script,
            &settings.inference_model,
            cancel,
            draft,
        )
    }
}
pub struct Service {
    pub tx: mpsc::Sender<Command>,
    pub snapshot: Arc<Mutex<Snapshot>>,
}
impl Service {
    pub fn start(root: PathBuf, settings: Settings) -> Result<Self> {
        let works = Real {
            root: root.clone(),
            recognizer: Mutex::new(None),
        };
        Self::start_with(root, settings, Arc::new(works))
    }
    fn start_with(root: PathBuf, settings: Settings, works: Arc<dyn Works>) -> Result<Self> {
        if settings.notebook == root.join("notebooks/Vocabulaire NTE.html") {
            notebook::seed_reference(&settings.notebook)?;
        } else {
            notebook::ensure(&settings.notebook)?;
        }
        crate::database::initialize(&root, Some(&settings))?;
        let clips = storage::recover(&root)?;
        let snapshot = Arc::new(Mutex::new(Snapshot {
            clips: Arc::new(clips),
            message: "Prêt à capturer le son de l’ordinateur.".into(),
            paused: settings.paused,
            whisper: inference::state_at_rest(&root, &settings),
            ..Snapshot::empty()
        }));
        let (tx, commands) = mpsc::channel();
        let actor = Actor::new(root, settings, snapshot.clone(), works);
        std::thread::spawn(move || actor.run(&commands));
        Ok(Self { tx, snapshot })
    }
    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Service {
    /// Ends what is under way. Nothing is served after it.
    pub fn stop(&self) {
        if self.tx.send(Command::Shutdown).is_err() {
            return;
        }
        // Give loopback time to finalize its WAV and the child time to release
        // the GPU. The UI never waits for an unresponsive network request.
        for _ in 0..75 {
            std::thread::sleep(Duration::from_millis(40));
            let state = self.snapshot.lock().unwrap();
            if !state.recording && !state.starting && state.busy.is_none() {
                break;
            }
        }
    }
}
impl Snapshot {
    pub(crate) fn empty() -> Self {
        Self {
            clips: Arc::default(),
            spectrum: Default::default(),
            recording: false,
            starting: false,
            realtime: false,
            live: Live::default(),
            drafts: vec![],
            waiting: None,
            device: String::new(),
            message: String::new(),
            error: None,
            busy: None,
            paused: false,
            whisper: WhisperState::default(),
        }
    }
    fn fail(&mut self, message: String) {
        self.message = message.clone();
        self.error = Some(message);
    }
    pub fn clips_mut(&mut self) -> &mut Vec<Clip> {
        Arc::make_mut(&mut self.clips)
    }
    pub fn clip(&self, id: &str) -> Option<&Clip> {
        // The latest are asked for most.
        self.clips.iter().rev().find(|clip| clip.id == id)
    }
    fn replace(&mut self, clip: Clip) {
        if let Some(row) = self.clips_mut().iter_mut().rev().find(|c| c.id == clip.id) {
            *row = clip;
        }
    }
}

/// What is being recorded.
enum Capturing {
    Clip(capture::Session, Box<Clip>),
    Lines(capture::Session),
}
impl Capturing {
    fn stop(&self) {
        let (Self::Clip(session, _) | Self::Lines(session)) = self;
        session.stop();
    }
}
/// A clip being transcribed or translated.
struct Job {
    id: String,
    cancel: Arc<AtomicBool>,
}
/// What a thread at work ends with.
enum Done {
    /// Whisper is loaded.
    Warm(Result<()>),
    /// The words so far of the line of this number.
    Growing(usize, Result<String>),
    Transcribed(Clip, Result<()>),
    Translated(Clip, Result<()>),
    Installed(Result<()>),
}
struct Actor {
    root: PathBuf,
    settings: Settings,
    snapshot: Arc<Mutex<Snapshot>>,
    works: Arc<dyn Works>,
    captured: (mpsc::Sender<capture::Event>, mpsc::Receiver<capture::Event>),
    done: (mpsc::Sender<Done>, mpsc::Receiver<Done>),
    capture: Option<Capturing>,
    /// What Whisper is at: one thing at a time. The line being said and the
    /// loading are no clip's.
    recognizing: Option<Job>,
    translating: Vec<Job>,
    install: Option<Arc<AtomicBool>>,
    /// The line being said, not yet heard this far.
    growing: Option<capture::Growing>,
    /// Whether a listening began that Whisper is not yet loaded for.
    cold: bool,
    strikes: u32,
    /// Until when translations wait, and how long the next failure holds them.
    held: Option<Instant>,
    hold: Duration,
    shutting_down: bool,
}
impl Actor {
    fn new(
        root: PathBuf,
        settings: Settings,
        snapshot: Arc<Mutex<Snapshot>>,
        works: Arc<dyn Works>,
    ) -> Self {
        Self {
            root,
            settings,
            snapshot,
            works,
            captured: mpsc::channel(),
            done: mpsc::channel(),
            capture: None,
            recognizing: None,
            translating: vec![],
            install: None,
            growing: None,
            cold: false,
            strikes: 0,
            held: None,
            hold: HOLD,
            shutting_down: false,
        }
    }
    fn run(mut self, commands: &mpsc::Receiver<Command>) {
        loop {
            match commands.recv_timeout(Duration::from_millis(30)) {
                Ok(command) => self.obey(command),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => self.obey(Command::Shutdown),
            }
            while let Ok(event) = self.captured.1.try_recv() {
                self.hear(event);
            }
            while let Ok(done) = self.done.1.try_recv() {
                self.finish(done);
            }
            let idle = self.recognizing.is_none() && self.translating.is_empty();
            if self.shutting_down {
                if self.capture.is_none() && idle && self.install.is_none() {
                    self.works.rest();
                    break;
                }
                self.tell_busy();
                continue;
            }
            if !self.settings.paused {
                self.recognize();
                self.translate();
            }
            // Whisper holds the graphics card's memory only while it listens
            // or has clips to transcribe.
            if self.capture.is_none() && self.recognizing.is_none() && self.works.rest() {
                self.snapshot.lock().unwrap().whisper =
                    inference::state_at_rest(&self.root, &self.settings);
            }
            self.tell_busy();
        }
    }
    fn tell_busy(&self) {
        let job = self.recognizing.iter().chain(&self.translating);
        let busy = job.map(|job| job.id.clone()).next();
        let mut state = self.snapshot.lock().unwrap();
        if state.busy != busy {
            state.busy = busy;
        }
    }
    fn fail(&self, message: String) {
        self.snapshot.lock().unwrap().fail(message);
    }
    fn obey(&mut self, command: Command) {
        match command {
            Command::Toggle | Command::Realtime if self.shutting_down => {}
            Command::Realtime if matches!(self.capture, Some(Capturing::Clip(..))) => {
                self.fail("Arrêter la capture manuelle avant de démarrer le temps réel.".into());
            }
            Command::Toggle | Command::Realtime if self.capture.is_some() => {
                self.capture.as_ref().inspect(|capture| capture.stop());
                self.snapshot.lock().unwrap().message = "Arrêt de la capture…".into();
            }
            Command::Toggle => self.record(),
            Command::Realtime => self.listen(),
            Command::Configure(updated) => {
                let other = self.settings.whisper() != updated.whisper();
                self.settings = updated;
                if other && self.install.is_none() && self.recognizing.is_none() {
                    self.snapshot.lock().unwrap().whisper =
                        inference::state_at_rest(&self.root, &self.settings);
                }
            }
            Command::InstallWhisper => self.install(),
            Command::CancelInstall => {
                if let Some(cancel) = &self.install {
                    cancel.store(true, Ordering::SeqCst);
                }
            }
            Command::Pause(paused) => {
                self.settings.paused = paused;
                self.snapshot.lock().unwrap().paused = paused;
                self.release_translations();
                if paused {
                    self.cancel_jobs();
                    if let Some(Capturing::Lines(session)) = &self.capture {
                        session.stop();
                    }
                }
            }
            Command::Cancel(id) => {
                let mut jobs = self.recognizing.iter().chain(&self.translating);
                if let Some(job) = jobs.find(|job| job.id == id) {
                    job.cancel.store(true, Ordering::SeqCst);
                }
                self.change(&id, |clip| {
                    clip.phase = Phase::Cancelled;
                    clip.error = Some("Annulé : audio conservé.".into());
                });
            }
            Command::Retry(id) => {
                let mut jobs = self.recognizing.iter().chain(&self.translating);
                if jobs.all(|job| job.id != id) {
                    self.snapshot.lock().unwrap().error = None;
                    self.change(&id, |clip| {
                        clip.phase = Phase::Queued;
                        clip.error = None;
                    });
                    self.release_translations();
                }
            }
            Command::Shutdown => {
                self.shutting_down = true;
                self.capture.as_ref().inspect(|capture| capture.stop());
                self.cancel_jobs();
                if let Some(cancel) = &self.install {
                    cancel.store(true, Ordering::SeqCst);
                }
            }
        }
    }
    fn cancel_jobs(&self) {
        for job in self.recognizing.iter().chain(&self.translating) {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }
    /// Changes the clip `id`, on disk too.
    fn change(&self, id: &str, change: impl FnOnce(&mut Clip)) {
        let mut state = self.snapshot.lock().unwrap();
        let Some(clip) = state.clips_mut().iter_mut().find(|c| c.id == id) else {
            return;
        };
        change(clip);
        if let Err(e) = storage::save_clip(&self.root, clip) {
            state.fail(format!("Sauvegarde impossible : {e:#}"));
        }
    }
    fn record(&mut self) {
        let clip = Clip::new(&self.root, &self.settings);
        if let Err(error) = storage::save_clip(&self.root, &clip) {
            return self.fail(format!("Capture impossible : {error:#}"));
        }
        self.starts(false);
        let session = capture::Session::start(
            clip.audio.clone(),
            self.captured.0.clone(),
            self.settings.cue_volume,
        );
        self.capture = Some(Capturing::Clip(session, Box::new(clip)));
    }
    fn listen(&mut self) {
        if self.settings.paused {
            return self.fail("Reprendre le traitement avant de démarrer le temps réel.".into());
        }
        if let Err(error) = self.works.can_transcribe(&self.settings) {
            return self.fail(format!("{error:#}"));
        }
        self.starts(true);
        self.growing = None;
        self.cold = true;
        self.strikes = 0;
        self.release_translations();
        self.capture = Some(Capturing::Lines(self.works.listen(
            self.root.join("captures"),
            self.captured.0.clone(),
            self.settings.cue_volume,
        )));
    }
    fn starts(&self, realtime: bool) {
        let mut state = self.snapshot.lock().unwrap();
        state.spectrum = Default::default();
        state.starting = true;
        state.realtime = realtime;
        state.live = Live::default();
        state.error = None;
        state.message = "Démarrage de la capture système…".into();
    }
    fn install(&mut self) {
        if self.install.is_some() || inference::installed(&self.root, &self.settings) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.install = Some(cancel.clone());
        self.snapshot.lock().unwrap().whisper = WhisperState::Connecting;
        let (root, settings) = (self.root.clone(), self.settings.clone());
        let (progress, done) = (self.snapshot.clone(), self.done.0.clone());
        std::thread::spawn(move || {
            let report = |state| progress.lock().unwrap().whisper = state;
            let _ = done.send(Done::Installed(inference::install(
                &root, &settings, &cancel, &report,
            )));
        });
    }
    /// What the recording thread tells.
    fn hear(&mut self, event: capture::Event) {
        let mut state = self.snapshot.lock().unwrap();
        match event {
            capture::Event::Started(device) => {
                state.recording = true;
                state.starting = false;
                state.device = device;
                state.message = if state.realtime {
                    "Sous-titres en direct · arrêt automatique après 4 h."
                } else {
                    "Enregistrement système en cours · maximum 90 secondes."
                }
                .into();
            }
            capture::Event::Analysis(frame) => state.spectrum = frame,
            capture::Event::Growing(line) => self.growing = Some(line),
            capture::Event::Line(path) => {
                self.growing = None;
                let mut clip = Clip::new(&self.root, &self.settings);
                clip.id = path.file_stem().unwrap().to_string_lossy().into_owned();
                clip.audio = path;
                if let Err(error) = storage::save_clip(&self.root, &clip) {
                    clip.phase = Phase::Failed;
                    clip.error = Some(format!("Sauvegarde impossible : {error:#}"));
                    self.capture.as_ref().inspect(|capture| capture.stop());
                    state.fail(format!(
                        "Écoute arrêtée : audio conservé, sauvegarde impossible : {error:#}"
                    ));
                }
                state.live.lines.push(clip.id.clone());
                state.clips_mut().push(clip);
            }
            capture::Event::Finished(result) => {
                state.stopped();
                if let Some(Capturing::Clip(_, mut clip)) = self.capture.take() {
                    complete_capture(&self.root, &mut clip, result, &mut state);
                    state.clips_mut().push(*clip);
                }
            }
            capture::Event::Ended(result) => {
                state.stopped();
                self.capture = None;
                self.growing = None;
                match result {
                    Ok(()) if state.error.is_none() => {
                        state.message = "Écoute terminée.".into();
                    }
                    Ok(()) => {}
                    Err(error) => state.fail(format!("Écoute interrompue : {error}")),
                }
            }
        }
    }
    /// Gives Whisper what it is needed for most: the lines heard, in order,
    /// then the one being said, then the clips from before.
    fn recognize(&mut self) {
        if self.recognizing.is_some() {
            return;
        }
        if std::mem::take(&mut self.cold) {
            return self.work(None, |works, settings, cancel, report| {
                Done::Warm(works.warm(settings, cancel, report))
            });
        }
        let next = {
            let state = self.snapshot.lock().unwrap();
            let waits = |clip: &&Clip| clip.phase == Phase::Queued && clip.transcript.is_empty();
            // The lines come last among the clips, whatever waited before.
            let heard = state.live.lines.first();
            let from = heard
                .and_then(|_| {
                    let line = |clip: &Clip| state.live.lines.contains(&clip.id);
                    state.clips.iter().rposition(|clip| !line(clip))
                })
                .map_or(0, |last| last + 1);
            let (before, lines) = state.clips.split_at(from);
            let older = || before.iter().find(waits).filter(|_| self.growing.is_none());
            lines.iter().find(waits).or_else(older).cloned()
        };
        if let Some(mut clip) = next {
            if !self.begin(&mut clip, Phase::Transcribing) {
                return;
            }
            let root = self.root.clone();
            self.work(
                Some(clip.id.clone()),
                move |works, settings, cancel, report| {
                    let result =
                        works
                            .transcribe(&clip, settings, cancel, report)
                            .and_then(|text| {
                                clip.transcript = text;
                                keep_transcript(&root, &mut clip)
                            });
                    Done::Transcribed(clip, result)
                },
            );
        } else if let Some(line) = self.growing.take() {
            self.work(None, move |works, settings, cancel, report| {
                let text = works.transcribe_growing(&line, settings, cancel, report);
                Done::Growing(line.line, text)
            });
        }
    }
    /// Has Whisper do `task`, on a thread of its own.
    fn work(
        &mut self,
        clip: Option<String>,
        task: impl FnOnce(&dyn Works, &Settings, &AtomicBool, Report) -> Done + Send + 'static,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.recognizing = Some(Job {
            id: clip.unwrap_or_default(),
            cancel: cancel.clone(),
        });
        let (works, settings) = (self.works.clone(), self.settings.clone());
        let (snapshot, done) = (self.snapshot.clone(), self.done.0.clone());
        std::thread::spawn(move || {
            let report = |state| snapshot.lock().unwrap().whisper = state;
            let _ = done.send(task(&*works, &settings, &cancel, &report));
        });
    }
    /// Marks `clip` as being in `phase`; false when that cannot be written.
    fn begin(&self, clip: &mut Clip, phase: Phase) -> bool {
        clip.phase = phase;
        clip.error = None;
        let saved = storage::save_clip(&self.root, clip);
        let mut state = self.snapshot.lock().unwrap();
        if let Err(e) = &saved {
            clip.phase = Phase::Failed;
            clip.error = Some(format!("Sauvegarde impossible : {e:#}"));
            state.fail(format!("Sauvegarde impossible : {e:#}"));
        }
        state.replace(clip.clone());
        saved.is_ok()
    }
    /// Translates what is transcribed, beside Whisper: the latest line first
    /// while listening, as a subtitle that comes late helps less.
    fn translate(&mut self) {
        while self.translating.len() < TRANSLATIONS {
            if self.held.is_some_and(|until| Instant::now() < until) {
                return;
            }
            let next = {
                let state = self.snapshot.lock().unwrap();
                let waits =
                    |clip: &&Clip| clip.phase == Phase::Queued && !clip.transcript.is_empty();
                if state.realtime {
                    state.clips.iter().rev().find(waits).cloned()
                } else {
                    state.clips.iter().find(waits).cloned()
                }
            };
            let Some(mut clip) = next else {
                return;
            };
            if clip.entry.is_none()
                && let Err(error) = self.works.can_translate(&self.settings)
            {
                self.held = Some(Instant::now() + SIGN_IN_CHECK);
                self.snapshot.lock().unwrap().waiting = Some(format!("{error:#}"));
                return;
            }
            if !self.begin(&mut clip, Phase::Enriching) {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            self.translating.push(Job {
                id: clip.id.clone(),
                cancel: cancel.clone(),
            });
            let (works, settings) = (self.works.clone(), self.settings.clone());
            let (snapshot, done) = (self.snapshot.clone(), self.done.0.clone());
            let root = self.root.clone();
            std::thread::spawn(move || {
                let id = clip.id.clone();
                let draft = |draft| {
                    let drafts = &mut snapshot.lock().unwrap().drafts;
                    drafts.retain(|(of, _)| *of != id);
                    drafts.push((id.clone(), draft));
                };
                let result = translated(&*works, &root, &settings, &mut clip, &cancel, &draft);
                let _ = done.send(Done::Translated(clip, result));
            });
        }
    }
    fn release_translations(&mut self) {
        self.held = None;
        self.hold = HOLD;
        self.snapshot.lock().unwrap().waiting = None;
    }
    fn finish(&mut self, done: Done) {
        match done {
            Done::Installed(result) => {
                let cancelled = self
                    .install
                    .take()
                    .is_some_and(|cancel| cancel.load(Ordering::SeqCst));
                self.snapshot.lock().unwrap().whisper = match result {
                    Err(error) if !cancelled => WhisperState::Missing {
                        problem: Some(format!("{error:#}")),
                    },
                    _ => inference::state_at_rest(&self.root, &self.settings),
                };
            }
            Done::Warm(result) => {
                self.recognizing = None;
                self.count(result.err());
            }
            Done::Growing(line, result) => {
                self.recognizing = None;
                match result {
                    Ok(text) => {
                        let mut state = self.snapshot.lock().unwrap();
                        // Its line may have ended meanwhile, and be next.
                        let said = state.live.lines.get(line);
                        let over = said.is_some_and(|id| {
                            state.clip(id).is_none_or(|c| !c.transcript.is_empty())
                        });
                        // One character is what Whisper makes of a breath.
                        if !over && text.chars().count() > 1 {
                            let script = self.settings.chinese_script;
                            state.live.hearing = script.convert(&text).unwrap_or(text);
                        }
                        drop(state);
                        self.count(None);
                    }
                    Err(error) => self.count(Some(error)),
                }
            }
            Done::Transcribed(clip, result) => {
                let cancelled = self.recognizing.take().is_some_and(|job| job.cancelled());
                self.transcribed(clip, result, cancelled);
            }
            Done::Translated(clip, result) => {
                let at = self.translating.iter().position(|job| job.id == clip.id);
                let job = at.map(|at| self.translating.remove(at));
                self.snapshot
                    .lock()
                    .unwrap()
                    .drafts
                    .retain(|(id, _)| *id != clip.id);
                self.translated(clip, result, job.is_some_and(|job| job.cancelled()));
            }
        }
    }
    /// Counts the failures of Whisper in a row: a graphics card or a package
    /// that does not work must not load again for each line.
    fn count(&mut self, failure: Option<anyhow::Error>) {
        let Some(error) = failure else {
            self.strikes = 0;
            return;
        };
        if self.settings.paused || self.shutting_down {
            return;
        }
        let mut state = self.snapshot.lock().unwrap();
        state.whisper = inference::state_at_rest(&self.root, &self.settings);
        self.strikes += 1;
        if self.strikes >= STRIKES
            && let Some(Capturing::Lines(session)) = &self.capture
        {
            session.stop();
            state.fail(format!("Écoute arrêtée : {error:#}"));
        }
    }
    fn transcribed(&mut self, mut clip: Clip, result: Result<()>, cancelled: bool) {
        let line = {
            let mut state = self.snapshot.lock().unwrap();
            let line = state.live.lines.contains(&clip.id);
            if line {
                state.live.hearing.clear();
            }
            line
        };
        let Err(error) = result else {
            self.count(None);
            clip.phase = Phase::Queued;
            if cancelled {
                self.cancelled(&mut clip, "Traitement annulé");
            }
            return self.settle(clip);
        };
        let silent = error.is::<NoSpeech>();
        if cancelled {
            self.cancelled(&mut clip, &format!("{error:#}"));
        } else if line && silent {
            // Music, noises, another language: there is no line to keep.
            self.count(None);
            match storage::discard_silent(&self.root, &clip) {
                Ok(()) => {
                    let mut state = self.snapshot.lock().unwrap();
                    state.clips_mut().retain(|c| c.id != clip.id);
                    return;
                }
                Err(e) => eprintln!("LISTENING_KEPT {e:#}"),
            }
            clip.phase = Phase::Failed;
            clip.error = Some(format!("{error:#}"));
        } else {
            clip.phase = Phase::Failed;
            clip.error = Some(format!("{error:#}"));
            self.count((!silent).then_some(error));
        }
        self.settle(clip);
    }
    fn translated(&mut self, mut clip: Clip, result: Result<()>, cancelled: bool) {
        let line = self.snapshot.lock().unwrap().live.lines.contains(&clip.id);
        match result {
            Ok(()) => self.release_translations(),
            Err(error) if cancelled => self.cancelled(&mut clip, &format!("{error:#}")),
            // The account or the network: the lines wait, and listening goes
            // on. What is wrong with one line stays that line's.
            Err(error) if line && !error.is::<plan::Unfit>() && clip.entry.is_none() => {
                clip.phase = Phase::Queued;
                if self.held.is_none_or(|until| until <= Instant::now()) {
                    self.held = Some(Instant::now() + self.hold);
                    self.hold = (self.hold * 2).min(LONGEST_HOLD);
                }
                self.snapshot.lock().unwrap().waiting = Some(format!("{error:#}"));
            }
            Err(error) => {
                clip.phase = Phase::Failed;
                clip.error = Some(format!("{error:#}"));
            }
        }
        self.settle(clip);
    }
    /// A pause leaves `clip` in the queue; a person's cancel takes it out.
    fn cancelled(&self, clip: &mut Clip, why: &str) {
        if self.settings.paused && !self.shutting_down {
            clip.phase = Phase::Queued;
            clip.error = None;
        } else {
            clip.phase = Phase::Cancelled;
            clip.error = Some(why.into());
        }
    }
    /// Keeps `clip` as its work left it, and says so.
    fn settle(&self, mut clip: Clip) {
        if let Err(e) = storage::save_clip(&self.root, &clip) {
            clip.phase = Phase::Failed;
            clip.error = Some(format!("Sauvegarde impossible : {e:#}"));
        }
        let mut state = self.snapshot.lock().unwrap();
        // While listening the message is the listening's, and a line's trouble
        // is shown with the line.
        if !state.realtime {
            state.error = clip.error.clone().filter(|_| clip.phase == Phase::Failed);
            state.message = clip.error.clone().unwrap_or_else(|| {
                match clip.phase {
                    Phase::Duplicate => "Réplique déjà présente : aucun doublon ajouté.",
                    Phase::Ready => "Réplique ajoutée au carnet.",
                    Phase::Queued if !clip.transcript.is_empty() => {
                        "Réplique transcrite · traduction en attente."
                    }
                    _ => "Traitement terminé.",
                }
                .into()
            });
        }
        state.replace(clip);
    }
}
impl Job {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}
impl Snapshot {
    /// Nothing is recorded any more.
    fn stopped(&mut self) {
        self.spectrum = Default::default();
        self.recording = false;
        self.starting = false;
        self.realtime = false;
    }
}
fn complete_capture(
    root: &Path,
    clip: &mut Clip,
    result: Result<capture::CaptureResult, String>,
    state: &mut Snapshot,
) {
    match result {
        Ok(result) if result.samples > 4000 && result.peak > 0.0001 => {
            state.message = "Son conservé · transcription locale en attente.".into();
        }
        Ok(_) => {
            clip.phase = Phase::Failed;
            clip.error = Some("Capture trop courte ou silencieuse. Audio conservé.".into());
        }
        Err(error) => {
            clip.phase = Phase::Failed;
            clip.error = Some(error);
        }
    }
    if let Err(e) = storage::save_clip(root, clip) {
        state.fail(format!("Sauvegarde impossible : {e:#}"));
    }
}
/// Writes what was recognized, in the script `clip` asks for, beside the raw
/// words.
fn keep_transcript(root: &Path, clip: &mut Clip) -> Result<()> {
    crate::script::prepare_transcript(clip)?;
    storage::save_clip(root, clip)
}
/// Reads and translates `clip`, then adds it to its notebook.
fn translated(
    works: &dyn Works,
    root: &Path,
    settings: &Settings,
    clip: &mut Clip,
    cancel: &AtomicBool,
    draft: &dyn Fn(Draft),
) -> Result<()> {
    let stopped = || -> Result<()> {
        anyhow::ensure!(!cancel.load(Ordering::SeqCst), "Traitement annulé");
        Ok(())
    };
    if clip.entry.is_none() {
        keep_transcript(root, clip)?;
        stopped()?;
        let mut entry = works.translate(clip, settings, cancel, draft)?;
        entry.uncertainty.insert(0,"Transcription locale automatique à confirmer à l’écoute. Le moteur ne fournit pas de score de confiance.".into());
        clip.entry = Some(entry);
        storage::save_clip(root, clip).context("Sauvegarde de l’enrichissement")?;
    }
    stopped()?;
    clip.phase = if notebook::append(root, clip)? {
        Phase::Ready
    } else {
        Phase::Duplicate
    };
    clip.error = None;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_transcript_keeps_its_raw_words_and_waits_for_its_translation() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        crate::database::initialize(root.path(), Some(&config)).unwrap();
        let mut clip = Clip::new(root.path(), &config);
        clip.transcript = "頭髮發展，乾杯！".into();
        keep_transcript(root.path(), &mut clip).unwrap();
        assert_eq!(clip.transcript, "头发发展，干杯！");
        assert_eq!(clip.raw_transcript.as_deref(), Some("頭髮發展，乾杯！"));
        assert_eq!(clip.phase, Phase::Queued);
        let saved = storage::load_clip(root.path(), &clip.id).unwrap();
        assert_eq!(saved.raw_transcript, clip.raw_transcript);
        assert!(saved.entry.is_none());
        // Repeated delivery/correction uses the same durable capture identity.
        storage::save_clip(root.path(), &saved).unwrap();
        assert_eq!(storage::recover(root.path()).unwrap().len(), 1);
        config.chinese_script = crate::script::ChineseScript::Traditional;
        let mut traditional = Clip::new(root.path(), &config);
        traditional.transcript = saved.transcript;
        keep_transcript(root.path(), &mut traditional).unwrap();
        assert_eq!(traditional.transcript, "頭髮發展，乾杯！");
    }

    /// A game, a Whisper and an account made of what a test says.
    #[derive(Default)]
    struct Fake {
        /// Where the test tells what is heard.
        events: Mutex<Option<mpsc::Sender<capture::Event>>>,
        stop: Mutex<Option<Arc<AtomicBool>>>,
        /// Why translations fail, while they do.
        down: Mutex<Option<&'static str>>,
        signed_out: AtomicBool,
        /// Holds each translation until it is let go.
        slow: AtomicBool,
        broken: AtomicBool,
        rested: AtomicBool,
    }
    impl Works for Fake {
        fn listen(
            &self,
            _: PathBuf,
            events: mpsc::Sender<capture::Event>,
            _: f32,
        ) -> capture::Session {
            let stop = Arc::new(AtomicBool::new(false));
            events.send(capture::Event::Started("jeu".into())).unwrap();
            *self.events.lock().unwrap() = Some(events.clone());
            *self.stop.lock().unwrap() = Some(stop.clone());
            let stopped = stop.clone();
            std::thread::spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = events.send(capture::Event::Ended(Ok(())));
            });
            capture::Session { stop }
        }
        fn can_transcribe(&self, _: &Settings) -> Result<()> {
            Ok(())
        }
        fn warm(&self, _: &Settings, _: &AtomicBool, report: Report) -> Result<()> {
            report(WhisperState::Ready {
                device: "test".into(),
            });
            Ok(())
        }
        /// A line's words are what its file holds.
        fn transcribe(
            &self,
            clip: &Clip,
            _: &Settings,
            _: &AtomicBool,
            _: Report,
        ) -> Result<String> {
            anyhow::ensure!(
                !self.broken.load(Ordering::SeqCst),
                "carte graphique perdue"
            );
            let words = std::fs::read_to_string(&clip.audio)?;
            anyhow::ensure!(!words.is_empty(), NoSpeech("rien"));
            Ok(words)
        }
        fn transcribe_growing(
            &self,
            line: &capture::Growing,
            _: &Settings,
            _: &AtomicBool,
            _: Report,
        ) -> Result<String> {
            Ok("一二三四五".chars().take(line.samples.len()).collect())
        }
        fn rest(&self) -> bool {
            self.rested.store(true, Ordering::SeqCst);
            false
        }
        fn can_translate(&self, _: &Settings) -> Result<()> {
            anyhow::ensure!(!self.signed_out.load(Ordering::SeqCst), "Connecter ChatGPT");
            Ok(())
        }
        fn translate(
            &self,
            clip: &Clip,
            _: &Settings,
            cancel: &AtomicBool,
            draft: &dyn Fn(Draft),
        ) -> Result<Entry> {
            draft(Draft {
                pinyin: String::new(),
                translation: format!("[{}", clip.transcript),
            });
            while self.slow.load(Ordering::SeqCst) {
                anyhow::ensure!(!cancel.load(Ordering::SeqCst), "annulé");
                std::thread::sleep(Duration::from_millis(5));
            }
            if let Some(why) = *self.down.lock().unwrap() {
                anyhow::bail!(why);
            }
            Ok(Entry {
                chinese: clip.transcript.clone(),
                pinyin: "pinyin".into(),
                translation: format!("[{}]", clip.transcript),
                vocabulary: vec![],
                segments: vec![],
                uncertainty: vec![],
            })
        }
    }
    struct Game {
        root: tempfile::TempDir,
        works: Arc<Fake>,
        service: Service,
    }
    impl Game {
        /// Live subtitles, just started.
        fn listening() -> Self {
            let root = tempfile::tempdir().unwrap();
            let works = Arc::new(Fake::default());
            let settings = Settings::new(root.path());
            let service = Service::start_with(root.path().into(), settings, works.clone()).unwrap();
            service.send(Command::Realtime);
            let game = Self {
                root,
                works,
                service,
            };
            game.until("listening", |state| state.realtime && state.recording);
            game
        }
        fn tell(&self, event: capture::Event) {
            let events = self.works.events.lock().unwrap();
            events.as_ref().unwrap().send(event).unwrap();
        }
        /// A line ends, saying `words`.
        fn says(&self, words: &str) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            let path = self.root.path().join("captures").join(format!("{id}.wav"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, words).unwrap();
            self.tell(capture::Event::Line(path));
            id
        }
        fn until(&self, what: &str, holds: impl Fn(&Snapshot) -> bool) -> Snapshot {
            let began = Instant::now();
            loop {
                let state = self.service.snapshot.lock().unwrap().clone();
                if holds(&state) {
                    return state;
                }
                assert!(began.elapsed() < Duration::from_secs(10), "never: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn phase(&self, id: &str, phase: Phase) -> Snapshot {
            self.until(&format!("{phase:?}"), |state| {
                state.clip(id).is_some_and(|clip| clip.phase == phase)
            })
        }
    }
    #[test]
    fn each_line_is_translated_and_kept_while_listening_goes_on() {
        let game = Game::listening();
        game.works.rested.store(false, Ordering::SeqCst);
        let line = |line, count| {
            capture::Event::Growing(capture::Growing {
                line,
                rate: 1,
                samples: vec![0.0; count],
            })
        };
        game.tell(line(0, 2));
        game.until("first words", |state| state.live.hearing == "一二");
        game.tell(line(0, 3));
        game.until("more words", |state| state.live.hearing == "一二三");
        game.works.slow.store(true, Ordering::SeqCst);
        let first = game.says("一二三四");
        let state = game.until("draft", |state| !state.drafts.is_empty());
        assert_eq!(state.drafts[0].1.translation, "[一二三四");
        assert_eq!(state.live.hearing, "");
        // The next lines do not wait for it.
        let second = game.says("你好");
        game.until("two at once", |state| state.drafts.len() == 2);
        game.works.slow.store(false, Ordering::SeqCst);
        game.phase(&first, Phase::Ready);
        let state = game.phase(&second, Phase::Ready);
        assert!(state.realtime && state.drafts.is_empty() && state.error.is_none());
        assert_eq!(state.live.lines, [first.clone(), second]);
        // The same words again are in the notebook once.
        let again = game.says("你好");
        game.phase(&again, Phase::Duplicate);
        let saved = storage::load_clip(game.root.path(), &first).unwrap();
        assert_eq!(saved.entry.unwrap().translation, "[一二三四]");
        assert!(!game.works.rested.load(Ordering::SeqCst), "Whisper stays");
        game.service.send(Command::Realtime);
        let state = game.until("stopped", |state| !state.recording);
        assert!(!state.realtime && state.error.is_none());
    }
    #[test]
    fn music_leaves_nothing_behind_and_does_not_end_listening() {
        let game = Game::listening();
        let silent: Vec<_> = (0..5).map(|_| game.says("")).collect();
        let said = game.says("你好");
        let state = game.phase(&said, Phase::Ready);
        assert!(state.realtime && state.clips.len() == 1);
        for id in silent {
            assert!(storage::load_clip(game.root.path(), &id).is_err());
            let sound = game.root.path().join("captures").join(format!("{id}.wav"));
            assert!(!sound.exists());
        }
    }
    #[test]
    fn lines_wait_for_an_account_that_fails_and_listening_goes_on() {
        let game = Game::listening();
        *game.works.down.lock().unwrap() = Some("réseau coupé");
        let first = game.says("你好");
        let state = game.until("held", |state| state.waiting.is_some());
        assert_eq!(state.waiting.as_deref(), Some("réseau coupé"));
        let second = game.says("快跑");
        let state = game.until("second heard", |state| {
            state
                .clip(&second)
                .is_some_and(|c| !c.transcript.is_empty())
        });
        assert!(state.realtime && state.error.is_none());
        game.phase(&first, Phase::Queued);
        *game.works.down.lock().unwrap() = None;
        // Asking again, as resuming does, does not wait for the delay.
        game.service.send(Command::Pause(false));
        game.phase(&first, Phase::Ready);
        let state = game.phase(&second, Phase::Ready);
        assert!(state.waiting.is_none() && state.realtime);
    }
    #[test]
    fn without_an_account_lines_are_written_and_wait() {
        let game = Game::listening();
        game.works.signed_out.store(true, Ordering::SeqCst);
        let line = game.says("你好");
        let state = game.until("asks for it", |state| state.waiting.is_some());
        assert_eq!(state.waiting.as_deref(), Some("Connecter ChatGPT"));
        assert_eq!(state.clip(&line).unwrap().phase, Phase::Queued);
        assert_eq!(state.clip(&line).unwrap().transcript, "你好");
        game.works.signed_out.store(false, Ordering::SeqCst);
        game.phase(&line, Phase::Ready);
    }
    #[test]
    fn a_whisper_that_keeps_failing_ends_listening_and_pausing_does_too() {
        let game = Game::listening();
        game.works.broken.store(true, Ordering::SeqCst);
        let lines: Vec<_> = (0..3).map(|_| game.says("你好")).collect();
        let state = game.until("stopped", |state| !state.recording);
        assert!(
            state
                .error
                .as_ref()
                .unwrap()
                .contains("carte graphique perdue")
        );
        // Their sound is kept, to try again.
        assert_eq!(state.clip(&lines[2]).unwrap().phase, Phase::Failed);
        game.works.broken.store(false, Ordering::SeqCst);
        game.service.send(Command::Retry(lines[0].clone()));
        game.phase(&lines[0], Phase::Ready);

        let game = Game::listening();
        game.works.slow.store(true, Ordering::SeqCst);
        let line = game.says("你好");
        game.until("translating", |state| !state.drafts.is_empty());
        game.service.send(Command::Pause(true));
        game.until("paused", |state| !state.recording && state.paused);
        game.phase(&line, Phase::Queued);
    }
    #[test]
    fn realtime_missing_model_refuses_before_opening_system_capture() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(root.path());
        // The one Whisper no other test or application installs.
        settings.preset = "whisper-base-f16".into();
        assert!(!inference::installed(root.path(), &settings));
        let service = Service::start(root.path().into(), settings).unwrap();
        service.send(Command::Realtime);
        let started = std::time::Instant::now();
        while service.snapshot.lock().unwrap().error.is_none() {
            assert!(started.elapsed() < Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(10));
        }
        let state = service.snapshot.lock().unwrap();
        assert!(!state.realtime && !state.recording && !state.starting);
        assert!(state.clips.is_empty());
        assert!(state.error.as_deref().unwrap().contains("Whisper"));
    }
    fn wait(service: &Service, phase: Phase) {
        let began = std::time::Instant::now();
        loop {
            if service.snapshot.lock().unwrap().clips[0].phase == phase {
                return;
            }
            assert!(
                began.elapsed() < Duration::from_secs(3),
                "phase {phase:?} not observed"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    #[test]
    fn cancel_retry_and_enrichment_failure_keep_original_audio_and_text() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        config.paused = true;
        let mut clip = Clip::new(root.path(), &config);
        clip.transcript = "頭髮發展，乾杯！".into();
        storage::save_clip(root.path(), &clip).unwrap();
        std::fs::write(&clip.audio, b"test-only-preserved-source").unwrap();
        let works = Arc::new(Fake::default());
        *works.down.lock().unwrap() = Some("ChatGPT ne répond pas");
        let service = Service::start_with(root.path().into(), config.clone(), works).unwrap();
        service.send(Command::Cancel(clip.id.clone()));
        wait(&service, Phase::Cancelled);
        service.send(Command::Retry(clip.id.clone()));
        wait(&service, Phase::Queued);
        service.send(Command::Pause(false));
        wait(&service, Phase::Failed);
        let saved: Clip = storage::load_clip(root.path(), &clip.id).unwrap();
        assert_eq!(saved.transcript, "头发发展，干杯！");
        assert_eq!(saved.raw_transcript.as_deref(), Some("頭髮發展，乾杯！"));
        assert_eq!(saved.language, "fr");
        assert_eq!(saved.notebook, clip.notebook);
        assert!(saved.error.unwrap().contains("ChatGPT"));
        config.chinese_script = crate::script::ChineseScript::Traditional;
        config.paused = true;
        service.send(Command::Configure(config));
        service.send(Command::Retry(clip.id.clone()));
        wait(&service, Phase::Queued);
        service.send(Command::Pause(false));
        wait(&service, Phase::Failed);
        let retried: Clip = storage::load_clip(root.path(), &clip.id).unwrap();
        assert_eq!(retried.transcript, saved.transcript);
        assert_eq!(retried.raw_transcript, saved.raw_transcript);
        assert_eq!(
            retried.chinese_script,
            crate::script::ChineseScript::Simplified
        );
        assert_eq!(
            std::fs::read(&clip.audio).unwrap(),
            b"test-only-preserved-source"
        );
    }
}
