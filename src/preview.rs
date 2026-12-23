//! `--preview`: a window's picture, drawn on the processor. No window opens,
//! nothing is heard, and the data is a fixture's in a folder of its own.
use crate::{
    art::Painter,
    design, desktop,
    main_window::SIZE,
    mini,
    quill::Picture,
    settings_view::Section,
    shared::{Shared, Window, WindowProgram},
    storage,
    ui::{Application, Message, Page},
};
use anyhow::{Context, Result, ensure};
use iced::{Event, Point, mouse};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use ueye::{
    prelude::ImageSource,
    primitives::{CanvasImage, DrawCmd},
};
use ueye_iced::headless::HeadlessWindow;

/// The preview's part of the command line.
pub struct Preview<'a> {
    arguments: &'a [String],
    pub output: PathBuf,
}
impl<'a> Preview<'a> {
    /// The preview `arguments` ask for, if they do.
    pub fn asked(arguments: &'a [String]) -> Option<Self> {
        let output = value(arguments, "--preview")?.into();
        Some(Self { arguments, output })
    }
    pub fn has(&self, flag: &str) -> bool {
        self.arguments.iter().any(|argument| argument == flag)
    }
    pub fn value(&self, flag: &str) -> Option<&'a str> {
        value(self.arguments, flag)
    }
    fn point(&self, flag: &str) -> Option<Point> {
        let at = self
            .arguments
            .iter()
            .position(|argument| argument == flag)?;
        let read = |offset: usize| self.arguments.get(at + offset)?.parse().ok();
        Some(Point::new(read(1)?, read(2)?))
    }
    fn number(&self, flag: &str) -> Option<f32> {
        self.value(flag)?.parse().ok()
    }
    /// Puts `app` in the state asked for.
    fn stage(&self, app: &mut Application) -> Result<()> {
        app.read_only = true;
        app.painter = Painter {
            draw: painted,
            every: Duration::from_secs(3600),
        };
        app.desktop.mini = self.has("--mini");
        app.desktop.bar_bottom = !self.has("--bar-top");
        if let Some(opacity) = self.number("--preview-bar-opacity") {
            app.desktop.bar_opacity = opacity;
            app.desktop.sanitize();
        }
        app.opacity_open = self.has("--preview-opacity-open");
        if let Some(state) = self.value("--preview-state") {
            mini::preview_fixture(app, state);
        }
        if let Some(whisper) = self.value("--preview-whisper") {
            app.service.snapshot.lock().unwrap().whisper = mini::preview_whisper(whisper);
        }
        if let Some(audio) = self.value("--preview-audio") {
            mini::preview_audio(app, Path::new(audio))?;
        }
        if let Some(update) = self.value("--preview-update") {
            app.updates.status = crate::update_view::preview(update)?;
        }
        app.page = match self.value("--preview-page") {
            Some("phrases") => Page::Phrases,
            Some("dictionary") => Page::Dictionary,
            Some("settings") => Page::Settings,
            Some("update") => Page::Update,
            None | Some("home") => Page::Home,
            Some(page) => anyhow::bail!("Page inconnue : {page}"),
        };
        if let Some(section) = self.value("--preview-section") {
            app.section = Section::from_key(section).context("Onglet inconnu")?;
        }
        if self.has("--preview-words") {
            mini::preview_fixture(app, "ready");
            app.tick();
            let id = mini::latest(&app.state).context("fixture")?.id.clone();
            for word in [0, 2, 3, 4, 5] {
                app.update(Message::SaveGroup(id.clone(), word));
            }
            app.dictionary_feedback = None;
        }
        app.dictionary_query = self
            .value("--preview-dictionary-query")
            .unwrap_or_default()
            .into();
        app.tick();
        Ok(())
    }
    /// Draws `app` as asked and saves the picture.
    ///
    /// # Errors
    ///
    /// An argument that means nothing, or a file that cannot be written.
    pub fn draw(&self, mut app: Application) -> Result<()> {
        self.stage(&mut app)?;
        let scale = self.number("--preview-scale").unwrap_or(1.0);
        ensure!((0.5..=4.0).contains(&scale), "Échelle entre 0,5 et 4");
        let mini = app.desktop.mini;
        let size = match self.value("--preview-size") {
            Some(size) => {
                let (width, height) = size.split_once('x').context("Taille : LARGEURxHAUTEUR")?;
                [width.parse()?, height.parse()?]
            }
            None => SIZE.into(),
        };
        let size = if mini {
            // The bar as it stands on a display of that size.
            let display = desktop::Display {
                area: [0, 0, (size[0] * scale) as i32, (size[1] * scale) as i32],
                scale,
            };
            desktop::bar_place(display, app.desktop.bar_bottom).size
        } else {
            size
        };
        let program = WindowProgram {
            shared: Shared::new(app),
            window: if mini { Window::Bar } else { Window::Main },
        };
        let mut surface = if mini {
            design::bar_surface(program, size)
        } else {
            HeadlessWindow::new(program, size.into(), design::theme())
        };
        let mut pass = |events: &[mouse::Event]| {
            for event in events {
                surface.send(&Event::Mouse(*event));
            }
            for _ in 0..40 {
                surface.advance(Duration::from_millis(50));
            }
        };
        pass(&[]);
        let moved = |position| mouse::Event::CursorMoved { position };
        if let Some(at) = self.point("--preview-hover") {
            pass(&[moved(at)]);
        }
        if let Some(at) = self.point("--preview-click") {
            pass(&[
                moved(at),
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ]);
        }
        if let Some(y) = self.number("--preview-scroll") {
            let middle = Point::new(size[0] * 0.6, size[1] * 0.6);
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -y };
            pass(&[moved(middle), mouse::Event::WheelScrolled { delta }]);
        }
        let pixels = surface.screenshot_at_scale(scale);
        let side = |points: f32| (points * scale).round() as u32;
        let png = encoded([side(size[0]), side(size[1])], pixels)?;
        storage::atomic_write(&self.output, &png)?;
        eprintln!("PREVIEW_SAVED {}", self.output.display());
        Ok(())
    }
}
fn value<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    let at = arguments.iter().position(|argument| argument == flag)?;
    arguments.get(at + 1).map(String::as_str)
}
/// The animated artwork as a picture already painted: on the processor a canvas
/// draws a mesh one triangle after the other, in minutes.
fn painted(picture: Picture, [width, height]: [f32; 2]) -> DrawCmd {
    const SCALE: f32 = 2.0;
    let size = [width, height].map(|side| (side * SCALE).ceil() as usize);
    let pixels = picture.painted(size, SCALE);
    let bytes = pixels
        .iter()
        .flatten()
        .map(|part| (part * 255.0).round() as u8)
        .collect();
    let png = encoded(size.map(|side| side as u32), bytes).unwrap_or_default();
    let source = ImageSource::Bytes {
        name: "scene.png".into(),
        mime: "image/png".into(),
        bytes: png.into(),
    };
    let rect = [0.0, 0.0, size[0] as f32 / SCALE, size[1] as f32 / SCALE];
    DrawCmd::Image(Rc::new(CanvasImage::new(source, rect)))
}
/// Rows of RGBA multiplied by their alpha as a PNG, which keeps them apart.
fn encoded(size: [u32; 2], mut pixels: Vec<u8>) -> Result<Vec<u8>> {
    for [red, green, blue, alpha] in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(*alpha).max(1);
        for color in [red, green, blue] {
            *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels)?;
    writer.finish()?;
    Ok(bytes)
}
