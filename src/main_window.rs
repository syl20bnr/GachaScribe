//! The main window's life: closed, it waits in the tray.
use crate::{
    APP_NAME, design,
    shared::{Shared, Window, WindowProgram},
    ui::Message,
};
use anyhow::Result;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use ueye::host::{HostOptions, WindowAction, WindowEvent, run_started_with};

pub const SIZE: (f32, f32) = (1180.0, 780.0);
const SMALLEST: (f32, f32) = (860.0, 560.0);

/// Runs the main window on this thread, the process's main one, until the
/// application quits. It opens once it is wanted: the bar alone uses no
/// graphics card.
///
/// # Errors
///
/// Why the window could not open or failed.
pub fn run(shared: Shared) -> Result<()> {
    if !shared.main_wanted() {
        return Ok(());
    }
    let options = HostOptions {
        title: APP_NAME.into(),
        app_id: Some("gachascribe".into()),
        size: SIZE,
        min_size: Some(SMALLEST),
        theme: design::theme(),
        icon: Some(include_bytes!("../assets/brand/gachascribe.png").into()),
        persistence: Some(shared.lock().root.join("window.json")),
        ..HostOptions::default()
    };
    let program = {
        let shared = shared.clone();
        move |_| {
            Ok(WindowProgram {
                shared,
                window: Window::Main,
            })
        }
    };
    // The calls answered so far, and whether the window is hidden.
    let mut answered = shared.lock().main_calls;
    let asleep = Arc::new(AtomicBool::new(false));
    run_started_with(program, options, move |_, dispatch, event| match event {
        WindowEvent::Opened => {
            let (dispatch, asleep) = (dispatch.clone(), asleep.clone());
            let app = shared.clone();
            shared.on_change(Window::Main, move || {
                // Hidden, it wakes only to be shown again or to quit.
                let wanted = || {
                    let app = app.lock();
                    app.main_shown || app.quitting
                };
                if !asleep.load(Ordering::SeqCst) || wanted() {
                    dispatch.send(Message::Refresh);
                }
            });
            WindowAction::Default
        }
        WindowEvent::CloseRequested => {
            shared.act(Some(Window::Main), Message::CloseMain);
            asleep.store(true, Ordering::SeqCst);
            WindowAction::Hide
        }
        WindowEvent::Poll => {
            let (shown, calls, quitting) = {
                let app = shared.lock();
                (app.main_shown, app.main_calls, app.quitting)
            };
            if quitting {
                WindowAction::Close
            } else if shown && calls != answered {
                answered = calls;
                asleep.store(false, Ordering::SeqCst);
                WindowAction::Show
            } else if !shown && !asleep.swap(true, Ordering::SeqCst) {
                WindowAction::Hide
            } else {
                WindowAction::Default
            }
        }
        _ => WindowAction::Default,
    })?;
    Ok(())
}
