//! `--rehearse`: live subtitles over a WAV, at the pace it was recorded. It
//! opens no device, plays nothing, translates nothing and keeps nothing.
use super::*;

struct Rehearsal {
    real: Real,
    audio: PathBuf,
}
impl Works for Rehearsal {
    fn listen(
        &self,
        folder: PathBuf,
        events: mpsc::Sender<capture::Event>,
        _: f32,
    ) -> capture::Session {
        capture::Session::rehearse(self.audio.clone(), folder, events)
    }
    fn can_transcribe(&self, settings: &Settings) -> Result<()> {
        self.real.can_transcribe(settings)
    }
    fn warm(&self, settings: &Settings, cancel: &AtomicBool, report: Report) -> Result<()> {
        self.real.warm(settings, cancel, report)
    }
    fn transcribe(
        &self,
        clip: &Clip,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String> {
        self.real.transcribe(clip, settings, cancel, report)
    }
    fn transcribe_growing(
        &self,
        line: &capture::Growing,
        settings: &Settings,
        cancel: &AtomicBool,
        report: Report,
    ) -> Result<String> {
        self.real.transcribe_growing(line, settings, cancel, report)
    }
    fn rest(&self) -> bool {
        self.real.rest()
    }
    fn can_translate(&self, _: &Settings) -> Result<()> {
        anyhow::bail!("Une répétition ne traduit pas.")
    }
    fn translate(
        &self,
        _: &Clip,
        _: &Settings,
        _: &AtomicBool,
        _: &dyn Fn(Draft),
    ) -> Result<Entry> {
        anyhow::bail!("Une répétition ne traduit pas.")
    }
}
/// Prints what live subtitles make of `audio`, with the Whisper `root` holds.
///
/// # Errors
///
/// Why they could not run, or what ended them early.
pub fn rehearse(root: PathBuf, settings: &Settings, audio: PathBuf) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let mut apart = Settings::new(folder.path());
    apart.preset.clone_from(&settings.preset);
    apart.chinese_script = settings.chinese_script;
    let works = Rehearsal {
        real: Real {
            root,
            recognizer: Mutex::new(None),
        },
        audio,
    };
    let service = Service::start_with(folder.path().into(), apart, Arc::new(works))?;
    service.send(Command::Realtime);
    let began = Instant::now();
    let mut heard = false;
    let mut before = Snapshot::empty();
    loop {
        std::thread::sleep(Duration::from_millis(15));
        let state = service.snapshot.lock().unwrap().clone();
        let tell = |what: &str| println!("{:8.2} {what}", began.elapsed().as_secs_f32());
        if state.whisper != before.whisper {
            tell(&format!("WHISPER {:?}", state.whisper));
        }
        if state.recording && !before.recording {
            tell("LISTENING");
        }
        if state.live.hearing != before.live.hearing && !state.live.hearing.is_empty() {
            tell(&format!("… {}", state.live.hearing));
        }
        for clip in state.clips.iter().filter(|c| !c.transcript.is_empty()) {
            let known = before.clip(&clip.id);
            if known.is_none_or(|clip| clip.transcript.is_empty()) {
                tell(&format!("LINE {}", clip.transcript));
            }
        }
        let waits = |clip: &Clip| {
            clip.transcript.is_empty() && matches!(clip.phase, Phase::Queued | Phase::Transcribing)
        };
        heard |= state.recording;
        if (heard || state.error.is_some()) && !state.recording && !state.clips.iter().any(waits) {
            let kept = state.clips.len();
            tell(&format!(
                "END {} heard, {kept} kept",
                state.live.lines.len()
            ));
            return state.error.map_or(Ok(()), |e| Err(anyhow::Error::msg(e)));
        }
        before = state;
    }
}
