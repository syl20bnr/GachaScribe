use crate::inference::protocol::{DEFAULT_MODEL, WHISPERS};
use anyhow::{Context, Result};
pub use gachascribe_domain::{AlignedWord, Entry, Word};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Settings {
    pub hotkey: String,
    pub notebook: PathBuf,
    pub notebooks: Vec<PathBuf>,
    pub language: String,
    #[serde(default)]
    pub chinese_script: crate::script::ChineseScript,
    /// Where versions before the engine kept their package: carried along, unread.
    pub model_dir: PathBuf,
    /// The Whisper to transcribe with, as [`Self::whisper`] reads it.
    pub preset: String,
    pub inference_model: String,
    pub paused: bool,
    pub host_id: String,
    #[serde(default = "default_cue_volume")]
    pub cue_volume: f32,
}
fn default_cue_volume() -> f32 {
    0.4
}
impl Settings {
    pub fn new(root: &Path) -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        let notebook = root.join("notebooks/Vocabulaire NTE.html");
        Self {
            hotkey: "Ctrl+Shift+F9".into(),
            notebooks: vec![notebook.clone()],
            notebook,
            language: "fr".into(),
            chinese_script: Default::default(),
            preset: DEFAULT_MODEL.into(),
            model_dir: home.join(".cache/metabolic/models/whisper-large-v3-turbo"),
            inference_model: String::new(),
            paused: false,
            host_id: format!("urn:uuid:{}", uuid::Uuid::new_v4()),
            cue_volume: default_cue_volume(),
        }
    }
    /// The published Whisper the settings name. Older settings name a preset,
    /// `whisper-small`, whose package is `whisper-small-f16` now.
    pub fn whisper(&self) -> &'static str {
        let preset = self.preset.trim_end_matches("-f16");
        WHISPERS
            .into_iter()
            .find(|whisper| whisper.trim_end_matches("-f16") == preset)
            .unwrap_or(DEFAULT_MODEL)
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub enum Phase {
    Queued,
    Transcribing,
    Enriching,
    Ready,
    Duplicate,
    Failed,
    Cancelled,
}
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub struct Clip {
    pub id: String,
    pub audio: PathBuf,
    pub notebook: PathBuf,
    pub language: String,
    #[serde(default)]
    pub chinese_script: crate::script::ChineseScript,
    pub created: u64,
    pub phase: Phase,
    pub transcript: String,
    /// Exact recognition output before script conversion; None for legacy clips.
    #[serde(default)]
    pub raw_transcript: Option<String>,
    pub error: Option<String>,
    pub entry: Option<Entry>,
}
impl Clip {
    pub fn new(root: &Path, settings: &Settings) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        Self {
            audio: root.join("captures").join(format!("{id}.wav")),
            id,
            notebook: settings.notebook.clone(),
            language: settings.language.clone(),
            chinese_script: settings.chinese_script,
            created: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            phase: Phase::Queued,
            transcript: String::new(),
            raw_transcript: None,
            error: None,
            entry: None,
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Chemin sans répertoire")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn atomic_copy(source: &Path, destination: &Path) -> Result<()> {
    let parent = destination.parent().context("Chemin sans répertoire")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::copy(&mut fs::File::open(source)?, &mut temp)?;
    temp.as_file().sync_all()?;
    temp.persist(destination).map_err(|e| e.error)?;
    Ok(())
}
pub fn relative_to(path: &Path, root: &Path) -> Option<PathBuf> {
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.into());
    }
    let mut parts = path.components();
    for expected in root.components() {
        let actual = parts.next()?;
        if !actual
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.as_os_str().to_string_lossy())
        {
            return None;
        }
    }
    Some(parts.collect())
}
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    atomic_write(path, &serde_json::to_vec_pretty(value)?)
}
pub fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("Lecture de {}", path.display()))
}
#[cfg(test)]
pub fn clip_path(root: &Path, id: &str) -> PathBuf {
    root.join("captures").join(format!("{id}.json"))
}
#[cfg(test)]
pub fn load_clip(root: &Path, id: &str) -> Result<Clip> {
    crate::database::with(root, |s| {
        s.clips()?
            .into_iter()
            .find(|c| c.id == id)
            .context("Capture absente")
    })
}
pub fn save_clip(root: &Path, clip: &Clip) -> Result<()> {
    crate::database::initialize(root, None)?;
    crate::database::with(root, |s| s.transaction(|| s.save_clip(clip)))
}
/// Forgets a line of a continuous listening in which nobody spoke: its row,
/// then its sound. One that has words is a capture, and is refused.
pub fn discard_silent(root: &Path, clip: &Clip) -> Result<()> {
    anyhow::ensure!(
        clip.transcript.is_empty() && clip.raw_transcript.is_none() && clip.entry.is_none(),
        "Une capture qui a du texte est conservée"
    );
    crate::database::with(root, |s| {
        s.execute(
            "DELETE FROM captures WHERE id=?1 AND transcript='' AND raw_transcript IS NULL",
            [clip.id.as_str()],
        )
    })?;
    Ok(fs::remove_file(&clip.audio)?)
}
pub fn recover(root: &Path) -> Result<Vec<Clip>> {
    crate::database::initialize(root, None)?;
    crate::database::with(root, |s| {
        s.transaction(|| {
            let mut clips = s.clips()?;
            for clip in &mut clips {
                if matches!(clip.phase, Phase::Transcribing | Phase::Enriching) {
                    clip.phase = Phase::Failed;
                    clip.error =
                        Some("Traitement interrompu : audio et texte conservés. Réessayer.".into());
                    s.save_clip(clip)?;
                }
            }
            Ok(clips)
        })
    })
}
pub fn settings(root: &Path) -> Result<Settings> {
    crate::database::initialize(root, None)?;
    crate::database::with(root, |s| s.settings())
}
pub fn save_settings(root: &Path, value: &Settings) -> Result<()> {
    crate::database::with(root, |s| s.transaction(|| s.save_settings(value)))
}
pub fn desktop(root: &Path) -> Result<crate::mini::DesktopPreferences> {
    crate::database::with(root, |s| s.desktop())
}
pub fn save_desktop(root: &Path, value: &crate::mini::DesktopPreferences) -> Result<()> {
    crate::database::with(root, |s| s.save_desktop(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_line_without_words_is_forgotten() {
        let temp = tempfile::tempdir().unwrap();
        let settings = Settings::new(temp.path());
        let mut clip = Clip::new(temp.path(), &settings);
        save_clip(temp.path(), &clip).unwrap();
        fs::create_dir_all(clip.audio.parent().unwrap()).unwrap();
        fs::write(&clip.audio, b"sound").unwrap();
        clip.transcript = "你好".into();
        assert!(discard_silent(temp.path(), &clip).is_err());
        assert!(clip.audio.is_file());
        clip.transcript.clear();
        discard_silent(temp.path(), &clip).unwrap();
        assert!(!clip.audio.exists());
        assert!(recover(temp.path()).unwrap().is_empty());
    }
    #[test]
    fn settings_of_every_version_name_a_published_whisper() {
        let mut settings = Settings::new(Path::new("root"));
        for (preset, whisper) in [
            ("whisper-large-v3-turbo", "whisper-large-v3-turbo-f16"),
            ("whisper-small", "whisper-small-f16"),
            ("whisper-tiny-f16", "whisper-tiny-f16"),
            ("something-else", DEFAULT_MODEL),
        ] {
            settings.preset = preset.into();
            assert_eq!(settings.whisper(), whisper);
        }
    }
    #[test]
    fn legacy_settings_and_captures_default_to_simplified() {
        let root = tempfile::tempdir().unwrap();
        let settings = Settings::new(root.path());
        let mut json = serde_json::to_value(&settings).unwrap();
        json.as_object_mut().unwrap().remove("chinese_script");
        let old: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(old.chinese_script, crate::script::ChineseScript::Simplified);
        let mut json = serde_json::to_value(Clip::new(root.path(), &old)).unwrap();
        json.as_object_mut().unwrap().remove("chinese_script");
        json.as_object_mut().unwrap().remove("raw_transcript");
        let old: Clip = serde_json::from_value(json).unwrap();
        assert_eq!(old.chinese_script, crate::script::ChineseScript::Simplified);
        assert!(old.raw_transcript.is_none());
    }
    #[test]
    fn interrupted_clips_keep_audio_text_destination_and_language() {
        let temp = tempfile::tempdir().unwrap();
        let settings = Settings::new(temp.path());
        let mut clip = Clip::new(temp.path(), &settings);
        clip.transcript = "你好".into();
        clip.phase = Phase::Enriching;
        save_clip(temp.path(), &clip).unwrap();
        // The worker's raw transcript is a JSON string, not capture metadata.
        save(&clip.audio.with_extension("transcript.json"), &"你好").unwrap();
        let restored = recover(temp.path()).unwrap().remove(0);
        assert_eq!(restored.phase, Phase::Failed);
        assert_eq!(restored.transcript, "你好");
        assert_eq!(restored.notebook, settings.notebook);
        assert_eq!(restored.language, "fr");
    }
}
