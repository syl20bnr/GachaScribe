//! The real portable reader, shared by the browser host and native UI tests.
use gachascribe_domain::{DictionaryWord, Entry, Library, Phrase, valid_alignment};
use ueye::core::{
    primitives::Color,
    state::{StateSlot, StateStyle},
    theme::{ColorRef, Emphasis, Paint},
    token::Corner,
};
use ueye::{prelude::*, primitives as p};
#[path = "../../src/art.rs"]
mod art;
#[derive(Clone, Debug)]
pub enum Message {
    Notebook(String),
    Dictionary,
    Search(String),
    Language(String),
    Save(String, usize, bool),
    Speak(String, bool),
    Reload,
}
#[derive(Default)]
pub struct Reader {
    pub data: Library,
    pub notebook: String,
    pub dictionary: bool,
    pub query: String,
    pub language: String,
    pub notice: String,
    initialized: bool,
}
fn gold() -> ColorRef {
    ColorRef::Custom(Color::from_rgb(241, 206, 142))
}
fn lilac() -> ColorRef {
    ColorRef::Custom(Color::from_rgb(205, 186, 246))
}
fn navigation(label: &str, icon: Icon, selected: bool, message: Message) -> Element<Message> {
    p::Pressable::new(
        p::Panel::new(
            p::Stack::row()
                .gap(Size::Sm)
                .align(p::Align::Center)
                .child(IconView::decorative(icon).size_points(18.0))
                .child(p::Label::new(label).size(14.0).wrap(p::Wrap::Word)),
        )
        .padding(12.0)
        .corners(Corner::from(8.0))
        .fill(
            StateStyle::from_base(if selected {
                Paint::from(ColorRef::Custom(Color::from_rgb(56, 51, 70)))
            } else {
                Paint::None
            })
            .with(
                StateSlot::Hovered,
                Paint::from(ColorRef::Custom(Color::from_rgb(34, 35, 64))),
            ),
        ),
    )
    .label(label)
    .selected(Some(selected))
    .on_press(message)
    .width(p::Length::FILL)
    .min_target(38.0)
    .into()
}
/// What a word of `entry` means, when it can be kept: its groups must match
/// the phrase, or it has none.
fn definition(entry: &Entry, index: usize) -> Option<&str> {
    valid_alignment(entry)
        .then(|| gachascribe_domain::meaning(entry, index))
        .flatten()
}
impl Reader {
    pub fn replace(&mut self, data: Library) {
        if !self.initialized {
            self.notebook = if data.active_notebook.is_empty() {
                data.notebooks
                    .first()
                    .map(|n| n.id.clone())
                    .unwrap_or_default()
            } else {
                data.active_notebook.clone()
            };
            self.language = data.target_language.clone();
            self.initialized = true;
        }
        self.data = data;
    }
    /// Whether the search and the language keep something of `language` that
    /// reads `parts`.
    fn keeps(&self, language: &str, parts: [&str; 3]) -> bool {
        (self.language.is_empty() || language == self.language)
            && gachascribe_domain::search_key(&parts.join(" "))
                .contains(&gachascribe_domain::search_key(&self.query))
    }
    fn phrases(&self) -> impl Iterator<Item = &Phrase> {
        self.data.phrases.iter().filter(|phrase| {
            let e = &phrase.entry;
            phrase.notebook_id == self.notebook
                && self.keeps(&phrase.language, [&e.chinese, &e.pinyin, &e.translation])
        })
    }
    fn words(&self) -> impl Iterator<Item = &DictionaryWord> {
        self.data
            .dictionary
            .iter()
            .filter(|w| self.keeps(&w.language, [&w.chinese, &w.pinyin, &w.translation]))
    }
    fn phrase(&self, phrase: &Phrase) -> Element<Message> {
        let e = &phrase.entry;
        let mut card = Card::new()
            .width(p::Length::Fill(1.0))
            .bordered(false)
            .elevated(false)
            .padding(Size::Lg)
            .gap(Size::Sm);
        if valid_alignment(e) {
            let mut words = p::Stack::row()
                .gap(Size::Xs)
                .wrap(true)
                .align(p::Align::Start);
            for (i, w) in e.segments.iter().enumerate() {
                let group = p::Stack::column()
                    .align(p::Align::Center)
                    .gap(Size::Xs)
                    .child(p::Label::new(&w.chinese).size(31.0).color(gold()))
                    .child(p::Label::new(&w.pinyin).size(14.0).color(lilac()));
                if let Some(definition) = definition(e, i) {
                    let saved = self.data.dictionary.iter().any(|d| {
                        d.chinese == w.chinese
                            && d.pinyin == w.pinyin
                            && d.language == phrase.language
                            && d.translation == definition
                    });
                    words = words.child(Tooltipped::new(
                        p::Pressable::new(p::Panel::new(group).padding(4.0))
                            .label(format!("Ajouter {}", w.chinese))
                            .on_press(Message::Save(phrase.id.clone(), i, false)),
                        format!(
                            "{} · {} · {}",
                            phrase.language.to_uppercase(),
                            definition,
                            if saved {
                                "Dans le dictionnaire"
                            } else {
                                "Cliquer pour ajouter"
                            }
                        ),
                    ));
                } else {
                    words = words.child(group);
                }
            }
            card = card.child(words);
        } else {
            card = card
                .child(
                    p::Label::new(&e.chinese)
                        .size(30.0)
                        .color(gold())
                        .wrap(p::Wrap::Word),
                )
                .child(
                    p::Label::new(&e.pinyin)
                        .size(15.0)
                        .color(lilac())
                        .wrap(p::Wrap::Word),
                );
        }
        card = card
            .child(p::Label::new(&e.translation).size(18.0).wrap(p::Wrap::Word))
            .child(
                p::Stack::row()
                    .gap(Size::Sm)
                    .child(
                        Button::new("Écouter")
                            .disabled(phrase.spoken_text.as_ref().is_none_or(|v| v.is_empty()))
                            .size(Size::Sm)
                            .on_press(Message::Speak(
                                phrase.spoken_text.clone().unwrap_or_default(),
                                false,
                            )),
                    )
                    .child(
                        Button::new("Lentement")
                            .disabled(phrase.spoken_text.as_ref().is_none_or(|v| v.is_empty()))
                            .size(Size::Sm)
                            .on_press(Message::Speak(
                                phrase.spoken_text.clone().unwrap_or_default(),
                                true,
                            )),
                    )
                    .child(Badge::new(phrase.language.to_uppercase())),
            );
        if !e.vocabulary.is_empty() {
            let mut vocabulary = p::Stack::row().gap(Size::Xs).wrap(true);
            for (i, w) in e.vocabulary.iter().enumerate() {
                vocabulary = vocabulary.child(Tooltipped::new(
                    Button::new(&w.chinese)
                        .size(Size::Sm)
                        .emphasis(Emphasis::Ghost)
                        .disabled(w.translation.trim().is_empty() || w.pinyin.trim().is_empty())
                        .on_press(Message::Save(phrase.id.clone(), i, true)),
                    format!("{} · {}", w.pinyin, w.translation),
                ));
            }
            card = card.child(vocabulary);
        }
        if !e.uncertainty.is_empty() {
            card = card.child(
                Collapsible::new(
                    format!("notes-{}", phrase.id),
                    format!("Notes · {}", e.uncertainty.len()),
                )
                .child(
                    p::Label::new(e.uncertainty.join("\n\n"))
                        .size(13.0)
                        .wrap(p::Wrap::Word)
                        .color(lilac()),
                ),
            );
        }
        p::Panel::new(card)
            .fill(Paint::from(ColorRef::Custom(Color::from_rgb(24, 25, 48))))
            .corners(Corner::from(14.0))
            .key(format!("phrase-{}", phrase.id))
            .width(p::Length::FILL)
            .into()
    }
}
impl Program for Reader {
    type Message = Message;
    fn update(&mut self, message: Message) {
        match message {
            Message::Notebook(id) => {
                self.notebook = id;
                self.dictionary = false;
                self.query.clear();
            }
            Message::Dictionary => {
                self.dictionary = true;
                self.query.clear();
            }
            Message::Search(query) => self.query = query,
            Message::Language(language) => self.language = language,
            Message::Save(..) | Message::Speak(..) | Message::Reload => {}
        }
    }
    fn view(&self) -> Element<Message> {
        let mut nav = p::Stack::column()
            .width(p::Length::Px(216.0))
            .gap(Size::Xs)
            .child(Heading::new("GachaScribe").font_size(24.0).color(gold()))
            .child(
                p::Canvas::sized(
                    art::AstralScene {
                        recording: false,
                        words: false,
                        painter: art::LIVE,
                    },
                    0,
                )
                .animate(art::LIVE.every)
                .decorative()
                .height(p::Length::Px(112.0))
                .width(p::Length::FILL),
            )
            .child(navigation(
                "Dictionnaire",
                Icon::BookOpen,
                self.dictionary,
                Message::Dictionary,
            ))
            .child(p::Label::caption("CARNETS").color(lilac()));
        for n in &self.data.notebooks {
            nav = nav.child(navigation(
                &n.name,
                Icon::Book,
                !self.dictionary && self.notebook == n.id,
                Message::Notebook(n.id.clone()),
            ));
        }
        nav = nav.child(navigation(
            "Actualiser",
            Icon::Refresh,
            false,
            Message::Reload,
        ));
        let title = if self.dictionary {
            "Dictionnaire"
        } else {
            self.data
                .notebooks
                .iter()
                .find(|n| n.id == self.notebook)
                .map(|n| n.name.as_str())
                .unwrap_or("Carnets")
        };
        let mut content = p::Stack::column()
            .width(p::Length::Fill(1.0))
            .gap(Size::Md)
            .child(Heading::new(title).font_size(28.0))
            .child(
                TextField::new("search", self.query.clone())
                    .placeholder("Rechercher hanzi, pinyin, traduction")
                    .on_input(Message::Search),
            )
            .child(
                SegmentedControl::new(
                    "target-language",
                    std::iter::once(Choice::new("", "Toutes")).chain(
                        self.data
                            .phrases
                            .iter()
                            .map(|p| p.language.as_str())
                            .chain(self.data.dictionary.iter().map(|w| w.language.as_str()))
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .map(|l| Choice::new(l, l.to_uppercase())),
                    ),
                )
                .selected(self.language.clone())
                .on_select(|v| Message::Language(v.as_str().into())),
            );
        if !self.notice.is_empty() {
            content = content.child(Text::new(&self.notice));
        }
        if !self.data.notice.is_empty() {
            content = content.child(Text::new(&self.data.notice));
        }
        let mut count = 0;
        if self.dictionary {
            for w in self.words() {
                count += 1;
                content = content.child(
                    Card::new()
                        .width(p::Length::Fill(1.0))
                        .bordered(false)
                        .elevated(false)
                        .padding(Size::Md)
                        .gap(Size::Xs)
                        .child(p::Label::new(&w.chinese).size(26.0).color(gold()))
                        .child(p::Label::new(&w.pinyin).size(14.0).color(lilac()))
                        .child(p::Label::new(&w.translation).size(17.0).wrap(p::Wrap::Word))
                        .child(
                            Button::new("Écouter")
                                .size(Size::Sm)
                                .emphasis(Emphasis::Ghost)
                                .on_press(Message::Speak(w.chinese.clone(), false)),
                        )
                        .child(
                            Collapsible::new(format!("sources-{}", w.id), "Contextes").child(
                                p::Stack::column()
                                    .gap(Size::Md)
                                    .children(w.contexts.iter().map(|source| {
                                        p::Stack::column()
                                            .gap(Size::Xs)
                                            .child(
                                                p::Label::new(&source.sentence)
                                                    .size(20.0)
                                                    .color(gold())
                                                    .wrap(p::Wrap::Word),
                                            )
                                            .child(
                                                p::Label::new(&source.translation)
                                                    .size(14.0)
                                                    .wrap(p::Wrap::Word),
                                            )
                                            .child(
                                                p::Label::new(source.uncertainty.join(" · "))
                                                    .size(12.0)
                                                    .color(lilac())
                                                    .wrap(p::Wrap::Word),
                                            )
                                    })),
                            ),
                        )
                        .child(Badge::new(format!(
                            "{} · {} contexte(s)",
                            w.language.to_uppercase(),
                            w.sources
                        ))),
                );
            }
        } else {
            for phrase in self.phrases() {
                count += 1;
                content = content.child(self.phrase(phrase));
            }
        }
        if count == 0 {
            content = content.child(Text::new(if self.dictionary {
                "Aucun mot enregistré."
            } else {
                "Aucune phrase correspondante."
            }));
        }
        p::Panel::new(
            p::Stack::row()
                .width(p::Length::Fill(1.0))
                .height(p::Length::Fill(1.0))
                .gap(Size::Lg)
                .responsive(p::Breakpoint { below: 720.0 })
                .child(nav)
                .child(ScrollArea::new().child(content).width(p::Length::Fill(1.0))),
        )
        .fill(Paint::from(ColorRef::Custom(Color::from_rgb(13, 14, 29))))
        .padding(20.0)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Library {
        use gachascribe_domain::*;
        let entry = Entry {
            chinese: "你好！".into(),
            pinyin: "nǐ hǎo!".into(),
            translation: "Bonjour".into(),
            segments: vec![
                AlignedWord {
                    chinese: "你好".into(),
                    pinyin: "nǐ hǎo".into(),
                    translation: "bonjour".into(),
                },
                AlignedWord {
                    chinese: "！".into(),
                    pinyin: String::new(),
                    translation: String::new(),
                },
            ],
            vocabulary: vec![Word {
                chinese: "你好".into(),
                pinyin: "nǐ hǎo".into(),
                translation: "bonjour".into(),
            }],
            uncertainty: vec!["À confirmer".into()],
        };
        Library {
            notebooks: vec![
                Notebook {
                    id: "a".into(),
                    name: "Jeu".into(),
                },
                Notebook {
                    id: "b".into(),
                    name: "Autre".into(),
                },
            ],
            phrases: vec![Phrase {
                id: "p:fr".into(),
                notebook_id: "a".into(),
                capture_id: Some("p".into()),
                language: "fr".into(),
                script: Some("simplified".into()),
                entry,
                spoken_text: Some("你好！".into()),
            }],
            active_notebook: "a".into(),
            target_language: "fr".into(),
            ..Default::default()
        }
    }
    fn shown(reader: &Reader) -> Vec<&str> {
        let phrases = reader.phrases().map(|phrase| phrase.id.as_str());
        phrases.collect()
    }
    #[test]
    fn routing_search_language_and_live_refresh_keep_navigation() {
        let mut reader = Reader::default();
        reader.replace(fixture());
        assert_eq!(shown(&reader), ["p:fr"]);
        reader.update(Message::Search("nihao".into()));
        assert_eq!(shown(&reader), ["p:fr"]);
        reader.update(Message::Search("absent".into()));
        assert!(shown(&reader).is_empty());
        reader.update(Message::Search(String::new()));
        reader.update(Message::Language("en".into()));
        assert!(shown(&reader).is_empty());
        reader.update(Message::Notebook("b".into()));
        reader.replace(fixture());
        assert_eq!(reader.notebook, "b");
        assert_eq!(reader.language, "en");
        reader.update(Message::Dictionary);
        assert!(reader.dictionary);
        assert_eq!(reader.words().count(), 0);
    }
    #[test]
    fn only_words_of_an_exact_grouping_that_mean_something_can_be_kept() {
        let mut entry = fixture().phrases.remove(0).entry;
        assert_eq!(definition(&entry, 0), Some("bonjour"));
        // Punctuation has no meaning.
        assert_eq!(definition(&entry, 1), None);
        entry.segments[0].chinese = "您好".into();
        assert_eq!(definition(&entry, 0), None);
        entry.segments.clear();
        assert_eq!(definition(&entry, 0), None);
    }
}
