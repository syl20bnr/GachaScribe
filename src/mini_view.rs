//! The subtitle bar: the phrase, and beside it what a player reaches for.
use crate::{
    design::{GOLD, INK, column, fill, ink, percent, rgb, row, sides, veil},
    mini::{self, BAR_HEIGHT, Status},
    ui::{Application, Message},
};
use ueye::core::{
    recipes::Border,
    state::{StateSlot, StateStyle},
    theme::Paint,
    token::Corner,
};
use ueye::{prelude::*, primitives as p, tree::Side};

/// Below this, a pixel lets a click through to the game: what can be pressed
/// or scrolled keeps it at any opacity, too faint to see.
const TOUCHABLE: u8 = 3;

pub(crate) fn bounded_text(text: &str) -> String {
    let mut chars = text.chars();
    let mut value: String = chars.by_ref().take(1500).collect();
    if chars.next().is_some() {
        value.push('…');
    }
    value
}
/// A control of the bar: an icon outlined by the bar's own colour.
fn control(icon: Icon, key: &str, help: &str, message: Message) -> p::Pressable<Message> {
    p::Pressable::new(
        p::Panel::new(IconView::decorative(icon).size_points(17.0))
            .padding(7.0)
            .corners(Corner::from(10.0))
            .fill(
                StateStyle::from_base(veil(INK, 70))
                    .with(StateSlot::Hovered, veil(rgb(96, 88, 150), 190))
                    .with(StateSlot::Pressed, veil(rgb(120, 108, 180), 220)),
            ),
    )
    .key(key)
    .label(help)
    .tooltip(help)
    .on_press(message)
}
fn short_status(status: Status) -> &'static str {
    match status {
        Status::Idle | Status::Ready => "PRÊT",
        Status::Starting | Status::Recording => "ÉCOUTE",
        Status::Transcribing => "TEXTE",
        Status::Enriching => "TRADUCTION",
        Status::Queued => "EN FILE",
        Status::Paused => "PAUSE",
        Status::Error => "ERREUR",
        Status::Cancelled => "ANNULÉ",
    }
}
/// The record button, what goes on, and the sound heard.
fn listening(app: &Application) -> Element<Message> {
    let status = if app.hotkey_error {
        Status::Error
    } else {
        mini::status(&app.state)
    };
    let (r, g, b) = status.rgb();
    let active = app.state.recording || app.state.starting;
    let feedback = app
        .dictionary_feedback
        .as_ref()
        .map(|(text, _)| text.as_str());
    let label = match feedback {
        Some("AJOUTÉ") => "MOT GARDÉ",
        Some("DÉJÀ AJOUTÉ") => "DÉJÀ GARDÉ",
        Some(_) => "NON GARDÉ",
        None => short_status(status),
    };
    let help = match feedback {
        Some(text) if label == "NON GARDÉ" => text,
        _ => app.state.error.as_deref().unwrap_or(&app.state.message),
    };
    let record = p::Pressable::new(
        p::Panel::new(
            IconView::decorative(if active { Icon::Stop } else { Icon::Microphone })
                .size_points(20.0),
        )
        .padding(11.0)
        .corners(Corner::from(21.0))
        .content_color(ink(INK))
        .fill(
            StateStyle::from_base(Paint::from(ink(if active {
                rgb(255, 112, 132)
            } else {
                GOLD
            })))
            .with(StateSlot::Hovered, Paint::from(ink(rgb(255, 228, 176)))),
        ),
    )
    .key("bar-record")
    .label(if active { "Arrêter" } else { "Enregistrer" })
    .tooltip(format!(
        "{} · {}",
        if active { "Arrêter" } else { "Enregistrer" },
        app.config.hotkey
    ))
    .on_press(Message::Toggle);
    let silence = || ueye::audio::AudioFrame::new([0.0; 24], 0);
    let spectrum = AudioSpectrum::recording(
        "bar-spectrum",
        if app.state.spectrum.levels().is_empty() {
            silence()
        } else {
            app.state.spectrum.clone()
        },
    )
    .extent(24.0.into())
    .height(p::Length::Px(24.0))
    .width(p::Length::Px(84.0))
    .floor(0.0)
    .baseline(true)
    .color(ink(rgb(r, g, b)));
    row()
        .gap(12.0)
        .child(record)
        .child(Tooltipped::new(
            p::Stack::column()
                .width(p::Length::Px(84.0))
                .align(p::Align::Center)
                .gap(4.0)
                .child(
                    p::Label::new(label)
                        .size(11.0)
                        .weight(Weight::Semibold)
                        .color(ink(rgb(r, g, b)))
                        .outline(1.0, INK),
                )
                .child(spectrum),
            help,
        ))
        .into()
}
/// Where the bar stands, how it looks, and the way out of it: two rows.
fn controls(app: &Application) -> Element<Message> {
    let bottom = app.desktop.bar_bottom;
    let opacity = Popover::new("bar-background", "Fond")
        .open(app.opacity_open)
        .on_open_change(Message::BarOpacityOpen)
        .anchor(control(
            Icon::Eye,
            "bar-opacity-open",
            "Opacité du fond",
            Message::BarOpacityOpen(!app.opacity_open),
        ))
        .side(if bottom { Side::Top } else { Side::Bottom })
        .width(230.0)
        .child(percent(
            "bar-opacity",
            "Opacité du fond",
            app.desktop.bar_opacity,
            Message::BarOpacity,
        ));
    let (dock, dock_help) = if bottom {
        (Icon::ArrowUpToLine, "Placer en haut")
    } else {
        (Icon::ArrowDownToLine, "Placer en bas")
    };
    let (pin, pin_help) = if app.desktop.topmost {
        (Icon::PinOff, "Laisser d’autres fenêtres la couvrir")
    } else {
        (Icon::Pin, "Garder au-dessus du jeu")
    };
    let rows = |gap| p::Stack::row().gap(gap);
    p::Stack::column()
        .gap(6.0)
        .child(
            rows(6.0)
                .child(control(
                    Icon::Activity,
                    "bar-realtime",
                    if app.state.realtime {
                        "Arrêter les sous-titres en direct · Ctrl+F10"
                    } else {
                        "Sous-titres en direct · Ctrl+F10"
                    },
                    Message::Realtime,
                ))
                .child(control(
                    Icon::ExternalLink,
                    "bar-expand",
                    "Ouvrir la grande fenêtre",
                    Message::MiniMode(false),
                ))
                .child(control(
                    Icon::Close,
                    "bar-hide",
                    "Masquer · Ctrl+F9",
                    Message::HideWindow,
                )),
        )
        .child(
            rows(6.0)
                .child(control(
                    dock,
                    "bar-dock",
                    dock_help,
                    Message::BarDock(!bottom),
                ))
                .child(opacity)
                .child(control(pin, "bar-pin", pin_help, Message::MiniTopmost)),
        )
        .into()
}
pub fn view(app: &Application) -> Element<Message> {
    let opacity = (app.desktop.bar_opacity * 255.0).round() as u8;
    let bar = p::Panel::new(
        row()
            .width(fill())
            .height(fill())
            .gap(18.0)
            .child(listening(app))
            .child(column().fill(1.0).child(crate::subtitles::view(app)))
            .child(controls(app)),
    )
    .padding(sides(18.0, 8.0))
    .corners(Corner::from(22.0))
    .width(fill())
    .height(p::Length::Px(BAR_HEIGHT))
    .border(Border::all(1.0, veil(rgb(150, 138, 214), opacity / 3)))
    .fill(veil(rgb(15, 16, 34), opacity.max(TOUCHABLE)));
    let room = p::Stack::column().height(fill());
    let whole = column().height(fill()).gap(0.0);
    if app.desktop.bar_bottom {
        whole.child(room).child(bar).into()
    } else {
        whole.child(bar).child(room).into()
    }
}
