//! The icon in the system tray, and its menu. It lives on the thread that
//! creates it, which must dispatch window messages.
use crate::{APP_NAME, shared::Shared, ui::Message};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

/// The icons' numbers in the executable's resources (`gachascribe.rc`).
const RESTING: u16 = 2;
const RECORDING: u16 = 3;

pub struct Tray {
    icon: TrayIcon,
    recording: bool,
}
/// The icon numbered `ordinal`, at the size the tray shows: the resource
/// holds one drawn for each.
fn drawn(ordinal: u16) -> anyhow::Result<Icon> {
    // SAFETY: reads a system setting.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    Ok(Icon::from_resource(ordinal, Some((side, side)))?)
}
impl Tray {
    pub fn new(shared: Shared) -> anyhow::Result<Self> {
        let open = MenuItem::new(format!("Ouvrir {APP_NAME}"), true, None);
        let bar = MenuItem::new("Afficher / masquer les sous-titres\tCtrl+F9", true, None);
        let capture = MenuItem::new("Démarrer / arrêter la capture", true, None);
        let quit = MenuItem::new("Quitter", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &bar,
            &capture,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let chosen = [
            (open.id().clone(), Message::OpenMain),
            (bar.id().clone(), Message::ToggleBar),
            (capture.id().clone(), Message::Toggle),
            (quit.id().clone(), Message::Quit),
        ];
        let from_menu = shared.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some((_, message)) = chosen.iter().find(|(id, _)| *id == event.id) {
                from_menu.act(None, message.clone());
            }
        }));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                shared.act(None, Message::OpenMain);
            }
        }));
        Ok(Self {
            icon: TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_tooltip(APP_NAME)
                .with_icon(drawn(RESTING)?)
                .build()?,
            recording: false,
        })
    }
    pub fn show(&mut self, recording: bool) {
        if self.recording == recording {
            return;
        }
        self.recording = recording;
        let (ordinal, tooltip) = match recording {
            true => (RECORDING, format!("{APP_NAME} · enregistrement en cours")),
            false => (RESTING, APP_NAME.to_string()),
        };
        match drawn(ordinal) {
            Ok(icon) => drop(self.icon.set_icon(Some(icon))),
            Err(error) => eprintln!("TRAY_ICON_ERROR {error:#}"),
        }
        let _ = self.icon.set_tooltip(Some(tooltip));
    }
}
