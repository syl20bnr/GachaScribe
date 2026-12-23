//! The main window: where to go on the left, the page on the right.
use crate::{
    APP_NAME,
    design::{
        self, CREAM, EMBER, GOLD, LILAC, card, column, fill, ink, muted, overline, row, sides,
        stretch, title, tool,
    },
    inference::WhisperState,
    mini::{self, Status},
    storage::{Clip, Phase},
    ui::{Application, Message, Page},
};
use std::sync::Arc;
use ueye::core::theme::{ColorRef, ColorRole, Emphasis, Paint};
use ueye::{prelude::*, primitives as p};

const SHOWN_PHRASES: usize = 50;
const NARROW: p::Breakpoint = p::Breakpoint { below: 720.0 };

/// How wide a page's content grows: lines stay short enough to read.
const WIDEST: f32 = 1120.0;

pub fn view(app: &Application) -> Element<Message> {
    let content = match app.page {
        Page::Home => home(app),
        Page::Phrases => phrases(app),
        Page::Dictionary => crate::dictionary::view(app),
        Page::Settings => crate::settings_view::view(app),
        Page::About => crate::update_view::view(app),
    };
    let mut page = column().gap(16.0);
    if !app.notice.is_empty() {
        page = page.child(notice(&app.notice));
    }
    p::Stack::row()
        .width(fill())
        .height(fill())
        .child(sidebar(app))
        .child(
            column().fill(1.0).height(fill()).child(top(app)).child(
                ScrollArea::new()
                    .key(format!("page-{:?}", app.page))
                    .width(fill())
                    .height(fill())
                    .child(
                        p::Panel::new(page.child(content).max_width(WIDEST))
                            .fill(Paint::None)
                            .width(fill())
                            .padding(sides(28.0, 8.0)),
                    ),
            ),
        )
        .into()
}
pub fn logo(side: f32) -> Element<Message> {
    static LOGO: &[u8] = include_bytes!("../assets/brand/gachascribe-small.png");
    static SHARED: std::sync::LazyLock<Arc<[u8]>> = std::sync::LazyLock::new(|| LOGO.into());
    p::Image::new(ImageSource::Bytes {
        name: "gachascribe-small.png".into(),
        mime: "image/png".into(),
        bytes: SHARED.clone(),
    })
    .width(p::Length::Px(side))
    .height(p::Length::Px(side))
    .into()
}
fn sidebar(app: &Application) -> Element<Message> {
    let entry = |page, label: &str, icon, count: usize| {
        let entry = NavItem::new(label)
            .key(format!("go-{page:?}"))
            .icon(icon)
            .selected(app.page == page)
            .glide_group("pages")
            .on_press(Message::Go(page));
        match count {
            0 => entry,
            count => entry.badge(count.to_string()),
        }
    };
    let pages = column()
        .gap(4.0)
        .child(entry(Page::Home, "Accueil", Icon::Home, 0))
        .child(entry(
            Page::Phrases,
            "Répliques",
            Icon::Message,
            app.state.clips.len(),
        ))
        .child(entry(
            Page::Dictionary,
            "Dictionnaire",
            Icon::BookOpen,
            app.dictionary.words.len(),
        ))
        .child(entry(Page::Settings, "Réglages", Icon::Settings, 0))
        .child(
            p::Panel::new(Divider::new())
                .fill(Paint::None)
                .width(fill())
                .padding(sides(8.0, 6.0)),
        )
        .child(entry(Page::About, "À propos", Icon::Info, 0));
    let brand = row().gap(10.0).child(logo(34.0)).child(
        Heading::new(APP_NAME)
            .family(FontRole::Serif)
            .font_size(20.0)
            .color(ink(CREAM)),
    );
    SideBar::new("navigation")
        .title(APP_NAME)
        .title_visible(false)
        .size(232.0)
        .header(p::Panel::new(brand).fill(Paint::None).padding(8.0))
        .navigation(pages)
        .footer(
            crate::update_view::reminder(app).child(whisper_line(app)).child(
                Button::new("Sous-titres sur le jeu")
                    .icon(Icon::FrameCorners)
                    .emphasis(Emphasis::Soft)
                    .size(Size::Sm)
                    .full_width(true)
                    .tooltip("Remplacer cette fenêtre par la barre de sous-titres · Ctrl+F9 l’affiche à tout moment")
                    .on_press(Message::MiniMode(true)),
            ),
        )
        .into()
}
/// What Whisper is doing, in a line.
fn whisper_line(app: &Application) -> Element<Message> {
    let (label, intent, pulsing) = match &app.state.whisper {
        WhisperState::Asleep => ("Whisper prêt".to_string(), Intent::Positive, false),
        WhisperState::Ready { .. } => ("Whisper chargé".into(), Intent::Positive, false),
        WhisperState::Missing { .. } => ("Whisper à installer".into(), Intent::Warning, false),
        WhisperState::Loading { share: Some(share) } => (
            format!("Chargement · {:.0} %", share * 100.0),
            Intent::Info,
            true,
        ),
        WhisperState::Loading { share: None } => ("Chargement…".into(), Intent::Info, true),
        WhisperState::Tuning => ("Première préparation…".into(), Intent::Info, true),
        _ => ("Installation…".into(), Intent::Info, true),
    };
    StatusDot::new(label)
        .intent(intent)
        .pulsing(pulsing)
        .size(Size::Sm)
        .into()
}
fn top(app: &Application) -> Element<Message> {
    let (name, about) = match app.page {
        Page::Home => ("Accueil", "Capturer, lire, retenir"),
        Page::Phrases => (
            "Répliques",
            "Ce que le jeu a dit, du plus récent au plus ancien",
        ),
        Page::Dictionary => ("Dictionnaire", "Les mots gardés depuis les répliques"),
        Page::Settings => ("Réglages", "Capture, transcription, traduction"),
        Page::About => ("À propos", "La version, son auteur et les mises à jour"),
    };
    p::Panel::new(
        p::Stack::column()
            .gap(2.0)
            .child(Heading::new(name).font_size(22.0).color(ink(CREAM)))
            .child(muted(about)),
    )
    .window_titlebar(true)
    .fill(Paint::None)
    .width(fill())
    .padding(sides(28.0, 14.0))
    .into()
}
fn notice(text: &str) -> Element<Message> {
    card(
        row()
            .width(fill())
            .gap(12.0)
            .child(IconView::decorative(Icon::Info).size_points(18.0))
            .child(p::Label::new(text).size(14.0).width(fill()).fill(1.0))
            .child(tool(Icon::Close, "Fermer", Message::DismissNotice)),
    )
    .padding(12.0)
    .key("notice")
    .into()
}
pub fn status(app: &Application) -> &'static str {
    match mini::status(&app.state) {
        Status::Recording if app.state.realtime => "Sous-titres en direct",
        Status::Recording => "Enregistrement",
        Status::Starting => "Démarrage…",
        Status::Transcribing => "Transcription…",
        Status::Enriching => "Traduction…",
        Status::Queued => "En attente",
        Status::Paused => "Traitement en pause",
        Status::Error => "Une réplique demande votre attention",
        _ => "Prêt à capturer",
    }
}
fn home(app: &Application) -> Element<Message> {
    let mut page = column().gap(16.0).child(hero(app));
    if app.whisper_missing() || app.state.whisper.installing() {
        page = page.child(card(crate::settings_view::whisper_install(app)));
    }
    if let Some(error) = &app.state.error {
        page = page.child(card(p::Label::new(error).size(14.0).color(ink(EMBER))));
    } else if let Some(reason) = &app.state.waiting {
        let waits = format!("La traduction est en attente. {reason}");
        page = page.child(card(p::Label::new(waits).size(14.0).color(ink(EMBER))));
    }
    // Side by side, both columns end where the taller one does.
    page.child(
        p::Stack::row()
            .width(fill())
            .align(p::Align::Stretch)
            .responsive(NARROW)
            .gap(16.0)
            .child(column().fill(1.7).child(latest(app).height(fill())))
            .child(
                column()
                    .fill(1.0)
                    .gap(16.0)
                    .child(notebooks(app))
                    .child(language(app).height(fill())),
            ),
    )
    .into()
}
fn hero(app: &Application) -> Element<Message> {
    const HEIGHT: f32 = 236.0;
    let active = app.state.recording || app.state.starting;
    let (r, g, b) = mini::status(&app.state).rgb();
    let state = row().gap(12.0).child(
        p::Label::new(status(app))
            .size(13.0)
            .weight(Weight::Semibold)
            .color(ink(design::rgb(r, g, b))),
    );
    let state = if active {
        state.child(
            AudioSpectrum::recording("home-spectrum", app.state.spectrum.clone())
                .extent(20.0.into())
                .height(p::Length::Px(20.0))
                .width(p::Length::Px(150.0))
                .floor(0.0)
                .baseline(true)
                .color(ink(GOLD)),
        )
    } else {
        state
    };
    // One button stops whichever is under way.
    let mut actions = row().gap(10.0).child(
        Button::new(match (active, app.state.realtime) {
            (true, true) => "Arrêter les sous-titres",
            (true, false) => "Arrêter",
            _ => "Enregistrer",
        })
        .key("record")
        .icon(if active { Icon::Stop } else { Icon::Microphone })
        .intent(if active {
            Intent::Danger
        } else {
            Intent::Primary
        })
        .on_press(Message::Toggle),
    );
    if !active {
        actions = actions.child(
            Button::new("Sous-titres en direct")
                .key("live")
                .icon(Icon::Activity)
                .emphasis(Emphasis::Soft)
                .intent(Intent::Secondary)
                .tooltip(format!(
                    "Écoute le jeu sans arrêt : chaque réplique s’écrit et se traduit dans la barre · {}",
                    crate::ui::LIVE_KEY
                ))
                .on_press(Message::Realtime),
        );
    }
    let actions = actions.child(tool(
        if app.state.paused {
            Icon::Play
        } else {
            Icon::Pause
        },
        if app.state.paused {
            "Reprendre transcriptions et traductions"
        } else {
            "Mettre transcriptions et traductions en pause"
        },
        Message::Pause,
    ));
    let shortcut = match app.state.realtime {
        true => crate::ui::LIVE_KEY,
        false => &app.config.hotkey,
    };
    let copy = p::Stack::column()
        .gap(12.0)
        .child(overline("SON DU JEU"))
        .child(
            Heading::new(if active {
                "J’écoute le jeu"
            } else {
                "Capturer une réplique"
            })
            .family(FontRole::Serif)
            .font_size(30.0)
            .color(ink(CREAM)),
        )
        .child(state)
        .child(actions)
        .child(
            row()
                .gap(8.0)
                .child(Kbd::chord(shortcut.split('+')).size(Size::Sm))
                .child(muted("démarre puis arrête, même en jeu")),
        );
    p::Stack::z()
        .width(fill())
        .child(
            p::Canvas::sized(
                crate::art::AstralScene {
                    recording: active,
                    words: true,
                    painter: app.painter,
                },
                u64::from(active),
            )
            .animate(app.painter.every)
            .decorative()
            .width(fill())
            .height(p::Length::Px(HEIGHT)),
        )
        .child(
            p::Panel::new(copy)
                .width(fill())
                .height(p::Length::Px(HEIGHT))
                .fill(Paint::None)
                .padding(28.0),
        )
        .into()
}
fn latest(app: &Application) -> p::Panel<Message> {
    // As high as the notebook's heading beside it, with or without its button.
    let heading = row()
        .width(fill())
        .height(p::Length::Px(32.0))
        .gap(8.0)
        .child(title("Dernière réplique"))
        .child(stretch());
    let Some(clip) = mini::latest(&app.state) else {
        return card(
            column().gap(12.0).child(heading).child(
                EmptyState::new()
                    .icon(Icon::Sparkles)
                    .title("Aucune réplique pour l’instant")
                    .description("Lancez un dialogue, puis enregistrez-le : le texte, le pinyin et la traduction arrivent ici."),
            ),
        );
    };
    let heading = heading.child(
        Button::new("Toutes")
            .trailing_icon(Icon::ArrowRight)
            .emphasis(Emphasis::Ghost)
            .size(Size::Sm)
            .on_press(Message::Go(Page::Phrases)),
    );
    card(column().gap(14.0).child(heading).child(phrase(clip, 30.0)))
}
/// What a clip says, how, and what it means, with what can be done with it.
fn phrase(clip: &Clip, size: f32) -> Element<Message> {
    let mut lines = column().gap(8.0).child(
        row()
            .width(fill())
            .gap(8.0)
            .child(design::phase(&clip.phase))
            .child(
                muted(format!(
                    "{} · {}",
                    design::ago(clip.created),
                    clip.notebook
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                ))
                .size(12.0),
            )
            .child(stretch())
            .child(actions(clip)),
    );
    if clip.transcript.is_empty() {
        lines = lines.child(muted("Son enregistré, texte à venir").size(15.0));
    } else {
        lines = lines.child(
            p::Label::new(&clip.transcript)
                .size(size)
                .line_height(1.3)
                .color(ink(CREAM))
                .selectable(true),
        );
    }
    if let Some(entry) = &clip.entry {
        lines = lines
            .child(
                p::Label::new(&entry.pinyin)
                    .size(15.0)
                    .color(ink(LILAC))
                    .selectable(true),
            )
            .child(
                p::Label::new(&entry.translation)
                    .size(16.0)
                    .selectable(true),
            );
        for note in &entry.uncertainty {
            lines = lines.child(muted(note).size(12.0));
        }
    }
    if let Some(error) = &clip.error {
        lines = lines.child(p::Label::new(error).size(13.0).color(ink(EMBER)));
    }
    lines.into()
}
fn actions(clip: &Clip) -> Element<Message> {
    let actions = row().gap(2.0).child(tool(
        Icon::Volume,
        "Écouter l’enregistrement",
        Message::OpenAudio(clip.audio.clone()),
    ));
    match clip.phase {
        Phase::Ready | Phase::Duplicate => actions,
        Phase::Failed | Phase::Cancelled => actions.child(tool(
            Icon::Refresh,
            "Réessayer",
            Message::Retry(clip.id.clone()),
        )),
        _ => actions.child(tool(
            Icon::Close,
            "Annuler",
            Message::Cancel(clip.id.clone()),
        )),
    }
    .into()
}
fn notebooks(app: &Application) -> Element<Message> {
    let mut list = column().gap(4.0);
    for path in &app.config.notebooks {
        let active = *path == app.config.notebook;
        list = list.child(
            NavItem::new(path.file_stem().unwrap_or_default().to_string_lossy())
                .key(format!("notebook-{}", path.display()))
                .icon(if active { Icon::BookOpen } else { Icon::Book })
                .selected(active)
                .size(Size::Sm)
                .on_press(Message::Activate(path.clone())),
        );
    }
    card(
        column()
            .gap(12.0)
            .child(
                row()
                    .width(fill())
                    .gap(2.0)
                    .child(title("Carnet"))
                    .child(stretch())
                    .child(tool(Icon::Plus, "Nouveau carnet", Message::NewNotebook))
                    .child(tool(
                        Icon::Download,
                        "Importer une copie d’un carnet HTML",
                        Message::ImportNotebook,
                    )),
            )
            .child(list)
            .child(
                Button::new("Lire dans le navigateur")
                    .icon(Icon::ExternalLink)
                    .emphasis(Emphasis::Soft)
                    .size(Size::Sm)
                    .full_width(true)
                    .on_press(Message::OpenNotebook),
            ),
    )
    .into()
}
fn language(app: &Application) -> p::Panel<Message> {
    card(
        column().gap(12.0).child(title("Traduire en")).child(
            SegmentedControl::new(
                "translation-language",
                [
                    ("fr", "FR"),
                    ("en", "EN"),
                    ("de", "DE"),
                    ("es", "ES"),
                    ("ja", "JA"),
                ]
                .map(|(key, label)| Choice::new(key, label)),
            )
            .size(Size::Sm)
            .selected(app.config.language.clone())
            .on_select(|key| Message::Language(key.as_str().into())),
        ),
    )
}
fn phrases(app: &Application) -> Element<Message> {
    if app.state.clips.is_empty() {
        return card(
            EmptyState::new()
                .icon(Icon::Message)
                .title("Aucune réplique")
                .description("Celles que vous enregistrez arrivent ici, avec leur son."),
        )
        .into();
    }
    let mut list = column().gap(12.0);
    for clip in app.state.clips.iter().rev().take(SHOWN_PHRASES) {
        list = list.child(card(phrase(clip, 24.0)).key(clip.id.clone()));
    }
    if app.state.clips.len() > SHOWN_PHRASES {
        list = list.child(muted(format!(
            "Les {SHOWN_PHRASES} dernières répliques. Le carnet les garde toutes."
        )));
    }
    list.into()
}
/// A line of a settings card: what it sets, then the control.
pub fn setting(name: &str, about: &str, control: impl Into<Element<Message>>) -> Element<Message> {
    column()
        .gap(6.0)
        .child(p::Label::new(name).size(14.0).weight(Weight::Medium))
        .child(control)
        .child(
            p::Label::new(about)
                .size(12.0)
                .color(ColorRef::Role(ColorRole::TextFaint)),
        )
        .into()
}
