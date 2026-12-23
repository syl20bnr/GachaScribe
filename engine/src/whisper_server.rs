//! The Whisper the engine serves: held or installed, loaded on the device,
//! then transcribing every recording GachaScribe asks of it, in turn.
use crate::console_account::ConsoleAccount;
use crate::package_store::{HeldPackage, PackageStore};
use crate::protocol::{EngineAsked, EngineSaid};
use metabolic_contract::{ComputeGroupList, ComputesPrecision, ModelPrecision, SpeechInstance};
use metabolic_inference::{
    ComputeDevice, FamilySettings, LoadOutput, LoadProgress, ModelHandle, Output, PrefixScope,
    RequestOutput, Runtime, SampleRate, ServeSettings, SettingsReferences, TranscriptionRequest,
};
use metabolic_platform::{ComputePlatformSelection, SingleDevice};
use metabolic_ui_core::{Heard, LiveDictation};
use std::io::{BufRead as _, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

/// The rate a growing recording is handed over at.
const LIVE_RATE_HZ: u32 = 16_000;

/// The clip a fresh Whisper transcribes before it serves: three seconds,
/// long enough that each of its kernels runs at the sizes a clip's take.
const TUNING_CLIP_SAMPLES: usize = 3 * LIVE_RATE_HZ as usize;

/// How loud the tuning clip's noise is: well under speech.
const TUNING_NOISE_AMPLITUDE: f32 = 1e-3;

/// What GachaScribe names of the Whisper to serve.
#[derive(Clone, Debug)]
pub struct WhisperWish {
    /// The engine's folder, where its Console sign-in is kept.
    pub home: PathBuf,
    pub model: String,
    pub device: Option<String>,
    pub language: Option<String>,
}

/// Brings Whisper up and serves GachaScribe's recordings with it.
pub struct WhisperServer {
    store: PackageStore,
    tell: Box<dyn FnMut(EngineSaid)>,
}

/// A recording heard as it is spoken: cut at the speaker's pauses, its open
/// segment transcribed again as it grows.
struct Listening {
    id: u64,
    dictation: LiveDictation,
}

/// What `input` asks, a line at a time, read on a thread of its own so that a
/// download or a sign-in under way notices when GachaScribe leaves. A line
/// that asks nothing known is passed over.
pub fn asked_on(input: impl Read + Send + 'static) -> Receiver<EngineAsked> {
    let (asked, receiver) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { return };
            if let Ok(ask) = serde_json::from_str(&line)
                && asked.send(ask).is_err()
            {
                return;
            }
        }
    });
    receiver
}

impl WhisperServer {
    pub fn new(store: PackageStore, tell: impl FnMut(EngineSaid) + 'static) -> Self {
        Self {
            store,
            tell: Box::new(tell),
        }
    }

    /// Loads the Whisper `wish` names, then transcribes each recording
    /// `asked` brings until it closes.
    ///
    /// # Errors
    ///
    /// Why no Whisper could be brought up.
    pub fn serve(mut self, wish: WhisperWish, asked: Receiver<EngineAsked>) -> Result<(), String> {
        let package = match self.store.held(&wish.model) {
            Some(package) => package,
            None => match self.install(&wish, &asked) {
                Some(package) => package,
                // GachaScribe left before the install was done.
                None => return Ok(()),
            },
        };
        let device = ComputePlatformSelection::resolve(wish.device.as_deref())
            .map_err(|error| format!("Aucun processeur graphique pour Whisper : {error}"))?;
        let mut whisper = self.bring_up(&wish, &device, &package)?;
        let mut listening: Option<Listening> = None;
        for ask in asked {
            match ask {
                EngineAsked::Install => {}
                EngineAsked::Transcribe { id, audio } => {
                    let said = match transcribe_file(&mut whisper, &audio) {
                        Ok(text) => EngineSaid::Heard { id, text },
                        Err(reason) => EngineSaid::Refused { id, reason },
                    };
                    (self.tell)(said);
                }
                EngineAsked::Hear { id, samples, whole } => {
                    // A new recording leaves the one before it unheard.
                    let live = listening
                        .take()
                        .filter(|live| live.id == id)
                        .unwrap_or_else(|| Listening {
                            id,
                            dictation: LiveDictation::default(),
                        });
                    match hear(&mut whisper, live, &samples, whole, &mut self.tell) {
                        Ok(live) => listening = live,
                        Err(reason) => (self.tell)(EngineSaid::Refused { id, reason }),
                    }
                }
            }
        }
        Ok(())
    }

    /// Says the Whisper is missing and waits to be asked for its install,
    /// signs in to the Console when nobody is, then pulls it; says again it
    /// is missing, and why, each time that fails. None once `asked` closes.
    fn install(
        &mut self,
        wish: &WhisperWish,
        asked: &Receiver<EngineAsked>,
    ) -> Option<HeldPackage> {
        let mut problem = None;
        loop {
            (self.tell)(EngineSaid::Missing {
                model: wish.model.clone(),
                problem: problem.take(),
            });
            self.install_asked(asked)?;
            match self.sign_in_and_pull(wish, asked) {
                Ok(package) => return Some(package),
                Err(reason) => problem = Some(reason),
            }
        }
    }

    /// Waits to be asked for the install, refusing the recordings that come
    /// meanwhile; none once `asked` closes first.
    fn install_asked(&mut self, asked: &Receiver<EngineAsked>) -> Option<()> {
        loop {
            match asked.recv().ok()? {
                EngineAsked::Install => return Some(()),
                EngineAsked::Hear { whole: false, .. } => {}
                EngineAsked::Hear { id, .. } | EngineAsked::Transcribe { id, .. } => {
                    (self.tell)(EngineSaid::Refused {
                        id,
                        reason: "Whisper n’est pas encore installé.".into(),
                    });
                }
            }
        }
    }

    fn sign_in_and_pull(
        &mut self,
        wish: &WhisperWish,
        asked: &Receiver<EngineAsked>,
    ) -> Result<HeldPackage, String> {
        let account = ConsoleAccount::kept_in(&wish.home);
        let tell = &mut self.tell;
        if !account.signed_in() {
            account.sign_in(
                |code, url| {
                    tell(EngineSaid::SigningIn {
                        code: code.to_string(),
                        url: url.to_string(),
                    });
                },
                |interval| still_wanted_after(asked, interval),
            )?;
        }
        let model = &wish.model;
        self.store
            .pull(model, account, &mut |done_bytes, total_bytes| {
                tell(EngineSaid::Pulling {
                    model: model.clone(),
                    done_bytes,
                    total_bytes,
                });
                !matches!(asked.try_recv(), Err(TryRecvError::Disconnected))
            })
    }

    /// Loads `package` on `device`, tunes it on a faint clip, and opens it.
    fn bring_up(
        &mut self,
        wish: &WhisperWish,
        device: &SingleDevice,
        package: &HeldPackage,
    ) -> Result<ModelHandle, String> {
        let model = &wish.model;
        let computing = ComputeDevice::new(device);
        // Computing in the precision its weights are stored in where the
        // device computes it, else in f32, as Metabolic's app sets it.
        let speech = SpeechInstance {
            language: wish.language.clone(),
            precision: ModelPrecision::stored(computing.loads_stored(package.precision())),
            ..SpeechInstance::new(package.model_id().as_str())
        };
        let groups = ComputeGroupList::default();
        let lookup = SettingsReferences::new(package, &[], &groups, &computing);
        let serve = ServeSettings::resolve_speech(&speech, &lookup)
            .map_err(|error| format!("{model} ne fonctionne pas sur {} : {error}", device.name))?;
        let precision = match &serve.family {
            FamilySettings::Speech(speech) => speech.precision.label().to_string(),
            _ => unreachable!("a speech instance resolves to speech settings"),
        };
        let loading = |stage: &str, done, total| EngineSaid::Loading {
            model: model.clone(),
            device: device.name.clone(),
            stage: stage.to_string(),
            done,
            total,
        };
        // The device measures itself before the load says anything.
        (self.tell)(loading("preparing", 0, 0));
        let mut loaded = None;
        for output in Runtime::of(device).load(serve) {
            match output {
                LoadOutput::Finished(model) => loaded = Some(model),
                LoadOutput::Progress(LoadProgress::Weights(read)) => {
                    (self.tell)(loading("weights", read.settled, read.requested));
                }
                LoadOutput::Progress(LoadProgress::Walking(walk)) => (self.tell)(loading(
                    &format!("{:?}", walk.stage).to_lowercase(),
                    walk.stage_progress.settled,
                    walk.stage_progress.requested,
                )),
                LoadOutput::Progress(LoadProgress::Walked(_)) => {}
            }
        }
        let loaded = loaded
            .ok_or("Le chargement s’est terminé sans modèle.")?
            .map_err(|error| format!("{model} ne se charge pas : {error:?}"))?;
        let mut handle = loaded
            .open(PrefixScope::Shared)
            .wait()
            .map_err(|refusal| format!("{model} n’obtient pas de mémoire : {refusal:?}"))?;
        (self.tell)(EngineSaid::Tuning {
            model: model.clone(),
            device: device.name.clone(),
        });
        transcribe(&mut handle, tuning_clip(), LIVE_RATE_HZ)
            .map_err(|reason| format!("{model} ne se prépare pas : {reason}"))?;
        (self.tell)(EngineSaid::Ready {
            model: model.clone(),
            device: device.name.clone(),
            precision,
        });
        Ok(handle)
    }
}

/// Waits `interval`; false as soon as GachaScribe has left.
fn still_wanted_after(asked: &Receiver<EngineAsked>, interval: Duration) -> bool {
    let until = std::time::Instant::now() + interval;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match asked.recv_timeout(left) {
            // Asked again while it is under way: nothing more to do.
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// A clip of faint noise, the same each time, from a fixed seed: what it says
/// matters not, only that every kernel runs.
fn tuning_clip() -> Vec<f32> {
    let mut state: u32 = 0x9E37_79B9;
    (0..TUNING_CLIP_SAMPLES)
        .map(|_| {
            // xorshift32: noise enough, and no dependency.
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * TUNING_NOISE_AMPLITUDE
        })
        .collect()
}

/// Transcribes what `live` calls for in the recording at `samples`, saying
/// the words so far after each pass, then all of them once it is `whole`;
/// gives `live` back, to hear more of it, until then.
fn hear(
    whisper: &mut ModelHandle,
    mut live: Listening,
    samples: &Path,
    whole: bool,
    tell: &mut dyn FnMut(EngineSaid),
) -> Result<Option<Listening>, String> {
    let samples = read_samples(samples)?;
    let heard = match whole {
        true => Heard::Whole(&samples),
        false => Heard::Growing(&samples),
    };
    let mut text = String::new();
    while let Some(pass) = live.dictation.step(heard) {
        let said = transcribe(whisper, pass, LIVE_RATE_HZ)?;
        live.dictation.landed(&said);
        if !whole {
            live.dictation.write_text(&mut text);
            tell(EngineSaid::Hearing {
                id: live.id,
                text: text.clone(),
            });
        }
    }
    if !whole {
        return Ok(Some(live));
    }
    live.dictation.write_text(&mut text);
    tell(EngineSaid::Heard { id: live.id, text });
    Ok(None)
}

/// The samples of the recording at `path`; those of a sample cut short by a
/// write under way are left for the next read.
fn read_samples(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let (samples, _) = bytes.as_chunks::<4>();
    Ok(samples
        .iter()
        .map(|&sample| f32::from_le_bytes(sample))
        .collect())
}

/// What the finished WAV at `audio` says.
fn transcribe_file(whisper: &mut ModelHandle, audio: &Path) -> Result<String, String> {
    let (samples, rate) = read_wav(audio)?;
    transcribe(whisper, samples, rate)
}

/// The samples and the rate of the mono `f32` WAV at `audio`.
fn read_wav(audio: &Path) -> Result<(Vec<f32>, u32), String> {
    let reader = hound::WavReader::open(audio)
        .map_err(|error| format!("Lecture de {} impossible : {error}", audio.display()))?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_format != hound::SampleFormat::Float {
        return Err("Audio attendu : WAV mono f32.".into());
    }
    let samples = reader
        .into_samples::<f32>()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok((samples, spec.sample_rate))
}

/// What `samples`, taken `rate` times a second, say.
fn transcribe(whisper: &mut ModelHandle, samples: Vec<f32>, rate: u32) -> Result<String, String> {
    for output in whisper.submit(TranscriptionRequest::new(samples, SampleRate(rate))) {
        let RequestOutput::Finished(finished) = output else {
            continue;
        };
        return match finished.output {
            Output::Transcription(transcript) => Ok(transcript.text.trim().to_string()),
            _ => Err(format!("Transcription interrompue : {:?}", finished.reason)),
        };
    }
    Err("La transcription s’est terminée sans texte.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tuning_clip_is_three_faint_seconds() {
        let clip = tuning_clip();
        assert_eq!(clip.len(), 3 * LIVE_RATE_HZ as usize);
        assert!(
            clip.iter()
                .all(|sample| sample.abs() <= TUNING_NOISE_AMPLITUDE)
        );
        assert!(clip.iter().any(|sample| *sample != 0.0));
    }

    #[test]
    fn lines_that_ask_nothing_known_are_passed_over_and_the_end_closes() {
        let asked = asked_on(std::io::Cursor::new(
            "nonsense\n{\"asked\":\"dance\"}\n{\"asked\":\"install\"}\n",
        ));
        assert_eq!(asked.recv(), Ok(EngineAsked::Install));
        assert!(asked.recv().is_err());
        assert!(!still_wanted_after(&asked, Duration::from_secs(5)));
    }

    #[test]
    fn a_growing_recording_is_read_up_to_its_last_whole_sample() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("live.f32");
        let mut bytes: Vec<u8> = [0.5f32, -0.25]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        bytes.extend([1, 2]);
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read_samples(&path).unwrap(), [0.5, -0.25]);
    }

    #[test]
    fn a_missing_whisper_refuses_recordings_until_its_install_is_asked() {
        let folder = tempfile::tempdir().unwrap();
        let (say, said) = channel();
        let store = PackageStore::new(folder.path().join("models"), None);
        let server = WhisperServer::new(store, move |line| say.send(line).unwrap());
        let wish = WhisperWish {
            home: folder.path().to_path_buf(),
            model: "whisper-tiny-f16".into(),
            device: None,
            language: Some("zh".into()),
        };
        let asked = asked_on(std::io::Cursor::new(
            r#"{"asked":"transcribe","id":7,"audio":"clip.wav"}"#,
        ));
        server.serve(wish, asked).unwrap();
        let said: Vec<_> = said.iter().collect();
        assert!(matches!(
            &said[0],
            EngineSaid::Missing { problem: None, .. }
        ));
        assert!(matches!(&said[1], EngineSaid::Refused { id: 7, .. }));
        assert_eq!(said.len(), 2);
    }
}
