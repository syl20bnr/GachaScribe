use crate::realtime::Segmenter;
use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const LONGEST_CLIP: Duration = Duration::from_secs(90);
/// Listening forgotten ends by itself.
const LONGEST_LISTENING: Duration = Duration::from_secs(4 * 60 * 60);
/// How long listening waits for an output to replace the one lost.
const WITHOUT_OUTPUT: Duration = Duration::from_secs(30);
/// Buffers a busy disk may leave waiting before a line has a gap: seconds.
const LISTENING_DEPTH: usize = 512;
/// How often the line being said is transcribed again.
const GROWTH: Duration = Duration::from_millis(800);

#[derive(Debug)]
pub enum Event {
    Started(String),
    Analysis(ueye::audio::AudioFrame),
    /// The line being heard, so far.
    Growing(Growing),
    /// A line of a continuous listening, written whole.
    Line(PathBuf),
    Finished(Result<CaptureResult, String>),
    /// A continuous listening is over.
    Ended(Result<(), String>),
}
/// The samples of a line that is still being said.
#[derive(Clone, Debug)]
pub struct Growing {
    /// How many lines came before it.
    pub line: usize,
    pub rate: u32,
    pub samples: Vec<f32>,
}
#[derive(Debug)]
pub struct CaptureResult {
    pub samples: u64,
    pub peak: f32,
}
pub struct Session {
    pub stop: Arc<AtomicBool>,
}
impl Session {
    /// Records one clip at `path`, for 90 seconds at most.
    pub fn start(path: PathBuf, sender: mpsc::Sender<Event>, volume: f32) -> Self {
        Self::run(sender, move |stop, events| {
            Event::Finished(record(path, stop, events, volume).map_err(|e| format!("{e:#}")))
        })
    }
    /// Listens until it is stopped, each line written in `folder`.
    pub fn listen(folder: PathBuf, sender: mpsc::Sender<Event>, volume: f32) -> Self {
        Self::run(sender, move |stop, events| {
            Event::Ended(listen(&folder, stop, events, volume).map_err(|e| format!("{e:#}")))
        })
    }
    /// Hears the WAV at `audio` as if it were played now, without playing it.
    pub fn rehearse(audio: PathBuf, folder: PathBuf, sender: mpsc::Sender<Event>) -> Self {
        Self::run(sender, move |stop, events| {
            Event::Ended(rehearse(&audio, &folder, stop, events).map_err(|e| format!("{e:#}")))
        })
    }
    fn run(
        sender: mpsc::Sender<Event>,
        work: impl FnOnce(&AtomicBool, &mpsc::Sender<Event>) -> Event + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let last = work(&flag, &sender);
            let _ = sender.send(last);
        });
        Self { stop }
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the computer plays, as a device to record: its name and its format.
/// Never a microphone.
#[cfg(not(target_os = "linux"))]
fn played() -> Result<(cpal::Device, String, cpal::SupportedStreamConfig)> {
    // An input stream built on an output device records what it plays: WASAPI's
    // loopback on Windows, a tap on the system's sound on macOS.
    let device = cpal::default_host()
        .default_output_device()
        .context("Aucune sortie audio disponible")?;
    let name = device.description()?.name().to_string();
    let supported = device.default_output_config()?;
    Ok((device, name, supported))
}
/// PulseAudio, and PipeWire in its place, give each output a source that hears
/// it: its monitor.
#[cfg(target_os = "linux")]
fn played() -> Result<(cpal::Device, String, cpal::SupportedStreamConfig)> {
    let host = cpal::host_from_id(cpal::HostId::PulseAudio)
        .context("La capture demande PipeWire (avec pipewire-pulse) ou PulseAudio")?;
    let output = host
        .default_output_device()
        .context("Aucune sortie audio disponible")?;
    let monitor = cpal::DeviceId::new(
        cpal::HostId::PulseAudio,
        format!("{}.monitor", output.id()?.id()),
    );
    let device = host
        .devices()?
        .find(|device| device.id().is_ok_and(|id| id == monitor))
        .context("Cette sortie audio ne peut pas être enregistrée")?;
    let name = output.description()?.name().to_string();
    let supported = device.default_input_config()?;
    Ok((device, name, supported))
}
/// What the computer plays, being recorded.
struct Loopback {
    stream: cpal::Stream,
    name: String,
    rate: u32,
    channels: usize,
    samples: mpsc::Receiver<Vec<f32>>,
    errors: mpsc::Receiver<String>,
    /// Set once samples came faster than they were taken.
    overflow: Arc<AtomicBool>,
}
impl Loopback {
    /// Opens it, stopped, with room for `depth` buffers not yet taken.
    fn open(depth: usize) -> Result<Self> {
        let (device, name, supported) = played()?;
        let config: cpal::StreamConfig = supported.config();
        let (rate, channels) = (config.sample_rate, config.channels as usize);
        let (samples_tx, samples) = mpsc::sync_channel::<Vec<f32>>(depth);
        let (error_tx, errors) = mpsc::channel::<String>();
        let overflow = Arc::new(AtomicBool::new(false));
        let mark = overflow.clone();
        let failed = move |error: cpal::Error| {
            if ends_capture(error.kind()) {
                let _ = error_tx.send(error.to_string());
            } else {
                eprintln!("CAPTURE_GLITCH {error}");
            }
        };
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                config,
                move |data: &[f32], _| {
                    if samples_tx.try_send(data.to_vec()).is_err() {
                        mark.store(true, Ordering::Relaxed);
                    }
                },
                failed,
                None,
            )?,
            cpal::SampleFormat::I16 => device.build_input_stream(
                config,
                move |data: &[i16], _| {
                    if samples_tx
                        .try_send(data.iter().map(|v| *v as f32 / 32768.0).collect())
                        .is_err()
                    {
                        mark.store(true, Ordering::Relaxed);
                    }
                },
                failed,
                None,
            )?,
            format => bail!("Format de sortie non pris en charge : {format:?}"),
        };
        Ok(Self {
            stream,
            name,
            rate,
            channels,
            samples,
            errors,
            overflow,
        })
    }
    /// The next samples, mixed to one channel; none when nothing plays.
    fn take(&self, mono: &mut Vec<f32>) -> bool {
        mono.clear();
        let Ok(data) = self.samples.recv_timeout(Duration::from_millis(20)) else {
            return false;
        };
        mono.extend(
            data.chunks_exact(self.channels)
                .map(|frame| frame.iter().sum::<f32>() / self.channels as f32),
        );
        true
    }
}
/// The sound's spectrum, told a few times a second. It stays on the recording
/// thread, outside the device's callback.
struct Meter {
    analyzer: Option<ueye::audio::SpectrumAnalyzer>,
    told: Instant,
    heard: Instant,
}
impl Meter {
    fn new(rate: u32) -> Self {
        Self {
            analyzer: ueye::audio::SpectrumAnalyzer::new(rate, 1024, 24).ok(),
            told: Instant::now(),
            heard: Instant::now(),
        }
    }
    fn follow(&mut self, mono: &[f32], events: &mpsc::Sender<Event>) {
        let Some(analyzer) = &mut self.analyzer else {
            return;
        };
        if !mono.is_empty() {
            self.heard = Instant::now();
            analyzer.push_pcm(mono);
        } else if self.heard.elapsed() > Duration::from_millis(150) {
            analyzer.reset();
        }
        if self.told.elapsed() >= Duration::from_millis(40) {
            self.told = Instant::now();
            let _ = events.send(Event::Analysis(analyzer.frame()));
        }
    }
}
fn mono_wav(rate: u32) -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    }
}
/// Writes `samples` at `path`, as a clip's sound is kept.
pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut writer = hound::WavWriter::create(path, mono_wav(rate))?;
    for sample in samples {
        writer.write_sample(*sample)?;
    }
    Ok(writer.finalize()?)
}
fn record(
    path: PathBuf,
    stop: &AtomicBool,
    events: &mpsc::Sender<Event>,
    volume: f32,
) -> Result<CaptureResult> {
    let loopback = Loopback::open(16)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut writer = hound::WavWriter::create(&path, mono_wav(loopback.rate))?;
    cue(true, volume);
    std::thread::sleep(Duration::from_millis(100));
    let mut result = CaptureResult {
        samples: 0,
        peak: 0.0,
    };
    let mut meter = Meter::new(loopback.rate);
    let mut mono = Vec::new();
    if !stop.load(Ordering::SeqCst) {
        loopback.stream.play()?;
        let _ = events.send(Event::Started(loopback.name.clone()));
        eprintln!("CAPTURE_STARTED {}", path.display());
        let started = Instant::now();
        while !stop.load(Ordering::SeqCst) && started.elapsed() < LONGEST_CLIP {
            if let Ok(error) = loopback.errors.try_recv() {
                drop(loopback);
                writer.finalize()?;
                cue(false, volume);
                bail!("Capture interrompue : {error}");
            }
            if loopback.overflow.load(Ordering::Relaxed) {
                drop(loopback);
                writer.finalize()?;
                cue(false, volume);
                bail!(
                    "Capture arrêtée : échantillons perdus (CPU ou disque saturé). Segment partiel conservé, non transcrit."
                );
            }
            loopback.take(&mut mono);
            for sample in &mono {
                result.peak = result.peak.max(sample.abs());
                writer.write_sample(*sample)?;
                result.samples += 1;
            }
            meter.follow(&mono, events);
        }
    }
    let overflow = loopback.overflow.clone();
    drop(loopback); // Stop loopback before playing the stop cue.
    writer.finalize()?;
    cue(false, volume);
    eprintln!(
        "CAPTURE_STOPPED {} samples={} peak={}",
        path.display(),
        result.samples,
        result.peak
    );
    if overflow.load(Ordering::Relaxed) {
        bail!("Échantillons perdus : disque ou CPU saturé. Audio partiel conservé.");
    }
    Ok(result)
}
/// Hears what the computer plays until `stop`, line after line. An output that
/// goes away, as when headphones are unplugged, is replaced by the next one.
fn listen(
    folder: &Path,
    stop: &AtomicBool,
    events: &mpsc::Sender<Event>,
    volume: f32,
) -> Result<()> {
    let mut lines = Lines::new(folder, events);
    let mut loopback = Loopback::open(LISTENING_DEPTH)?;
    cue(true, volume);
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    let going = || !stop.load(Ordering::SeqCst) && started.elapsed() < LONGEST_LISTENING;
    let ended = loop {
        if let Err(error) = lines.hear(&loopback, &going) {
            break Err(error);
        }
        drop(loopback);
        match reopened(&going) {
            Ok(Some(next)) => loopback = next,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    cue(false, volume);
    eprintln!("LISTENING_STOPPED lines={}", lines.told);
    ended
}
/// The output that replaces the one lost; none once listening stops first.
fn reopened(going: &impl Fn() -> bool) -> Result<Option<Loopback>> {
    let lost = Instant::now();
    while going() {
        match Loopback::open(LISTENING_DEPTH) {
            Ok(loopback) => return Ok(Some(loopback)),
            Err(error) if lost.elapsed() > WITHOUT_OUTPUT => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
    Ok(None)
}
fn rehearse(
    audio: &Path,
    folder: &Path,
    stop: &AtomicBool,
    events: &mpsc::Sender<Event>,
) -> Result<()> {
    let reader = hound::WavReader::open(audio)?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_format != hound::SampleFormat::Float {
        bail!("Audio attendu : WAV mono f32.");
    }
    let samples = reader
        .into_samples::<f32>()
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = Lines::new(folder, events);
    lines.begin(spec.sample_rate);
    let _ = events.send(Event::Started(audio.display().to_string()));
    let started = Instant::now();
    // As a sound card gives them: ten milliseconds at a time.
    for (at, chunk) in samples.chunks(spec.sample_rate as usize / 100).enumerate() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let due = Duration::from_millis(10 * at as u64);
        std::thread::sleep(due.saturating_sub(started.elapsed()));
        lines.push(chunk)?;
    }
    lines.end()
}
struct Lines<'a> {
    folder: &'a Path,
    events: &'a mpsc::Sender<Event>,
    /// How many were told.
    told: usize,
    rate: u32,
    segmenter: Segmenter,
    /// When the line being said was last told.
    grew: Instant,
}
impl<'a> Lines<'a> {
    fn new(folder: &'a Path, events: &'a mpsc::Sender<Event>) -> Self {
        Self {
            folder,
            events,
            told: 0,
            rate: 1,
            segmenter: Segmenter::new(1),
            grew: Instant::now(),
        }
    }
    /// What comes next is taken `rate` times a second.
    fn begin(&mut self, rate: u32) {
        self.rate = rate;
        self.segmenter = Segmenter::new(rate);
    }
    fn push(&mut self, mono: &[f32]) -> Result<()> {
        if let Some(line) = self.segmenter.push(mono) {
            self.grew = Instant::now();
            return self.tell(&line);
        }
        if self.grew.elapsed() >= GROWTH
            && let Some(open) = self.segmenter.open()
        {
            self.grew = Instant::now();
            let _ = self.events.send(Event::Growing(Growing {
                line: self.told,
                rate: self.rate,
                samples: open.to_vec(),
            }));
        }
        Ok(())
    }
    /// Tells the line that was being said.
    fn end(&mut self) -> Result<()> {
        let segmenter = std::mem::replace(&mut self.segmenter, Segmenter::new(self.rate));
        segmenter.finish().map_or(Ok(()), |line| self.tell(&line))
    }
    /// Hears `loopback` until it is lost, or no longer `going`.
    fn hear(&mut self, loopback: &Loopback, going: &impl Fn() -> bool) -> Result<()> {
        loopback.stream.play()?;
        let _ = self.events.send(Event::Started(loopback.name.clone()));
        eprintln!("LISTENING_STARTED rate={}", loopback.rate);
        let mut meter = Meter::new(loopback.rate);
        self.begin(loopback.rate);
        let mut mono = Vec::new();
        let mut silent = Instant::now();
        while going() {
            if let Ok(error) = loopback.errors.try_recv() {
                eprintln!("LISTENING_LOST {error}");
                break;
            }
            if loopback.overflow.swap(false, Ordering::Relaxed) {
                // The line keeps its gap, and the next ones are whole.
                eprintln!("LISTENING_GAP");
            }
            if loopback.take(&mut mono) {
                silent = Instant::now();
            } else if silent.elapsed() > Duration::from_millis(100) {
                // Windows gives nothing while nothing plays: that is silence,
                // and it ends a line as any other does.
                silent = Instant::now();
                mono.resize(loopback.rate as usize / 10, 0.0);
            }
            meter.follow(&mono, self.events);
            self.push(&mono)?;
        }
        self.end()
    }
    fn tell(&mut self, line: &[f32]) -> Result<()> {
        let path = self.folder.join(format!("{}.wav", uuid::Uuid::new_v4()));
        write_wav(&path, line, self.rate)
            .with_context(|| format!("Écriture de {} impossible", path.display()))?;
        self.told += 1;
        let _ = self.events.send(Event::Line(path));
        Ok(())
    }
}
/// Whether the stream is over. The others are told while it goes on: Windows
/// marks a gap whenever an application starts to play after a silence.
fn ends_capture(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    !matches!(kind, DeviceChanged | RealtimeDenied | Xrun)
}
pub fn cue(start: bool, volume: f32) {
    if let Err(error) = crate::cues::play(start, volume) {
        eprintln!("CUE_ERROR {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_line_is_written_whole_before_it_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let (events, told) = mpsc::channel();
        let mut lines = Lines::new(folder.path(), &events);
        lines.begin(48_000);
        lines.tell(&[0.5, -0.25]).unwrap();
        let Ok(Event::Line(path)) = told.try_recv() else {
            panic!("no line told")
        };
        let reader = hound::WavReader::open(path).unwrap();
        assert_eq!(reader.spec(), mono_wav(48_000));
        let samples: Result<Vec<f32>, _> = reader.into_samples().collect();
        assert_eq!(samples.unwrap(), [0.5, -0.25]);
        assert_eq!(lines.told, 1);
    }
    #[test]
    fn a_gap_in_the_sound_does_not_end_a_capture() {
        use cpal::ErrorKind;
        assert!(!ends_capture(ErrorKind::Xrun));
        assert!(!ends_capture(ErrorKind::RealtimeDenied));
        assert!(ends_capture(ErrorKind::DeviceNotAvailable));
        assert!(ends_capture(ErrorKind::StreamInvalidated));
    }
    #[test]
    #[ignore = "plays a quiet test tone on the actual output"]
    fn loopback_records_render_tone_without_notification_cues() {
        let root = std::env::var_os("GACHASCRIBE_QA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("gachascribe-qa"));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("loopback.wav");
        let (tx, rx) = mpsc::channel();
        let session = Session::start(path.clone(), tx, 0.0);
        let event = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(event, Event::Started(_)), "{event:?}");
        let device = cpal::default_host().default_output_device().unwrap();
        let supported = device.default_output_config().unwrap();
        assert_eq!(supported.sample_format(), cpal::SampleFormat::F32);
        let config: cpal::StreamConfig = supported.config();
        let rate = config.sample_rate as f32;
        let mut at = 0u64;
        let output = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    for frame in data.chunks_mut(config.channels as usize) {
                        let value =
                            (std::f32::consts::TAU * 440.0 * at as f32 / rate).sin() * 0.025;
                        frame.fill(value);
                        at += 1;
                    }
                },
                |error| eprintln!("{error}"),
                None,
            )
            .unwrap();
        output.play().unwrap();
        std::thread::sleep(Duration::from_millis(800));
        drop(output);
        std::thread::sleep(Duration::from_millis(80));
        session.stop();
        let event = loop {
            let event = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if !matches!(event, Event::Analysis(_)) {
                break event;
            }
        };
        let Event::Finished(Ok(result)) = event else {
            panic!("{event:?}")
        };
        assert!(result.samples > 10_000, "{result:?}");
        assert!(result.peak > 0.001, "{result:?}");
        let reader = hound::WavReader::open(&path).unwrap();
        let rate = reader.spec().sample_rate as f64;
        let samples = reader
            .into_samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let power = |hz: f64| {
            let (mut real, mut imaginary) = (0.0, 0.0);
            for (at, value) in samples.iter().enumerate() {
                let phase = std::f64::consts::TAU * hz * at as f64 / rate;
                real += *value as f64 * phase.cos();
                imaginary += *value as f64 * phase.sin();
            }
            real * real + imaginary * imaginary
        };
        let tone = power(440.0);
        let cues = power(520.0).max(power(880.0));
        assert!(tone > cues * 20.0, "440 Hz={tone}; cues={cues}");
        println!(
            "Loopback verified: {} · {} samples · peak {} · tone/cue power ratio {}",
            path.display(),
            result.samples,
            result.peak,
            tone / cues.max(1e-20)
        );
    }
}
