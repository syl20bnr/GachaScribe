use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

pub fn samples(rate: u32, start: bool, volume: f32) -> Vec<f32> {
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let note = (rate as f32 * 0.095) as usize;
    let notes = if start {
        [523.25, 659.25]
    } else {
        [659.25, 523.25]
    };
    let mut output = Vec::with_capacity(note * 2);
    for frequency in notes {
        for i in 0..note {
            let progress = i as f32 / (note - 1).max(1) as f32;
            let envelope = (std::f32::consts::PI * progress).sin().powi(2);
            let phase = std::f32::consts::TAU * frequency * i as f32 / rate.max(1) as f32;
            output.push((phase.sin() + 0.08 * (2.0 * phase).sin()) * envelope * 0.025 * volume);
        }
    }
    output
}
/// Playback and its silent tail finish before loopback is started.
pub fn play(start: bool, volume: f32) -> Result<()> {
    if volume <= 0.0 {
        return Ok(());
    }
    let device = cpal::default_host()
        .default_output_device()
        .context("Sortie des signaux indisponible")?;
    let supported = device.default_output_config()?;
    let config: cpal::StreamConfig = supported.config();
    let channels = config.channels as usize;
    let samples = samples(config.sample_rate, start, volume);
    let total = samples.len();
    let position = Arc::new(AtomicUsize::new(0));
    let cursor = position.clone();
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let at = cursor.fetch_add(1, Ordering::Relaxed);
                    frame.fill(samples.get(at).copied().unwrap_or(0.0));
                }
            },
            |error| eprintln!("CUE_ERROR {error}"),
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(channels) {
                    let at = cursor.fetch_add(1, Ordering::Relaxed);
                    frame.fill((samples.get(at).copied().unwrap_or(0.0) * i16::MAX as f32) as i16);
                }
            },
            |error| eprintln!("CUE_ERROR {error}"),
            None,
        )?,
        format => bail!("Signal sonore : format {format:?} indisponible"),
    };
    stream.play()?;
    let began = Instant::now();
    while position.load(Ordering::Relaxed) < total && began.elapsed() < Duration::from_millis(600) {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(80));
    drop(stream);
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn cues_have_soft_envelopes_bounded_level_and_mute() {
        for start in [false, true] {
            let samples = super::samples(48000, start, 0.4);
            assert!(samples.iter().all(|sample| sample.abs() <= 0.011));
            assert!(samples.first().unwrap().abs() < 1e-6);
            assert!(samples.last().unwrap().abs() < 1e-6);
            assert!(
                super::samples(48000, start, 0.0)
                    .iter()
                    .all(|sample| *sample == 0.0)
            );
        }
        assert_ne!(
            super::samples(48000, true, 0.4),
            super::samples(48000, false, 0.4)
        );
    }
}
