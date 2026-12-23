//! The subtitle bar over the game.
//!
//! Its window never takes the focus and is drawn on the processor: the
//! graphics card stays the game's. A click on a clear pixel reaches the window
//! beneath. Each system has its own window ([`Glass`]); what the bar does with
//! it is the same everywhere.
#[cfg(target_os = "linux")]
#[path = "overlay/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "overlay/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "overlay/windows.rs"]
mod system;

pub use system::*;

use crate::{
    desktop::{Display, Place, bar_place},
    instance::Ask,
    shared::{Shared, Window, WindowProgram},
    tray::Tray,
    ui::Message,
};
use anyhow::Result;
use std::time::{Duration, Instant};
use ueye_iced::headless::HeadlessWindow;

/// How often the bar moves while something on it does.
const FRAME: Duration = Duration::from_millis(33);
/// How long after the last change its transitions have all ended.
const SETTLED: Duration = Duration::from_millis(1200);

/// What happened to the bar's window, in its own pixels.
#[derive(Clone, Copy, Debug)]
enum Input {
    Moved(i32, i32),
    Left,
    Pressed(i32, i32),
    Released(i32, i32),
    Wheel(f32),
    Changed,
    /// A second launch asks this one for something.
    #[cfg_attr(not(windows), allow(dead_code, reason = "it comes by a socket"))]
    Asked(Ask),
    Frame,
    Displays,
}

/// The system's window the bar is seen through.
trait Glass {
    /// The display showing the window the person works in: the game's.
    fn display(&mut self) -> Result<Display>;
    /// Makes room for the bar at `place`; it shows with the first picture.
    fn open(&mut self, display: Display, place: Place) -> Result<()>;
    /// Shows `drawn`, rows of RGBA already multiplied by their alpha.
    fn present(&mut self, drawn: &[u8]);
    fn close(&mut self);
    /// Keeps the window over the others, or lets them cover it.
    fn raise(&mut self, topmost: bool);
    /// Whether [`Input::Frame`] is wanted, one every [`FRAME`].
    fn pace(&mut self, moving: bool);
    /// Shows a hand over what can be pressed.
    fn pointer(&mut self, hand: bool);
}

/// The parts of a picture that are not clear, as [left, top, right, bottom]:
/// where the pointer is the bar's.
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "the system reads the pixels, or the pointer is asked for"
    )
)]
fn solid(drawn: &[u8], width: usize) -> Vec<[i32; 4]> {
    let mut parts: Vec<[i32; 4]> = Vec::new();
    // The parts the row above ends on: a row like it makes them taller.
    let mut above = 0..0;
    for (y, row) in drawn.chunks_exact(width.max(1) * 4).enumerate() {
        let mut spans: Vec<[i32; 2]> = Vec::new();
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            let x = x as i32;
            match spans.last_mut() {
                _ if pixel[3] == 0 => {}
                Some(span) if span[1] == x => span[1] = x + 1,
                _ => spans.push([x, x + 1]),
            }
        }
        let y = y as i32;
        let alike = above.len() == spans.len()
            && parts[above.clone()]
                .iter()
                .zip(&spans)
                .all(|(part, span)| [part[0], part[2]] == *span);
        if alike {
            for part in &mut parts[above.clone()] {
                part[3] = y + 1;
            }
        } else {
            let first = parts.len();
            parts.extend(spans.iter().map(|[left, right]| [*left, y, *right, y + 1]));
            above = first..parts.len();
        }
    }
    parts
}

/// The bar while it is shown.
struct Shown {
    surface: HeadlessWindow<WindowProgram>,
    display: Display,
    place: Place,
    /// How many frames of the surface the screen has seen.
    frames: Option<u64>,
    /// When its clock was last moved on, and when it may stand still.
    moved: Instant,
    settles: Instant,
}
struct Bar<G: Glass> {
    shared: Shared,
    glass: G,
    tray: Option<Tray>,
    shown: Option<Shown>,
    topmost: bool,
    recording: bool,
}
impl<G: Glass> Bar<G> {
    /// The bar behind `glass`, and the tray's icon, which lives on its thread.
    fn new(shared: Shared, glass: G) -> Self {
        let tray = Tray::new(shared.clone())
            .inspect_err(|error| {
                shared.lock().notice = format!("Zone de notification indisponible : {error:#}");
            })
            .ok();
        Self {
            shared,
            glass,
            tray,
            shown: None,
            topmost: true,
            recording: false,
        }
    }
    /// Takes in what happened and shows what came of it; false once the
    /// application quits.
    fn turn(&mut self, inputs: Vec<Input>) -> bool {
        for input in inputs {
            self.hear(input);
        }
        if self.shared.lock().quitting {
            self.hide();
            // The icon would otherwise stay until the pointer passes over it.
            self.tray = None;
            return false;
        }
        self.reconcile();
        self.present();
        true
    }
    fn hear(&mut self, input: Input) {
        use iced::{Event, mouse};
        match input {
            Input::Asked(ask) => return self.shared.act(None, ask.message()),
            // Found again where the display now is.
            Input::Displays => return self.hide(),
            _ => {}
        }
        let Some(shown) = &mut self.shown else { return };
        let now = Instant::now();
        shown.surface.advance(now - shown.moved);
        shown.moved = now;
        // While recording, the meter's changes come at a steady pace: each is a
        // frame, and drawing between them would take from the game.
        let meter = self.recording && matches!(input, Input::Changed);
        if !meter && !matches!(input, Input::Frame) {
            shown.settles = now + SETTLED;
        }
        let scale = shown.display.scale;
        let moved = |x: i32, y: i32| mouse::Event::CursorMoved {
            position: iced::Point::new(x as f32 / scale, y as f32 / scale),
        };
        // A press says where it is: the bar may have come under a pointer
        // that has not moved since.
        let events = match input {
            Input::Moved(x, y) => [Some(moved(x, y)), None],
            Input::Left => [Some(mouse::Event::CursorLeft), None],
            Input::Pressed(x, y) => [
                Some(moved(x, y)),
                Some(mouse::Event::ButtonPressed(mouse::Button::Left)),
            ],
            Input::Released(x, y) => [
                Some(moved(x, y)),
                Some(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            // The words scroll sideways.
            Input::Wheel(lines) => [
                Some(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: lines, y: 0.0 },
                }),
                None,
            ],
            Input::Changed => {
                shown.surface.dispatch().send(Message::Refresh);
                shown.surface.wake();
                return;
            }
            Input::Frame | Input::Asked(_) | Input::Displays => return,
        };
        for event in events.into_iter().flatten() {
            shown.surface.send(&Event::Mouse(event));
        }
        let hand = shown.surface.mouse_interaction() == mouse::Interaction::Pointer;
        self.glass.pointer(hand);
    }
    /// Shows, moves or hides the bar as the application now has it.
    fn reconcile(&mut self) {
        let (wanted, bottom, topmost, recording) = {
            let app = self.shared.lock();
            (
                app.bar_shown,
                app.desktop.bar_bottom,
                app.desktop.topmost,
                app.state.recording || app.state.starting,
            )
        };
        if let Some(tray) = &mut self.tray {
            tray.show(recording);
        }
        if self.recording != recording {
            self.recording = recording;
            if let Some(shown) = &mut self.shown {
                shown.settles = Instant::now() + SETTLED;
            }
        }
        if !wanted {
            return self.hide();
        }
        if topmost != self.topmost {
            self.topmost = topmost;
            self.glass.raise(topmost);
        }
        if let Some(shown) = &mut self.shown {
            let place = bar_place(shown.display, bottom);
            if place != shown.place {
                shown.place = place;
                shown.frames = None;
                if let Err(error) = self.glass.open(shown.display, place) {
                    eprintln!("BAR_ERROR {error:#}");
                }
            }
            self.glass.pace(Instant::now() < shown.settles);
            return;
        }
        if let Err(error) = self.show(bottom) {
            let mut app = self.shared.lock();
            app.bar_shown = false;
            app.notice = format!("{error:#}");
        }
    }
    fn show(&mut self, bottom: bool) -> Result<()> {
        let display = self.glass.display()?;
        let place = bar_place(display, bottom);
        self.glass.open(display, place)?;
        let program = WindowProgram {
            shared: self.shared.clone(),
            window: Window::Bar,
        };
        let now = Instant::now();
        self.shown = Some(Shown {
            surface: crate::design::bar_surface(program, place.size),
            display,
            place,
            frames: None,
            moved: now,
            settles: now + SETTLED,
        });
        self.glass.pace(true);
        Ok(())
    }
    fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.glass.pace(false);
            self.glass.close();
        }
    }
    /// Puts the surface's last frame on screen, when the screen has not seen it.
    fn present(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let stats = shown.surface.frame_stats();
        let frames = stats.ui_pass_count + stats.paint_only_frame_count;
        if shown.frames.replace(frames) != Some(frames) {
            let drawn = shown.surface.screenshot_at_scale(shown.display.scale);
            self.glass.present(&drawn);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::solid;

    #[test]
    fn the_pointer_is_the_bars_only_where_it_is_painted() {
        // Two rows alike, one apart, one clear.
        let rows = ["xx..x", "xx..x", ".xxx.", "....."];
        let drawn: Vec<u8> = rows
            .iter()
            .flat_map(|row| row.bytes())
            .flat_map(|pixel| [0, 0, 0, if pixel == b'x' { 9 } else { 0 }])
            .collect();
        let parts = [[0, 0, 2, 2], [4, 0, 5, 2], [1, 2, 4, 3]];
        assert_eq!(solid(&drawn, 5), parts);
        assert!(solid(&[0; 80], 5).is_empty());
    }
}
