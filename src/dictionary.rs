//! App-owned dictionary; only exact enriched word definitions may be saved.
use crate::{
    design::{CREAM, EMBER, LILAC, card, column, ink, muted, row, tool},
    storage::{self, Clip, Entry},
    ui::{Application, Message},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use ueye::{prelude::*, primitives as p};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub clip_id: String,
    pub sentence: String,
    pub translation: String,
    pub audio: PathBuf,
    pub uncertainty: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub id: String,
    pub chinese: String,
    pub pinyin: String,
    pub translation: String,
    pub language: String,
    pub sources: Vec<Source>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dictionary {
    pub version: u32,
    pub words: Vec<Word>,
    #[serde(skip)]
    pub(crate) revision: i64,
    #[serde(skip)]
    index: std::collections::HashSet<(String, String, String, String)>,
}
impl Default for Dictionary {
    fn default() -> Self {
        Self {
            version: 1,
            words: vec![],
            revision: 0,
            index: Default::default(),
        }
    }
}
pub(crate) fn key(text: &str) -> String {
    gachascribe_domain::dictionary_key(text)
}
pub fn meaning(entry: &Entry, index: usize) -> Option<&str> {
    gachascribe_domain::meaning(entry, index)
}
fn same(word: &Word, chinese: &str, pinyin: &str, translation: &str, language: &str) -> bool {
    key(&word.chinese) == key(chinese)
        && key(&word.pinyin) == key(pinyin)
        && word.language.eq_ignore_ascii_case(language)
        && key(&word.translation) == key(translation)
}
impl Dictionary {
    pub fn load(root: &Path) -> Result<Self> {
        crate::database::initialize(root, None)?;
        crate::database::with(root, |store| store.dictionary())
    }
    pub(crate) fn rebuild_index(&mut self) {
        self.index = self
            .words
            .iter()
            .map(|word| {
                (
                    key(&word.chinese),
                    key(&word.pinyin),
                    key(&word.translation),
                    word.language.to_lowercase(),
                )
            })
            .collect();
    }
    pub fn contains(&self, clip: &Clip, index: usize) -> bool {
        clip.entry
            .as_ref()
            .and_then(|entry| Some((entry.segments.get(index)?, meaning(entry, index)?)))
            .is_some_and(|(word, translation)| {
                self.index.contains(&(
                    key(&word.chinese),
                    key(&word.pinyin),
                    key(translation),
                    clip.language.to_lowercase(),
                ))
            })
    }
    pub fn add(&mut self, root: &Path, clip: &Clip, index: usize) -> Result<bool> {
        let entry = clip
            .entry
            .as_ref()
            .context("Traduction du mot indisponible")?;
        anyhow::ensure!(
            crate::subtitles::valid_alignment(entry),
            "Groupes de mots indisponibles"
        );
        let word = entry.segments.get(index).context("Groupe indisponible")?;
        let translation = meaning(entry, index).context("Traduction du mot indisponible")?;
        let source = Source {
            clip_id: clip.id.clone(),
            sentence: entry.chinese.clone(),
            translation: entry.translation.clone(),
            audio: clip.audio.clone(),
            uncertainty: entry.uncertainty.clone(),
        };
        self.insert(
            root,
            &storage::Word {
                chinese: word.chinese.clone(),
                pinyin: word.pinyin.clone(),
                translation: translation.into(),
            },
            &clip.language,
            source,
        )
    }
    pub(crate) fn insert(
        &mut self,
        root: &Path,
        word: &storage::Word,
        language: &str,
        source: Source,
    ) -> Result<bool> {
        let translation = word.translation.trim();
        anyhow::ensure!(
            !translation.is_empty()
                && !word.pinyin.trim().is_empty()
                && word.chinese.chars().any(char::is_alphanumeric),
            "Définition du mot indisponible"
        );
        let origin_id = source.clip_id.clone();
        let mut next = self.clone();
        let added = if let Some(saved) = next
            .words
            .iter_mut()
            .find(|saved| same(saved, &word.chinese, &word.pinyin, translation, language))
        {
            if saved
                .sources
                .iter()
                .any(|source| source.clip_id == origin_id)
            {
                return Ok(false);
            }
            saved.sources.push(source);
            false
        } else {
            next.words.push(Word {
                id: uuid::Uuid::new_v4().to_string(),
                chinese: word.chinese.clone(),
                pinyin: word.pinyin.clone(),
                translation: translation.into(),
                language: language.to_lowercase(),
                sources: vec![source],
            });
            true
        };
        next.rebuild_index();
        crate::database::initialize(root, None)?;
        next.revision = crate::database::with(root, |store| {
            store.transaction(|| store.save_dictionary(&next, Some(self.revision)))
        })?;
        *self = next;
        Ok(added)
    }
}
use gachascribe_domain::search_key;
pub fn matches(word: &Word, query: &str) -> bool {
    let query = search_key(query);
    [
        &word.chinese,
        &word.pinyin,
        &word.translation,
        &word.language,
    ]
    .iter()
    .any(|value| search_key(value).contains(&query))
}
/// The dictionary's page.
pub fn view(app: &Application) -> Element<Message> {
    const SHOWN: usize = 200;
    let words = &app.dictionary.words;
    let query = &app.dictionary_query;
    let found: Vec<&Word> = words
        .iter()
        .rev()
        .filter(|word| matches(word, query))
        .collect();
    let mut body = column().gap(12.0).child(
        row()
            .width(p::Length::Fill(1.0))
            .gap(8.0)
            .child(
                TextField::new("dictionary-search", query.clone())
                    .label("Rechercher")
                    .label_visible(false)
                    .placeholder("Caractères, pinyin ou traduction")
                    .on_input(Message::DictionarySearch),
            )
            .child(tool(
                Icon::Refresh,
                "Recharger le dictionnaire",
                Message::DictionaryReload,
            )),
    );
    if let Some(error) = &app.dictionary_error {
        body = body.child(card(p::Label::new(error).size(14.0).color(ink(EMBER))));
    }
    if found.is_empty() {
        let (title, description) = if words.is_empty() {
            (
                "Votre dictionnaire est vide",
                "Cliquez sur un mot de la barre de sous-titres pour le garder ici.",
            )
        } else {
            (
                "Aucun mot trouvé",
                "Essayez un autre caractère, un pinyin sans accents, ou la traduction.",
            )
        };
        return body
            .child(card(
                EmptyState::new()
                    .icon(Icon::BookOpen)
                    .title(title)
                    .description(description),
            ))
            .into();
    }
    if !query.is_empty() {
        body = body.child(muted(format!("{} sur {}", found.len(), words.len())));
    }
    for word in found.iter().take(SHOWN) {
        body = body.child(entry(word).key(word.id.clone()));
    }
    if found.len() > SHOWN {
        body = body.child(muted(format!(
            "Les {SHOWN} premiers mots. Précisez la recherche pour voir les autres."
        )));
    }
    body.into()
}
fn entry(word: &Word) -> p::Panel<Message> {
    let term = p::Stack::column()
        .gap(2.0)
        .width(p::Length::Px(168.0))
        .child(
            p::Label::new(&word.chinese)
                .size(26.0)
                .color(ink(CREAM))
                .selectable(true),
        )
        .child(
            p::Label::new(&word.pinyin)
                .size(14.0)
                .color(ink(LILAC))
                .selectable(true),
        );
    let mut meaning = column()
        .fill(1.0)
        .gap(4.0)
        .child(p::Label::new(&word.translation).size(16.0).selectable(true));
    if let Some(source) = word.sources.first() {
        let help = [
            source.sentence.as_str(),
            &source.translation,
            &source.uncertainty.join("\n"),
        ]
        .join("\n");
        meaning = meaning.child(Tooltipped::new(
            muted(&source.sentence)
                .max_lines(1)
                .overflow(p::Overflow::Ellipsis),
            help.trim(),
        ));
    }
    card(
        row()
            .width(p::Length::Fill(1.0))
            .gap(16.0)
            .child(term)
            .child(meaning)
            .child(
                Badge::new(word.language.to_uppercase())
                    .intent(Intent::Secondary)
                    .size(Size::Sm),
            ),
    )
    .padding(16.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{AlignedWord, Settings};
    fn clip(root: &Path) -> Clip {
        let mut clip = Clip::new(root, &Settings::new(root));
        clip.entry = Some(Entry {
            chinese: "你好！".into(),
            pinyin: "Nǐ hǎo!".into(),
            translation: "Bonjour !".into(),
            vocabulary: vec![],
            segments: vec![
                AlignedWord {
                    chinese: "你好".into(),
                    pinyin: "Nǐ hǎo".into(),
                    translation: "bonjour".into(),
                },
                AlignedWord {
                    chinese: "！".into(),
                    pinyin: String::new(),
                    translation: String::new(),
                },
            ],
            uncertainty: vec!["Écoute à vérifier".into()],
        });
        clip
    }
    #[test]
    fn persistence_deduplication_languages_senses_and_source_context() {
        let root = tempfile::tempdir().unwrap();
        let clip = clip(root.path());
        let mut dictionary = Dictionary::load(root.path()).unwrap();
        assert!(dictionary.add(root.path(), &clip, 0).unwrap());
        let original = serde_json::to_vec(&Dictionary::load(root.path()).unwrap()).unwrap();
        assert!(!dictionary.add(root.path(), &clip, 0).unwrap());
        assert_eq!(
            serde_json::to_vec(&Dictionary::load(root.path()).unwrap()).unwrap(),
            original
        );
        let mut another = clip.clone();
        another.id = "another-source".into();
        assert!(!dictionary.add(root.path(), &another, 0).unwrap());
        assert_eq!(dictionary.words[0].sources.len(), 2);
        let mut english = clip.clone();
        english.language = "en".into();
        english.entry.as_mut().unwrap().translation = "Hello!".into();
        english.entry.as_mut().unwrap().segments[0].translation = "hello".into();
        assert!(dictionary.add(root.path(), &english, 0).unwrap());
        let mut other_sense = clip.clone();
        other_sense.entry.as_mut().unwrap().segments[0].translation = "salut".into();
        assert!(dictionary.add(root.path(), &other_sense, 0).unwrap());
        let restored = Dictionary::load(root.path()).unwrap();
        assert_eq!(restored.words.len(), 3);
        let mut settings = Settings::new(root.path());
        settings.paused = true;
        storage::save(&root.path().join("settings.json"), &settings).unwrap();
        let before = std::fs::read(root.path().join("settings.json")).unwrap();
        {
            let restarted = Application::new(root.path().into(), settings).unwrap();
            assert_eq!(restarted.dictionary.words.len(), 3);
        }
        assert_eq!(
            std::fs::read(root.path().join("settings.json")).unwrap(),
            before
        );
        assert_eq!(restored.words[0].sources[0].sentence, "你好！");
        assert_eq!(restored.words[0].sources[0].audio, clip.audio);
        assert_eq!(
            restored.words[0].sources[0].uncertainty,
            vec!["Écoute à vérifier"]
        );
        assert!(matches(&restored.words[0], "nihao"));
        assert!(matches(&restored.words[0], "你好"));
        assert!(matches(&restored.words[1], "hello"));
    }
    #[test]
    fn external_edits_are_not_overwritten_by_a_later_click() {
        let root = tempfile::tempdir().unwrap();
        let mut clip = clip(root.path());
        let mut dictionary = Dictionary::default();
        dictionary.add(root.path(), &clip, 0).unwrap();
        let mut another = Dictionary::load(root.path()).unwrap();
        let mut changed_clip = clip.clone();
        changed_clip.entry.as_mut().unwrap().segments[0].translation = "autre sens".into();
        another.add(root.path(), &changed_clip, 0).unwrap();
        let changed = serde_json::to_vec(&Dictionary::load(root.path()).unwrap()).unwrap();
        clip.entry.as_mut().unwrap().segments[0].translation = "salut".into();
        assert!(dictionary.add(root.path(), &clip, 0).is_err());
        assert_eq!(
            serde_json::to_vec(&Dictionary::load(root.path()).unwrap()).unwrap(),
            changed
        );
        assert_eq!(dictionary.words.len(), 1);
    }
    #[test]
    fn missing_meaning_never_uses_sentence_translation_or_guesses_groups() {
        let root = tempfile::tempdir().unwrap();
        let mut clip = clip(root.path());
        let mut dictionary = Dictionary::default();
        clip.entry.as_mut().unwrap().segments[0].translation.clear();
        assert_eq!(meaning(clip.entry.as_ref().unwrap(), 0), None);
        assert!(dictionary.add(root.path(), &clip, 0).is_err());
        assert!(!root.path().join("dictionary.json").exists());
        clip.entry.as_mut().unwrap().vocabulary.push(storage::Word {
            chinese: "你好".into(),
            pinyin: "nǐ hǎo".into(),
            translation: "bonjour".into(),
        });
        assert_eq!(meaning(clip.entry.as_ref().unwrap(), 0), Some("bonjour"));
        assert!(dictionary.add(root.path(), &clip, 1).is_err()); // punctuation is not a word
        clip.entry.as_mut().unwrap().segments.clear();
        assert!(dictionary.add(root.path(), &clip, 0).is_err());
    }
    #[test]
    fn corrupt_dictionary_and_failed_writes_preserve_existing_data() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(root.path());
        settings.paused = true;
        let path = root.path().join("dictionary.json");
        std::fs::write(&path, b"original invalid bytes").unwrap();
        assert!(Application::new(root.path().into(), settings).is_err());
        let clip = clip(root.path());
        assert_eq!(std::fs::read(&path).unwrap(), b"original invalid bytes");
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join(crate::database::FILE)).unwrap();
        let mut dictionary = Dictionary::default();
        assert!(dictionary.add(other.path(), &clip, 0).is_err());
        assert!(dictionary.words.is_empty());
    }
}
