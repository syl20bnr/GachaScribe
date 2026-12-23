//! The bar's window on Windows: layered, never focused, each pixel with its own
//! transparency. A click on a clear pixel reaches the window beneath. It
//! shares its thread with the tray, which needs the same message loop.
use super::{Bar, FRAME, Glass, Input};
use crate::{
    desktop::{Display, Place},
    instance::Ask,
    shared::{Shared, Window},
};
use anyhow::{Result, ensure};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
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
/// A second launch asks this one for something: `wparam` says what.
const ASKED: u32 = WM_APP + 2;
const CLOCK: usize = 1;
thread_local! {
    static INPUTS: RefCell<Vec<Input>> = const { RefCell::new(Vec::new()) };
    static CURSOR: Cell<windows_sys::core::PCWSTR> = const { Cell::new(IDC_ARROW) };
}

/// Asks the instance already running for `ask`; false without one.
pub fn ask(ask: Ask) -> bool {
    // SAFETY: finds a window by its class and posts to it, or finds none.
    unsafe {
        let window = FindWindowW(CLASS, null());
        if window.is_null() {
            return false;
        }
        if ask == Ask::Open {
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            // The person launched this process: it lets the other come forward.
            AllowSetForegroundWindow(process);
        }
        PostMessageW(window, ASKED, ask as WPARAM, 0) != 0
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
        ASKED => Ask::numbered(wparam).map_or(0, |ask| said(Input::Asked(ask))),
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
        .spawn(move || match Layered::new(&shared) {
            Ok(glass) => {
                let _ = ready.send(Ok(()));
                run(Bar::new(shared, glass));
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

struct Layered {
    window: HWND,
    pixels: Option<Pixels>,
    at: [i32; 2],
    seen: bool,
}
impl Layered {
    fn new(shared: &Shared) -> Result<Self> {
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
        Ok(Self {
            window,
            pixels: None,
            at: [0; 2],
            seen: false,
        })
    }
}
impl Glass for Layered {
    fn display(&mut self) -> Result<Display> {
        Ok(display_in_use())
    }
    fn open(&mut self, display: Display, place: Place) -> Result<()> {
        self.at = place.at;
        let size = place.pixels(display.scale);
        if self
            .pixels
            .as_ref()
            .is_none_or(|pixels| pixels.size != size)
        {
            self.pixels = Some(Pixels::new(size)?);
        }
        Ok(())
    }
    fn present(&mut self, drawn: &[u8]) {
        let Some(pixels) = &mut self.pixels else {
            return;
        };
        pixels.take(drawn);
        let [x, y] = self.at;
        let [cx, cy] = pixels.size;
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
                pixels.context,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            );
            if !self.seen {
                self.seen = true;
                ShowWindow(self.window, SW_SHOWNOACTIVATE);
            }
        };
    }
    fn close(&mut self) {
        CURSOR.set(IDC_ARROW);
        self.pixels = None;
        self.seen = false;
        // SAFETY: the window is this thread's.
        unsafe { ShowWindow(self.window, SW_HIDE) };
    }
    fn raise(&mut self, topmost: bool) {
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
    fn pace(&mut self, moving: bool) {
        // SAFETY: a timer of this window, replaced or absent.
        unsafe {
            if moving {
                SetTimer(self.window, CLOCK, FRAME.as_millis() as u32, None);
            } else {
                KillTimer(self.window, CLOCK);
            }
        }
    }
    fn pointer(&mut self, hand: bool) {
        CURSOR.set(if hand { IDC_HAND } else { IDC_ARROW });
    }
}
impl Drop for Layered {
    fn drop(&mut self) {
        // SAFETY: the window is this thread's.
        unsafe { DestroyWindow(self.window) };
    }
}

fn run(mut bar: Bar<Layered>) {
    bar.turn(vec![]);
    let mut message = MSG::default();
    // SAFETY: this thread's own message loop.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let inputs = INPUTS.take();
        if !inputs.is_empty() && !bar.turn(inputs) {
            break;
        }
    }
}
