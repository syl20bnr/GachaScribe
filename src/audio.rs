//! Reject obvious silence and pure tones before spending GPU time on Whisper.
//! This is a conservative input guard, not a speech confidence estimator.
use anyhow::{Result, bail};
pub fn check_speech_input(samples: &[f32], rate: u32) -> Result<()> {
    if rate == 0 || samples.len() < rate as usize / 3 {
        bail!("Capture trop courte pour identifier une parole.");
    }
    let step = (rate as usize / 8000).max(1);
    let signal: Vec<f64> = samples.iter().step_by(step).map(|s| *s as f64).collect();
    let energy: f64 = signal.iter().map(|s| s * s).sum();
    if !energy.is_finite() || energy / (signal.len() as f64) < 1e-8 {
        bail!("Audio silencieux ou invalide. Capture conservée pour vérification.");
    }
    let effective_rate = rate as f64 / step as f64;
    let window = &signal[..signal.len().min((effective_rate * 2.0) as usize)];
    let power: f64 = window.iter().map(|s| s * s).sum();
    if power / (window.len() as f64) < 1e-8 {
        return Ok(());
    } // a silent beginning can precede actual dialogue
    for frequency in (80..=1600).step_by(20) {
        let omega = std::f64::consts::TAU * frequency as f64 / effective_rate;
        let coefficient = 2.0 * omega.cos();
        let (mut previous, mut before) = (0.0, 0.0);
        for sample in window {
            let current = sample + coefficient * previous - before;
            before = previous;
            previous = current;
        }
        let spectral = previous * previous + before * before - coefficient * previous * before;
        let concentration = 2.0 * spectral / (window.len() as f64 * power);
        if concentration > 0.72 {
            bail!(
                "Son trop périodique pour confirmer une parole. Whisper peut inventer du texte sur un signal musical. Audio conservé, aucun ajout au carnet."
            );
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_and_test_tone_are_not_submitted_as_speech() {
        assert!(check_speech_input(&vec![0.0; 16000], 16000).is_err());
        let tone: Vec<_> = (0..16000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / 16000.0).sin() * 0.025)
            .collect();
        assert!(check_speech_input(&tone, 16000).is_err());
        assert!(check_speech_input(&[f32::NAN; 16000], 16000).is_err());
    }
}
