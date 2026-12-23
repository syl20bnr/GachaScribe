//! The global shortcut has its own Win32 message loop, independent of redraws.
use crate::service::Command;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
    mpsc,
};

/// A second shortcut, fixed, and what it does.
pub type BarShortcut = Option<(String, Arc<dyn Fn() + Send + Sync>)>;
struct Actions {
    commands: mpsc::Sender<Command>,
    bar: BarShortcut,
}
pub struct Hotkeys {
    tx: mpsc::Sender<Option<String>>,
    pub results: mpsc::Receiver<Result<String, String>>,
    active: Arc<Mutex<String>>,
    /// The last one asked for, taken or not.
    requested: Mutex<String>,
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Hotkeys {
    pub fn new(
        initial: String,
        commands: mpsc::Sender<Command>,
        bar: BarShortcut,
    ) -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (results_tx, results) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let active = Arc::new(Mutex::new(String::new()));
        let current = active.clone();
        let requested = Mutex::new(initial.clone());
        let actions = Actions { commands, bar };
        let thread = std::thread::spawn(move || {
            let result = run(initial, actions, rx, results_tx, current, ready_tx);
            if let Err(error) = result {
                eprintln!("HOTKEY_THREAD_ERROR {error:#}");
            }
        });
        let thread_id = ready_rx.recv_timeout(std::time::Duration::from_secs(3))??;
        Ok(Self {
            tx,
            results,
            active,
            requested,
            thread_id,
            thread: Some(thread),
        })
    }
    pub fn requested(&self) -> String {
        self.requested.lock().unwrap().clone()
    }
    pub fn configure(&self, key: String) {
        self.requested.lock().unwrap().clone_from(&key);
        let _ = self.tx.send(Some(key));
        self.wake();
    }
    pub fn active(&self) -> String {
        self.active.lock().unwrap().clone()
    }
    fn wake(&self) {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                self.thread_id,
                windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 17,
                0,
                0,
            );
        }
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        let _ = self.tx.send(None);
        self.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn run(
    initial: String,
    actions: Actions,
    rx: mpsc::Receiver<Option<String>>,
    results: mpsc::Sender<Result<String, String>>,
    active: Arc<Mutex<String>>,
    ready: mpsc::Sender<anyhow::Result<u32>>,
) -> anyhow::Result<()> {
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage},
    };
    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            let _ = ready.send(Err(anyhow::anyhow!("{error}")));
            return Ok(());
        }
    };
    let selected = Arc::new(AtomicU32::new(0));
    let selected_event = selected.clone();
    let mut bar_error = None;
    let bar_key =
        actions.bar.as_ref().and_then(|(key, _)| {
            match (|| -> anyhow::Result<HotKey> {
                let key = key.parse()?;
                manager.register(key)?;
                Ok(key)
            })() {
                Ok(key) => {
                    eprintln!("BAR_HOTKEY_READY {}", key.id());
                    Some(key)
                }
                Err(error) => {
                    bar_error = Some(format!("Mini barre : {error}"));
                    None
                }
            }
        });
    let bar_id = bar_key.map(|key| key.id());
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state != HotKeyState::Pressed {
            return;
        }
        if event.id == selected_event.load(Ordering::SeqCst) {
            eprintln!("HOTKEY_PRESSED {}", event.id);
            let _ = actions.commands.send(Command::Toggle);
        } else if Some(event.id) == bar_id
            && let Some((_, toggle)) = &actions.bar
        {
            toggle();
        }
    }));
    let mut held = None;
    configure(
        &manager, &initial, &mut held, &selected, &active, &results, bar_key,
    );
    if let Some(error) = bar_error {
        let _ = results.send(Err(error));
    }
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    loop {
        let mut message = MSG::default();
        let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        while let Ok(request) = rx.try_recv() {
            let Some(key) = request else {
                return Ok(());
            };
            configure(
                &manager, &key, &mut held, &selected, &active, &results, bar_key,
            );
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}
fn configure(
    manager: &GlobalHotKeyManager,
    key: &str,
    held: &mut Option<HotKey>,
    selected: &AtomicU32,
    active: &Mutex<String>,
    results: &mpsc::Sender<Result<String, String>>,
    reserved: Option<HotKey>,
) {
    let result = (|| -> anyhow::Result<()> {
        let hotkey: HotKey = key.parse()?;
        anyhow::ensure!(
            reserved != Some(hotkey),
            "Ctrl+F9 est réservé à la mini barre"
        );
        if held.as_ref() == Some(&hotkey) {
            return Ok(());
        }
        manager.register(hotkey)?;
        if let Some(previous) = held.take() {
            let _ = manager.unregister(previous);
        }
        *held = Some(hotkey);
        selected.store(hotkey.id(), Ordering::SeqCst);
        *active.lock().unwrap() = key.into();
        Ok(())
    })();
    match result {
        Ok(()) => {
            eprintln!("HOTKEY_READY {key} dedicated-message-loop");
            let _ = results.send(Ok(key.into()));
        }
        Err(error) => {
            eprintln!("HOTKEY_UNAVAILABLE {key}: {error:#}");
            let _ = results.send(Err(format!("{error:#}")));
        }
    }
}

#[cfg(test)]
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
            Some((reserved.clone(), Arc::new(|| {}))),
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
        let keys = Hotkeys::new(second.clone(), commands, None).unwrap();
        assert_eq!(
            keys.results.recv_timeout(Duration::from_secs(3)).unwrap(),
            Ok(second)
        );
        drop(keys);
    }
}
