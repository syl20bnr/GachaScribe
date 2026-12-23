//! Whisper, transcribing in GachaScribe's own engine process.
//!
//! `gachascribe-engine` stands beside the application and speaks one JSON
//! object a line ([`protocol`]). Ending it gives the GPU's memory back whole;
//! only the application's own child is ever ended.
use crate::{
    audio::NoSpeech,
    storage::{Clip, Settings},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use protocol::{EngineAsked, EngineSaid};
use std::{
    io::{BufRead as _, BufReader, Write as _},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

// The engine's side of the protocol says and hears more than this one does.
#[allow(dead_code)]
#[path = "../engine/src/protocol.rs"]
pub mod protocol;

const ENGINE: &str = if cfg!(windows) {
    "gachascribe-engine.exe"
} else {
    "gachascribe-engine"
};
/// What a package's folder holds once it was pulled whole: written last.
const PACKAGE_CARD: &str = "metabolic.json";
/// How long one recording may take, a first load and its kernels included.
const PATIENCE: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(40);

/// What Whisper is doing, as the interface shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum WhisperState {
    /// Installed and asleep: it loads when a recording needs it.
    #[default]
    Asleep,
    /// Not installed. `problem` says why the last install failed.
    Missing { problem: Option<String> },
    /// The install asked for has not said anything yet.
    Connecting,
    /// The Console wants the person to enter `code` at `url`.
    SigningIn { code: String, url: String },
    /// Downloading; no total while it is unknown.
    Pulling { done: u64, total: u64 },
    /// Loading on the device: the share done, once known.
    Loading { share: Option<f32> },
    /// Compiling its kernels, the first time on this device.
    Tuning,
    /// Loaded, on the device named.
    Ready { device: String },
}

impl WhisperState {
    /// What the engine's `said` means for the interface, if anything.
    fn of(said: &EngineSaid) -> Option<Self> {
        Some(match said {
            EngineSaid::Missing { problem, .. } => Self::Missing {
                problem: problem.clone(),
            },
            EngineSaid::SigningIn { code, url } => Self::SigningIn {
                code: code.clone(),
                url: url.clone(),
            },
            EngineSaid::Pulling {
                done_bytes,
                total_bytes,
                ..
            } => Self::Pulling {
                done: *done_bytes,
                total: *total_bytes,
            },
            EngineSaid::Loading { done, total, .. } => Self::Loading {
                share: (*total > 0).then(|| (*done as f32 / *total as f32).min(1.0)),
            },
            EngineSaid::Tuning { .. } => Self::Tuning,
            EngineSaid::Ready { device, .. } => Self::Ready {
                device: device.clone(),
            },
            _ => return None,
        })
    }
    /// Whether an install is under way.
    pub fn installing(&self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::SigningIn { .. } | Self::Pulling { .. }
        )
    }
}

/// Starts `command` without a console, and behind the game: it never takes the
/// processor from it.
#[cfg(windows)]
fn start_behind(command: &mut Command) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()
}
#[cfg(unix)]
fn start_behind(command: &mut Command) -> std::io::Result<Child> {
    let child = command.spawn()?;
    let engine = rustix::process::Pid::from_child(&child);
    // Refused, it runs as it is.
    let _ = rustix::process::setpriority_process(Some(engine), 10);
    Ok(child)
}
fn engine_home(root: &Path) -> PathBuf {
    root.join("engine")
}
fn engine_path() -> Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name(ENGINE);
    ensure!(
        path.is_file(),
        "Moteur de transcription absent : {}. Construire GachaScribe avec « xtask run ».",
        path.display()
    );
    Ok(path)
}
/// Whether a store the engine reads holds the Whisper of `settings`.
pub fn installed(root: &Path, settings: &Settings) -> bool {
    let metabolic = std::env::home_dir().map(|home| home.join(".cache/metabolic/models"));
    [Some(engine_home(root).join("models")), metabolic]
        .into_iter()
        .flatten()
        .any(|store| store.join(settings.whisper()).join(PACKAGE_CARD).is_file())
}
pub fn state_at_rest(root: &Path, settings: &Settings) -> WhisperState {
    if installed(root, settings) {
        WhisperState::Asleep
    } else {
        WhisperState::Missing { problem: None }
    }
}
/// # Errors
///
/// Why a recording could not be transcribed now.
pub fn available(root: &Path, settings: &Settings) -> Result<()> {
    ensure!(
        installed(root, settings),
        "Whisper n’est pas installé. Ouvrir les réglages pour l’installer."
    );
    engine_path().map(drop)
}

/// The engine's process, holding one Whisper on the GPU between recordings.
pub struct Worker {
    child: Child,
    input: Option<ChildStdin>,
    said: mpsc::Receiver<EngineSaid>,
    model: String,
    log: PathBuf,
    asked: u64,
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Closing its input is how it is asked to leave; a GPU call under way
        // would keep it, so it is not waited for.
        self.input.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn start(root: &Path, model: &str) -> Result<Self> {
        let home = engine_home(root);
        std::fs::create_dir_all(&home)?;
        let log = home.join("engine.log");
        let mut command = Command::new(engine_path()?);
        command
            .arg("--home")
            .arg(&home)
            .args(["--model", model, "--language", "zh"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&log)?);
        let mut child =
            start_behind(&mut command).context("Démarrage du moteur de transcription")?;
        let output = child.stdout.take().context("Canal du moteur fermé")?;
        let (tell, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { return };
                if let Ok(said) = serde_json::from_str(&line)
                    && tell.send(said).is_err()
                {
                    return;
                }
            }
        });
        Ok(Self {
            input: child.stdin.take(),
            child,
            said,
            model: model.into(),
            log,
            asked: 0,
        })
    }
    fn ask(&mut self, ask: &EngineAsked) -> Result<()> {
        let input = self.input.as_mut().context("Canal du moteur fermé")?;
        writeln!(input, "{}", serde_json::to_string(ask)?)?;
        Ok(input.flush()?)
    }
    /// What the engine says next, or none for now.
    fn hear(&mut self) -> Result<Option<EngineSaid>> {
        match self.said.recv_timeout(POLL) {
            Ok(EngineSaid::Failed { reason }) => {
                bail!("{reason} · journal : {}", self.log.display())
            }
            Ok(said) => Ok(Some(said)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = self.child.wait()?;
                bail!(
                    "Le moteur de transcription s’est arrêté ({status}). {} · journal : {}",
                    last_words(&self.log),
                    self.log.display()
                );
            }
        }
    }
}
/// The end of the engine's log, for a message.
fn last_words(log: &Path) -> String {
    let log = std::fs::read(log).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let skipped = log.chars().count().saturating_sub(600);
    log.chars().skip(skipped).collect::<String>().trim().into()
}

/// The words `clip` says, transcribed by the Whisper of `settings`, which
/// `pool` keeps loaded for the next one. `report` hears what Whisper does.
///
/// # Errors
///
/// Why there are no words; the recording is kept whatever happens.
pub fn transcribe(
    pool: &mut Option<Worker>,
    root: &Path,
    clip: &Clip,
    settings: &Settings,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
) -> Result<String> {
    let reader = hound::WavReader::open(&clip.audio)?;
    let rate = reader.spec().sample_rate;
    let samples = reader
        .into_samples::<f32>()
        .collect::<Result<Vec<_>, _>>()?;
    crate::audio::check_speech_input(&samples, rate)?;
    drop(samples);
    available(root, settings)?;
    let text = heard(pool, root, &clip.audio, settings, cancelled, report).inspect_err(|_| {
        // Whatever went wrong, the next recording starts from a fresh engine.
        *pool = None;
    })?;
    ensure!(
        crate::audio::is_speech(&text),
        NoSpeech("Aucune parole chinoise reconnue avec certitude. Écouter l’audio et réessayer.")
    );
    Ok(text)
}
/// The words of a line still being said, empty while none is recognized. Its
/// sound passes through the engine's folder and is never kept.
///
/// # Errors
///
/// Why the engine could not hear it.
pub fn transcribe_growing(
    pool: &mut Option<Worker>,
    root: &Path,
    line: &crate::capture::Growing,
    settings: &Settings,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
) -> Result<String> {
    if crate::audio::check_speech_input(&line.samples, line.rate).is_err() {
        return Ok(String::new());
    }
    let audio = engine_home(root).join("growing.wav");
    crate::capture::write_wav(&audio, &line.samples, line.rate)?;
    let text = heard(pool, root, &audio, settings, cancelled, report);
    let _ = std::fs::remove_file(&audio);
    let text = text.inspect_err(|_| *pool = None)?;
    Ok(if crate::audio::is_speech(&text) {
        text
    } else {
        String::new()
    })
}
/// Loads the Whisper of `settings`, so that the first line finds it ready.
///
/// # Errors
///
/// Why it does not load.
pub fn warm(
    pool: &mut Option<Worker>,
    root: &Path,
    settings: &Settings,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
) -> Result<()> {
    if pool.as_ref().is_some_and(|w| w.model == settings.whisper()) {
        return Ok(());
    }
    available(root, settings)?;
    *pool = None;
    let worker = awake(pool, root, settings, report)?;
    wait(worker, cancelled, report, |said| {
        matches!(said, EngineSaid::Ready { .. }).then_some(Ok(()))
    })
    .inspect_err(|_| *pool = None)
}
/// The engine holding the Whisper of `settings`, started if none does.
fn awake<'a>(
    pool: &'a mut Option<Worker>,
    root: &Path,
    settings: &Settings,
    report: &dyn Fn(WhisperState),
) -> Result<&'a mut Worker> {
    let model = settings.whisper();
    if pool.as_ref().is_some_and(|worker| worker.model != model) {
        *pool = None;
    }
    Ok(match pool {
        Some(worker) => worker,
        None => {
            report(WhisperState::Loading { share: None });
            pool.insert(Worker::start(root, model)?)
        }
    })
}
fn heard(
    pool: &mut Option<Worker>,
    root: &Path,
    audio: &Path,
    settings: &Settings,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
) -> Result<String> {
    let worker = awake(pool, root, settings, report)?;
    worker.asked += 1;
    let wanted = worker.asked;
    worker.ask(&EngineAsked::Transcribe {
        id: wanted,
        audio: audio.into(),
    })?;
    wait(worker, cancelled, report, |said| match said {
        EngineSaid::Heard { id, text } if *id == wanted => Some(Ok(text.clone())),
        EngineSaid::Refused { id, reason } if *id == wanted => Some(Err(anyhow!("{reason}"))),
        _ => None,
    })
}
/// Follows what `worker` says until `answer` finds what it waits for.
fn wait<T>(
    worker: &mut Worker,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
    answer: impl Fn(&EngineSaid) -> Option<Result<T>>,
) -> Result<T> {
    let started = Instant::now();
    loop {
        ensure!(
            !cancelled.load(Ordering::SeqCst),
            "Transcription annulée. Capture conservée."
        );
        ensure!(
            started.elapsed() < PATIENCE,
            "Délai de 10 minutes dépassé. Capture conservée."
        );
        let Some(said) = worker.hear()? else { continue };
        if matches!(said, EngineSaid::Missing { .. }) {
            bail!("Le modèle Whisper installé ne convient pas à ce moteur. Le réinstaller.");
        }
        if let Some(state) = WhisperState::of(&said) {
            report(state);
        }
        if let Some(answer) = answer(&said) {
            return answer;
        }
    }
}

/// Installs the Whisper of `settings`: the engine signs in to the Tracel
/// Console, which the person confirms on its page, then downloads it.
///
/// # Errors
///
/// Why it is not installed.
pub fn install(
    root: &Path,
    settings: &Settings,
    cancelled: &AtomicBool,
    report: &dyn Fn(WhisperState),
) -> Result<()> {
    let mut worker = Worker::start(root, settings.whisper())?;
    let mut asked = false;
    loop {
        ensure!(!cancelled.load(Ordering::SeqCst), "Installation annulée.");
        match worker.hear()? {
            Some(EngineSaid::Missing { problem: None, .. }) if !asked => {
                asked = true;
                worker.ask(&EngineAsked::Install)?;
            }
            Some(EngineSaid::Missing { problem, .. }) => {
                bail!(
                    "{}",
                    problem.unwrap_or_else(|| "Installation impossible.".into())
                )
            }
            // It is held and starts to load: a recording will load it.
            Some(
                EngineSaid::Loading { .. } | EngineSaid::Tuning { .. } | EngineSaid::Ready { .. },
            ) => return Ok(()),
            Some(said) => {
                if let Some(state) = WhisperState::of(&said) {
                    report(state);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_follows_what_the_engine_says() {
        let pulling = EngineSaid::Pulling {
            model: "whisper-tiny-f16".into(),
            done_bytes: 5,
            total_bytes: 20,
        };
        let state = WhisperState::of(&pulling).unwrap();
        assert_eq!(state, WhisperState::Pulling { done: 5, total: 20 });
        assert!(state.installing());
        let loading = |done, total| {
            WhisperState::of(&EngineSaid::Loading {
                model: String::new(),
                device: String::new(),
                stage: String::new(),
                done,
                total,
            })
        };
        assert_eq!(loading(0, 0), Some(WhisperState::Loading { share: None }));
        assert_eq!(
            loading(1, 4),
            Some(WhisperState::Loading { share: Some(0.25) })
        );
        let heard = EngineSaid::Heard {
            id: 1,
            text: String::new(),
        };
        assert_eq!(WhisperState::of(&heard), None);
    }

    #[test]
    fn a_package_counts_once_its_card_is_written() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(root.path());
        // One no store of this computer is expected to hold.
        settings.preset = "whisper-base-f16".into();
        let folder = engine_home(root.path()).join("models/whisper-base-f16");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("model.bpk"), b"partial").unwrap();
        let metabolic = std::env::home_dir()
            .unwrap()
            .join(".cache/metabolic/models/whisper-base-f16")
            .join(PACKAGE_CARD);
        assert_eq!(installed(root.path(), &settings), metabolic.is_file());
        std::fs::write(folder.join(PACKAGE_CARD), b"{}").unwrap();
        assert!(installed(root.path(), &settings));
        assert_eq!(state_at_rest(root.path(), &settings), WhisperState::Asleep);
    }
}
