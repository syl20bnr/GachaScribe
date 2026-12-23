//! The bar as an X11 window that no window manager places, decorates or
//! focuses. Its clear pixels need a compositor, which every desktop runs.
use super::{Input, Server};
use crate::{
    desktop::{Display, Place},
    overlay::{Glass, solid},
};
use anyhow::{Context as _, Result};
use std::{
    os::fd::{AsFd as _, BorrowedFd},
    time::{Duration, Instant},
};
use x11rb::{
    NONE,
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        randr::ConnectionExt as _,
        shape::{ConnectionExt as _, SK, SO},
        xproto::{
            AtomEnum, ButtonIndex, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc,
            ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, Cursor,
            EventMask, Gcontext, ImageFormat, Pixmap, PropMode, Rectangle, StackMode, Visibility,
            VisualClass, Window, WindowClass,
        },
    },
    resource_manager::new_from_default,
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

/// How often the bar comes back over what covered it.
const RAISE: Duration = Duration::from_secs(1);

/// What the bar is drawn on before the window shows it whole.
struct Picture {
    pixmap: Pixmap,
    context: Gcontext,
    size: [u16; 2],
}
pub struct Unmanaged {
    connection: RustConnection,
    root: Window,
    window: Window,
    cursors: [Cursor; 2],
    picture: Option<Picture>,
    seen: bool,
    topmost: bool,
    hand: bool,
    raised: Instant,
}
impl Unmanaged {
    pub fn connect() -> Result<Self> {
        let (connection, at) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[at];
        let root = screen.root;
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == 32)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == VisualClass::TRUE_COLOR)
            .context("aucun affichage transparent")?
            .visual_id;
        let [colormap, window, font] = [
            connection.generate_id()?,
            connection.generate_id()?,
            connection.generate_id()?,
        ];
        connection.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
        connection.create_window(
            32,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &CreateWindowAux::new()
                .background_pixel(0)
                .border_pixel(0)
                .colormap(colormap)
                .override_redirect(1)
                .event_mask(
                    EventMask::EXPOSURE
                        | EventMask::POINTER_MOTION
                        | EventMask::LEAVE_WINDOW
                        | EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::VISIBILITY_CHANGE,
                ),
        )?;
        connection.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"GachaScribe",
        )?;
        // The server's own arrow and hand (`left_ptr`, `hand2`).
        connection.open_font(font, b"cursor")?;
        let mut cursors = [NONE; 2];
        for (cursor, glyph) in cursors.iter_mut().zip([68, 60]) {
            *cursor = connection.generate_id()?;
            let white = u16::MAX;
            connection.create_glyph_cursor(
                *cursor,
                font,
                font,
                glyph,
                glyph + 1,
                0,
                0,
                0,
                white,
                white,
                white,
            )?;
        }
        connection.close_font(font)?;
        let aux = ChangeWindowAttributesAux::new().cursor(cursors[0]);
        connection.change_window_attributes(window, &aux)?;
        // Tells when displays come, go or change size.
        connection.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?;
        connection.flush()?;
        Ok(Self {
            connection,
            root,
            window,
            cursors,
            picture: None,
            seen: false,
            topmost: true,
            hand: false,
            raised: Instant::now(),
        })
    }
    /// How many pixels a point takes, as the desktop tells X11 applications.
    fn scale(&self) -> f32 {
        new_from_default(&self.connection)
            .ok()
            .and_then(|settings| settings.get_value::<f32>("Xft.dpi", "").ok().flatten())
            .map_or(1.0, |dpi| (dpi / 96.0).clamp(1.0, 4.0))
    }
    /// The screen without the desktop's own bars, when it says.
    fn work_area(&self) -> Option<[i32; 4]> {
        let name = b"_NET_WORKAREA";
        let atom = self.connection.intern_atom(true, name).ok()?.reply().ok()?;
        let area = self
            .connection
            .get_property(false, self.root, atom.atom, AtomEnum::CARDINAL, 0, 4)
            .ok()?
            .reply()
            .ok()?;
        let area: Vec<i32> = area.value32()?.map(|side| side as i32).collect();
        let [x, y, width, height] = area.try_into().ok()?;
        Some([x, y, x + width, y + height])
    }
    fn stack(&self, mode: StackMode) -> Result<()> {
        let aux = ConfigureWindowAux::new().stack_mode(mode);
        self.connection.configure_window(self.window, &aux)?;
        Ok(self.connection.flush()?)
    }
    /// Shows the picture in the window.
    fn copy(&self) -> Result<()> {
        if let Some(picture) = &self.picture {
            let [width, height] = picture.size;
            self.connection.copy_area(
                picture.pixmap,
                self.window,
                picture.context,
                0,
                0,
                0,
                0,
                width,
                height,
            )?;
        }
        Ok(self.connection.flush()?)
    }
    fn draw(&mut self, drawn: &[u8]) -> Result<()> {
        let Some(Picture {
            pixmap,
            context,
            size: [width, height],
        }) = self.picture
        else {
            return Ok(());
        };
        let row = width as usize * 4;
        if drawn.len() != row * height as usize {
            return Ok(());
        }
        let mut pixels = drawn.to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        // A request has a largest size: the picture goes by bands of rows.
        let rows = ((self.connection.maximum_request_bytes() - 64) / row).max(1);
        for (at, band) in pixels.chunks(rows * row).enumerate() {
            self.connection.put_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                context,
                width,
                (band.len() / row) as u16,
                0,
                (at * rows) as i16,
                0,
                32,
                band,
            )?;
        }
        let parts: Vec<Rectangle> = solid(drawn, width as usize)
            .iter()
            .map(|[left, top, right, bottom]| Rectangle {
                x: *left as i16,
                y: *top as i16,
                width: (right - left) as u16,
                height: (bottom - top) as u16,
            })
            .collect();
        self.connection.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.window,
            0,
            0,
            &parts,
        )?;
        if !self.seen {
            self.seen = true;
            self.connection.map_window(self.window)?;
            self.stack(if self.topmost {
                StackMode::ABOVE
            } else {
                StackMode::BELOW
            })?;
        }
        self.copy()
    }
    fn forget_picture(&mut self) {
        if let Some(picture) = self.picture.take() {
            let _ = self.connection.free_gc(picture.context);
            let _ = self.connection.free_pixmap(picture.pixmap);
        }
    }
}
impl Glass for Unmanaged {
    fn display(&mut self) -> Result<Display> {
        let pointer = self.connection.query_pointer(self.root)?.reply()?;
        let at = [i32::from(pointer.root_x), i32::from(pointer.root_y)];
        let monitors = self.connection.randr_get_monitors(self.root, true)?;
        let areas: Vec<[i32; 4]> = monitors
            .reply()?
            .monitors
            .iter()
            .map(|monitor| {
                let [x, y] = [i32::from(monitor.x), i32::from(monitor.y)];
                [
                    x,
                    y,
                    x + i32::from(monitor.width),
                    y + i32::from(monitor.height),
                ]
            })
            .collect();
        let area = areas
            .iter()
            .find(|area| (area[0]..area[2]).contains(&at[0]) && (area[1]..area[3]).contains(&at[1]))
            .or(areas.first())
            .copied()
            .context("aucun écran")?;
        let free = self.work_area().map(|work| {
            [
                area[0].max(work[0]),
                area[1].max(work[1]),
                area[2].min(work[2]),
                area[3].min(work[3]),
            ]
        });
        Ok(Display {
            area: free
                .filter(|free| free[0] < free[2] && free[1] < free[3])
                .unwrap_or(area),
            scale: self.scale(),
        })
    }
    fn open(&mut self, display: Display, place: Place) -> Result<()> {
        let size = place.pixels(display.scale).map(|side| side as u16);
        let aux = ConfigureWindowAux::new()
            .x(place.at[0])
            .y(place.at[1])
            .width(u32::from(size[0]))
            .height(u32::from(size[1]));
        self.connection.configure_window(self.window, &aux)?;
        if self
            .picture
            .as_ref()
            .is_none_or(|picture| picture.size != size)
        {
            self.forget_picture();
            let (pixmap, context) = (
                self.connection.generate_id()?,
                self.connection.generate_id()?,
            );
            let [width, height] = size;
            self.connection
                .create_pixmap(32, pixmap, self.window, width, height)?
                .check()?;
            self.connection.create_gc(
                context,
                pixmap,
                &CreateGCAux::new().graphics_exposures(0),
            )?;
            self.picture = Some(Picture {
                pixmap,
                context,
                size,
            });
        }
        Ok(())
    }
    fn present(&mut self, drawn: &[u8]) {
        if let Err(error) = self.draw(drawn) {
            eprintln!("BAR_ERROR {error:#}");
        }
    }
    fn close(&mut self) {
        self.seen = false;
        self.forget_picture();
        let _ = self.connection.unmap_window(self.window);
        let _ = self.connection.flush();
    }
    fn raise(&mut self, topmost: bool) {
        self.topmost = topmost;
        if self.seen {
            let _ = self.stack(if topmost {
                StackMode::ABOVE
            } else {
                StackMode::BELOW
            });
        }
    }
    fn pace(&mut self, _: bool) {}
    fn pointer(&mut self, hand: bool) {
        if self.hand != hand {
            self.hand = hand;
            let aux = ChangeWindowAttributesAux::new().cursor(self.cursors[usize::from(hand)]);
            let _ = self.connection.change_window_attributes(self.window, &aux);
            let _ = self.connection.flush();
        }
    }
}
impl Server for Unmanaged {
    fn descriptor(&self) -> BorrowedFd<'_> {
        self.connection.stream().as_fd()
    }
    fn heard(&mut self, inputs: &mut Vec<Input>) -> Result<()> {
        while let Some(event) = self.connection.poll_for_event()? {
            let place = |x: i16, y: i16| (i32::from(x), i32::from(y));
            match event {
                Event::MotionNotify(event) => {
                    let (x, y) = place(event.event_x, event.event_y);
                    // Only the last of a run of moves matters.
                    if matches!(inputs.last(), Some(Input::Moved(..))) {
                        inputs.pop();
                    }
                    inputs.push(Input::Moved(x, y));
                }
                Event::LeaveNotify(_) => inputs.push(Input::Left),
                Event::ButtonPress(event) => {
                    let (x, y) = place(event.event_x, event.event_y);
                    match event.detail.into() {
                        ButtonIndex::M1 => inputs.push(Input::Pressed(x, y)),
                        ButtonIndex::M4 => inputs.push(Input::Wheel(1.0)),
                        ButtonIndex::M5 => inputs.push(Input::Wheel(-1.0)),
                        _ => {}
                    }
                }
                Event::ButtonRelease(event) if event.detail == u8::from(ButtonIndex::M1) => {
                    let (x, y) = place(event.event_x, event.event_y);
                    inputs.push(Input::Released(x, y));
                }
                Event::Expose(_) => self.copy()?,
                Event::VisibilityNotify(event)
                    if event.state != Visibility::UNOBSCURED
                        && self.seen
                        && self.topmost
                        && self.raised.elapsed() > RAISE =>
                {
                    self.raised = Instant::now();
                    self.stack(StackMode::ABOVE)?;
                }
                Event::ConfigureNotify(event) if event.window == self.root => {
                    inputs.push(Input::Displays);
                }
                _ => {}
            }
        }
        Ok(())
    }
}
