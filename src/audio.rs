//! Reject obvious silence and pure tones before spending GPU time on Whisper.
//! This is a conservative input guard, not a speech confidence estimator.
use anyhow::{Result, bail};

/// A recording that says nothing in Chinese, for the reason it holds. Nothing
/// went wrong: there is only nothing to read.
#[derive(Debug)]
pub struct NoSpeech(pub &'static str);
impl std::fmt::Display for NoSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for NoSpeech {}

/// Whether `text` holds Chinese that a voice may have said.
pub fn is_speech(text: &str) -> bool {
    text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) && !invented(text)
}
/// Whether `text` is what Whisper makes up over music and noise: the credits
/// of the videos it learned from, or one phrase again and again.
fn invented(text: &str) -> bool {
    const CREDITS: [&str; 11] = [
        "优优独播剧场",
        "yoyo television",
        "未经许可",
        "请不吝点赞",
        "明镜与点点",
        "字幕志愿者",
        "字幕由",
        "字幕制作",
        "字幕提供",
        "中文字幕",
        "amara.org",
    ];
    const FAREWELLS: [&str; 7] = [
        "谢谢大家收看",
        "谢谢观看",
        "感谢观看",
        "谢谢收看",
        "谢谢大家观看",
        "感谢您的观看",
        "感谢大家观看",
    ];
    let simplified = crate::script::ChineseScript::Simplified
        .convert(text)
        .unwrap_or_else(|_| text.into())
        .to_lowercase();
    let said: Vec<char> = simplified.chars().filter(|c| c.is_alphanumeric()).collect();
    let words: String = said.iter().collect();
    // Laughter repeats one character; a voice does not repeat a phrase so.
    let repeats = |length: usize| {
        said.len() >= length * 6 && said.iter().zip(&said[length..]).all(|(a, b)| a == b)
    };
    let laughs = said.windows(2).all(|pair| pair[0] == pair[1]);
    CREDITS.iter().any(|credit| simplified.contains(credit))
        || FAREWELLS.contains(&words.as_str())
        || (!laughs && (2..=8).any(repeats))
}
pub fn check_speech_input(samples: &[f32], rate: u32) -> Result<()> {
    if rate == 0 || samples.len() < rate as usize / 3 {
        bail!(NoSpeech("Capture trop courte pour identifier une parole."));
    }
    let step = (rate as usize / 8000).max(1);
    let signal: Vec<f64> = samples.iter().step_by(step).map(|s| *s as f64).collect();
    let energy: f64 = signal.iter().map(|s| s * s).sum();
    if !energy.is_finite() || energy / (signal.len() as f64) < 1e-8 {
        bail!(NoSpeech(
            "Audio silencieux ou invalide. Capture conservée pour vérification."
        ));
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
            bail!(NoSpeech(
                "Son trop périodique pour confirmer une parole. Whisper peut inventer du texte sur un signal musical. Audio conservé, aucun ajout au carnet."
            ));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_whisper_makes_up_is_told_from_what_a_voice_says() {
        for said in [
            "你就是死神",
            "哈哈哈哈哈哈哈哈",
            "快跑，快跑，快跑！",
            "谢谢你。",
        ] {
            assert!(is_speech(said), "{said}");
        }
        for invented in [
            "",
            "Thank you.",
            "謝謝觀看！",
            "请不吝点赞 订阅 转发 打赏支持明镜与点点栏目",
            "优优独播剧场——YoYo Television Series Exclusive",
            "字幕由 Amara.org 社区提供",
            "我们走 我们走 我们走 我们走 我们走 我们走 我们",
        ] {
            assert!(!is_speech(invented), "{invented}");
        }
    }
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
