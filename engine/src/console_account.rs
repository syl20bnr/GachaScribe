//! The Tracel Console sign-in GachaScribe keeps for itself: made by code on
//! the Console's page, renewed by the Console's clients, and stored protected
//! by Windows for the current user, elsewhere in a file only that user reads.
//! No other application's sign-in is read.
use metabolic_console::{ConsoleCredentials, StoredSignIn};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracel::console::{
    AccessToken, ConsoleError, DeviceApproval, DeviceLogin, RefreshToken, SessionStore,
    SessionStoreError, StoredAppSession, env_from_environment,
};

/// The client GachaScribe signs in as: the Console lets in only the clients
/// it knows, and Track signs in as this one too.
const CLIENT_ID: &str = "tracel-cli";

/// What a `slow_down` adds to the wait between polls, as the device flow
/// prescribes.
const SLOW_DOWN: Duration = Duration::from_secs(5);

/// The sign-in's file, named after what protects it.
#[cfg(windows)]
const FILE: &str = "console-account.dpapi";
#[cfg(not(windows))]
const FILE: &str = "console-account.json";

/// The sign-in's file and the lock its renewals hold.
pub struct ConsoleAccount {
    file: PathBuf,
    lock: PathBuf,
}

/// The sign-in as it is written down, times in seconds since the epoch.
#[derive(Serialize, Deserialize)]
struct WrittenSession {
    access_token: String,
    access_token_expires_at: u64,
    refresh_token: String,
    refresh_token_expires_at: u64,
}

impl ConsoleAccount {
    /// The sign-in kept under `home`.
    pub fn kept_in(home: &Path) -> Self {
        Self {
            file: home.join(FILE),
            lock: home.join("console-account.lock"),
        }
    }

    /// Whether a sign-in is kept and has not run out.
    pub fn signed_in(&self) -> bool {
        matches!(self.load(), Ok(Some(session)) if !session.has_ended_at(SystemTime::now()))
    }

    /// The kept sign-in as credentials a connection renews by itself.
    ///
    /// # Errors
    ///
    /// The environment names no Console.
    pub fn credentials(self) -> Result<ConsoleCredentials, String> {
        let env = env_from_environment().map_err(|error| error.to_string())?;
        Ok(ConsoleCredentials::StoredSignIn(StoredSignIn::new(
            Arc::new(self),
            &env,
            CLIENT_ID,
        )))
    }

    /// Signs in by code: `show` gets the code and the page to enter it on,
    /// `wait` waits between polls and answers false to give up.
    ///
    /// # Errors
    ///
    /// The Console could not be reached, refused, or the person gave up.
    pub fn sign_in(
        &self,
        show: impl FnOnce(&str, &str),
        mut wait: impl FnMut(Duration) -> bool,
    ) -> Result<(), String> {
        let login = DeviceLogin::start(CLIENT_ID).map_err(sign_in_failure)?;
        show(&login.user_code, &login.verification_uri_complete);
        let expires = Instant::now() + login.expires_in;
        let mut interval = login.interval.max(Duration::from_secs(1));
        while Instant::now() < expires {
            if !wait(interval) {
                return Err("Connexion à Tracel Console abandonnée.".into());
            }
            match login.poll().map_err(sign_in_failure)? {
                DeviceApproval::Approved(issued) => {
                    let session = StoredAppSession::issued(issued, SystemTime::now());
                    return self.save(&session).map_err(|error| error.to_string());
                }
                DeviceApproval::PollLessOften => interval += SLOW_DOWN,
                _ => {}
            }
        }
        Err(sign_in_failure(ConsoleError::LoginExpired))
    }
}

impl SessionStore for ConsoleAccount {
    fn load(&self) -> Result<Option<StoredAppSession>, SessionStoreError> {
        let protected = match std::fs::read(&self.file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(store_failure(error)),
        };
        let written: WrittenSession =
            serde_json::from_slice(&protect(&protected, Protection::Remove)?)
                .map_err(store_failure)?;
        Ok(Some(StoredAppSession {
            access_token: AccessToken::new(written.access_token),
            access_token_expires_at: UNIX_EPOCH
                + Duration::from_secs(written.access_token_expires_at),
            refresh_token: RefreshToken::new(written.refresh_token),
            refresh_token_expires_at: UNIX_EPOCH
                + Duration::from_secs(written.refresh_token_expires_at),
        }))
    }

    fn save(&self, session: &StoredAppSession) -> Result<(), SessionStoreError> {
        let written = serde_json::to_vec(&WrittenSession {
            access_token: session.access_token.as_str().to_string(),
            access_token_expires_at: epoch_secs(session.access_token_expires_at),
            refresh_token: session.refresh_token.as_str().to_string(),
            refresh_token_expires_at: epoch_secs(session.refresh_token_expires_at),
        })
        .map_err(store_failure)?;
        let partial = self.file.with_extension("partial");
        write_private(&partial, &protect(&written, Protection::Apply)?).map_err(store_failure)?;
        std::fs::rename(&partial, &self.file).map_err(store_failure)
    }

    fn clear(&self) -> Result<(), SessionStoreError> {
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(store_failure(error)),
            _ => Ok(()),
        }
    }

    fn with_exclusion(&self, critical: &mut dyn FnMut()) -> Result<(), SessionStoreError> {
        let lock = File::create(&self.lock).map_err(store_failure)?;
        lock.lock().map_err(store_failure)?;
        critical();
        Ok(())
    }
}

fn epoch_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn store_failure(error: impl std::fmt::Display) -> SessionStoreError {
    SessionStoreError::new(error.to_string())
}

fn sign_in_failure(error: ConsoleError) -> String {
    match error {
        ConsoleError::LoginDenied => "La connexion à Tracel Console a été refusée.".into(),
        ConsoleError::LoginExpired => {
            "Le code Tracel Console a expiré avant d’être saisi. Réessayer.".into()
        }
        error => format!("Connexion à Tracel Console impossible : {error}"),
    }
}

/// Writes a file that only the current user can read, from its first byte.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A leftover could be readable by others: the file is always new.
        let _ = std::fs::remove_file(path);
        options.create_new(true).mode(0o600);
    }
    #[cfg(not(unix))]
    options.create(true).truncate(true);
    std::io::Write::write_all(&mut options.open(path)?, bytes)
}

/// Whether Windows' protection is put on or taken off.
#[derive(Clone, Copy)]
enum Protection {
    Apply,
    Remove,
}

/// `bytes` as they are: elsewhere than on Windows, the file's permissions
/// protect them.
#[cfg(not(windows))]
fn protect(bytes: &[u8], protection: Protection) -> Result<Vec<u8>, SessionStoreError> {
    match protection {
        Protection::Apply | Protection::Remove => Ok(bytes.to_vec()),
    }
}
/// `bytes` with Windows' protection for the current user applied or removed.
#[cfg(windows)]
fn protect(bytes: &[u8], protection: Protection) -> Result<Vec<u8>, SessionStoreError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(store_failure)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` borrows `bytes` for the call, which only reads it;
    // `output` is allocated by the call on success, copied once and freed.
    unsafe {
        let done = match protection {
            Protection::Apply => CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            ),
            Protection::Remove => CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            ),
        };
        if done == 0 {
            return Err(store_failure(std::io::Error::last_os_error()));
        }
        let copied = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(access_token: &str) -> StoredAppSession {
        let now = UNIX_EPOCH + Duration::from_secs(epoch_secs(SystemTime::now()));
        StoredAppSession {
            access_token: AccessToken::new(access_token.to_string()),
            access_token_expires_at: now + Duration::from_secs(3600),
            refresh_token: RefreshToken::new("test-refresh".to_string()),
            refresh_token_expires_at: now + Duration::from_secs(7200),
        }
    }

    #[test]
    fn a_sign_in_round_trips_and_its_file_is_the_users_alone() {
        let home = tempfile::tempdir().unwrap();
        let account = ConsoleAccount::kept_in(home.path());
        assert!(!account.signed_in());

        account.save(&session("test-access")).unwrap();

        assert!(account.load().unwrap() == Some(session("test-access")));
        assert!(account.signed_in());
        #[cfg(windows)]
        {
            let kept = std::fs::read(&account.file).unwrap();
            assert!(!kept.windows(4).any(|window| window == b"test"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = account.file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        account.clear().unwrap();
        assert!(account.load().unwrap().is_none());
    }

    #[test]
    fn an_ended_sign_in_signs_nobody_in() {
        let home = tempfile::tempdir().unwrap();
        let account = ConsoleAccount::kept_in(home.path());
        let ended = StoredAppSession {
            refresh_token_expires_at: UNIX_EPOCH + Duration::from_secs(1),
            ..session("test-access")
        };
        account.save(&ended).unwrap();
        assert!(!account.signed_in());
    }
}
