//! The scene of the capture panel: the quill afloat over its circle of light,
//! and the star that twirls around it. Drawn the same on the desktop and in
//! the browser.
use crate::quill::{self, Picture, Pose};
use std::{rc::Rc, time::Duration};
use ueye::core::{
    primitives::Color,
    theme::{ColorRef, Paint, TintedColor},
};
use ueye::primitives::{
    CanvasMesh, CanvasPicture, CanvasVertex, DrawCmd, DrawingFrame, SizedDrawing,
};
fn color(r: u8, g: u8, b: u8) -> ColorRef {
    ColorRef::Custom(Color::from_rgb(r, g, b))
}
/// How often the star goes round, in turns a second.
const TURNS: f32 = 0.26;
/// How the scene reaches the screen.
#[derive(Clone, Copy)]
pub struct Painter {
    /// Turns the picture of a canvas of that size into what it draws.
    pub draw: fn(Picture, [f32; 2]) -> DrawCmd,
    /// The time from one picture to the next.
    pub every: Duration,
}
/// Moving, where the graphics card draws.
pub const LIVE: Painter = Painter {
    draw: mesh,
    every: Duration::from_millis(33),
};
pub struct AstralScene {
    pub recording: bool,
    /// Whether words stand on the left of the scene.
    pub words: bool,
    pub painter: Painter,
}
impl SizedDrawing for AstralScene {
    fn draw(&self, frame: &DrawingFrame) -> CanvasPicture {
        let [w, h] = frame.size;
        let t = frame.time as f32;
        let panel = DrawCmd::Rect {
            rect: [0.0, 0.0, w, h],
            radius: 24.0,
            fill: Paint::linear(color(22, 26, 50), color(48, 34, 84), 18.0),
            stroke: Some((1.0, Paint::from(color(86, 76, 118)))),
        };
        vec![panel, (self.painter.draw)(self.scene([w, h], t), [w, h])].into()
    }
}
impl AstralScene {
    fn scene(&self, [w, h]: [f32; 2], t: f32) -> Picture {
        // A pixel at 100 %, over which edges melt: finer displays only get a
        // softer edge.
        const SOFT: f32 = 1.0;
        let mut picture = Picture::default();
        let middle = [w * if self.words { 0.81 } else { 0.5 }, h * 0.455];
        let length = (h * 0.86).min(w * 0.5);
        let lively = if self.recording { 1.0 } else { 0.0 };
        // The light keeps within the panel's round corners.
        let wide = (w - middle[0]).min(middle[0]).min(length * 1.05);
        let light = [0.58, 0.44, 0.96, 0.46 + 0.10 * lively * (t * 2.4).sin()];
        picture.glow(middle, [wide, h * 0.46], light);
        for i in 0..26 {
            let x = ((i * 173 + 31) % 997) as f32 / 997.0 * w;
            let y = ((i * 117 + 43) % 293) as f32 / 293.0 * h;
            // None behind the words nor on the edges.
            if (self.words && x < w * 0.58) || !(8.0..w - 8.0).contains(&x) {
                continue;
            }
            if !(8.0..h - 8.0).contains(&y) {
                continue;
            }
            let shine = 0.55 + 0.45 * (t * (0.5 + 0.07 * (i % 5) as f32) + i as f32 * 1.9).sin();
            let size = if i % 5 == 0 { 5.5 } else { 2.4 };
            picture.star([x, y], size, 0.0, 0.25 + 0.6 * shine, SOFT);
        }
        let still = [middle[0] - length * 0.06, middle[1] + length * 0.475];
        // The higher the quill floats, the fainter the light under it.
        let near = 0.78 + 0.14 * (t * 0.9).sin() + 0.2 * lively;
        quill::circle(&mut picture, still, length * 0.40, t, near, SOFT);
        let mut pose = Pose::floating(middle, length, t);
        pose.breeze += 0.7 * lively;
        // While it listens a second star joins the first.
        let stars = if self.recording {
            &[0.0, 0.5][..]
        } else {
            &[0.0]
        };
        for front in [false, true] {
            for apart in stars {
                pose.magic(&mut picture, t * TURNS + 0.43 + apart, front, SOFT);
            }
            if !front {
                pose.quill(&mut picture, SOFT);
            }
        }
        picture
    }
}
fn mesh(picture: Picture, _: [f32; 2]) -> DrawCmd {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    DrawCmd::Mesh(Rc::new(CanvasMesh {
        vertices: picture
            .corners
            .iter()
            .map(|corner| CanvasVertex {
                position: corner.at,
                color: TintedColor::from(ColorRef::Custom(Color::from_rgba_unmultiplied(
                    byte(corner.ink[0]),
                    byte(corner.ink[1]),
                    byte(corner.ink[2]),
                    byte(corner.ink[3]),
                ))),
            })
            .collect(),
        indices: picture.triangles,
    }))
}
