//! Shared native/browser vocabulary and read models; no storage or inference.
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub chinese: String,
    pub pinyin: String,
    pub translation: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlignedWord {
    pub chinese: String,
    pub pinyin: String,
    #[serde(default)]
    pub translation: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub chinese: String,
    pub pinyin: String,
    pub translation: String,
    pub vocabulary: Vec<Word>,
    #[serde(default)]
    pub segments: Vec<AlignedWord>,
    pub uncertainty: Vec<String>,
}
pub fn valid_alignment(entry: &Entry) -> bool {
    !entry.segments.is_empty()
        && entry.segments.len() <= 256
        && entry.segments.iter().all(|w| {
            !w.chinese.is_empty()
                && w.chinese.chars().count() <= 64
                && w.pinyin.chars().count() <= 256
                && (!w.chinese.chars().any(char::is_alphanumeric) || !w.pinyin.trim().is_empty())
        })
        && entry
            .segments
            .iter()
            .map(|w| w.chinese.as_str())
            .collect::<String>()
            == entry.chinese
}
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Library {
    pub notebooks: Vec<Notebook>,
    pub phrases: Vec<Phrase>,
    pub dictionary: Vec<DictionaryWord>,
    pub notice: String,
    #[serde(default)]
    pub active_notebook: String,
    #[serde(default)]
    pub target_language: String,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Notebook {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Phrase {
    pub id: String,
    pub notebook_id: String,
    pub capture_id: Option<String>,
    pub language: String,
    pub script: Option<String>,
    pub entry: Entry,
    #[serde(default)]
    pub spoken_text: Option<String>,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DictionaryWord {
    pub id: String,
    pub chinese: String,
    pub pinyin: String,
    pub translation: String,
    pub language: String,
    pub sources: usize,
    #[serde(default)]
    pub contexts: Vec<DictionaryContext>,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DictionaryContext {
    pub sentence: String,
    pub translation: String,
    pub uncertainty: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct SaveWord {
    pub phrase_id: String,
    pub position: usize,
    #[serde(default)]
    pub vocabulary: bool,
}
pub fn dictionary_key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
pub fn meaning(entry: &Entry, index: usize) -> Option<&str> {
    let word = entry.segments.get(index)?;
    if !word.chinese.chars().any(char::is_alphanumeric) {
        return None;
    }
    if !word.translation.trim().is_empty() {
        return Some(word.translation.trim());
    }
    entry
        .vocabulary
        .iter()
        .find(|v| {
            v.chinese == word.chinese
                && dictionary_key(&v.pinyin) == dictionary_key(&word.pinyin)
                && !v.translation.trim().is_empty()
        })
        .map(|v| v.translation.trim())
}

pub fn search_key(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            'ā' | 'á' | 'ǎ' | 'à' | 'â' | 'ä' => 'a',
            'ē' | 'é' | 'ě' | 'è' | 'ê' | 'ë' => 'e',
            'ī' | 'í' | 'ǐ' | 'ì' | 'î' | 'ï' => 'i',
            'ō' | 'ó' | 'ǒ' | 'ò' | 'ô' | 'ö' => 'o',
            'ū' | 'ú' | 'ǔ' | 'ù' | 'û' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' | 'ü' => 'u',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}
