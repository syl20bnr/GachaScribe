//! The bar's window on Linux: a layer of the Wayland desktop where it has
//! layers, else an X11 window no window manager touches. GNOME has no layers
//! and shows the X11 one.
use super::{Bar, FRAME, Glass, Input};
use crate::{
    desktop::{Display, Place},
    shared::{Shared, Window},
};
use anyhow::{Result, anyhow};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    pipe::{PipeFlags, pipe_with},
};
use std::{os::fd::BorrowedFd, sync::Arc, time::Instant};

#[path = "wayland.rs"]
mod wayland;
#[path = "x11.rs"]
mod x11;

/// A window of a display server, whose events arrive on a descriptor.
trait Server: Glass {
    fn descriptor(&self) -> BorrowedFd<'_>;
    /// Takes what has arrived, without waiting.
    fn heard(&mut self, inputs: &mut Vec<Input>) -> Result<()>;
}

/// The window, or why there is none: the application works without the bar.
struct Screen {
    server: Result<Box<dyn Server>, String>,
    moving: bool,
}
impl Screen {
    fn connect() -> Self {
        let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let mut reasons = Vec::new();
        let mut server: Option<Box<dyn Server>> = None;
        if set("WAYLAND_DISPLAY") {
            match wayland::Layer::connect() {
                Ok(layer) => server = Some(Box::new(layer)),
                Err(error) => reasons.push(format!("Wayland : {error:#}")),
            }
        }
        if server.is_none() && set("DISPLAY") {
            match x11::Unmanaged::connect() {
                Ok(window) => server = Some(Box::new(window)),
                Err(error) => reasons.push(format!("X11 : {error:#}")),
            }
        }
        Self {
            server: server.ok_or_else(|| {
                let reasons = reasons.join(" ; ");
                format!("Barre de sous-titres indisponible sur ce bureau. {reasons}")
            }),
            moving: false,
        }
    }
    fn heard(&mut self) -> Vec<Input> {
        let mut inputs = Vec::new();
        if let Ok(server) = &mut self.server
            && let Err(error) = server.heard(&mut inputs)
        {
            self.server = Err(format!("Barre de sous-titres fermée : {error:#}"));
            // Shown again, it says why it cannot be.
            return vec![Input::Displays];
        }
        inputs
    }
}
impl Glass for Screen {
    fn display(&mut self) -> Result<Display> {
        match &mut self.server {
            Ok(server) => server.display(),
            Err(reason) => Err(anyhow!(reason.clone())),
        }
    }
    fn open(&mut self, display: Display, place: Place) -> Result<()> {
        match &mut self.server {
            Ok(server) => server.open(display, place),
            Err(reason) => Err(anyhow!(reason.clone())),
        }
    }
    fn present(&mut self, drawn: &[u8]) {
        if let Ok(server) = &mut self.server {
            server.present(drawn);
        }
    }
    fn close(&mut self) {
        if let Ok(server) = &mut self.server {
            server.close();
        }
    }
    fn raise(&mut self, topmost: bool) {
        if let Ok(server) = &mut self.server {
            server.raise(topmost);
        }
    }
    fn pace(&mut self, moving: bool) {
        self.moving = moving;
    }
    fn pointer(&mut self, hand: bool) {
        if let Ok(server) = &mut self.server {
            server.pointer(hand);
        }
    }
}

/// Runs the bar and the tray on a thread of their own until the application
/// quits.
pub fn start(shared: Shared) -> Result<std::thread::JoinHandle<()>> {
    let (woken, wake) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)?;
    let wake = Arc::new(wake);
    shared.on_change(Window::Bar, move || {
        // Full, it wakes the thread all the same.
        let _ = rustix::io::write(&wake, &[1]);
    });
    let run = move || {
        let mut bar = Bar::new(shared, Screen::connect());
        let mut inputs = Vec::new();
        let mut frame = Instant::now();
        while bar.turn(std::mem::take(&mut inputs)) {
            let now = Instant::now();
            if bar.glass.moving && frame <= now {
                frame = now + FRAME;
            }
            let patience = bar.glass.moving.then(|| Timespec {
                tv_sec: 0,
                tv_nsec: (frame - now).as_nanos() as _,
            });
            let mut watched = vec![PollFd::new(&woken, PollFlags::IN)];
            if let Ok(server) = &bar.glass.server {
                watched.push(PollFd::from_borrowed_fd(server.descriptor(), PollFlags::IN));
            }
            let _ = poll(&mut watched, patience.as_ref());
            drop(watched);
            let mut bytes = [0; 64];
            while matches!(rustix::io::read(&woken, &mut bytes), Ok(1..)) {
                if inputs.is_empty() {
                    inputs.push(Input::Changed);
                }
            }
            inputs.extend(bar.glass.heard());
            if bar.glass.moving && frame <= Instant::now() {
                inputs.push(Input::Frame);
            }
        }
    };
    Ok(std::thread::Builder::new()
        .name("subtitles".into())
        // Views are built by recursion, as on the main thread.
        .stack_size(8 << 20)
        .spawn(run)?)
}
