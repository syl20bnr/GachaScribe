//! Word blocks are measured together by Ueye; no character/syllable guessing.
use crate::{
    design::{self, CREAM, EMBER, GOLD, INK, JADE, LILAC, fill, ink, sides, veil},
    plan::Draft,
    service::Snapshot,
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
const SINCE: f32 = 16.0;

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
/// What live subtitles show: a line and its meaning, and above it what was
/// said since. A line keeps its place until the next one has a meaning too,
/// so that there is time to read it.
#[derive(Debug, PartialEq)]
struct Said<'a> {
    since: String,
    line: Option<&'a Clip>,
}
impl<'a> Said<'a> {
    fn of(state: &'a Snapshot) -> Self {
        let lines = || {
            let ids = state.live.lines.iter().rev();
            ids.filter_map(|id| state.clip(id))
                .filter(|clip| !clip.transcript.is_empty())
        };
        // With no translation to come, the last words said are the line.
        let translated = |clip: &&Clip| {
            clip.entry.is_some()
                || draft(state, clip).is_some_and(|draft| !draft.translation.is_empty())
        };
        let line = lines()
            .find(|clip| state.waiting.is_some() || translated(clip))
            .or_else(|| lines().next());
        let mut since: Vec<&str> = lines()
            .take_while(|clip| line.is_some_and(|line| line.id != clip.id))
            .map(|clip| clip.transcript.as_str())
            .collect();
        since.reverse();
        since.push(&state.live.hearing);
        since.retain(|words| !words.is_empty());
        Self {
            since: since.join(" "),
            line,
        }
    }
}
fn draft<'a>(state: &'a Snapshot, clip: &Clip) -> Option<&'a Draft> {
    let mut drafts = state.drafts.iter();
    drafts
        .find(|(id, _)| *id == clip.id)
        .map(|(_, draft)| draft)
}
/// The end of `words`, which are the ones being said.
fn end(words: &str) -> String {
    const LONGEST: usize = 46;
    let count = words.chars().count();
    if count <= LONGEST {
        return words.into();
    }
    let kept = words.chars().skip(count - LONGEST);
    ['…'].into_iter().chain(kept).collect()
}
/// What Whisper still does before it can hear anything.
fn preparing(state: &Snapshot) -> Option<String> {
    use crate::inference::WhisperState;
    match &state.whisper {
        WhisperState::Loading { share: None } => Some("Whisper se charge…".into()),
        WhisperState::Loading { share: Some(share) } => {
            Some(format!("Whisper se prépare… {:.0} %", share * 100.0))
        }
        WhisperState::Tuning => Some("Whisper se prépare…".into()),
        _ => None,
    }
}
/// The bar's text: live subtitles, or the latest phrase.
pub fn view(app: &Application) -> Element<Message> {
    if app.state.realtime {
        return live(app);
    }
    let column = p::Stack::column().width(fill()).gap(4.0);
    let listening = app.state.recording || app.state.starting;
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
                &format!(
                    "{} démarre et arrête la capture · {} les sous-titres en direct",
                    app.config.hotkey,
                    crate::ui::LIVE_KEY
                ),
                15.0,
                LILAC,
            ))
            .into();
    };
    if clip.transcript.is_empty() && clip.entry.is_none() {
        let (waiting, color) = waiting(app, clip);
        return column.child(centered(&waiting, 22.0, color)).into();
    }
    column.child(phrase(app, clip)).into()
}
fn live(app: &Application) -> Element<Message> {
    let column = p::Stack::column().width(fill()).gap(4.0);
    let said = Said::of(&app.state);
    let Some(line) = said.line else {
        let preparing = preparing(&app.state);
        let words = match (&preparing, said.since.is_empty()) {
            (Some(preparing), _) => preparing.clone(),
            (None, true) => "J’écoute le jeu…".into(),
            (None, false) => end(&said.since),
        };
        let help = match preparing {
            Some(_) => "Les répliques entendues d’ici là s’écriront ensuite",
            None => "Les répliques s’écrivent ici, puis se traduisent",
        };
        return column
            .child(centered(&words, 26.0, CREAM))
            .child(centered(help, 15.0, LILAC))
            .into();
    };
    // Its place stays when nothing is said, so that the line does not move.
    column
        .child(
            centered(&end(&said.since), SINCE, GOLD)
                .key("since")
                .height(p::Length::Px(SINCE * 1.2)),
        )
        .child(phrase(app, line))
        .into()
}
/// What a phrase without a meaning waits for, or why it has none.
fn waiting(app: &Application, clip: &Clip) -> (String, Color) {
    if let Some(error) = &clip.error {
        return (error.clone(), EMBER);
    }
    if let Some(reason) = &app.state.waiting {
        return (reason.clone(), EMBER);
    }
    let status = match app.state.realtime {
        true => "Traduction",
        false => crate::main_view::status(app).trim_end_matches('…'),
    };
    (format!("{status}…"), LILAC)
}
/// A phrase: its words over their pronunciation, then its meaning.
fn phrase(app: &Application, clip: &Clip) -> Element<Message> {
    let column = p::Stack::column().width(fill()).gap(4.0);
    let meaning = design::rgb(240, 241, 252);
    let Some(entry) = &clip.entry else {
        let column = column.child(centered(&clip.transcript, WORDS, CREAM));
        let Some(draft) = draft(&app.state, clip) else {
            let (waiting, color) = waiting(app, clip);
            return column.child(centered(&waiting, 16.0, color)).into();
        };
        // The reading as it comes; its words can be kept once it is whole.
        return column
            .child(centered(&draft.pinyin, PINYIN, LILAC))
            .child(centered(&draft.translation, 18.0, meaning))
            .into();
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
        .child(centered(&entry.translation, 18.0, meaning))
        .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{AlignedWord, Settings};

    #[test]
    fn a_line_stays_until_the_next_one_has_a_meaning() {
        let root = tempfile::tempdir().unwrap();
        let settings = Settings::new(root.path());
        let mut state = Snapshot::empty();
        assert_eq!(Said::of(&state).line, None);
        state.live.hearing = "你就".into();
        assert_eq!(Said::of(&state).since, "你就");
        for (id, words) in [("a", "你就是死神"), ("silent", ""), ("b", "给你们看")] {
            let mut clip = Clip::new(root.path(), &settings);
            clip.id = id.into();
            clip.transcript = words.into();
            state.live.lines.push(id.into());
            state.clips_mut().push(clip);
        }
        state.live.hearing = "快跑".into();
        // Nothing is translated: the last line is shown at once.
        let shown = |state: &Snapshot| {
            let said = Said::of(state);
            (said.line.unwrap().id.clone(), said.since)
        };
        assert_eq!(shown(&state), ("b".into(), "快跑".into()));
        let meaning = |translation: &str| Draft {
            pinyin: String::new(),
            translation: translation.into(),
        };
        state.drafts = vec![("a".into(), meaning("Tu es"))];
        assert_eq!(shown(&state), ("a".into(), "给你们看 快跑".into()));
        state.drafts.push(("b".into(), meaning("")));
        assert_eq!(shown(&state).0, "a");
        state.drafts[1].1 = meaning("Re");
        assert_eq!(shown(&state), ("b".into(), "快跑".into()));
        // No meaning will come: the words go on alone.
        state.drafts.pop();
        state.waiting = Some("Connecter ChatGPT".into());
        assert_eq!(shown(&state), ("b".into(), "快跑".into()));
    }
    #[test]
    fn the_words_being_said_show_their_end() {
        assert_eq!(end("你好"), "你好");
        let long = "一".repeat(60) + "完";
        assert_eq!(end(&long).chars().count(), 47);
        assert!(end(&long).starts_with('…') && end(&long).ends_with('完'));
    }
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
