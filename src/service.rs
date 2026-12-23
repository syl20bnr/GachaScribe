use crate::{
    capture,
    inference::{self, WhisperState},
    notebook, plan,
    storage::{self, Clip, Phase, Settings},
};
use anyhow::{Context, Result};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Clone)]
pub struct Snapshot {
    pub clips: Vec<Clip>,
    pub spectrum: ueye::audio::AudioFrame,
    pub recording: bool,
    pub starting: bool,
    /// Opt-in, runtime only. It never resumes capturing after a restart.
    pub realtime: bool,
    pub device: String,
    pub message: String,
    pub error: Option<String>,
    pub busy: Option<String>,
    pub paused: bool,
    pub whisper: WhisperState,
}
impl PartialEq for Snapshot {
    /// The spectrum goes by its revision, which each new one changes.
    fn eq(&self, other: &Self) -> bool {
        self.spectrum.revision() == other.spectrum.revision()
            && self.clips == other.clips
            && self.recording == other.recording
            && self.starting == other.starting
            && self.realtime == other.realtime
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
pub struct Service {
    pub tx: mpsc::Sender<Command>,
    pub snapshot: Arc<Mutex<Snapshot>>,
}
impl Service {
    pub fn start(root: PathBuf, settings: Settings) -> Result<Self> {
        if settings.notebook == root.join("notebooks/Vocabulaire NTE.html") {
            notebook::seed_reference(&settings.notebook)?;
        } else {
            notebook::ensure(&settings.notebook)?;
        }
        crate::database::initialize(&root, Some(&settings))?;
        let clips = storage::recover(&root)?;
        let snapshot = Arc::new(Mutex::new(Snapshot {
            clips,
            spectrum: Default::default(),
            recording: false,
            starting: false,
            realtime: false,
            device: String::new(),
            message: "Prêt à capturer la sortie audio Windows.".into(),
            error: None,
            busy: None,
            paused: settings.paused,
            whisper: inference::state_at_rest(&root, &settings),
        }));
        let (tx, rx) = mpsc::channel();
        let view = snapshot.clone();
        std::thread::spawn(move || actor(root, settings, view, rx));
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
struct Processing {
    id: String,
    cancel: Arc<AtomicBool>,
}
fn actor(
    root: PathBuf,
    mut settings: Settings,
    snapshot: Arc<Mutex<Snapshot>>,
    rx: mpsc::Receiver<Command>,
) {
    let (capture_tx, capture_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel::<Clip>();
    let mut capture: Option<(capture::Session, Clip)> = None;
    let mut processing: Option<Processing> = None;
    let recognizer = Arc::new(Mutex::new(None));
    let mut install: Option<Arc<AtomicBool>> = None;
    let (installed_tx, installed_rx) = mpsc::channel::<Result<()>>();
    let mut shutting_down = false;
    loop {
        let command = match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(command) => Some(command),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(Command::Shutdown),
        };
        if let Some(command) = command {
            match command {
                command @ (Command::Toggle | Command::Realtime) if !shutting_down => {
                    if let Some((session, _)) = &capture {
                        if matches!(command, Command::Realtime)
                            && !snapshot.lock().unwrap().realtime
                        {
                            snapshot.lock().unwrap().fail(
                                "Arrêter la capture manuelle avant de démarrer le temps réel."
                                    .into(),
                            );
                            continue;
                        }
                        session.stop();
                        snapshot.lock().unwrap().message = "Arrêt de la capture…".into();
                    } else {
                        let live = matches!(command, Command::Realtime);
                        if live && processing.is_some() {
                            snapshot.lock().unwrap().fail("Attendre la fin du traitement ou le mettre en pause avant de démarrer le temps réel.".into());
                            continue;
                        }
                        let ready = inference::available(&root, &settings);
                        if live && (settings.paused || ready.is_err()) {
                            let error = ready.err().map_or_else(
                                || {
                                    "Reprendre le traitement avant de démarrer le temps réel."
                                        .into()
                                },
                                |e| format!("{e:#}"),
                            );
                            snapshot.lock().unwrap().fail(error);
                            continue;
                        }
                        let clip = Clip::new(&root, &settings);
                        if let Err(error) = storage::save_clip(&root, &clip) {
                            snapshot
                                .lock()
                                .unwrap()
                                .fail(format!("Capture impossible : {error:#}"));
                        } else {
                            let mut state = snapshot.lock().unwrap();
                            state.spectrum = Default::default();
                            state.starting = true;
                            state.realtime = live;
                            state.error = None;
                            state.message = "Démarrage de la capture système…".into();
                            capture = Some((
                                capture::Session::start_mode(
                                    clip.audio.clone(),
                                    capture_tx.clone(),
                                    settings.cue_volume,
                                    live,
                                ),
                                clip,
                            ));
                        }
                    }
                }
                Command::Configure(updated) => {
                    let other = settings.whisper() != updated.whisper();
                    settings = updated;
                    if other && install.is_none() && processing.is_none() {
                        snapshot.lock().unwrap().whisper =
                            inference::state_at_rest(&root, &settings);
                    }
                }
                Command::InstallWhisper => {
                    if install.is_none() && !inference::installed(&root, &settings) {
                        let cancel = Arc::new(AtomicBool::new(false));
                        install = Some(cancel.clone());
                        snapshot.lock().unwrap().whisper = WhisperState::Connecting;
                        let (root, settings) = (root.clone(), settings.clone());
                        let (progress, done) = (snapshot.clone(), installed_tx.clone());
                        std::thread::spawn(move || {
                            let report = |state| progress.lock().unwrap().whisper = state;
                            let _ =
                                done.send(inference::install(&root, &settings, &cancel, &report));
                        });
                    }
                }
                Command::CancelInstall => {
                    if let Some(cancel) = &install {
                        cancel.store(true, Ordering::SeqCst);
                    }
                }
                Command::Pause(paused) => {
                    settings.paused = paused;
                    snapshot.lock().unwrap().paused = paused;
                    if paused && let Some(job) = &processing {
                        job.cancel.store(true, Ordering::SeqCst);
                    }
                    if paused
                        && snapshot.lock().unwrap().realtime
                        && let Some((session, _)) = &capture
                    {
                        session.stop();
                    }
                }
                Command::Cancel(id) => {
                    if let Some(job) = &processing
                        && job.id == id
                    {
                        job.cancel.store(true, Ordering::SeqCst);
                    }
                    let mut state = snapshot.lock().unwrap();
                    if let Some(clip) = state.clips.iter_mut().find(|c| c.id == id) {
                        clip.phase = Phase::Cancelled;
                        clip.error = Some("Annulé : audio conservé.".into());
                        if let Err(e) = storage::save_clip(&root, clip) {
                            state.fail(format!("Sauvegarde impossible : {e:#}"));
                        }
                    }
                }
                Command::Retry(id) => {
                    let mut state = snapshot.lock().unwrap();
                    if processing.as_ref().is_none_or(|p| p.id != id)
                        && let Some(clip) = state.clips.iter_mut().find(|c| c.id == id)
                    {
                        clip.phase = Phase::Queued;
                        clip.error = None;
                        let saved = storage::save_clip(&root, clip);
                        state.error = None;
                        if let Err(e) = saved {
                            state.fail(format!("Sauvegarde impossible : {e:#}"));
                        }
                    }
                }
                Command::Shutdown => {
                    shutting_down = true;
                    if let Some((session, _)) = &capture {
                        session.stop();
                    }
                    if let Some(job) = &processing {
                        job.cancel.store(true, Ordering::SeqCst);
                    }
                    if let Some(cancel) = &install {
                        cancel.store(true, Ordering::SeqCst);
                    }
                }
                Command::Toggle | Command::Realtime => {}
            }
        }
        while let Ok(event) = capture_rx.try_recv() {
            let mut state = snapshot.lock().unwrap();
            match event {
                capture::Event::Started(device) => {
                    state.recording = true;
                    state.starting = false;
                    state.device = device;
                    state.message = if state.realtime {
                        "Temps réel · écoute système · segments aux pauses ou toutes les 12 s · arrêt automatique après 4 h."
                    } else { "Enregistrement système en cours · maximum 90 secondes." }.into();
                }
                capture::Event::Analysis(frame) => state.spectrum = frame,
                capture::Event::Opened(path) => {
                    if let Some((session, clip)) = &mut capture {
                        *clip = Clip::new(&root, &settings);
                        clip.id = path.file_stem().unwrap().to_string_lossy().into_owned();
                        clip.audio = path;
                        if let Err(error) = storage::save_clip(&root, clip) {
                            session.stop();
                            state.fail(format!(
                                "Segment conservé sur disque, sauvegarde impossible : {error:#}"
                            ));
                        }
                    }
                }
                capture::Event::Segment(path, result) => {
                    if let Some((session, current)) = &capture {
                        let mut clip = current.clone();
                        clip.audio = path;
                        complete_capture(&root, &mut clip, Ok(result), &mut state);
                        state.clips.push(clip);
                        if state
                            .clips
                            .iter()
                            .filter(|c| c.phase == Phase::Queued && c.transcript.is_empty())
                            .count()
                            >= crate::realtime::MAX_PENDING
                        {
                            session.stop();
                            state.fail("Temps réel arrêté : file locale pleine. Segments conservés, reprendre après traitement.".into());
                        }
                    }
                }
                capture::Event::Finished(result) => {
                    state.spectrum = Default::default();
                    state.recording = false;
                    state.starting = false;
                    state.realtime = false;
                    if let Some((_, mut clip)) = capture.take() {
                        complete_capture(&root, &mut clip, result, &mut state);
                        state.clips.push(clip);
                    }
                }
            }
        }
        while let Ok(mut clip) = done_rx.try_recv() {
            if clip.phase == Phase::Failed
                && snapshot.lock().unwrap().realtime
                && let Some((session, _)) = &capture
            {
                // A bad package/device or rejected audio must not repeatedly
                // reload the GPU model while continuing to accumulate sound.
                session.stop();
            }
            if clip.phase == Phase::Cancelled && settings.paused && !shutting_down {
                clip.phase = Phase::Queued;
                clip.error = None;
                if let Err(e) = storage::save_clip(&root, &clip) {
                    clip.phase = Phase::Failed;
                    clip.error = Some(format!("Sauvegarde impossible : {e:#}"));
                }
            }
            processing = None;
            let mut state = snapshot.lock().unwrap();
            state.busy = None;
            state.error = if clip.phase == Phase::Failed {
                clip.error.clone()
            } else {
                None
            };
            state.message = clip.error.clone().unwrap_or_else(|| match clip.phase {
                Phase::Duplicate => "Réplique déjà présente : aucun doublon ajouté.".into(),
                Phase::Ready => "Réplique ajoutée au carnet.".into(),
                Phase::Queued if !clip.transcript.is_empty() => {
                    "Segment transcrit localement · traduction en attente.".into()
                }
                _ => "Traitement terminé.".into(),
            });
            if let Some(existing) = state.clips.iter_mut().find(|c| c.id == clip.id) {
                *existing = clip;
            }
        }
        while let Ok(result) = installed_rx.try_recv() {
            let cancelled = install
                .take()
                .is_some_and(|cancel| cancel.load(Ordering::SeqCst));
            let mut state = snapshot.lock().unwrap();
            state.whisper = match result {
                Err(error) if !cancelled => WhisperState::Missing {
                    problem: Some(format!("{error:#}")),
                },
                _ => inference::state_at_rest(&root, &settings),
            };
        }
        if shutting_down && capture.is_none() && processing.is_none() && install.is_none() {
            break;
        }
        let live = snapshot.lock().unwrap().realtime;
        if !shutting_down && (capture.is_none() || live) && processing.is_none() && !settings.paused
        {
            let mut state = snapshot.lock().unwrap();
            // While listening, local recognition has priority. Remote enrichment
            // cannot hold up subsequent segments and starts after listening stops.
            if let Some(clip) = state
                .clips
                .iter_mut()
                .find(|c| c.phase == Phase::Queued && (!live || c.transcript.is_empty()))
            {
                clip.phase = if clip.transcript.is_empty() {
                    Phase::Transcribing
                } else {
                    Phase::Enriching
                };
                if let Err(e) = storage::save_clip(&root, clip) {
                    clip.phase = Phase::Failed;
                    clip.error = Some(format!("Sauvegarde impossible : {e:#}"));
                    state.fail(format!("Sauvegarde impossible : {e:#}"));
                    continue;
                }
                let clip = clip.clone();
                let config = settings.clone();
                let root = root.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                processing = Some(Processing {
                    id: clip.id.clone(),
                    cancel: cancel.clone(),
                });
                state.busy = Some(clip.id.clone());
                let done = done_tx.clone();
                let progress = snapshot.clone();
                let recognizer = recognizer.clone();
                std::thread::spawn(move || {
                    let mut clip = clip;
                    let result = process(
                        &root,
                        &config,
                        &mut clip,
                        &cancel,
                        &progress,
                        &recognizer,
                        live,
                    );
                    if let Err(error) = result {
                        clip.phase = if cancel.load(Ordering::SeqCst) {
                            Phase::Cancelled
                        } else {
                            Phase::Failed
                        };
                        clip.error = Some(format!("{error:#}"));
                    }
                    if let Err(e) = storage::save_clip(&root, &clip) {
                        clip.phase = Phase::Failed;
                        clip.error = Some(format!("Échec de sauvegarde : {e:#}"));
                    }
                    let _ = done.send(clip);
                });
            }
        }
        if capture.is_none() && processing.is_none() {
            // Release VRAM while idle, paused or waiting for a manual retry.
            if recognizer.lock().unwrap().take().is_some() {
                snapshot.lock().unwrap().whisper = inference::state_at_rest(&root, &settings);
            }
        }
    }
}
fn complete_capture(
    root: &std::path::Path,
    clip: &mut Clip,
    result: Result<capture::CaptureResult, String>,
    state: &mut Snapshot,
) {
    match result {
        Ok(result) if result.samples > 4000 && result.peak > 0.0001 => {
            state.message = "Segment conservé · transcription locale en attente.".into();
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
impl Snapshot {
    fn fail(&mut self, message: String) {
        self.message = message.clone();
        self.error = Some(message);
    }
}
fn process(
    root: &std::path::Path,
    settings: &Settings,
    clip: &mut Clip,
    cancel: &AtomicBool,
    snapshot: &Mutex<Snapshot>,
    recognizer: &Mutex<Option<inference::Worker>>,
    local_only: bool,
) -> Result<()> {
    if clip.transcript.is_empty() {
        let report = |state| snapshot.lock().unwrap().whisper = state;
        clip.transcript = inference::transcribe(
            &mut recognizer.lock().unwrap(),
            root,
            clip,
            settings,
            cancel,
            &report,
        )
        .inspect_err(|_| report(inference::state_at_rest(root, settings)))?;
    }
    if !local_only {
        // No inference allocation survives a remote enrichment request.
        if recognizer.lock().unwrap().take().is_some() {
            snapshot.lock().unwrap().whisper = inference::state_at_rest(root, settings);
        }
    }
    if clip.entry.is_none() {
        crate::script::prepare_transcript(clip)?;
        clip.phase = if local_only {
            Phase::Queued
        } else {
            Phase::Enriching
        };
        storage::save_clip(root, clip)?;
        if let Some(row) = snapshot
            .lock()
            .unwrap()
            .clips
            .iter_mut()
            .find(|c| c.id == clip.id)
        {
            *row = clip.clone();
        }
    }
    if cancel.load(Ordering::SeqCst) {
        anyhow::bail!("Traitement annulé");
    }
    if local_only {
        clip.phase = Phase::Queued;
        return Ok(());
    }
    if clip.entry.is_none() {
        let mut entry = plan::enrich(
            &clip.transcript,
            &clip.language,
            clip.chinese_script,
            &settings.inference_model,
            cancel,
        )?;
        entry.uncertainty.insert(0,"Transcription locale automatique à confirmer à l’écoute. Le moteur ne fournit pas de score de confiance.".into());
        clip.entry = Some(entry);
        storage::save_clip(root, clip).context("Sauvegarde de l’enrichissement")?;
    }
    if cancel.load(Ordering::SeqCst) {
        anyhow::bail!("Traitement annulé");
    }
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
    fn finalized_local_segments_keep_raw_script_and_never_call_enrichment() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Settings::new(root.path());
        config.paused = true;
        let service = Service::start(root.path().into(), config.clone()).unwrap();
        assert!(!service.snapshot.lock().unwrap().realtime);
        assert!(!service.snapshot.lock().unwrap().recording);
        let mut clip = Clip::new(root.path(), &config);
        clip.transcript = "頭髮發展，乾杯！".into();
        let cancelled = AtomicBool::new(false);
        process(
            root.path(),
            &config,
            &mut clip,
            &cancelled,
            &service.snapshot,
            &Mutex::new(None),
            true,
        )
        .unwrap();
        assert_eq!(clip.transcript, "头发发展，干杯！");
        assert_eq!(clip.raw_transcript.as_deref(), Some("頭髮發展，乾杯！"));
        assert_eq!(clip.phase, Phase::Queued);
        assert!(clip.entry.is_none());
        let saved = storage::load_clip(root.path(), &clip.id).unwrap();
        assert_eq!(saved.raw_transcript, clip.raw_transcript);
        assert!(saved.entry.is_none());
        let original = saved.transcript.clone();
        // Repeated delivery/correction uses the same durable capture identity.
        storage::save_clip(root.path(), &saved).unwrap();
        assert_eq!(storage::recover(root.path()).unwrap().len(), 1);
        config.chinese_script = crate::script::ChineseScript::Traditional;
        let mut traditional = Clip::new(root.path(), &config);
        traditional.transcript = original;
        process(
            root.path(),
            &config,
            &mut traditional,
            &cancelled,
            &service.snapshot,
            &Mutex::new(None),
            true,
        )
        .unwrap();
        assert_eq!(traditional.transcript, "頭髮發展，乾杯！");
        assert!(traditional.entry.is_none());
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
        let service = Service::start(root.path().into(), config.clone()).unwrap();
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
