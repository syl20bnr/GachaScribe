//! The icon in the notification area, or the menu bar, and its menu. It lives
//! on the thread that creates it: on Windows one that dispatches window
//! messages, on macOS the main one.
use crate::{APP_NAME, shared::Shared, ui::Message};
use std::sync::Arc;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

pub struct Tray {
    icon: TrayIcon,
    recording: bool,
}
/// The icon as the executable's resources hold it (`gachascribe.rc`), at the
/// size the tray shows: there is one drawn for each.
#[cfg(windows)]
fn drawn(recording: bool) -> anyhow::Result<Icon> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    // SAFETY: reads a system setting.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let ordinal = if recording { 3 } else { 2 };
    Ok(Icon::from_resource(ordinal, Some((side, side)))?)
}
/// The icon at 64 pixels: the system reduces it.
#[cfg(not(windows))]
fn drawn(recording: bool) -> anyhow::Result<Icon> {
    let picture: &[u8] = if recording {
        include_bytes!("../assets/brand/gachascribe-tray-recording.png")
    } else {
        include_bytes!("../assets/brand/gachascribe-tray.png")
    };
    let mut reader = png::Decoder::new(std::io::Cursor::new(picture)).read_info()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let mut pixels = vec![0; width as usize * height as usize * 4];
    let read = reader.next_frame(&mut pixels)?;
    anyhow::ensure!(read.buffer_size() == pixels.len(), "icône RGBA attendue");
    Ok(Icon::from_rgba(pixels, width, height)?)
}
impl Tray {
    pub fn new(shared: Shared) -> anyhow::Result<Self> {
        let open = MenuItem::new(format!("Ouvrir {APP_NAME}"), true, None);
        // Only Windows aligns what follows a tab, as its own shortcuts.
        let with = |label: &str, key: &str| match cfg!(windows) {
            true => format!("{label}\t{key}"),
            false => label.to_string(),
        };
        let bar = MenuItem::new(
            with("Afficher / masquer la barre", crate::ui::BAR_KEY),
            true,
            None,
        );
        let live = MenuItem::new(
            with(
                "Démarrer / arrêter les sous-titres en direct",
                crate::ui::LIVE_KEY,
            ),
            true,
            None,
        );
        let capture = MenuItem::new("Démarrer / arrêter la capture", true, None);
        let quit = MenuItem::new("Quitter", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &bar,
            &live,
            &capture,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let chosen = [
            (open.id().clone(), Message::OpenMain),
            (bar.id().clone(), Message::ToggleBar),
            (live.id().clone(), Message::Realtime),
            (capture.id().clone(), Message::Toggle),
            (quit.id().clone(), Message::Quit),
        ];
        let from_menu = shared.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, message)) = chosen.iter().find(|(id, _)| *id == event.id) {
                from_menu.act(None, message.clone());
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                // In the menu bar a click opens the menu.
                && !cfg!(target_os = "macos")
            {
                shared.act(None, Message::OpenMain);
            }
        }));
        Ok(Self {
            icon: TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(cfg!(target_os = "macos"))
                .with_tooltip(APP_NAME)
                .with_icon(drawn(false)?)
                .build()?,
            recording: false,
        })
    }
    pub fn show(&mut self, recording: bool) {
        if self.recording == recording {
            return;
        }
        self.recording = recording;
        let tooltip = match recording {
            true => format!("{APP_NAME} · enregistrement en cours"),
            false => APP_NAME.to_string(),
        };
        match drawn(recording) {
            Ok(icon) => drop(self.icon.set_icon(Some(icon))),
            Err(error) => eprintln!("TRAY_ICON_ERROR {error:#}"),
        }
        let _ = self.icon.set_tooltip(Some(tooltip));
    }
}
