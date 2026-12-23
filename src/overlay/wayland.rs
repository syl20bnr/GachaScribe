//! The bar as a layer of a Wayland desktop (`wlr-layer-shell`), on the display
//! the desktop chooses: the one in use.
use super::{Input, Server};
use crate::{
    desktop::{Display, Place},
    overlay::{Glass, solid},
};
use anyhow::{Context as _, Result, ensure};
use rustix::fs::{MemfdFlags, memfd_create};
use std::{
    collections::HashMap,
    fs::File,
    os::{
        fd::{AsFd as _, BorrowedFd},
        unix::fs::FileExt as _,
    },
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, WEnum,
    backend::WaylandError,
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_compositor::WlCompositor,
        wl_pointer::{self, WlPointer},
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::{self, WlSurface},
    },
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
        wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    },
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

/// Pictures in shared memory. The desktop may hold one on screen and another
/// for its next refresh, which leaves one to draw on.
const PICTURES: usize = 3;
/// How long the desktop may take to answer for a new surface.
const PATIENCE: Duration = Duration::from_secs(1);
/// The left button, as Linux numbers it.
const LEFT: u32 = 0x110;
/// How far one notch of a wheel scrolls, in points.
const NOTCH: f64 = 15.0;

struct Pointer {
    pointer: WlPointer,
    shape: Option<WpCursorShapeDeviceV1>,
    entered: u32,
    at: [f64; 2],
}
struct Memory {
    file: File,
    buffers: [WlBuffer; PICTURES],
    /// The desktop reads a buffer until it releases it.
    busy: [bool; PICTURES],
    size: [i32; 2],
}
struct Panel {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    viewport: Option<WpViewport>,
    fraction: Option<WpFractionalScaleV1>,
    /// The size the desktop last gave it, in points; none before its answer.
    given: Option<[u32; 2]>,
    memory: Option<Memory>,
    /// Drawn while every buffer was busy.
    waiting: Option<Vec<u8>>,
    /// The bar's size in points, and the pixels to the point it is drawn at.
    size: [f32; 2],
    scale: f32,
}
impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(memory) = self.memory.take() {
            memory.buffers.iter().for_each(WlBuffer::destroy);
        }
        if let Some(fraction) = &self.fraction {
            fraction.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }
}
struct State {
    compositor: WlCompositor,
    shell: ZwlrLayerShellV1,
    shm: WlShm,
    viewporter: Option<WpViewporter>,
    fractions: Option<WpFractionalScaleManagerV1>,
    shapes: Option<WpCursorShapeManagerV1>,
    pointers: HashMap<u32, Pointer>,
    panel: Option<Panel>,
    inputs: Vec<Input>,
    /// The scale the desktop last asked for: known once a surface is shown.
    scale: f32,
    topmost: bool,
    hand: bool,
}
impl State {
    fn level(&self) -> zwlr_layer_shell_v1::Layer {
        if self.topmost {
            zwlr_layer_shell_v1::Layer::Overlay
        } else {
            zwlr_layer_shell_v1::Layer::Bottom
        }
    }
    /// The desktop wants `scale` pixels to the point.
    fn scaled(&mut self, scale: f32) {
        self.scale = scale;
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.memory.is_some() && panel.scale != scale)
        {
            self.inputs.push(Input::Displays);
        }
    }
    fn show_cursor(&self) {
        let shape = if self.hand {
            Shape::Pointer
        } else {
            Shape::Default
        };
        for pointer in self.pointers.values() {
            if let Some(device) = &pointer.shape {
                device.set_shape(pointer.entered, shape);
            }
        }
    }
    fn forget_seat(&mut self, name: u32) {
        if let Some(pointer) = self.pointers.remove(&name) {
            if let Some(shape) = pointer.shape {
                shape.destroy();
            }
            if pointer.pointer.version() >= 3 {
                pointer.pointer.release();
            }
        }
    }
    /// Shows `drawn`, or keeps it for the first buffer the desktop releases.
    fn draw(&mut self, drawn: Vec<u8>, queue: &QueueHandle<Self>) -> Result<()> {
        let Some(panel) = &mut self.panel else {
            return Ok(());
        };
        let Some(memory) = &mut panel.memory else {
            return Ok(());
        };
        let [width, height] = memory.size;
        if drawn.len() != width as usize * height as usize * 4 {
            return Ok(());
        }
        let Some(free) = memory.busy.iter().position(|busy| !busy) else {
            panel.waiting = Some(drawn);
            return Ok(());
        };
        let parts = solid(&drawn, width as usize);
        let mut pixels = drawn;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        memory
            .file
            .write_all_at(&pixels, (free * pixels.len()) as u64)?;
        memory.busy[free] = true;
        // The rest of the surface lets the pointer through, in points.
        let region = self.compositor.create_region(queue, ());
        for part in parts {
            let [left, top] = [part[0], part[1]].map(|side| (side as f32 / panel.scale) as i32);
            let [right, bottom] =
                [part[2], part[3]].map(|side| (side as f32 / panel.scale).ceil() as i32);
            region.add(left, top, right - left, bottom - top);
        }
        let surface = &panel.surface;
        surface.set_input_region(Some(&region));
        region.destroy();
        match &panel.viewport {
            Some(viewport) => viewport.set_destination(panel.size[0] as i32, panel.size[1] as i32),
            None => surface.set_buffer_scale(panel.scale as i32),
        }
        surface.attach(Some(&memory.buffers[free]), 0, 0);
        surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        surface.commit();
        Ok(())
    }
}

pub struct Layer {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
}
impl Layer {
    pub fn connect() -> Result<Self> {
        let connection = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<State>(&connection)?;
        let handle = queue.handle();
        let state = State {
            shell: globals
                .bind(&handle, 1..=4, ())
                .context("ce bureau n’a pas de couches")?,
            compositor: globals.bind(&handle, 4..=6, ())?,
            shm: globals.bind(&handle, 1..=1, ())?,
            viewporter: globals.bind(&handle, 1..=1, ()).ok(),
            fractions: globals.bind(&handle, 1..=1, ()).ok(),
            shapes: globals.bind(&handle, 1..=1, ()).ok(),
            pointers: HashMap::new(),
            panel: None,
            inputs: Vec::new(),
            scale: 1.0,
            topmost: true,
            hand: false,
        };
        globals.contents().with_list(|list| {
            for global in list.iter().filter(|global| global.interface == "wl_seat") {
                seat(globals.registry(), global.name, global.version, &handle);
            }
        });
        Ok(Self {
            connection,
            queue,
            state,
        })
    }
    /// Waits until the desktop has given the surface a size.
    fn given(&mut self) -> Result<[u32; 2]> {
        let started = Instant::now();
        while started.elapsed() < PATIENCE {
            self.queue.roundtrip(&mut self.state)?;
            match &self.state.panel {
                Some(panel) => {
                    if let Some(given) = panel.given {
                        return Ok(given);
                    }
                }
                None => break,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        anyhow::bail!("le bureau n’a pas donné de place à la barre")
    }
    fn memory(&self, size: [i32; 2]) -> Result<Memory> {
        let handle = self.queue.handle();
        let length = size[0] * size[1] * 4;
        ensure!(length > 0, "barre vide");
        let file = File::from(memfd_create("gachascribe", MemfdFlags::CLOEXEC)?);
        file.set_len(PICTURES as u64 * length as u64)?;
        let pool = self
            .state
            .shm
            .create_pool(file.as_fd(), PICTURES as i32 * length, &handle, ());
        let buffers = std::array::from_fn(|at| {
            pool.create_buffer(
                at as i32 * length,
                size[0],
                size[1],
                size[0] * 4,
                wl_shm::Format::Argb8888,
                &handle,
                (),
            )
        });
        pool.destroy();
        Ok(Memory {
            file,
            buffers,
            busy: [false; PICTURES],
            size,
        })
    }
}
/// Follows a seat's pointer, whose name is the seat's.
fn seat(registry: &WlRegistry, name: u32, version: u32, handle: &QueueHandle<State>) {
    registry.bind::<WlSeat, _, _>(name, version.min(5), handle, name);
}

impl Glass for Layer {
    /// Opens a surface over the whole display, without anything on it, to
    /// learn how much of it is free.
    fn display(&mut self) -> Result<Display> {
        let handle = self.queue.handle();
        let state = &mut self.state;
        state.panel = None;
        let surface = state.compositor.create_surface(&handle, ());
        let layer = state.shell.get_layer_surface(
            &surface,
            None,
            state.level(),
            "gachascribe".into(),
            &handle,
            (),
        );
        layer.set_anchor(Anchor::all());
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let viewport = state
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, &handle, ()));
        // Only a viewport shows a picture drawn between two whole scales.
        let fraction = state
            .fractions
            .as_ref()
            .filter(|_| viewport.is_some())
            .map(|fractions| fractions.get_fractional_scale(&surface, &handle, ()));
        surface.commit();
        state.panel = Some(Panel {
            surface,
            layer,
            viewport,
            fraction,
            given: None,
            memory: None,
            waiting: None,
            size: [0.0; 2],
            scale: 1.0,
        });
        let given = self.given()?;
        let scale = self.state.scale;
        let [width, height] = given.map(|side| (side as f32 * scale).round() as i32);
        Ok(Display {
            area: [0, 0, width, height],
            scale,
        })
    }
    fn open(&mut self, display: Display, place: Place) -> Result<()> {
        let memory = self.memory(place.pixels(display.scale))?;
        let panel = self.state.panel.as_mut().context("surface absente")?;
        if let Some(before) = panel.memory.replace(memory) {
            before.buffers.iter().for_each(WlBuffer::destroy);
        }
        panel.waiting = None;
        panel.size = place.size;
        panel.scale = display.scale;
        // Against one edge only, the desktop centers it along that edge.
        let below = place.at[1] + place.pixels(display.scale)[1];
        let gaps = [place.at[1] - display.area[1], display.area[3] - below];
        let [top, bottom] = gaps.map(|gap| (gap as f32 / display.scale).round() as i32);
        let at_bottom = bottom <= top;
        panel.layer.set_anchor(if at_bottom {
            Anchor::Bottom
        } else {
            Anchor::Top
        });
        let gap = |here: bool, gap: i32| if here { gap } else { 0 };
        panel
            .layer
            .set_margin(gap(!at_bottom, top), 0, gap(at_bottom, bottom), 0);
        panel
            .layer
            .set_size(place.size[0] as u32, place.size[1] as u32);
        panel.given = None;
        panel.surface.commit();
        self.given().map(drop)
    }
    fn present(&mut self, drawn: &[u8]) {
        let handle = self.queue.handle();
        if let Err(error) = self.state.draw(drawn.to_vec(), &handle) {
            eprintln!("BAR_ERROR {error:#}");
        }
        let _ = self.connection.flush();
    }
    fn close(&mut self) {
        self.state.panel = None;
        let _ = self.connection.flush();
    }
    fn raise(&mut self, topmost: bool) {
        self.state.topmost = topmost;
        if let Some(panel) = &self.state.panel {
            // Older desktops only choose the layer of a new surface.
            if panel.layer.version() >= 2 {
                panel.layer.set_layer(self.state.level());
                panel.surface.commit();
                let _ = self.connection.flush();
            } else {
                self.state.inputs.push(Input::Displays);
            }
        }
    }
    fn pace(&mut self, _: bool) {}
    fn pointer(&mut self, hand: bool) {
        if self.state.hand != hand {
            self.state.hand = hand;
            self.state.show_cursor();
            let _ = self.connection.flush();
        }
    }
}
impl Server for Layer {
    fn descriptor(&self) -> BorrowedFd<'_> {
        self.queue.as_fd()
    }
    fn heard(&mut self, inputs: &mut Vec<Input>) -> Result<()> {
        self.queue.dispatch_pending(&mut self.state)?;
        if let Some(reading) = self.queue.prepare_read() {
            match reading.read() {
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                read => drop(read?),
            }
        }
        self.queue.dispatch_pending(&mut self.state)?;
        self.connection.flush()?;
        inputs.append(&mut self.state.inputs);
        Ok(())
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(panel) = state.panel.as_mut().filter(|panel| panel.layer == *layer) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                panel.given = Some([width, height]);
            }
            // Its display went away: the bar opens on another.
            zwlr_layer_surface_v1::Event::Closed => state.inputs.push(Input::Displays),
            _ => {}
        }
    }
}
impl Dispatch<WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event
            && state
                .panel
                .as_ref()
                .is_some_and(|panel| panel.fraction.is_none())
        {
            state.scaled(factor.max(1) as f32);
        }
    }
}
impl Dispatch<WpFractionalScaleV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.scaled(scale.max(60) as f32 / 120.0);
        }
    }
}
impl Dispatch<WlBuffer, ()> for State {
    fn event(
        state: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let Some(panel) = &mut state.panel else {
            return;
        };
        let Some(memory) = &mut panel.memory else {
            return;
        };
        if let wl_buffer::Event::Release = event
            && let Some(at) = memory.buffers.iter().position(|held| held == buffer)
        {
            memory.busy[at] = false;
            if let Some(drawn) = panel.waiting.take()
                && let Err(error) = state.draw(drawn, queue)
            {
                eprintln!("BAR_ERROR {error:#}");
            }
        }
    }
}
impl Dispatch<WlSeat, u32> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        name: &u32,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(can),
        } = event
        else {
            return;
        };
        if !can.contains(wl_seat::Capability::Pointer) {
            return state.forget_seat(*name);
        }
        if !state.pointers.contains_key(name) {
            let pointer = seat.get_pointer(queue, *name);
            let shape = state
                .shapes
                .as_ref()
                .map(|shapes| shapes.get_pointer(&pointer, queue, ()));
            let pointer = Pointer {
                pointer,
                shape,
                entered: 0,
                at: [0.0; 2],
            };
            state.pointers.insert(*name, pointer);
        }
    }
}
impl Dispatch<WlPointer, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let scale = state.panel.as_ref().map_or(1.0, |panel| panel.scale);
        let Some(pointer) = state.pointers.get_mut(name) else {
            return;
        };
        let pixels = |at: [f64; 2]| {
            let [x, y] = at.map(|side| (side * f64::from(scale)) as i32);
            (x, y)
        };
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                pointer.entered = serial;
                pointer.at = [surface_x, surface_y];
                let (x, y) = pixels(pointer.at);
                state.inputs.push(Input::Moved(x, y));
                state.show_cursor();
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                pointer.at = [surface_x, surface_y];
                let (x, y) = pixels(pointer.at);
                // Only the last of a run of moves matters.
                if matches!(state.inputs.last(), Some(Input::Moved(..))) {
                    state.inputs.pop();
                }
                state.inputs.push(Input::Moved(x, y));
            }
            wl_pointer::Event::Leave { .. } => state.inputs.push(Input::Left),
            wl_pointer::Event::Button {
                button: LEFT,
                state: WEnum::Value(pressed),
                ..
            } => {
                let (x, y) = pixels(pointer.at);
                state.inputs.push(match pressed {
                    wl_pointer::ButtonState::Pressed => Input::Pressed(x, y),
                    _ => Input::Released(x, y),
                });
            }
            // Down and right are positive here, and back on a wheel.
            wl_pointer::Event::Axis { value, .. } => {
                state.inputs.push(Input::Wheel((-value / NOTCH) as f32));
            }
            _ => {}
        }
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_seat" => seat(registry, name, version, queue),
            wl_registry::Event::GlobalRemove { name } => state.forget_seat(name),
            _ => {}
        }
    }
}
delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlRegion);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore ZwlrLayerShellV1);
delegate_noop!(State: ignore WpViewporter);
delegate_noop!(State: ignore WpViewport);
delegate_noop!(State: ignore WpFractionalScaleManagerV1);
delegate_noop!(State: ignore WpCursorShapeManagerV1);
delegate_noop!(State: ignore WpCursorShapeDeviceV1);
