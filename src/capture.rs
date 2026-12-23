use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Debug)]
pub enum Event {
    Started(String),
    Analysis(ueye::audio::AudioFrame),
    Segment(PathBuf, CaptureResult),
    Opened(PathBuf),
    Finished(Result<CaptureResult, String>),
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
    pub fn start(path: PathBuf, sender: mpsc::Sender<Event>, volume: f32) -> Self {
        Self::start_mode(path, sender, volume, false)
    }
    pub fn start_mode(path: PathBuf, sender: mpsc::Sender<Event>, volume: f32, live: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let result = record(path, flag, &sender, volume, live).map_err(|e| format!("{e:#}"));
            let _ = sender.send(Event::Finished(result));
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
fn record(
    path: PathBuf,
    stop: Arc<AtomicBool>,
    events: &mpsc::Sender<Event>,
    volume: f32,
    live: bool,
) -> Result<CaptureResult> {
    let (device, name, supported) = played()?;
    let config: cpal::StreamConfig = supported.config();
    let channels = config.channels as usize;
    let (samples_tx, samples_rx) = mpsc::sync_channel::<Vec<f32>>(16);
    let (error_tx, error_rx) = mpsc::channel::<String>();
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
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: config.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut current_path = path.clone();
    let mut writer = hound::WavWriter::create(&current_path, spec)?;
    cue(true, volume);
    std::thread::sleep(Duration::from_millis(100));
    let mut result = CaptureResult {
        samples: 0,
        peak: 0.0,
    };
    // Analysis stays on this worker, outside the real-time device callback.
    let mut meter = ueye::audio::SpectrumAnalyzer::new(config.sample_rate, 1024, 24).ok();
    let mut mono = Vec::new();
    let mut last_frame = Instant::now();
    let mut last_audio = Instant::now();
    let mut segmenter = crate::realtime::Segmenter::new(config.sample_rate);
    if !stop.load(Ordering::SeqCst) {
        stream.play()?;
        let _ = events.send(Event::Started(name));
        eprintln!("CAPTURE_STARTED {}", path.display());
        let started = Instant::now();
        while !stop.load(Ordering::SeqCst)
            && started.elapsed() < Duration::from_secs(if live { 4 * 60 * 60 } else { 90 })
        {
            if let Ok(error) = error_rx.try_recv() {
                drop(stream);
                writer.finalize()?;
                cue(false, volume);
                bail!("Capture interrompue : {error}");
            }
            if overflow.load(Ordering::Relaxed) {
                drop(stream);
                writer.finalize()?;
                cue(false, volume);
                bail!(
                    "Capture arrêtée : échantillons perdus (CPU ou disque saturé). Segment partiel conservé, non transcrit."
                );
            }
            if let Ok(data) = samples_rx.recv_timeout(Duration::from_millis(20)) {
                mono.clear();
                for frame in data.chunks_exact(channels) {
                    let sample = frame.iter().copied().sum::<f32>() / channels as f32;
                    result.peak = result.peak.max(sample.abs());
                    writer.write_sample(sample)?;
                    result.samples += 1;
                    mono.push(sample);
                }
                last_audio = Instant::now();
                if let Some(meter) = &mut meter {
                    meter.push_pcm(&mono);
                }
                if live && segmenter.push(&mono) {
                    writer.finalize()?;
                    let _ = events.send(Event::Segment(current_path.clone(), result));
                    current_path = path.with_file_name(format!("{}.wav", uuid::Uuid::new_v4()));
                    let _ = events.send(Event::Opened(current_path.clone()));
                    // Announce the new identity before opening its file. If
                    // opening fails (e.g. a full disk), Finished must refer to
                    // this segment, never overwrite the one just finalized.
                    writer = hound::WavWriter::create(&current_path, spec)?;
                    result = CaptureResult {
                        samples: 0,
                        peak: 0.0,
                    };
                    segmenter = crate::realtime::Segmenter::new(config.sample_rate);
                }
            } else if last_audio.elapsed() > Duration::from_millis(150)
                && let Some(meter) = &mut meter
            {
                meter.reset();
            }
            if last_frame.elapsed() >= Duration::from_millis(40) {
                if let Some(meter) = &meter {
                    let _ = events.send(Event::Analysis(meter.frame()));
                }
                last_frame = Instant::now();
            }
        }
    }
    drop(stream); // Stop loopback before playing the stop cue.
    writer.finalize()?;
    cue(false, volume);
    eprintln!(
        "CAPTURE_STOPPED {} samples={} peak={}",
        current_path.display(),
        result.samples,
        result.peak
    );
    if overflow.load(Ordering::Relaxed) {
        bail!("Échantillons perdus : disque ou CPU saturé. Audio partiel conservé.");
    }
    Ok(result)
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
