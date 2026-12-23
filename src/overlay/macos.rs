//! The bar's panel on macOS, over every space and full-screen game, and what
//! else lives on the main thread with it: the menu bar's icon and the
//! shortcuts. The main window's own loop runs them, by a timer.
use super::{Bar, FRAME, Glass, Input};
use crate::{
    desktop::{Display, Place},
    hotkeys::Registrar,
    shared::{Shared, Window},
    ui::Message,
};
use anyhow::{Context as _, Result, ensure};
use block2::RcBlock;
use objc2::{
    AnyThread as _, MainThreadMarker, MainThreadOnly as _, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::NSObject,
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSCalibratedRGBColorSpace, NSColor, NSColorSpace,
    NSEvent, NSImage, NSImageView, NSNormalWindowLevel, NSPanel, NSPopUpMenuWindowLevel, NSScreen,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes,
    NSSize, NSTimer,
};
use std::{
    cell::RefCell,
    ptr::{NonNull, copy_nonoverlapping, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// How far one notch of a wheel scrolls, in points.
const NOTCH: f64 = 10.0;
/// `aevt` and `rapp`: the Dock's icon was clicked, or the application opened
/// again.
const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN: u32 = u32::from_be_bytes(*b"rapp");

thread_local! {
    static INPUTS: RefCell<Vec<Input>> = const { RefCell::new(Vec::new()) };
    static SHARED: RefCell<Option<Shared>> = const { RefCell::new(None) };
}
fn said(input: Input) {
    INPUTS.with_borrow_mut(|inputs| inputs.push(input));
}

define_class!(
    // SAFETY: NSImageView has no subclassing requirements, the signatures are
    // those of NSResponder, and the class adds no state.
    #[unsafe(super(NSImageView))]
    #[name = "GachaScribeSubtitles"]
    struct Picture;

    impl Picture {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(needsPanelToBecomeKey))]
        fn needs_panel_to_become_key(&self) -> bool {
            false
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.pixel(event);
            said(Input::Pressed(x, y));
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (x, y) = self.pixel(event);
            said(Input::Moved(x, y));
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let (x, y) = self.pixel(event);
            said(Input::Released(x, y));
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
            let moved = if x.abs() > y.abs() { x } else { y };
            let lines = if event.hasPreciseScrollingDeltas() {
                moved / NOTCH
            } else {
                moved
            };
            said(Input::Wheel(lines as f32));
        }
    }
);
impl Picture {
    /// Where `event` happened, in pixels from the top left.
    fn pixel(&self, event: &NSEvent) -> (i32, i32) {
        let at = event.locationInWindow();
        let scale = self
            .window()
            .map_or(1.0, |window| window.backingScaleFactor());
        let height = self.frame().size.height;
        ((at.x * scale) as i32, ((height - at.y) * scale) as i32)
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the method has the
    // signature of an Apple event handler.
    #[unsafe(super(NSObject))]
    #[name = "GachaScribeReopen"]
    struct Reopen;

    impl Reopen {
        #[unsafe(method(reopen:reply:))]
        fn reopen(&self, _event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let shared = SHARED.with_borrow(Clone::clone);
            if let Some(shared) = shared {
                shared.act(None, Message::OpenMain);
            }
        }
    }
);

/// `drawn`, rows of premultiplied RGBA, as an image `points` large.
fn image(drawn: &[u8], [width, height]: [i32; 2], points: NSSize) -> Result<Retained<NSImage>> {
    ensure!(
        drawn.len() == width as usize * height as usize * 4,
        "image des sous-titres incomplète"
    );
    // SAFETY: with no planes AppKit allocates the buffer, laid out as `drawn`:
    // rows of four bytes a pixel, without padding.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), null_mut(), width as isize, height as isize,
            8, 4, true, false, NSCalibratedRGBColorSpace, width as isize * 4, 32,
        )
    }
    .context("image des sous-titres impossible")?;
    let data = bitmap.bitmapData();
    ensure!(!data.is_null(), "image des sous-titres impossible");
    // SAFETY: the buffer holds `height` rows of `width * 4` bytes.
    unsafe { copy_nonoverlapping(drawn.as_ptr(), data, drawn.len()) };
    let bitmap = bitmap
        .bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())
        .context("couleurs des sous-titres impossibles")?;
    let image = NSImage::initWithSize(NSImage::alloc(), points);
    image.addRepresentation(&bitmap);
    Ok(image)
}

/// The panel while the bar has a place.
struct Panel {
    panel: Retained<NSPanel>,
    view: Retained<Picture>,
    frame: NSRect,
    scale: f64,
    pixels: [i32; 2],
    /// Which pixels are the bar's, once drawn.
    solid: Vec<bool>,
    seen: bool,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.panel.orderOut(None);
    }
}
struct Floating {
    main: MainThreadMarker,
    panel: Option<Panel>,
    /// The free part of the display in use, in the system's points.
    free: NSRect,
    topmost: bool,
    moving: bool,
    /// The bar's pixel the pointer was last on.
    over: Option<(i32, i32)>,
}
impl Floating {
    /// Where the pointer is on the bar. The panel lets clicks through while it
    /// is on a clear pixel, so the system tells nothing of it there.
    fn follow_pointer(&mut self) -> Option<Input> {
        let panel = self.panel.as_ref().filter(|panel| panel.seen)?;
        if NSEvent::pressedMouseButtons() & 1 != 0 {
            // A press on the bar goes on past it; one elsewhere is not its.
            return None;
        }
        let at = NSEvent::mouseLocation();
        let frame = panel.frame;
        let x = ((at.x - frame.origin.x) * panel.scale).floor() as i32;
        let y = ((frame.origin.y + frame.size.height - at.y) * panel.scale).floor() as i32;
        let [width, height] = panel.pixels;
        let on = (0..width).contains(&x)
            && (0..height).contains(&y)
            && panel.solid.get((y * width + x) as usize) == Some(&true);
        let now = on.then_some((x, y));
        let was = std::mem::replace(&mut self.over, now);
        if on != was.is_some() {
            panel.panel.setIgnoresMouseEvents(!on);
        }
        // Still, it says nothing: the bar may rest.
        if now == was {
            return None;
        }
        Some(now.map_or(Input::Left, |(x, y)| Input::Moved(x, y)))
    }
}
impl Glass for Floating {
    fn display(&mut self) -> Result<Display> {
        // The screen of the window that has the keyboard.
        let screen = NSScreen::mainScreen(self.main).context("aucun écran")?;
        self.free = screen.visibleFrame();
        let scale = screen.backingScaleFactor();
        let side = |points: f64| (points * scale).round() as i32;
        Ok(Display {
            area: [
                0,
                0,
                side(self.free.size.width),
                side(self.free.size.height),
            ],
            scale: scale as f32,
        })
    }
    fn open(&mut self, display: Display, place: Place) -> Result<()> {
        let scale = f64::from(display.scale);
        let size = NSSize::new(place.size[0].into(), place.size[1].into());
        let [x, y] = place.at.map(|side| f64::from(side) / scale);
        // The system counts from the bottom.
        let top = self.free.origin.y + self.free.size.height;
        let origin = NSPoint::new(self.free.origin.x + x, top - y - size.height);
        let frame = NSRect::new(origin, size);
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(self.main),
            frame,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setOpaque(false);
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setIgnoresMouseEvents(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        let bounds = NSRect::new(NSPoint::default(), size);
        // SAFETY: NSImageView's designated initializer, on a subclass that
        // adds nothing to initialize.
        let view: Retained<Picture> =
            unsafe { msg_send![Picture::alloc(self.main), initWithFrame: bounds] };
        panel.setContentView(Some(&view));
        self.over = None;
        self.panel = Some(Panel {
            panel,
            view,
            frame,
            scale,
            pixels: place.pixels(display.scale),
            solid: Vec::new(),
            seen: false,
        });
        self.raise(self.topmost);
        Ok(())
    }
    fn present(&mut self, drawn: &[u8]) {
        let Some(panel) = &mut self.panel else { return };
        autoreleasepool(|_| match image(drawn, panel.pixels, panel.frame.size) {
            Ok(image) => {
                panel.view.setImage(Some(&image));
                let pixels = drawn.as_chunks::<4>().0;
                panel.solid = pixels.iter().map(|pixel| pixel[3] != 0).collect();
                if !panel.seen {
                    panel.seen = true;
                    panel.panel.orderFrontRegardless();
                }
            }
            Err(error) => eprintln!("BAR_ERROR {error:#}"),
        });
    }
    fn close(&mut self) {
        self.panel = None;
    }
    fn raise(&mut self, topmost: bool) {
        self.topmost = topmost;
        if let Some(panel) = &self.panel {
            panel.panel.setLevel(if topmost {
                NSPopUpMenuWindowLevel
            } else {
                NSNormalWindowLevel
            });
        }
    }
    fn pace(&mut self, moving: bool) {
        self.moving = moving;
    }
    /// The system lets only the application in front choose the pointer.
    fn pointer(&mut self, _: bool) {}
}

/// The displays as they stand: each one's rectangle and scale.
fn displays(main: MainThreadMarker) -> Vec<(NSRect, f64)> {
    NSScreen::screens(main)
        .iter()
        .map(|screen| (screen.frame(), screen.backingScaleFactor()))
        .collect()
}
/// What the timer runs until it is dropped.
pub struct Running {
    timer: Retained<NSTimer>,
    _reopen: Retained<Reopen>,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.timer.invalidate();
        SHARED.take();
        NSAppleEventManager::sharedAppleEventManager()
            .removeEventHandlerForEventClass_andEventID(CORE_EVENTS, REOPEN);
    }
}

/// Starts the bar, the menu bar's icon and the shortcuts on the main thread,
/// whose loop is already running.
pub fn start(shared: Shared, mut shortcuts: Registrar) -> Result<Running> {
    let main = MainThreadMarker::new().context("le fil principal est attendu")?;
    let changed = Arc::new(AtomicBool::new(true));
    let bell = changed.clone();
    shared.on_change(Window::Bar, move || bell.store(true, Ordering::SeqCst));
    SHARED.set(Some(shared.clone()));
    let glass = Floating {
        main,
        panel: None,
        free: NSRect::default(),
        topmost: true,
        moving: false,
        over: None,
    };
    // Gone once the application quits: its icon and its panel go with it.
    let bar = RefCell::new(Some(Bar::new(shared, glass)));
    let shortcuts = RefCell::new(move || shortcuts.poll());
    let known = RefCell::new(displays(main));
    let tick = RcBlock::new(move |_: NonNull<NSTimer>| {
        // The system may run its loop again inside a menu's.
        let (Ok(mut held), Ok(mut poll)) = (bar.try_borrow_mut(), shortcuts.try_borrow_mut())
        else {
            return;
        };
        poll();
        let Some(bar) = held.as_mut() else { return };
        let mut inputs = Vec::new();
        if changed.swap(false, Ordering::SeqCst) {
            inputs.push(Input::Changed);
        }
        let now = displays(main);
        if known.replace(now.clone()) != now {
            inputs.push(Input::Displays);
        }
        inputs.extend(bar.glass.follow_pointer());
        inputs.append(&mut INPUTS.take());
        if bar.glass.moving {
            inputs.push(Input::Frame);
        }
        if !inputs.is_empty() && !bar.turn(inputs) {
            *held = None;
        }
    });
    // SAFETY: the timer and its block stay on the main thread's loop.
    let timer = unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(FRAME.as_secs_f64(), true, &tick);
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        timer
    };
    // SAFETY: NSObject's initializer, on a subclass that adds no state.
    let reopen: Retained<Reopen> = unsafe { msg_send![Reopen::alloc(), init] };
    // SAFETY: the handler has the selector's signature, and `Running` keeps it
    // as long as the loop runs.
    unsafe {
        NSAppleEventManager::sharedAppleEventManager()
            .setEventHandler_andSelector_forEventClass_andEventID(
                &reopen,
                sel!(reopen:reply:),
                CORE_EVENTS,
                REOPEN,
            );
    }
    Ok(Running {
        timer,
        _reopen: reopen,
    })
}
