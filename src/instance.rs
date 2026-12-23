//! What a second launch asks of the application already running: one instance
//! holds the data. On Linux it is also how a desktop without global shortcuts
//! gets them: its own settings can run these commands.
use crate::ui::Message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Open,
    ToggleCapture,
    ToggleBar,
    ToggleLive,
}
impl Ask {
    const ALL: [Self; 4] = [
        Self::Open,
        Self::ToggleCapture,
        Self::ToggleBar,
        Self::ToggleLive,
    ];

    /// What the command line asks of a running instance: its window, unless
    /// an argument names something else.
    pub fn of(arguments: &[String]) -> Self {
        let has = |flag: &str| arguments.iter().any(|argument| argument == flag);
        if has("--toggle-capture") {
            Self::ToggleCapture
        } else if has("--toggle-bar") {
            Self::ToggleBar
        } else if has("--toggle-live") {
            Self::ToggleLive
        } else {
            Self::Open
        }
    }
    /// The one sent as `number`.
    pub fn numbered(number: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|ask| *ask as usize == number)
    }
    pub fn message(self) -> Message {
        match self {
            Self::Open => Message::OpenMain,
            Self::ToggleCapture => Message::Toggle,
            Self::ToggleBar => Message::ToggleBar,
            Self::ToggleLive => Message::Realtime,
        }
    }
}

#[cfg(windows)]
pub fn ask(ask: Ask) -> bool {
    crate::overlay::ask(ask)
}

#[cfg(unix)]
pub use socket::{Listener, ask};

/// Each ask is one byte on a socket in the data folder.
#[cfg(unix)]
mod socket {
    use super::Ask;
    use crate::{migration::root_path, shared::Shared};
    use anyhow::{Context as _, Result};
    use std::{
        io::{Read as _, Write as _},
        os::unix::net::{UnixListener, UnixStream},
        path::{Path, PathBuf},
        time::Duration,
    };

    fn path(root: &Path) -> PathBuf {
        root.join("instance.sock")
    }
    /// Asks the instance already running for `ask`; false without one.
    pub fn ask(ask: Ask) -> bool {
        UnixStream::connect(path(&root_path()))
            .and_then(|mut stream| stream.write_all(&[ask as u8]))
            .is_ok()
    }
    /// Answers until it is dropped.
    pub struct Listener(PathBuf);
    impl Listener {
        /// `root` is locked by this process: a socket left there is nobody's.
        pub fn start(root: &Path, shared: Shared) -> Result<Self> {
            let path = path(root);
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path)
                .with_context(|| format!("Écoute sur {}", path.display()))?;
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if shared.lock().quitting {
                        return;
                    }
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let mut asked = [0];
                    if stream.read_exact(&mut asked).is_ok()
                        && let Some(ask) = Ask::numbered(asked[0].into())
                    {
                        shared.act(None, ask.message());
                    }
                }
            });
            Ok(Self(path))
        }
    }
    impl Drop for Listener {
        fn drop(&mut self) {
            // Wakes the thread, which sees that the application has quit.
            let _ = UnixStream::connect(&self.0);
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::{storage::Settings, ui::Application};

        #[test]
        fn a_second_launch_is_heard_and_leaves_no_socket_behind() {
            let root = tempfile::tempdir().unwrap();
            crate::database::initialize(root.path(), None).unwrap();
            let mut settings = Settings::new(root.path());
            settings.paused = true;
            let shared = Shared::new(Application::new(root.path().into(), settings).unwrap());
            std::fs::write(path(root.path()), b"left by a crash").unwrap();
            let listener = Listener::start(root.path(), shared.clone()).unwrap();
            let mut stream = UnixStream::connect(path(root.path())).unwrap();
            stream.write_all(&[Ask::ToggleBar as u8]).unwrap();
            let shown = (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                shared.lock().bar_shown
            });
            assert!(shown);
            drop(listener);
            assert!(!path(root.path()).exists());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_asks_for_the_window_unless_it_names_a_toggle() {
        let of = |line: &str| Ask::of(&line.split(' ').map(String::from).collect::<Vec<_>>());
        assert_eq!(of("--background"), Ask::Open);
        assert_eq!(of("--toggle-capture"), Ask::ToggleCapture);
        assert_eq!(of("--toggle-bar"), Ask::ToggleBar);
        assert_eq!(of("--toggle-live"), Ask::ToggleLive);
        for ask in Ask::ALL {
            assert_eq!(Ask::numbered(ask as usize), Some(ask));
        }
        assert_eq!(Ask::numbered(4), None);
    }
}
