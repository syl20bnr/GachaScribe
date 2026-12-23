//! One application, several windows: each shows and changes the same state,
//! from the thread it lives on.
use crate::{
    hotkeys::Hotkeys,
    ui::{Application, Message},
};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};
use ueye::prelude::{Element, Program};

/// Which window did something, so that it is not told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Main,
    Bar,
}
/// Tells a window that what it shows may have changed.
type Bell = Box<dyn Fn() + Send + Sync>;
struct Cell {
    app: Mutex<Application>,
    /// Signalled with each change, for the thread that waits to open the main
    /// window.
    changed: Condvar,
    bells: Mutex<Vec<(Window, Bell)>>,
}
#[derive(Clone)]
pub struct Shared(Arc<Cell>);
impl Shared {
    pub fn new(app: Application) -> Self {
        Self(Arc::new(Cell {
            app: Mutex::new(app),
            changed: Condvar::new(),
            bells: Mutex::default(),
        }))
    }
    pub fn lock(&self) -> MutexGuard<'_, Application> {
        // A panic in one window's view leaves the state itself whole.
        self.0.app.lock().unwrap_or_else(|error| error.into_inner())
    }
    /// Does `message`, then tells the windows other than `from`.
    pub fn act(&self, from: Option<Window>, message: Message) {
        if matches!(message, Message::Refresh) {
            return;
        }
        self.lock().update(message);
        self.ring(from);
    }
    pub fn ring(&self, from: Option<Window>) {
        self.0.changed.notify_all();
        for (window, bell) in self.0.bells.lock().unwrap().iter() {
            if Some(*window) != from {
                bell();
            }
        }
    }
    /// Rings `bell`, from any thread, when `window` has something to show.
    pub fn on_change(&self, window: Window, bell: impl Fn() + Send + Sync + 'static) {
        self.0.bells.lock().unwrap().push((window, Box::new(bell)));
    }
    /// Waits until the main window is wanted; false when the application
    /// quits first.
    pub fn main_wanted(&self) -> bool {
        let app = self
            .0
            .changed
            .wait_while(self.lock(), |app| !app.main_shown && !app.quitting)
            .unwrap_or_else(|error| error.into_inner());
        !app.quitting
    }
    /// Follows what happens outside the windows, until the application quits:
    /// captures, transcriptions, sign-ins, and the system's answers about the
    /// shortcut.
    pub fn follow(self, hotkeys: Hotkeys) {
        loop {
            let recording = {
                let mut app = self.lock();
                if app.quitting {
                    return;
                }
                if app.hotkey_requested != hotkeys.requested() {
                    hotkeys.configure(app.hotkey_requested.clone());
                }
                let mut changed = false;
                while let Ok(result) = hotkeys.results.try_recv() {
                    app.hotkey_answered(result, hotkeys.active());
                    changed = true;
                }
                changed |= app.tick();
                changed |= app.follow_updates();
                let recording = app.state.recording || app.state.starting;
                drop(app);
                if changed {
                    self.ring(None);
                }
                recording
            };
            // Fifteen frames a second show a voice; the rest can wait.
            std::thread::sleep(Duration::from_millis(if recording { 66 } else { 120 }));
        }
    }
}

/// The program of one window over the shared application.
pub struct WindowProgram {
    pub shared: Shared,
    pub window: Window,
}
impl Program for WindowProgram {
    type Message = Message;
    fn update(&mut self, message: Message) {
        self.shared.act(Some(self.window), message);
    }
    fn view(&self) -> Element<Message> {
        let app = self.shared.lock();
        match self.window {
            Window::Main => crate::main_view::view(&app),
            Window::Bar => crate::mini_view::view(&app),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_window_hears_of_the_others_changes_and_quitting_ends_the_wait() {
        let root = tempfile::tempdir().unwrap();
        crate::database::initialize(root.path(), None).unwrap();
        let mut settings = crate::storage::Settings::new(root.path());
        settings.paused = true;
        let shared = Shared::new(Application::new(root.path().into(), settings).unwrap());
        let heard = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        for (at, window) in [Window::Main, Window::Bar].into_iter().enumerate() {
            let heard = heard.clone();
            shared.on_change(window, move || {
                heard[at].fetch_add(1, Ordering::SeqCst);
            });
        }
        let counts = || [0, 1].map(|at: usize| heard[at].load(Ordering::SeqCst));
        shared.act(Some(Window::Bar), Message::BarDock(false));
        assert_eq!(counts(), [1, 0]);
        shared.act(None, Message::ToggleBar);
        assert_eq!(counts(), [2, 1]);
        // What a bell sends back is not a change.
        shared.act(Some(Window::Main), Message::Refresh);
        assert_eq!(counts(), [2, 1]);
        let waiting = shared.clone();
        let wait = std::thread::spawn(move || waiting.main_wanted());
        shared.act(None, Message::OpenMain);
        assert!(wait.join().unwrap());
        shared.act(None, Message::CloseMain);
        let waiting = shared.clone();
        let wait = std::thread::spawn(move || waiting.main_wanted());
        shared.act(None, Message::Quit);
        assert!(!wait.join().unwrap());
    }
}
