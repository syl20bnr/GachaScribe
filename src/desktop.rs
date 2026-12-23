//! Where the subtitle bar stands on a display, in its pixels.
use crate::mini;

/// The display's edge and the bar keep this many points between them.
const MARGIN: f32 = 14.0;
/// On a wide display the bar stays near the middle, where the eyes are.
const MAX_WIDTH: f32 = 1240.0;

/// A display: its pixels (left, top, right, bottom) without the taskbar, and
/// how many of them a point takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub area: [i32; 4],
    pub scale: f32,
}
/// A window's place: its top left pixel, and its size in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: [i32; 2],
    pub size: [f32; 2],
}
impl Place {
    /// The size in the pixels of a display with `scale` of them to the point.
    pub fn pixels(&self, scale: f32) -> [i32; 2] {
        self.size.map(|side| (side * scale).round() as i32)
    }
}
/// Where the bar's window stands: centered along the bottom or the top edge.
/// Its height includes the empty room its tooltips open in, away from the edge.
pub fn bar_place(display: Display, bottom: bool) -> Place {
    let Display { area, scale } = display;
    let points = |pixels: i32| pixels as f32 / scale;
    let width = (points(area[2] - area[0]) - 2.0 * MARGIN).clamp(1.0, MAX_WIDTH);
    let height = (mini::BAR_HEIGHT + mini::BAR_ROOM).min(points(area[3] - area[1]));
    let size = [width.floor(), height.floor()];
    let pixels = Place { at: [0; 2], size }.pixels(scale);
    let margin = (MARGIN * scale).round() as i32;
    Place {
        at: [
            area[0] + (area[2] - area[0] - pixels[0]) / 2,
            if bottom {
                area[3] - margin - pixels[1]
            } else {
                area[1] + margin
            },
        ],
        size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_is_centered_against_its_edge_on_any_display() {
        // Left of the primary display: negative pixels.
        let left = Display {
            area: [-1920, 0, 0, 1040],
            scale: 1.0,
        };
        let height = mini::BAR_HEIGHT + mini::BAR_ROOM;
        let place = bar_place(left, true);
        assert_eq!(place.size, [MAX_WIDTH, height]);
        assert_eq!(place.at, [-1580, 1040 - 14 - height as i32]);
        assert_eq!(bar_place(left, false).at, [-1580, 14]);
        // Twice the pixels to the point: the same points.
        let sharp = Display {
            area: [0, 0, 3840, 2080],
            scale: 2.0,
        };
        let place = bar_place(sharp, true);
        assert_eq!(place.size, [MAX_WIDTH, height]);
        assert_eq!(place.pixels(2.0), [2480, 2 * height as i32]);
        assert_eq!(place.at, [680, 2080 - 28 - 2 * height as i32]);
    }

    #[test]
    fn a_small_display_holds_the_whole_bar() {
        let small = Display {
            area: [0, 0, 800, 200],
            scale: 1.25,
        };
        let place = bar_place(small, false);
        assert_eq!(place.size, [612.0, 160.0]);
        assert!(place.at[0] >= 0 && place.at[0] + place.pixels(1.25)[0] <= 800);
    }
}
