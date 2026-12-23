//! Word blocks are measured together by Ueye; no character/syllable guessing.
use crate::{
    design::{self, CREAM, EMBER, GOLD, INK, JADE, LILAC, fill, ink, sides, veil},
    storage::{Clip, Entry},
    ui::{Application, Message},
};
use ueye::core::{
    primitives::Color,
    state::{StateSlot, StateStyle},
    theme::Paint,
    token::Corner,
};
use ueye::{prelude::*, primitives as p};

const WORDS: f32 = 32.0;
const PINYIN: f32 = 15.0;

pub fn valid_alignment(entry: &Entry) -> bool {
    !entry.segments.is_empty()
        && entry.segments.len() <= 256
        && entry.segments.iter().all(|word| {
            !word.chinese.is_empty()
                && word.chinese.chars().count() <= 64
                && word.pinyin.chars().count() <= 256
                && (!word.chinese.chars().any(char::is_alphanumeric)
                    || !word.pinyin.trim().is_empty())
        })
        && entry
            .segments
            .iter()
            .map(|word| word.chinese.as_str())
            .collect::<String>()
            == entry.chinese
}
/// One line over the game, outlined so that it reads on anything.
fn text(value: &str, size: f32, color: Color) -> p::Label<Message> {
    p::Label::new(crate::mini_view::bounded_text(value))
        .size(size)
        .line_height(1.2)
        .color(ink(color))
        .outline(1.4, INK)
        .wrap(p::Wrap::None)
        .max_lines(1)
        .overflow(p::Overflow::Ellipsis)
}
fn centered(value: &str, size: f32, color: Color) -> Tooltipped<Message> {
    Tooltipped::new(
        text(value, size, color)
            .width(fill())
            .align(p::TextAlign::Center),
        value,
    )
}
/// A word over its pronunciation. One that has a meaning can be kept.
fn word(app: &Application, clip: &Clip, entry: &Entry, index: usize) -> Element<Message> {
    let word = &entry.segments[index];
    let saved = app.dictionary.contains(clip, index);
    let group = p::Stack::column()
        .gap(0.0)
        .align(p::Align::Center)
        .child(text(&word.chinese, WORDS, if saved { JADE } else { CREAM }))
        .child(text(&word.pinyin, PINYIN, LILAC));
    let frame = |fill: StateStyle<Paint>| {
        p::Panel::new(group)
            .padding(sides(4.0, 1.0))
            .corners(Corner::from(8.0))
            .fill(fill)
    };
    if !word.chinese.chars().any(char::is_alphanumeric) {
        return frame(StateStyle::from_base(Paint::None)).into();
    }
    let meaning = crate::dictionary::meaning(entry, index);
    let shown = meaning.map_or_else(|| "Traduction indisponible".to_string(), short);
    let next = match (meaning, saved) {
        (None, _) => "Ce mot n’a pas de définition propre",
        (_, true) => "Dans le dictionnaire",
        _ => "Cliquer pour le garder",
    };
    p::Pressable::new(frame(
        StateStyle::from_base(Paint::None)
            .with(StateSlot::Hovered, veil(GOLD, 46))
            .with(StateSlot::Pressed, veil(GOLD, 78)),
    ))
    .key(format!("word-{}-{index}", clip.id))
    .label(format!("{} · {} · {shown}", word.chinese, word.pinyin))
    .tooltip(format!("{shown}\n{next}"))
    .selected(Some(saved))
    .on_press(Message::SaveGroup(clip.id.clone(), index))
    .into()
}
/// The start of a definition, on one line.
fn short(definition: &str) -> String {
    const LONGEST: usize = 48;
    let line = definition.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LONGEST {
        return line;
    }
    line.chars().take(LONGEST).chain(['…']).collect()
}
/// The latest phrase: its words over their pronunciation, then its meaning.
pub fn view(app: &Application) -> Element<Message> {
    let column = p::Stack::column().width(fill()).gap(4.0);
    let listening = app.state.realtime || app.state.recording || app.state.starting;
    // What failed before is history once the next capture is under way.
    let latest =
        crate::mini::latest(&app.state).filter(|clip| !(listening && clip.error.is_some()));
    let Some(clip) = latest else {
        return column
            .child(centered(
                if listening {
                    "J’écoute le jeu…"
                } else {
                    "Prêt à capturer"
                },
                26.0,
                CREAM,
            ))
            .child(centered(
                &format!("{} démarre et arrête la capture", app.config.hotkey),
                15.0,
                LILAC,
            ))
            .into();
    };
    let Some(entry) = &clip.entry else {
        let waiting = clip
            .error
            .clone()
            .unwrap_or_else(|| format!("{}…", crate::main_view::status(app).trim_end_matches('…')));
        let color = if clip.error.is_some() { EMBER } else { LILAC };
        return if clip.transcript.is_empty() {
            column.child(centered(&waiting, 22.0, color)).into()
        } else {
            column
                .child(centered(&clip.transcript, WORDS, CREAM))
                .child(centered(&waiting, 16.0, color))
                .into()
        };
    };
    let column = if valid_alignment(entry) {
        let words = (0..entry.segments.len()).map(|index| word(app, clip, entry, index));
        column.child(
            ScrollArea::new()
                .key(format!("words-{}", clip.id))
                .horizontal(true)
                .vertical(false)
                .width(fill())
                .child(
                    p::Stack::row()
                        .width(fill())
                        .justify(p::Justify::Center)
                        .gap(2.0)
                        .children(words),
                ),
        )
    } else {
        // Without reliable word groups the phrase stays whole: none is guessed.
        column
            .child(centered(&entry.chinese, WORDS, CREAM))
            .child(centered(&entry.pinyin, PINYIN, LILAC))
    };
    column
        .child(centered(
            &entry.translation,
            18.0,
            design::rgb(240, 241, 252),
        ))
        .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::AlignedWord;
    #[test]
    fn alignment_requires_exact_exhaustive_groups_and_real_pronunciation() {
        let mut entry:Entry=serde_json::from_str(r#"{"chinese":"你好！","pinyin":"Nǐ hǎo!","translation":"Bonjour !","vocabulary":[],"uncertainty":[]}"#).unwrap();
        assert!(!valid_alignment(&entry)); // Old notebooks retain plain text.
        entry.segments = vec![
            AlignedWord {
                chinese: "你好".into(),
                pinyin: "Nǐ hǎo".into(),
                translation: String::new(),
            },
            AlignedWord {
                chinese: "！".into(),
                pinyin: String::new(),
                translation: String::new(),
            },
        ];
        assert!(valid_alignment(&entry));
        entry.segments[0].pinyin.clear();
        assert!(!valid_alignment(&entry));
        entry.segments[0].pinyin = "Nǐ hǎo".into();
        entry.segments.pop();
        assert!(!valid_alignment(&entry));
    }
}
