//! The global shortcuts, taken from the system away from any redraw. Windows
//! and X11 hand them to a thread of their own, macOS to the main one, and
//! Wayland leaves them to the desktop's portal.
use crate::service::Command;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
    mpsc,
};

#[cfg(target_os = "linux")]
#[path = "hotkeys/portal.rs"]
mod portal;

/// A shortcut the settings do not change.
pub struct Fixed {
    pub key: String,
    /// What it is for, as a desktop lists it, and the name it goes by there.
    pub title: &'static str,
    pub name: &'static str,
    pub act: Box<dyn Fn() + Send + Sync>,
}
struct Actions {
    commands: mpsc::Sender<Command>,
    fixed: Vec<Fixed>,
}
impl Actions {
    fn capture(&self) {
        let _ = self.commands.send(Command::Toggle);
    }
}
type Results = mpsc::Sender<Result<String, String>>;

/// The shortcuts as the rest of the application sees them, from any thread.
pub struct Hotkeys {
    /// What the shortcut should be now; closing it releases them all.
    tx: Option<mpsc::Sender<String>>,
    pub results: mpsc::Receiver<Result<String, String>>,
    active: Arc<Mutex<String>>,
    /// The last one asked for, taken or not.
    requested: Mutex<String>,
    #[cfg(windows)]
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}
/// The other end, on the thread that holds them.
struct Requests {
    initial: String,
    actions: Actions,
    asked: mpsc::Receiver<String>,
    results: Results,
    active: Arc<Mutex<String>>,
}
impl Hotkeys {
    fn pair(
        initial: String,
        commands: mpsc::Sender<Command>,
        fixed: Vec<Fixed>,
    ) -> (Self, Requests) {
        let (tx, asked) = mpsc::channel();
        let (tell, results) = mpsc::channel();
        let active = Arc::new(Mutex::new(String::new()));
        let handle = Self {
            tx: Some(tx),
            results,
            active: active.clone(),
            requested: Mutex::new(initial.clone()),
            #[cfg(windows)]
            thread_id: 0,
            thread: None,
        };
        let requests = Requests {
            initial,
            actions: Actions { commands, fixed },
            asked,
            results: tell,
            active,
        };
        (handle, requests)
    }
    pub fn requested(&self) -> String {
        self.requested.lock().unwrap().clone()
    }
    pub fn configure(&self, key: String) {
        self.requested.lock().unwrap().clone_from(&key);
        if let Some(tx) = &self.tx {
            let _ = tx.send(key);
        }
        self.wake();
    }
    pub fn active(&self) -> String {
        self.active.lock().unwrap().clone()
    }
    #[cfg(windows)]
    fn wake(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
        // SAFETY: posts to a thread, or to none once it has ended.
        unsafe { PostThreadMessageW(self.thread_id, WM_APP + 17, 0, 0) };
    }
    /// The other threads wait on the channel itself, or look at it often.
    #[cfg(not(windows))]
    fn wake(&self) {}
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.tx = None;
        self.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
impl Hotkeys {
    /// Takes the shortcuts, on a thread with a message loop of its own.
    pub fn new(
        initial: String,
        commands: mpsc::Sender<Command>,
        fixed: Vec<Fixed>,
    ) -> anyhow::Result<Self> {
        use windows_sys::Win32::{
            System::Threading::GetCurrentThreadId,
            UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage},
        };
        let (mut handle, requests) = Self::pair(initial, commands, fixed);
        let (ready, started) = mpsc::channel();
        handle.thread = Some(std::thread::spawn(move || {
            let mut registrar = match Registrar::new(requests) {
                Ok(registrar) => registrar,
                Err(error) => return drop(ready.send(Err(error))),
            };
            // SAFETY: names this thread.
            let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
            let mut message = MSG::default();
            // SAFETY: this thread's own message loop.
            while registrar.poll()
                && unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0
            {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }));
        handle.thread_id = started.recv_timeout(std::time::Duration::from_secs(3))??;
        Ok(handle)
    }
}
#[cfg(target_os = "macos")]
impl Hotkeys {
    /// The shortcuts, taken once the main thread, whose they are, makes the
    /// [`Registrar`] of what comes with them.
    pub fn new(
        initial: String,
        commands: mpsc::Sender<Command>,
        fixed: Vec<Fixed>,
    ) -> (Self, impl FnOnce() -> anyhow::Result<Registrar>) {
        let (handle, requests) = Self::pair(initial, commands, fixed);
        (handle, move || Registrar::new(requests))
    }
}
#[cfg(target_os = "linux")]
impl Hotkeys {
    /// Takes the shortcuts from the desktop: on Wayland through its portal,
    /// else from the X server.
    pub fn new(
        initial: String,
        commands: mpsc::Sender<Command>,
        fixed: Vec<Fixed>,
    ) -> anyhow::Result<Self> {
        let (mut handle, requests) = Self::pair(initial, commands, fixed);
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
        handle.thread = Some(std::thread::Builder::new().name("shortcuts".into()).spawn(
            move || {
                if wayland {
                    if let Err(error) = portal::run(requests) {
                        eprintln!("HOTKEY_PORTAL_ERROR {error:#}");
                    }
                    return;
                }
                // The manager says nothing when there is no server.
                if let Err(error) = x11rb::connect(None) {
                    return refuse(&requests, &format!("serveur X injoignable ({error})"));
                }
                match Registrar::new(requests) {
                    Ok(mut registrar) => while registrar.wait() {},
                    Err(error) => eprintln!("HOTKEY_THREAD_ERROR {error:#}"),
                }
            },
        )?);
        Ok(handle)
    }
}
/// Says that no shortcut can be had, and what does the same.
#[cfg(target_os = "linux")]
fn refuse(requests: &Requests, reason: &str) {
    let _ = requests.results.send(Err(format!(
        "{reason}. Dans les réglages du bureau, associez une touche à « gachascribe --toggle-capture », et d’autres à « gachascribe --toggle-live » et « gachascribe --toggle-bar »"
    )));
}

/// Holds the shortcuts on the thread the system wants them on.
pub struct Registrar {
    manager: GlobalHotKeyManager,
    held: Option<HotKey>,
    selected: Arc<AtomicU32>,
    reserved: Vec<HotKey>,
    asked: mpsc::Receiver<String>,
    results: Results,
    active: Arc<Mutex<String>>,
}
impl Registrar {
    fn new(requests: Requests) -> anyhow::Result<Self> {
        let Requests {
            initial,
            actions,
            asked,
            results,
            active,
        } = requests;
        let manager = GlobalHotKeyManager::new()?;
        let selected = Arc::new(AtomicU32::new(0));
        let mut refused = Vec::new();
        let take = |key: &str| -> anyhow::Result<HotKey> {
            let key = key.parse()?;
            manager.register(key)?;
            Ok(key)
        };
        // One another application holds leaves the others.
        let fixed: Vec<_> = actions
            .fixed
            .iter()
            .map(|fixed| match take(&fixed.key) {
                Ok(key) => {
                    eprintln!("HOTKEY_READY {} {}", fixed.name, fixed.key);
                    Some(key)
                }
                Err(error) => {
                    refused.push(format!("{} ({}) : {error}", fixed.key, fixed.title));
                    None
                }
            })
            .collect();
        let reserved = fixed.iter().flatten().copied().collect();
        let capture = selected.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state != HotKeyState::Pressed {
                return;
            }
            if event.id == capture.load(Ordering::SeqCst) {
                eprintln!("HOTKEY_PRESSED {}", event.id);
                actions.capture();
            } else if let Some(at) = fixed
                .iter()
                .position(|key| key.is_some_and(|key| key.id() == event.id))
            {
                (actions.fixed[at].act)();
            }
        }));
        let mut registrar = Self {
            manager,
            held: None,
            selected,
            reserved,
            asked,
            results,
            active,
        };
        registrar.configure(&initial);
        for error in refused {
            let _ = registrar.results.send(Err(error));
        }
        Ok(registrar)
    }
    /// Takes the shortcuts asked for since; false once none is wanted.
    #[cfg(not(target_os = "linux"))]
    pub fn poll(&mut self) -> bool {
        loop {
            match self.asked.try_recv() {
                Ok(key) => self.configure(&key),
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
    }
    /// Waits for the next shortcut and takes it; false once none is wanted.
    #[cfg(target_os = "linux")]
    fn wait(&mut self) -> bool {
        self.asked.recv().map(|key| self.configure(&key)).is_ok()
    }
    fn configure(&mut self, key: &str) {
        let result = (|| -> anyhow::Result<()> {
            let hotkey: HotKey = key.parse()?;
            anyhow::ensure!(
                !self.reserved.contains(&hotkey),
                "déjà pris par un autre raccourci de GachaScribe"
            );
            if self.held == Some(hotkey) {
                return Ok(());
            }
            self.manager.register(hotkey)?;
            if let Some(previous) = self.held.replace(hotkey) {
                let _ = self.manager.unregister(previous);
            }
            self.selected.store(hotkey.id(), Ordering::SeqCst);
            *self.active.lock().unwrap() = key.into();
            Ok(())
        })();
        let _ = self.results.send(match result {
            Ok(()) => {
                eprintln!("HOTKEY_READY {key}");
                Ok(key.into())
            }
            Err(error) => {
                eprintln!("HOTKEY_UNAVAILABLE {key}: {error:#}");
                Err(format!("{error:#}"))
            }
        });
    }
}

// Off Windows a test has no desktop to take a shortcut from.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Duration;

    // No input injection or capture service: only native registration and cleanup.
    #[test]
    fn native_registration_reconfiguration_and_release() {
        let (commands, _unused) = mpsc::channel();
        let first = "Ctrl+Alt+Shift+F23".to_owned();
        let second = "Ctrl+Alt+Shift+F24".to_owned();
        let reserved = "Ctrl+Alt+Shift+F22".to_string();
        let keys = Hotkeys::new(
            first.clone(),
            commands.clone(),
            vec![Fixed {
                key: reserved.clone(),
                title: "test",
                name: "test",
                act: Box::new(|| {}),
            }],
        )
        .unwrap();
        assert_eq!(
            keys.results.recv_timeout(Duration::from_secs(3)).unwrap(),
            Ok(first.clone())
        );
        keys.configure(reserved);
        assert!(
            keys.results
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .is_err()
        );
        assert_eq!(keys.active(), first);
        keys.configure("invalid-shortcut".into());
        assert!(
            keys.results
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .is_err()
        );
        assert_eq!(keys.active(), first);
        keys.configure(second.clone());
        assert_eq!(
            keys.results.recv_timeout(Duration::from_secs(3)).unwrap(),
            Ok(second.clone())
        );
        drop(keys);
        let keys = Hotkeys::new(second.clone(), commands, vec![]).unwrap();
        assert_eq!(
            keys.results.recv_timeout(Duration::from_secs(3)).unwrap(),
            Ok(second)
        );
        drop(keys);
    }
}
