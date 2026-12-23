//! The subtitle bar over the game, and the thread that owns it and the tray.
//!
//! The bar is a layered window that never takes the focus, drawn on the
//! processor: the graphics card stays the game's, and each pixel has its own
//! transparency. A click on a clear pixel reaches the window beneath.
use crate::{
    desktop::{Display, Place, bar_place},
    shared::{Shared, Window, WindowProgram},
    tray::Tray,
    ui::Message,
};
use anyhow::{Result, ensure};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use ueye_iced::headless::HeadlessWindow;
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CLASS: windows_sys::core::PCWSTR = w!("GachaScribe.Subtitles");
/// Another thread changed what the bar shows.
const CHANGED: u32 = WM_APP + 1;
/// A second launch asks this one to open its window.
const OPEN: u32 = WM_APP + 2;
const CLOCK: usize = 1;
/// How often the bar moves while something on it does.
const FRAME: Duration = Duration::from_millis(33);
/// How long after the last change its transitions have all ended.
const SETTLED: Duration = Duration::from_millis(1200);

/// What the window's messages say, for the loop to act on once each has
/// been answered.
#[derive(Clone, Copy, Debug)]
enum Input {
    Moved(i32, i32),
    Left,
    Pressed(i32, i32),
    Released(i32, i32),
    Wheel(f32),
    Changed,
    Open,
    Frame,
    Displays,
}
thread_local! {
    static INPUTS: RefCell<Vec<Input>> = const { RefCell::new(Vec::new()) };
    static CURSOR: Cell<windows_sys::core::PCWSTR> = const { Cell::new(IDC_ARROW) };
}

/// Asks the instance already running to open its window; false without one.
pub fn open_running_instance() -> bool {
    // SAFETY: finds a window by its class and posts to it, or finds none.
    unsafe {
        let window = FindWindowW(CLASS, null());
        if window.is_null() {
            return false;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        // The person launched this process: it lets the other come forward.
        AllowSetForegroundWindow(process);
        PostMessageW(window, OPEN, 0, 0) != 0
    }
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let said = |input| {
        INPUTS.with_borrow_mut(|inputs| inputs.push(input));
        0
    };
    let (x, y) = (
        (lparam & 0xffff) as i16 as i32,
        (lparam >> 16 & 0xffff) as i16 as i32,
    );
    match message {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            // SAFETY: loads a system cursor and shows it.
            unsafe { SetCursor(LoadCursorW(null_mut(), CURSOR.get())) };
            1
        }
        WM_MOUSEMOVE => {
            let mut leaving = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            // SAFETY: the structure outlives the call, which copies it.
            unsafe { TrackMouseEvent(&mut leaving) };
            said(Input::Moved(x, y))
        }
        WM_MOUSELEAVE => said(Input::Left),
        WM_LBUTTONDOWN => {
            // SAFETY: a drag, on the opacity slider, goes on past the bar.
            unsafe { SetCapture(window) };
            said(Input::Pressed(x, y))
        }
        WM_LBUTTONUP => {
            // SAFETY: gives back what the press took.
            unsafe { ReleaseCapture() };
            said(Input::Released(x, y))
        }
        WM_MOUSEWHEEL => said(Input::Wheel(
            (wparam >> 16 & 0xffff) as i16 as f32 / WHEEL_DELTA as f32,
        )),
        CHANGED => said(Input::Changed),
        OPEN => said(Input::Open),
        WM_TIMER => said(Input::Frame),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => said(Input::Displays),
        // SAFETY: the arguments are the system's own.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Runs the bar and the tray on a thread of their own until the application
/// quits. `Err` when the bar's window cannot be created.
pub fn start(shared: Shared) -> Result<std::thread::JoinHandle<()>> {
    let (ready, opened) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("subtitles".into())
        // Views are built by recursion, as on the main thread.
        .stack_size(8 << 20)
        .spawn(move || match Bar::new(shared) {
            Ok(mut bar) => {
                let _ = ready.send(Ok(()));
                bar.run();
            }
            Err(error) => drop(ready.send(Err(error))),
        })?;
    opened.recv()??;
    Ok(thread)
}

/// The display showing the window the person works in: the game's.
fn display_in_use() -> Display {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut same) = (96, 0);
    // SAFETY: every pointer is to a local of the type the call fills.
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    let area = info.rcWork;
    Display {
        area: [area.left, area.top, area.right, area.bottom],
        scale: dpi as f32 / 96.0,
    }
}

/// The pixels the system shows the bar with.
struct Pixels {
    context: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bytes: *mut u8,
    size: [i32; 2],
}
impl Pixels {
    fn new(size: [i32; 2]) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0],
                // Rows from the top.
                biHeight: -size[1],
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bytes = null_mut();
        // SAFETY: the bitmap's memory is the system's, alive until Drop.
        unsafe {
            let bitmap =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bytes, null_mut(), 0);
            ensure!(!bitmap.is_null(), "Image des sous-titres impossible");
            let context = CreateCompatibleDC(null_mut());
            let before = SelectObject(context, bitmap as HGDIOBJ);
            Ok(Self {
                context,
                bitmap,
                before,
                bytes: bytes.cast(),
                size,
            })
        }
    }
    /// Takes `drawn`, rows of RGBA already multiplied by their alpha, as the
    /// system's BGRA.
    fn take(&mut self, drawn: &[u8]) {
        let length = self.size[0] as usize * self.size[1] as usize * 4;
        if drawn.len() != length {
            return;
        }
        // SAFETY: the section holds exactly `length` bytes, only used here.
        let shown = unsafe { std::slice::from_raw_parts_mut(self.bytes, length) };
        for (to, from) in shown
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(drawn.as_chunks::<4>().0)
        {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }
    }
}
impl Drop for Pixels {
    fn drop(&mut self) {
        // SAFETY: gives back what `new` created, in the reverse order.
        unsafe {
            SelectObject(self.context, self.before);
            DeleteDC(self.context);
            DeleteObject(self.bitmap as HGDIOBJ);
        }
    }
}

/// The bar while it is shown.
struct Shown {
    surface: HeadlessWindow<WindowProgram>,
    display: Display,
    place: Place,
    pixels: Pixels,
    /// How many frames of the surface the screen has seen.
    frames: Option<u64>,
    /// When its clock was last moved on, and when it may stand still.
    moved: Instant,
    settles: Instant,
}
struct Bar {
    shared: Shared,
    window: HWND,
    tray: Option<Tray>,
    shown: Option<Shown>,
    topmost: bool,
    recording: bool,
}
impl Bar {
    fn new(shared: Shared) -> Result<Self> {
        // SAFETY: registers a class whose procedure is `answer`, then creates
        // a hidden window of it on this thread.
        let window = unsafe {
            let instance = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(answer),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!("GachaScribe · sous-titres"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        ensure!(
            !window.is_null(),
            "Fenêtre des sous-titres impossible : {}",
            std::io::Error::last_os_error()
        );
        let address = window as isize;
        shared.on_change(Window::Bar, move || {
            // SAFETY: posts to a window, or to none once it is gone.
            unsafe { PostMessageW(address as HWND, CHANGED, 0, 0) };
        });
        let tray = Tray::new(shared.clone())
            .inspect_err(|error| {
                shared.lock().notice = format!("Zone de notification indisponible : {error:#}");
            })
            .ok();
        Ok(Self {
            shared,
            window,
            tray,
            shown: None,
            topmost: true,
            recording: false,
        })
    }
    fn run(&mut self) {
        self.reconcile();
        let mut message = MSG::default();
        // SAFETY: this thread's own message loop.
        while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let inputs = INPUTS.take();
            if inputs.is_empty() {
                continue;
            }
            for input in inputs {
                self.hear(input);
            }
            if self.shared.lock().quitting {
                break;
            }
            self.reconcile();
            self.present();
        }
        self.hide();
        // The icon would otherwise stay until the pointer passes over it.
        self.tray = None;
        // SAFETY: the window is this thread's.
        unsafe { DestroyWindow(self.window) };
    }
    fn hear(&mut self, input: Input) {
        use iced::{Event, mouse};
        match input {
            Input::Open => return self.shared.act(None, Message::OpenMain),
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
            Input::Frame | Input::Open | Input::Displays => return,
        };
        for event in events.into_iter().flatten() {
            shown.surface.send(&Event::Mouse(event));
        }
        CURSOR.set(match shown.surface.mouse_interaction() {
            mouse::Interaction::Pointer => IDC_HAND,
            _ => IDC_ARROW,
        });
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
            let level = if topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            // SAFETY: only the window's level changes.
            unsafe {
                SetWindowPos(
                    self.window,
                    level,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
        if let Some(shown) = &mut self.shown {
            let place = bar_place(shown.display, bottom);
            if place != shown.place {
                shown.place = place;
                shown.frames = None;
            }
            let moving = Instant::now() < shown.settles;
            // SAFETY: a timer of this window, replaced or absent.
            unsafe {
                if moving {
                    SetTimer(self.window, CLOCK, FRAME.as_millis() as u32, None);
                } else {
                    KillTimer(self.window, CLOCK);
                }
            }
            return;
        }
        if let Err(error) = self.show(bottom) {
            let mut app = self.shared.lock();
            app.bar_shown = false;
            app.notice = format!("{error:#}");
        }
    }
    fn show(&mut self, bottom: bool) -> Result<()> {
        let display = display_in_use();
        let place = bar_place(display, bottom);
        let program = WindowProgram {
            shared: self.shared.clone(),
            window: Window::Bar,
        };
        let surface = crate::design::bar_surface(program, place.size);
        let now = Instant::now();
        self.shown = Some(Shown {
            surface,
            display,
            place,
            pixels: Pixels::new(place.pixels(display.scale))?,
            frames: None,
            moved: now,
            settles: now + SETTLED,
        });
        self.present();
        // SAFETY: shown where it was presented, without taking the focus.
        unsafe {
            SetTimer(self.window, CLOCK, FRAME.as_millis() as u32, None);
            ShowWindow(self.window, SW_SHOWNOACTIVATE)
        };
        Ok(())
    }
    fn hide(&mut self) {
        if self.shown.take().is_some() {
            CURSOR.set(IDC_ARROW);
            // SAFETY: the window is this thread's.
            unsafe {
                KillTimer(self.window, CLOCK);
                ShowWindow(self.window, SW_HIDE)
            };
        }
    }
    /// Puts the surface's last frame on screen, when the screen has not seen it.
    fn present(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let stats = shown.surface.frame_stats();
        let frames = stats.ui_pass_count + stats.paint_only_frame_count;
        if shown.frames.replace(frames) == Some(frames) {
            return;
        }
        let drawn = shown.surface.screenshot_at_scale(shown.display.scale);
        shown.pixels.take(&drawn);
        let [x, y] = shown.place.at;
        let [cx, cy] = shown.pixels.size;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: every pointer is to a value alive through the call.
        unsafe {
            UpdateLayeredWindow(
                self.window,
                null_mut(),
                &POINT { x, y },
                &SIZE { cx, cy },
                shown.pixels.context,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            )
        };
    }
}
