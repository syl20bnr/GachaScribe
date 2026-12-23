//! Local phrase-aware script conversion, before text enrichment/word alignment.
use anyhow::{Result, anyhow};
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChineseScript {
    #[default]
    Simplified,
    Traditional,
}
impl ChineseScript {
    pub fn key(self) -> &'static str {
        match self {
            Self::Simplified => "simplified",
            Self::Traditional => "traditional",
        }
    }
    pub fn tag(self) -> &'static str {
        match self {
            Self::Simplified => "zh-Hans",
            Self::Traditional => "zh-Hant",
        }
    }
    pub fn convert(self, input: &str) -> Result<String> {
        static SIMPLIFIED: OnceLock<Result<OpenCC, String>> = OnceLock::new();
        static TRADITIONAL: OnceLock<Result<OpenCC, String>> = OnceLock::new();
        let (cache, config) = match self {
            Self::Simplified => (&SIMPLIFIED, BuiltinConfig::T2s),
            Self::Traditional => (&TRADITIONAL, BuiltinConfig::S2t),
        };
        let converter =
            cache.get_or_init(|| OpenCC::from_config(config).map_err(|e| e.to_string()));
        converter
            .as_ref()
            .map(|c| c.convert(input))
            .map_err(|e| anyhow!("Conversion chinoise indisponible : {e}. Texte brut conservé."))
    }
}

/// Historical enriched clips are immutable; retries keep their captured script.
pub fn prepare_transcript(clip: &mut crate::storage::Clip) -> Result<()> {
    if clip.entry.is_some() {
        return Ok(());
    }
    let raw = clip
        .raw_transcript
        .get_or_insert_with(|| clip.transcript.clone());
    clip.transcript = clip.chinese_script.convert(raw)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{self, AlignedWord, Clip, Entry, Settings};
    #[test]
    fn raw_provenance_alignment_dictionary_and_notebook_use_captured_script() {
        for script in [ChineseScript::Simplified, ChineseScript::Traditional] {
            let root = tempfile::tempdir().unwrap();
            let mut settings = Settings::new(root.path());
            settings.chinese_script = script;
            let mut clip = Clip::new(root.path(), &settings);
            clip.transcript = "頭髮".into();
            prepare_transcript(&mut clip).unwrap();
            let expected = if script == ChineseScript::Simplified {
                "头发"
            } else {
                "頭髮"
            };
            assert_eq!(clip.transcript, expected);
            assert_eq!(clip.raw_transcript.as_deref(), Some("頭髮"));
            storage::save_clip(root.path(), &clip).unwrap();
            let mut restored: Clip = storage::load_clip(root.path(), &clip.id).unwrap();
            prepare_transcript(&mut restored).unwrap();
            assert_eq!(restored.transcript, expected);
            assert_eq!(restored.raw_transcript, clip.raw_transcript);
            let entry = Entry {
                chinese: expected.into(),
                pinyin: "tóufa".into(),
                translation: "cheveux".into(),
                vocabulary: vec![],
                segments: vec![AlignedWord {
                    chinese: expected.into(),
                    pinyin: "tóufa".into(),
                    translation: "cheveux".into(),
                }],
                uncertainty: vec!["Fixture, aucune inférence".into()],
            };
            crate::plan::validate_entry(&entry, &restored.transcript).unwrap();
            let mut wrong = entry.clone();
            wrong.chinese = if script == ChineseScript::Simplified {
                "頭髮"
            } else {
                "头发"
            }
            .into();
            assert!(crate::plan::validate_entry(&wrong, &restored.transcript).is_err());
            wrong = entry.clone();
            wrong.segments[0].chinese = "頭发".into();
            assert!(crate::plan::validate_entry(&wrong, &restored.transcript).is_err());
            restored.entry = Some(entry);
            let mut dictionary = crate::dictionary::Dictionary::default();
            assert!(dictionary.add(root.path(), &restored, 0).unwrap());
            assert!(!dictionary.add(root.path(), &restored, 0).unwrap());
            assert_eq!(dictionary.words[0].chinese, expected);
            assert_eq!(dictionary.words[0].language, "fr");
            assert!(crate::notebook::append(root.path(), &restored).unwrap());
            let original_html = std::fs::read(&restored.notebook).unwrap();
            let html = std::str::from_utf8(&original_html).unwrap();
            assert!(html.contains(&format!("lang=\"{}\"", script.tag())));
            assert!(html.contains(&format!("<h2>{expected}</h2>")));
            assert!(html.contains("Transcription brute (Whisper) : 頭髮"));
            // A later global preference cannot rewrite aligned/history surfaces.
            settings.chinese_script = if script == ChineseScript::Simplified {
                ChineseScript::Traditional
            } else {
                ChineseScript::Simplified
            };
            prepare_transcript(&mut restored).unwrap();
            assert_eq!(restored.transcript, expected);
            assert_eq!(restored.entry.as_ref().unwrap().chinese, expected);
            assert!(!crate::notebook::append(root.path(), &restored).unwrap());
            assert_eq!(std::fs::read(&restored.notebook).unwrap(), original_html);
            assert_eq!(
                Clip::new(root.path(), &settings).chinese_script,
                settings.chinese_script
            );
            let mut historical = restored.clone();
            historical.chinese_script = ChineseScript::Simplified;
            historical.transcript = "頭髮".into();
            historical.entry.as_mut().unwrap().chinese = "頭髮".into();
            historical.raw_transcript = None;
            let before = serde_json::to_vec(&historical).unwrap();
            prepare_transcript(&mut historical).unwrap();
            assert_eq!(serde_json::to_vec(&historical).unwrap(), before);
        }
    }
    #[test]
    fn phrase_conversion_mixed_input_and_idempotence() {
        let simplified = ChineseScript::Simplified;
        let traditional = ChineseScript::Traditional;
        assert_eq!(
            simplified
                .convert("頭髮發展，乾杯！学习中文。RTX 4080")
                .unwrap(),
            "头发发展，干杯！学习中文。RTX 4080"
        );
        assert_eq!(
            traditional.convert("头发发展，干杯！学习中文。").unwrap(),
            "頭髮發展，乾杯！學習中文。"
        );
        // These shared simplified characters need phrase context, not a char map.
        assert_eq!(
            traditional
                .convert("皇后在后面理发，发现干净的面条。")
                .unwrap(),
            "皇后在後面理髮，發現乾淨的麪條。"
        );
        for script in [simplified, traditional] {
            for input in [
                "頭髮發展，乾杯！学习中文。",
                "皇后在后面理发",
                "",
                "OpenAI 😀 123",
            ] {
                let converted = script.convert(input).unwrap();
                assert_eq!(script.convert(&converted).unwrap(), converted);
            }
        }
    }
}
