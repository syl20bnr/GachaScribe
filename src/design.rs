//! GachaScribe's look: a night sky, gold for what is said and done, lilac for
//! how it is pronounced.
use crate::{shared::WindowProgram, storage::Phase, ui::Message};
use ueye::core::{
    primitives::{Color, ThemeMode},
    theme::{ColorRef, ColorRole, Paint, Space},
    token::{Corner, Insets},
};
use ueye::{prelude::*, primitives as p};
use ueye_iced::headless::HeadlessWindow;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r, g, b)
}
pub const GOLD: Color = rgb(241, 206, 142);
pub const CREAM: Color = rgb(255, 241, 214);
pub const LILAC: Color = rgb(205, 186, 246);
pub const JADE: Color = rgb(160, 229, 194);
pub const EMBER: Color = rgb(250, 178, 142);
/// What outlines the words over a game.
pub const INK: Color = rgb(6, 8, 18);

pub fn theme() -> ThemeConfig {
    let mut theme = ThemeConfig::default().with_name("Nuit astrale");
    let night = &mut theme.theme.palettes.dark;
    night.background = rgb(13, 14, 29);
    night.panel = rgb(18, 19, 38);
    night.surface = rgb(24, 25, 48);
    night.raised = rgb(34, 35, 64);
    night.well = rgb(10, 11, 23);
    night.border = rgb(43, 44, 76);
    night.border_strong = rgb(70, 69, 112);
    night.text = rgb(230, 230, 244);
    night.text_muted = rgb(163, 163, 196);
    night.text_faint = rgb(121, 121, 158);
    night.text_strong = Some(CREAM);
    theme.appearance.theme = ThemeMode::Dark;
    theme.appearance.primary = GOLD;
    theme.appearance.secondary = Some(rgb(178, 156, 240));
    theme.appearance.show_powered_by = false;
    theme
}
/// The bar's drawing surface: clear wherever the bar paints nothing.
pub fn bar_surface(program: WindowProgram, size: [f32; 2]) -> HeadlessWindow<WindowProgram> {
    let mut surface = HeadlessWindow::new(program, size.into(), theme());
    surface.set_transparent(true);
    surface.record_resolved(false);
    surface
}
pub fn ink(color: Color) -> ColorRef {
    ColorRef::Custom(color)
}
pub fn veil(color: Color, alpha: u8) -> Paint {
    Paint::from(ink(Color::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        alpha,
    )))
}
pub fn muted(text: impl Into<String>) -> p::Label<Message> {
    p::Label::new(text)
        .size(13.0)
        .color(ColorRef::Role(ColorRole::TextMuted))
}
/// A card's title.
pub fn title(text: impl Into<String>) -> Heading<Message> {
    Heading::new(text).font_size(16.0)
}
/// The small capitals above a title.
pub fn overline(text: impl Into<String>) -> p::Label<Message> {
    p::Label::new(text)
        .size(11.0)
        .weight(Weight::Semibold)
        .color(ink(GOLD))
}
pub fn fill() -> p::Length {
    p::Length::Fill(1.0)
}
pub fn column() -> p::Stack<Message> {
    p::Stack::column().width(fill())
}
pub fn row() -> p::Stack<Message> {
    p::Stack::row().align(p::Align::Center)
}
/// Takes the room its neighbours leave.
pub fn stretch() -> p::Stack<Message> {
    p::Stack::row().width(fill()).fill(1.0)
}
/// A card of the main window around `content`.
pub fn card(content: impl Into<Element<Message>>) -> p::Panel<Message> {
    p::Panel::new(content)
        .width(fill())
        .padding(20.0)
        .corners(Corner::from(16.0))
        .fill(Paint::from(ColorRef::Role(ColorRole::Surface)))
}
/// A panel's padding: `x` beside its content, `y` above and below it.
pub fn sides(x: f32, y: f32) -> Insets<Space> {
    Insets::xy(x.into(), y.into())
}
/// A slider over a share of one, read as a percentage.
pub fn percent(
    key: &'static str,
    label: &str,
    share: f32,
    message: fn(f64) -> Message,
) -> Slider<Message> {
    Slider::new(key, f64::from(share * 100.0).round(), 0.0..=100.0)
        .label(label)
        .step(1.0)
        .decimals(0)
        .suffix(" %")
        .on_change(move |value| message(value / 100.0))
}
/// A small button of one icon.
pub fn tool(icon: Icon, label: &str, message: Message) -> IconButton<Message> {
    IconButton::new(icon, label)
        .emphasis(ueye::core::theme::Emphasis::Ghost)
        .size(Size::Sm)
        .tooltip(label)
        .on_press(message)
}
pub fn phase(phase: &Phase) -> Badge<Message> {
    let (label, intent) = match phase {
        Phase::Queued => ("En attente", Intent::Neutral),
        Phase::Transcribing => ("Transcription", Intent::Info),
        Phase::Enriching => ("Traduction", Intent::Secondary),
        Phase::Ready => ("Ajoutée au carnet", Intent::Positive),
        Phase::Duplicate => ("Déjà au carnet", Intent::Neutral),
        Phase::Failed => ("Erreur", Intent::Warning),
        Phase::Cancelled => ("Annulée", Intent::Neutral),
    };
    Badge::new(label).intent(intent).size(Size::Sm)
}
/// How long ago `seconds` since the epoch was.
pub fn ago(seconds: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    elapsed(now.saturating_sub(seconds))
}
fn elapsed(seconds: u64) -> String {
    match seconds {
        0..60 => "à l’instant".into(),
        60..3_600 => format!("il y a {} min", seconds / 60),
        3_600..86_400 => format!("il y a {} h", seconds / 3_600),
        _ => format!("il y a {} j", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_is_told_in_its_largest_unit() {
        assert_eq!(super::elapsed(59), "à l’instant");
        assert_eq!(super::elapsed(3_599), "il y a 59 min");
        assert_eq!(super::elapsed(7_300), "il y a 2 h");
        assert_eq!(super::elapsed(200_000), "il y a 2 j");
    }
}
