//! What the subtitle bar remembers, and what the application is doing in a
//! word.
use crate::{
    service::Snapshot,
    storage::{Clip, Phase},
    ui::Application,
};
use serde::{Deserialize, Serialize};

/// The bar's height, and the clear room beside it its tooltips open in.
pub const BAR_HEIGHT: f32 = 132.0;
pub const BAR_ROOM: f32 = 132.0;
const OPACITY: f32 = 0.82;

/// Earlier versions wrote more in `desktop.json`: it is passed over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopPreferences {
    /// Whether the application opens on the bar rather than its main window.
    pub mini: bool,
    pub bar_bottom: bool,
    pub bar_opacity: f32,
    pub topmost: bool,
}
impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            mini: false,
            bar_bottom: true,
            bar_opacity: OPACITY,
            topmost: true,
        }
    }
}
impl DesktopPreferences {
    pub fn sanitize(&mut self) {
        self.bar_opacity = if self.bar_opacity.is_finite() {
            self.bar_opacity.clamp(0.0, 1.0)
        } else {
            OPACITY
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Starting,
    Recording,
    Transcribing,
    Enriching,
    Queued,
    Paused,
    Error,
    Ready,
    Cancelled,
}
pub fn latest(state: &Snapshot) -> Option<&Clip> {
    state.clips.iter().max_by_key(|c| c.created)
}
pub fn status(state: &Snapshot) -> Status {
    if state.recording {
        return Status::Recording;
    }
    if state.starting {
        return Status::Starting;
    }
    if let Some(clip) = state
        .busy
        .as_ref()
        .and_then(|id| state.clips.iter().find(|c| c.id == *id))
    {
        return if clip.phase == Phase::Enriching {
            Status::Enriching
        } else {
            Status::Transcribing
        };
    }
    if state.error.is_some() || latest(state).is_some_and(|c| c.phase == Phase::Failed) {
        return Status::Error;
    }
    if state.paused {
        return Status::Paused;
    }
    if state.clips.iter().any(|c| c.phase == Phase::Queued) {
        return Status::Queued;
    }
    match latest(state).map(|c| &c.phase) {
        Some(Phase::Ready | Phase::Duplicate) => Status::Ready,
        Some(Phase::Cancelled) => Status::Cancelled,
        _ => Status::Idle,
    }
}
impl Status {
    pub(crate) fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Recording | Self::Starting => (250, 133, 146),
            Self::Error => (247, 181, 116),
            Self::Transcribing | Self::Enriching | Self::Queued => (194, 171, 239),
            Self::Idle | Self::Ready => (148, 219, 189),
            _ => (174, 184, 205),
        }
    }
}
/// Isolated renderer fixtures, enabled only by the --preview CLI path.
/// These are deliberately not inference results or persisted user captures.
pub fn preview_fixture(app: &mut Application, kind: &str) {
    let mut state = app.service.snapshot.lock().unwrap();
    state.paused = false;
    if kind == "recording" {
        state.recording = true;
        return;
    }
    // Live subtitles: before a line, over one that is read, and without an
    // account to translate it.
    let live = kind.starts_with("realtime");
    if live {
        state.recording = true;
        state.realtime = true;
        state.message = "Fixture · sous-titres en direct, aucun audio capturé.".into();
    }
    if kind == "realtime" {
        return;
    }
    if kind == "realtime-loading" {
        state.whisper = preview_whisper("loading");
        return;
    }
    if kind == "idle" {
        return;
    }
    let mut clip = Clip::new(&app.root, &app.config);
    clip.transcript = "你好，我们又见面了。".into();
    crate::script::prepare_transcript(&mut clip)
        .expect("embedded converter for isolated render fixture");
    clip.phase = match kind {
        "transcribing" => Phase::Transcribing,
        "enriching" => Phase::Enriching,
        "error" => Phase::Failed,
        _ => Phase::Ready,
    };
    if kind == "transcribing" {
        clip.transcript.clear();
    }
    if matches!(kind, "transcribing" | "enriching") {
        state.busy = Some(clip.id.clone());
    }
    if kind == "error" {
        clip.error = Some("Connexion ChatGPT requise.".into());
    }
    if matches!(
        kind,
        "realtime-line" | "ready" | "long" | "aligned-long" | "historical" | "missing-meaning"
    ) {
        clip.entry = Some(crate::storage::Entry {
            chinese: clip.transcript.clone(),
            pinyin: "Nǐ hǎo, wǒmen yòu jiànmiàn le.".into(),
            translation: "Bonjour, nous nous retrouvons.".into(),
            vocabulary: vec![],
            segments: [
                ("你好", "Nǐ hǎo"),
                ("，", ""),
                ("我们", "wǒmen"),
                ("又", "yòu"),
                ("见面", "jiànmiàn"),
                ("了", "le"),
                ("。", ""),
            ]
            .into_iter()
            .map(|(chinese, pinyin)| crate::storage::AlignedWord {
                chinese: clip
                    .chinese_script
                    .convert(chinese)
                    .expect("fixture word conversion"),
                pinyin: pinyin.into(),
                translation: match chinese {
                    "你好" => "bonjour",
                    "我们" => "nous",
                    "又" => "de nouveau",
                    "见面" => "se revoir",
                    "了" => "particule aspectuelle",
                    _ => "",
                }
                .into(),
            })
            .collect(),
            uncertainty: vec!["Démonstration de rendu uniquement".into()],
        });
        if matches!(kind, "historical" | "missing-meaning")
            && let Some(entry) = &mut clip.entry
        {
            for word in &mut entry.segments {
                word.translation.clear();
            }
            if kind == "historical" {
                entry.vocabulary.push(crate::storage::Word {
                    chinese: "你好".into(),
                    pinyin: "Nǐ hǎo".into(),
                    translation: "bonjour".into(),
                });
            }
        }
        if kind == "aligned-long"
            && let Some(entry) = &mut clip.entry
        {
            entry.chinese = entry.chinese.repeat(20);
            entry.pinyin = entry.pinyin.repeat(20);
            entry.translation = entry.translation.repeat(20);
            entry.segments = (0..20)
                .flat_map(|_| entry.segments.iter().cloned())
                .collect();
        }
        if kind == "long"
            && let Some(entry) = &mut clip.entry
        {
            entry.chinese = entry.chinese.repeat(100);
            entry.pinyin = entry.pinyin.repeat(100);
            entry.translation = entry.translation.repeat(100);
        }
    }
    if live {
        state.live.lines.push(clip.id.clone());
        state.live.hearing = "站得高，声音就".into();
        if kind == "realtime-draft" {
            clip.phase = Phase::Enriching;
            state.drafts = vec![(
                clip.id.clone(),
                crate::plan::Draft {
                    pinyin: "Nǐ hǎo, wǒmen yòu jiànmiàn le.".into(),
                    translation: "Bonjour, nous nous".into(),
                },
            )];
        }
        if kind == "realtime-signed-out" {
            clip.phase = Phase::Queued;
            state.waiting = Some("Connecter ChatGPT dans les réglages pour traduire.".into());
        }
    }
    state.clips_mut().push(clip);
}

/// Whisper as a preview shows it, by name.
pub fn preview_whisper(kind: &str) -> crate::inference::WhisperState {
    use crate::inference::WhisperState;
    match kind {
        "sign-in" => WhisperState::SigningIn {
            code: "ABCD-EFGH".into(),
            url: "https://example.com".into(),
        },
        "download" => WhisperState::Pulling {
            done: 640_000_000,
            total: 1_620_000_000,
        },
        "loading" => WhisperState::Loading { share: Some(0.4) },
        "ready" => WhisperState::Asleep,
        _ => WhisperState::Missing { problem: None },
    }
}
/// Silent render QA from an existing mono float WAV, never live device capture.
pub fn preview_audio(app: &mut Application, path: &std::path::Path) -> anyhow::Result<()> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    anyhow::ensure!(
        spec.channels == 1 && spec.sample_format == hound::SampleFormat::Float,
        "Le spectre de prévisualisation attend un WAV mono float."
    );
    let mut analyzer = ueye::audio::SpectrumAnalyzer::new(spec.sample_rate, 1024, 24)?;
    let mut strongest = ueye::audio::AudioFrame::default();
    let mut energy = 0.0;
    let samples = reader
        .samples::<f32>()
        .take(spec.sample_rate as usize * 90)
        .collect::<Result<Vec<_>, _>>()?;
    for chunk in samples.chunks(1024) {
        analyzer.push_pcm(chunk);
        let frame = analyzer.frame();
        let power: f32 = frame.levels().iter().sum();
        if power > energy {
            energy = power;
            strongest = frame;
        }
    }
    app.service.snapshot.lock().unwrap().spectrum = strongest;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_audio_preview_uses_pcm_without_capture_or_playback() {
        let root = tempfile::tempdir().unwrap();
        let mut config = crate::storage::Settings::new(root.path());
        config.paused = true;
        let mut app = Application::new(root.path().into(), config).unwrap();
        let path = root.path().join("meter.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..4000 {
            writer
                .write_sample((std::f32::consts::TAU * 440.0 * i as f32 / 16000.0).sin() * 0.1)
                .unwrap();
        }
        writer.finalize().unwrap();
        preview_audio(&mut app, &path).unwrap();
        {
            let state = app.service.snapshot.lock().unwrap();
            assert_eq!(state.spectrum.levels().len(), 24);
            assert!(state.spectrum.levels().iter().any(|level| *level > 0.0));
            assert!(!state.recording && !state.starting && state.clips.is_empty());
        }
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..4000 {
            writer.write_sample(0.0f32).unwrap();
        }
        writer.finalize().unwrap();
        preview_audio(&mut app, &path).unwrap();
        assert!(
            app.service
                .snapshot
                .lock()
                .unwrap()
                .spectrum
                .levels()
                .iter()
                .all(|v| *v == 0.0)
        );
    }
    #[test]
    fn preferences_of_earlier_versions_load_and_an_opacity_stays_one() {
        let mut earlier: DesktopPreferences =
            serde_json::from_str(r#"{"mini":true,"show_text":false,"full_size":[980,720]}"#)
                .unwrap();
        assert!(earlier.mini && earlier.topmost && earlier.bar_bottom);
        for (written, kept) in [(f32::NAN, OPACITY), (7.0, 1.0), (-1.0, 0.0), (0.4, 0.4)] {
            earlier.bar_opacity = written;
            earlier.sanitize();
            assert_eq!(earlier.bar_opacity, kept);
        }
    }
    #[test]
    fn status_prioritizes_recording_and_retains_unenriched_text() {
        let root = tempfile::tempdir().unwrap();
        let config = crate::storage::Settings::new(root.path());
        let mut clip = Clip::new(root.path(), &config);
        clip.phase = Phase::Failed;
        clip.transcript = "你好".into();
        let mut state = Snapshot {
            clips: std::sync::Arc::new(vec![clip]),
            spectrum: Default::default(),
            recording: false,
            starting: false,
            realtime: false,
            live: Default::default(),
            drafts: vec![],
            waiting: None,
            device: String::new(),
            message: String::new(),
            error: None,
            busy: None,
            paused: false,
            whisper: Default::default(),
        };
        assert_eq!(status(&state), Status::Error);
        assert!(latest(&state).unwrap().entry.is_none());
        assert_eq!(latest(&state).unwrap().transcript, "你好");
        state.recording = true;
        assert_eq!(status(&state), Status::Recording);
        state.recording = false;
        state.starting = true;
        assert_eq!(status(&state), Status::Starting);
        state.starting = false;
        state.busy = Some(state.clips[0].id.clone());
        state.clips_mut()[0].phase = Phase::Transcribing;
        assert_eq!(status(&state), Status::Transcribing);
        state.clips_mut()[0].phase = Phase::Enriching;
        assert_eq!(status(&state), Status::Enriching);
        assert_eq!(
            crate::mini_view::bounded_text(&"中".repeat(3000))
                .chars()
                .count(),
            1501
        );
        state.busy = None;
        state.clips_mut().clear();
        assert_eq!(status(&state), Status::Idle);
        let mut clip = Clip::new(root.path(), &config);
        clip.phase = Phase::Queued;
        state.clips_mut().push(clip);
        assert_eq!(status(&state), Status::Queued);
        state.paused = true;
        assert_eq!(status(&state), Status::Paused);
        state.error = Some("Disk unavailable".into());
        assert_eq!(status(&state), Status::Error);
    }
}
