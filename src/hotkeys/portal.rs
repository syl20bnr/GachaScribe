//! The shortcuts on Wayland, where only the desktop hears every key: its
//! portal is asked for them, and the person may choose others there.
use super::{Fixed, Requests, refuse};
use anyhow::{Context as _, Result};
use ashpd::{
    AppID,
    desktop::{
        CreateSessionOptions, Session,
        global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut},
    },
};
use futures_util::StreamExt as _;
use global_hotkey::hotkey::{HotKey, Modifiers};
use pollster::block_on;
use std::sync::Arc;

const CAPTURE: &str = "capture";

/// `key` as the shortcuts specification writes it: `CTRL+SHIFT+F9`.
fn trigger(key: &str) -> Result<String> {
    let hotkey: HotKey = key.parse()?;
    let mut parts: Vec<String> = [
        (Modifiers::CONTROL, "CTRL"),
        (Modifiers::ALT, "ALT"),
        (Modifiers::SHIFT, "SHIFT"),
        (Modifiers::SUPER, "LOGO"),
    ]
    .into_iter()
    .filter(|(modifier, _)| hotkey.mods.contains(*modifier))
    .map(|(_, name)| name.into())
    .collect();
    let name = hotkey.key.to_string();
    parts.push(match name.strip_prefix("Key") {
        Some(letter) => letter.to_lowercase(),
        None => name.strip_prefix("Digit").unwrap_or(&name).into(),
    });
    Ok(parts.join("+"))
}
async fn bind(
    portal: &GlobalShortcuts,
    capture: &str,
    fixed: &[Fixed],
) -> Result<Session<GlobalShortcuts>> {
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    let mut wanted = vec![
        NewShortcut::new(CAPTURE, "Démarrer ou arrêter la capture")
            .preferred_trigger(trigger(capture)?.as_str()),
    ];
    for Fixed {
        key, title, name, ..
    } in fixed
    {
        wanted.push(NewShortcut::new(*name, *title).preferred_trigger(trigger(key)?.as_str()));
    }
    let bound = portal
        .bind_shortcuts(&session, &wanted, None, BindShortcutsOptions::default())
        .await?
        .response()?;
    for shortcut in bound.shortcuts() {
        eprintln!(
            "HOTKEY_READY {} {} portal",
            shortcut.id(),
            shortcut.trigger_description()
        );
    }
    Ok(session)
}

/// Holds the shortcuts until none is wanted.
///
/// # Errors
///
/// The desktop's portal stopped answering.
pub fn run(requests: Requests) -> Result<()> {
    // Lets the desktop name the application; older ones do without.
    if let Ok(id) = AppID::try_from(crate::APP_ID) {
        let _ = block_on(ashpd::register_host_app(id));
    }
    let opened = block_on(async {
        let portal = GlobalShortcuts::new().await?;
        let activated = portal.receive_activated().await?;
        Ok::<_, ashpd::Error>((portal, activated))
    });
    let (portal, activated) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            refuse(&requests, "ce bureau ne propose pas de raccourcis globaux");
            return Err(error).context("GlobalShortcuts");
        }
    };
    let Requests {
        initial,
        actions,
        asked,
        results,
        active,
    } = requests;
    let actions = Arc::new(actions);
    let heard = actions.clone();
    // Ends with the process: the stream has no end of its own.
    std::thread::spawn(move || {
        block_on(async {
            let mut activated = std::pin::pin!(activated);
            while let Some(shortcut) = activated.next().await {
                match shortcut.shortcut_id() {
                    CAPTURE => heard.capture(),
                    name => {
                        if let Some(fixed) = heard.fixed.iter().find(|fixed| fixed.name == name) {
                            (fixed.act)();
                        }
                    }
                }
            }
        });
    });
    let mut session = None;
    let mut wanted = Some(initial);
    while let Some(key) = wanted {
        // The portal binds once a session: another shortcut takes another.
        if let Some(session) = session.take() {
            let session: Session<GlobalShortcuts> = session;
            let _ = block_on(session.close());
        }
        let _ = results.send(match block_on(bind(&portal, &key, &actions.fixed)) {
            Ok(bound) => {
                session = Some(bound);
                active.lock().unwrap().clone_from(&key);
                Ok(key)
            }
            Err(error) => Err(format!("{error:#}")),
        });
        wanted = asked.recv().ok();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::trigger;

    #[test]
    fn a_shortcut_is_written_as_the_portal_reads_it() {
        assert_eq!(trigger("Ctrl+Shift+F9").unwrap(), "CTRL+SHIFT+F9");
        assert_eq!(trigger("Super+Alt+K").unwrap(), "ALT+LOGO+k");
        assert_eq!(trigger("Ctrl+1").unwrap(), "CTRL+1");
        assert!(trigger("nothing").is_err());
    }
}
