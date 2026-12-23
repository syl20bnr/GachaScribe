//! Puts a downloaded version in this one's place, and back if it does not
//! start.
use crate::APP_NAME;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tempfile::TempDir;

const PREFIX: &str = ".gachascribe-update-";
/// There until the new version has started.
const PENDING: &str = "pending-start";
/// Tells the new version which folder holds the one it replaced.
const CLEANUP: &str = "GACHASCRIBE_UPDATE_CLEANUP";
/// How the version put back is started: it says that the update failed.
pub const FAILED: &str = "--update-failed";

/// This copy of the application, and the download that replaces it.
pub(super) struct Target {
    pub name: &'static str,
    exe: PathBuf,
    /// What an update replaces: files and folders side by side in one folder.
    folder: PathBuf,
    parts: &'static [&'static str],
    #[cfg(target_os = "linux")]
    package: Option<Package>,
}

/// The executables an installed copy holds.
#[cfg(windows)]
const PARTS: &[&str] = &["gachascribe.exe", "gachascribe-engine.exe", "web"];
#[cfg(target_os = "linux")]
const PARTS: &[&str] = &["gachascribe", "gachascribe-engine", "web"];
#[cfg(target_os = "macos")]
const PARTS: &[&str] = &["GachaScribe.app"];

impl Target {
    /// # Errors
    ///
    /// Why this copy is not one a release can replace.
    pub fn current() -> Result<Self> {
        let exe = std::env::current_exe()?;
        let folder = installation(&exe).context("Dossier de l’application introuvable")?;
        // A build among its sources has no reader beside it, and stays there.
        ensure!(
            PARTS.iter().all(|part| folder.join(part).exists()),
            "Cette copie vient des sources. Installez {APP_NAME} depuis GitHub pour les mises à jour."
        );
        #[cfg(windows)]
        {
            ensure!(
                cfg!(target_arch = "x86_64"),
                "Mises à jour pour Windows x64 seulement."
            );
            Ok(Self {
                name: "GachaScribe-windows-x86_64.zip",
                folder,
                exe,
                parts: PARTS,
            })
        }
        #[cfg(target_os = "macos")]
        {
            ensure!(
                cfg!(target_arch = "aarch64"),
                "Mises à jour pour les puces Apple seulement."
            );
            Ok(Self {
                name: "GachaScribe-macos-arm64.zip",
                folder,
                exe,
                parts: PARTS,
            })
        }
        #[cfg(target_os = "linux")]
        {
            ensure!(
                cfg!(target_arch = "x86_64"),
                "Mises à jour pour Linux x64 seulement."
            );
            let package = if folder.starts_with("/usr") {
                Some(Package::detect()?)
            } else {
                None
            };
            let name = match package {
                Some(Package::Debian) => "GachaScribe-linux-x86_64.deb",
                Some(Package::Arch) => "GachaScribe-linux-x86_64.pkg.tar.zst",
                None => "GachaScribe-linux-x86_64.tar.gz",
            };
            Ok(Self {
                name,
                folder,
                exe,
                parts: PARTS,
                package,
            })
        }
    }
    /// Unpacks `bytes` beside this copy, ready to replace it.
    pub fn install(self, bytes: &[u8]) -> Result<Restart> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(PREFIX);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        #[cfg(target_os = "linux")]
        if let Some(package) = self.package {
            let work = builder.tempdir()?;
            let path = work.path().join(self.name);
            fs::write(&path, bytes)?;
            package.install(&path)?;
            return Ok(Restart {
                exe: self.exe,
                replacement: None,
            });
        }
        // On the same disk a rename cannot stop half way.
        let work = builder
            .tempdir_in(&self.folder)
            .context("Le dossier de l’application est protégé en écriture")?;
        let archive = work.path().join(self.name);
        fs::write(&archive, bytes)?;
        let staged = unpack(&archive, &self.folder)?;
        fs::remove_file(&archive)?;
        for part in self.parts {
            ensure!(
                staged.join(part).exists(),
                "Il manque {part} au téléchargement."
            );
        }
        Ok(Restart {
            exe: self.exe,
            replacement: Some(Replacement {
                work,
                staged,
                folder: self.folder,
                parts: self.parts,
            }),
        })
    }
}
/// The folder what an update replaces is in: the application's own, or on
/// macOS the one its bundle is in.
fn installation(exe: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = exe.ancestors().nth(3)
        && bundle.extension().is_some_and(|kind| kind == "app")
    {
        return bundle.parent().map(Path::to_owned);
    }
    exe.parent().map(Path::to_owned)
}

/// Unpacks `archive` in its folder; answers with the one its parts are in.
#[cfg(windows)]
fn unpack(archive: &Path, installed: &Path) -> Result<PathBuf> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let folder = archive.parent().context("dossier")?;
    let windows = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot absent")?);
    let status = Command::new(windows.join("System32/tar.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(folder)
        .status()?;
    ensure!(status.success(), "L’archive est illisible.");
    let staged = folder.join("GachaScribe");
    // The names go by the environment: a path may hold a quote. A signed copy
    // is only replaced by one of the same publisher.
    let script = r#"
        $ErrorActionPreference = 'Stop'
        Import-Module "$PSHOME/Modules/Microsoft.PowerShell.Security/Microsoft.PowerShell.Security.psd1"
        $old = Get-AuthenticodeSignature -LiteralPath $env:GACHASCRIBE_CURRENT
        $new = Get-AuthenticodeSignature -LiteralPath $env:GACHASCRIBE_NEW
        if ($old.Status -eq 'NotSigned' -and $new.Status -eq 'NotSigned') { exit 0 }
        if ($new.Status -ne 'Valid') { exit 1 }
        if ($old.Status -ne 'NotSigned' -and $old.SignerCertificate.Subject -ne $new.SignerCertificate.Subject) { exit 1 }
    "#;
    for part in PARTS.iter().filter(|part| part.ends_with(".exe")) {
        let status = Command::new(windows.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("GACHASCRIBE_CURRENT", installed.join(part))
            .env("GACHASCRIBE_NEW", staged.join(part))
            .status()?;
        ensure!(
            status.success(),
            "Windows n’a pas pu vérifier l’éditeur de {part}."
        );
    }
    Ok(staged)
}
#[cfg(target_os = "macos")]
fn unpack(archive: &Path, installed: &Path) -> Result<PathBuf> {
    let folder = archive.parent().context("dossier")?;
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(archive)
        .arg(folder)
        .status()?;
    ensure!(status.success(), "L’archive est illisible.");
    let signing = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=4"])
        .arg(installed.join(PARTS[0]))
        .output()?;
    ensure!(
        signing.status.success(),
        "La signature de l’application installée est illisible."
    );
    let description = String::from_utf8_lossy(&signing.stderr);
    let team = description
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .context("L’application installée n’a pas de signature")?;
    let mut requirement = format!("-R=identifier \"{}\"", crate::APP_ID);
    if team != "not set" {
        ensure!(
            team.len() == 10 && team.bytes().all(|byte| byte.is_ascii_alphanumeric()),
            "Signature inattendue."
        );
        requirement.push_str(&format!(
            " and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ));
    }
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", &requirement])
        .arg(folder.join(PARTS[0]))
        .status()?;
    ensure!(
        status.success(),
        "macOS n’a pas pu vérifier la signature de la nouvelle version."
    );
    Ok(folder.into())
}
#[cfg(target_os = "linux")]
fn unpack(archive: &Path, _installed: &Path) -> Result<PathBuf> {
    let folder = archive.parent().context("dossier")?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(folder)
        .status()?;
    ensure!(status.success(), "L’archive est illisible.");
    Ok(folder.join("GachaScribe"))
}

/// A copy the system's own package manager installed.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum Package {
    Debian,
    Arch,
}
#[cfg(target_os = "linux")]
impl Package {
    fn detect() -> Result<Self> {
        ensure!(
            Path::new("/usr/bin/pkexec").is_file(),
            "Installez cette version avec votre gestionnaire de paquets : PolicyKit est absent."
        );
        [
            ("/usr/bin/dpkg-query", "-W", Self::Debian),
            ("/usr/bin/pacman", "-Q", Self::Arch),
        ]
        .into_iter()
        .find(|(program, query, _)| {
            Command::new(program)
                .args([query, "gachascribe"])
                .output()
                .is_ok_and(|answer| answer.status.success())
        })
        .map(|(.., package)| package)
        .context("Installez cette version avec votre gestionnaire de paquets.")
    }
    /// Only the package manager runs as administrator, once the desktop has
    /// asked for the person's password.
    fn install(self, path: &Path) -> Result<()> {
        let mut command = Command::new("/usr/bin/pkexec");
        match self {
            Self::Debian => command.args(["/usr/bin/dpkg", "--install"]),
            Self::Arch => command.args(["/usr/bin/pacman", "--noconfirm", "-U"]),
        };
        let status = command.arg(path).status()?;
        ensure!(
            status.success(),
            "L’installation du paquet a échoué ou a été annulée."
        );
        Ok(())
    }
}

/// A version ready to start in this one's place. Dropped, it changes nothing.
pub struct Restart {
    exe: PathBuf,
    replacement: Option<Replacement>,
}
impl Restart {
    /// Puts the new version in place and starts it: this process is done.
    ///
    /// # Errors
    ///
    /// Why it did not start; the previous version was put back and started.
    pub fn launch(self) -> Result<()> {
        let mut command = Command::new(&self.exe);
        let Some(replacement) = self.replacement else {
            command.spawn()?;
            return Ok(());
        };
        replacement.activate(&mut command).inspect_err(|_| {
            let _ = Command::new(&self.exe).arg(FAILED).spawn();
        })
    }
}
struct Replacement {
    work: TempDir,
    /// The new parts' folder, and the one they go to.
    staged: PathBuf,
    folder: PathBuf,
    parts: &'static [&'static str],
}
impl Replacement {
    fn activate(self, launch: &mut Command) -> Result<()> {
        let previous = self.work.path().join("previous");
        let pending = self.work.path().join(PENDING);
        fs::create_dir(&previous)?;
        fs::write(&pending, [])?;
        launch.env(CLEANUP, self.work.path().file_name().unwrap_or_default());
        let started = self
            .exchange(&previous)
            .and_then(|()| start(launch, &pending).context("La nouvelle version n’a pas démarré"));
        let Err(error) = started else {
            // The new version removes the folder: this process still runs from
            // what it holds.
            let _ = self.work.keep();
            return Ok(());
        };
        if self.restore(&previous).is_err() {
            // The only copy left is never removed.
            let kept = self.work.keep().join("previous");
            anyhow::bail!(
                "{error:#}. La version précédente est dans {}",
                kept.display()
            );
        }
        Err(error.context("La version précédente a été remise en place"))
    }
    /// Puts each new part in the place of the previous one, kept aside.
    fn exchange(&self, previous: &Path) -> Result<()> {
        for part in self.parts {
            let place = self.folder.join(part);
            if place.exists() {
                fs::rename(&place, previous.join(part))
                    .with_context(|| format!("{part} ne peut pas être remplacé"))?;
            }
            fs::rename(self.staged.join(part), &place)
                .with_context(|| format!("{part} ne peut pas être installé"))?;
        }
        Ok(())
    }
    /// Undoes [`Self::exchange`], however far it went.
    fn restore(&self, previous: &Path) -> std::io::Result<()> {
        for part in self.parts {
            let (kept, place) = (previous.join(part), self.folder.join(part));
            if kept.exists() {
                if place.exists() {
                    fs::rename(&place, self.staged.join(part))?;
                }
                fs::rename(kept, place)?;
            }
        }
        Ok(())
    }
}
/// Starts the new version. One known to have ended is a failure; a slow one,
/// or one the system asks the person about, is not.
fn start(launch: &mut Command, pending: &Path) -> std::io::Result<()> {
    let mut child = launch.spawn()?;
    for _ in 0..200 {
        let status = child.try_wait();
        if !pending.exists() {
            return Ok(());
        }
        if let Ok(Some(status)) = status {
            return Err(std::io::Error::other(format!("{status}")));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Says that this version has started, then removes the one it replaced: a
/// folder of ours beside the application, and nothing else.
pub fn cleanup() {
    let Ok(token) = std::env::var(CLEANUP) else {
        return;
    };
    let ours = token.strip_prefix(PREFIX).is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    let Some(folder) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(installation)
    else {
        return;
    };
    let folder = folder.join(token);
    if !ours || folder.is_symlink() || fs::remove_file(folder.join(PENDING)).is_err() {
        return;
    }
    // Windows keeps the previous executable until its process has ended.
    std::thread::spawn(move || {
        for _ in 0..60 {
            if fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &[&str] = &["app", "web"];

    /// A copy of one file and one folder, and the version to replace it with.
    fn replacement(root: &Path, staged_web: bool) -> Replacement {
        let work = tempfile::Builder::new()
            .prefix(PREFIX)
            .tempdir_in(root)
            .unwrap();
        let staged = work.path().join("GachaScribe");
        for (folder, content) in [(root, "previous"), (staged.as_path(), "new")] {
            fs::create_dir_all(folder.join("web")).unwrap();
            fs::write(folder.join("app"), content).unwrap();
            fs::write(folder.join("web/index.html"), content).unwrap();
        }
        if !staged_web {
            fs::remove_dir_all(staged.join("web")).unwrap();
        }
        Replacement {
            work,
            staged,
            folder: root.into(),
            parts: TWO,
        }
    }
    fn assert_previous(root: &Path) {
        assert_eq!(fs::read(root.join("app")).unwrap(), b"previous");
        assert_eq!(fs::read(root.join("web/index.html")).unwrap(), b"previous");
        assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    }

    #[test]
    fn the_previous_version_comes_back_when_the_new_one_does_not_start() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        let ready = replacement(root.path(), true);
        assert!(ready.activate(&mut Command::new(missing)).is_err());
        assert_previous(root.path());
        // One that starts and ends at once is no better.
        let mut ends = Command::new(std::env::current_exe().unwrap());
        ends.arg("--list").stdout(std::process::Stdio::null());
        let ready = replacement(root.path(), true);
        assert!(ready.activate(&mut ends).is_err());
        assert_previous(root.path());
    }

    #[test]
    fn the_previous_version_comes_back_when_a_part_cannot_be_replaced() {
        let root = tempfile::tempdir().unwrap();
        let ready = replacement(root.path(), false);
        let mut never = Command::new("never-started");
        let error = ready.activate(&mut never).unwrap_err();
        assert!(format!("{error:#}").contains("web"), "{error:#}");
        assert_previous(root.path());
    }

    /// A copy of this test's own executable replaces itself while it runs, in
    /// a folder whose name has a space, and starts again.
    #[test]
    fn a_running_version_is_replaced_and_starts_again() {
        const STAGE: &str = "GACHASCRIBE_RESTART_TEST";
        const NAME: &str = "Gacha Test.exe";
        const PART: &[&str] = &[NAME];
        let exe = std::env::current_exe().unwrap();
        let folder = exe.parent().unwrap().to_owned();
        let run = |path: &Path, stage: &str| {
            let mut command = Command::new(path);
            command
                .arg("a_running_version_is_replaced_and_starts_again")
                .env(STAGE, stage)
                .stdout(std::process::Stdio::null());
            command
        };
        match std::env::var(STAGE).as_deref() {
            Ok("new") => {
                cleanup();
                fs::write(folder.join("restarted"), []).unwrap();
                // Its thread needs the previous process to end first.
                std::thread::sleep(Duration::from_secs(2));
            }
            Ok("previous") => {
                assert!(exe.ends_with(NAME), "a disposable copy is expected");
                let work = tempfile::Builder::new()
                    .prefix(PREFIX)
                    .tempdir_in(&folder)
                    .unwrap();
                let staged = work.path().join("GachaScribe");
                fs::create_dir(&staged).unwrap();
                fs::copy(&exe, staged.join(NAME)).unwrap();
                let ready = Replacement {
                    work,
                    staged,
                    folder,
                    parts: PART,
                };
                ready.activate(&mut run(&exe, "new")).unwrap();
            }
            _ => {
                let root = tempfile::tempdir().unwrap();
                let folder = root.path().join("with space");
                fs::create_dir(&folder).unwrap();
                let copy = folder.join(NAME);
                fs::copy(&exe, &copy).unwrap();
                assert!(run(&copy, "previous").status().unwrap().success());
                assert!(folder.join("restarted").is_file());
                let cleaned = (0..200).any(|_| {
                    std::thread::sleep(Duration::from_millis(25));
                    fs::read_dir(&folder).unwrap().count() == 2
                });
                assert!(cleaned, "the previous version is still there");
                // Windows lets the copy go once it has ended.
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}
