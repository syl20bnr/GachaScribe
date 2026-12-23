//! The ChatGPT sign-in, in a file only the current user can read: Windows also
//! encrypts it for them; elsewhere the file's permissions alone protect it.
use anyhow::Result;
use std::path::PathBuf;
const FILE: &str = if cfg!(windows) {
    "chatgpt-plan.dpapi"
} else {
    "chatgpt-plan.json"
};
pub struct Vault {
    path: PathBuf,
}
impl Vault {
    pub fn new() -> Self {
        let root = crate::migration::root_path();
        Self {
            path: root.join(FILE),
        }
    }
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }
    pub fn get_password(&self) -> Result<String> {
        Ok(String::from_utf8(protect(
            &std::fs::read(&self.path)?,
            false,
        )?)?)
    }
    pub fn set_password(&self, value: &str) -> Result<()> {
        crate::storage::atomic_write(&self.path, &protect(value.as_bytes(), true)?)
    }
    pub fn delete_credential(&self) -> Result<()> {
        if self.path.exists() {
            std::fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}
/// The file is written for its owner alone (`storage::atomic_write`).
#[cfg(not(windows))]
fn protect(bytes: &[u8], _: bool) -> Result<Vec<u8>> {
    Ok(bytes.into())
}
#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // DPAPI allocates output with LocalAlloc. Copy once and release it even
    // when the content is empty; no pointers outlive their source.
    unsafe {
        let success = if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if success == 0 {
            anyhow::bail!(
                "Protection Windows des identifiants : {}",
                std::io::Error::last_os_error()
            );
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn the_sign_in_is_readable_by_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let vault = super::Vault {
            path: root.path().join(super::FILE),
        };
        vault.set_password("test-only").unwrap();
        assert_eq!(vault.get_password().unwrap(), "test-only");
        let mode = vault.path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    #[cfg(windows)]
    #[test]
    fn large_credentials_roundtrip_with_windows_protection() {
        let value = "test-only-no-real-credentials".repeat(1000);
        let encrypted = super::protect(value.as_bytes(), true).unwrap();
        assert!(
            !encrypted
                .windows(20)
                .any(|part| part == &value.as_bytes()[..20])
        );
        assert_eq!(super::protect(&encrypted, false).unwrap(), value.as_bytes());
    }
}
