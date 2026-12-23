//! New versions of GachaScribe, looked for on GitHub every few hours. Nothing is
//! downloaded until the person asks for the update; it then replaces the
//! application, which starts again.
mod changes;
mod install;

use crate::{APP_NAME, storage};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub use changes::{Change, ChangeKind};
pub use install::{FAILED, Restart, cleanup};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = "https://github.com/syl20bnr/learn-chinese-with-gacha";
pub const RELEASES: &str = "https://github.com/syl20bnr/learn-chinese-with-gacha/releases";
const API: &str = "https://api.github.com/repos/syl20bnr/learn-chinese-with-gacha";
const SUMS: &str = "SHA256SUMS";
const MIB: u64 = 1024 * 1024;
/// The largest download accepted: the application and its engine together.
const LARGEST: u64 = 768 * MIB;
const INTERVAL: Duration = Duration::from_secs(4 * 60 * 60);

type Checked = Result<Option<Release>, String>;

/// Where looking for a new version stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Installing,
    Failed(String),
}
/// What is remembered between two runs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The version the person set aside.
    dismissed: Option<String>,
}
pub struct Updates {
    pub status: Status,
    kept: Kept,
    file: PathBuf,
    /// When the next automatic check is due; none has run yet.
    due: Option<Instant>,
    check: Option<JoinHandle<Checked>>,
    install: Option<JoinHandle<Result<Restart, String>>>,
    /// The new version, ready to take this one's place once it has quit.
    pub restart: Option<Restart>,
}
impl Updates {
    pub fn new(root: &Path) -> Self {
        let file = root.join("updates.json");
        Self {
            status: Status::Idle,
            kept: storage::load(&file).unwrap_or_default(),
            file,
            due: None,
            check: None,
            install: None,
            restart: None,
        }
    }
    /// Takes in what ended and starts an automatic check when one is due; true
    /// when the status changed.
    pub fn follow(&mut self, now: Instant, look: fn() -> Checked) -> bool {
        let mut changed = false;
        if let Some(thread) = self.install.take_if(|thread| thread.is_finished()) {
            changed = true;
            match thread.join() {
                Ok(Ok(restart)) => self.restart = Some(restart),
                Ok(Err(error)) => self.status = Status::Failed(error),
                Err(_) => self.status = Status::Failed("La mise à jour s’est arrêtée.".into()),
            }
        }
        if let Some(thread) = self.check.take_if(|thread| thread.is_finished()) {
            changed = true;
            let asked = self.status == Status::Checking;
            let answer = thread
                .join()
                .unwrap_or_else(|_| Err("La recherche s’est arrêtée.".into()));
            match answer {
                // The version being installed is the one that was shown.
                _ if self.status == Status::Installing => {}
                Ok(Some(release)) => self.status = Status::Available(release),
                // Only a check the person asked for says that there is nothing.
                Ok(None) if asked => self.status = Status::Current,
                Err(error) if asked => self.status = Status::Failed(error),
                Ok(None) => {}
                Err(error) => eprintln!("UPDATE_CHECK_ERROR {error}"),
            }
        }
        if self.check.is_none()
            && self.install.is_none()
            && self.restart.is_none()
            && self.due.is_none_or(|due| now >= due)
        {
            self.due = Some(now + INTERVAL);
            self.check = Some(std::thread::spawn(look));
        }
        changed
    }
    /// The version just installed did not start and this one is back: that stays
    /// on screen until the next check, hours later or asked for.
    pub fn came_back(&mut self) {
        self.status = Status::Failed(
            "La nouvelle version n’a pas démarré : la précédente a été remise en place.".into(),
        );
        self.due = Some(Instant::now() + INTERVAL);
    }
    /// Checks now, and says what came of it.
    pub fn ask(&mut self, look: fn() -> Checked) {
        if self.busy() {
            return;
        }
        self.status = Status::Checking;
        self.due = Some(Instant::now() + INTERVAL);
        self.check.get_or_insert_with(|| std::thread::spawn(look));
    }
    /// Downloads the version on offer and gets it ready.
    pub fn install(&mut self) {
        if let Status::Available(release) = &self.status
            && release.obstacle.is_none()
        {
            let release = release.clone();
            self.status = Status::Installing;
            self.install = Some(std::thread::spawn(move || {
                prepare(&release).map_err(|error| format!("{error:#}"))
            }));
        }
    }
    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Installing)
    }
    /// The version to tell of: a new one the person has not set aside.
    pub fn offered(&self) -> Option<&Release> {
        match &self.status {
            Status::Available(release)
                if self.kept.dismissed.as_ref() != Some(&release.version) =>
            {
                Some(release)
            }
            _ => None,
        }
    }
    pub fn dismiss(&mut self) {
        if let Status::Available(release) = &self.status {
            self.kept.dismissed = Some(release.version.clone());
            if let Err(error) = storage::save(&self.file, &self.kept) {
                eprintln!("UPDATE_DISMISS_ERROR {error:#}");
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub changes: Vec<Change>,
    /// Why this copy cannot install it by itself.
    pub obstacle: Option<String>,
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}
impl Metadata {
    fn newer_than(&self, installed: &str) -> Result<Option<Version>> {
        let version = Version::parse(
            self.tag_name
                .strip_prefix('v')
                .context("Étiquette de version inattendue")?,
        )?;
        Ok((!self.draft
            && !self.prerelease
            && version.pre.is_empty()
            && version.build.is_empty()
            && version > Version::parse(installed)?)
        .then_some(version))
    }
    fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|asset| asset.name == name)
            .with_context(|| format!("Cette version n’a pas {name}. Réessayer plus tard."))
    }
}

/// What `url` holds, at most `limit` bytes; none where there is nothing.
fn download(url: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    use std::io::Read as _;
    let patience = if limit > 16 * MIB { 30 * 60 } else { 30 };
    let response = reqwest::blocking::Client::builder()
        .user_agent(concat!("GachaScribe/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(patience))
        .build()?
        .get(url)
        .send()?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    response
        .error_for_status()?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Téléchargement trop grand");
    Ok(Some(bytes))
}
fn latest() -> Result<Metadata> {
    let json = download(&format!("{API}/releases/latest"), MIB)
        .context("GitHub ne répond pas")?
        .context("Aucune version n’est encore publiée sur GitHub.")?;
    serde_json::from_slice(&json).context("La dernière version publiée est illisible")
}
/// GitHub's own notes can be a mere link: the commits' subjects then tell more.
/// The address is this repository's, never one found in the notes.
fn changes_since(installed: &str, version: &Version) -> Result<Vec<Change>> {
    let url = format!("{API}/compare/v{installed}...v{version}");
    let json = download(&url, 16 * MIB)?.context("Comparaison absente")?;
    changes::commits(&json).context("Comparaison illisible")
}
fn available() -> Result<Option<Release>> {
    let metadata = latest()?;
    let Some(version) = metadata.newer_than(VERSION)? else {
        return Ok(None);
    };
    let obstacle = install::Target::current()
        .and_then(|target| {
            metadata.asset(target.name)?;
            metadata.asset(SUMS)?;
            Ok(())
        })
        .err()
        .map(|error| format!("{error:#}"));
    let mut changes = changes::summarize(metadata.body.as_deref().unwrap_or_default());
    if changes.is_empty() {
        // Without them the update is as good.
        changes = changes_since(VERSION, &version).unwrap_or_default();
    }
    Ok(Some(Release {
        version: version.to_string(),
        changes,
        obstacle,
    }))
}
/// The latest version published, when it is newer than this one.
pub fn check() -> Checked {
    available().map_err(|error| format!("{error:#}"))
}
/// Whether `bytes` are the ones both GitHub and the release's sums name.
fn verify(asset: &Asset, sums: &str, bytes: &[u8]) -> Result<()> {
    let mut entries = sums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, name)| *name == asset.name);
    let hash = format!("{:x}", Sha256::digest(bytes));
    ensure!(
        !bytes.is_empty()
            && entries.next().is_some_and(|(expected, _)| expected == hash)
            && entries.next().is_none()
            && asset
                .digest
                .as_ref()
                .is_none_or(|digest| digest == &format!("sha256:{hash}")),
        "Le téléchargement ne correspond pas à sa somme SHA-256. Réessayer."
    );
    Ok(())
}
fn prepare(release: &Release) -> Result<Restart> {
    // Only names and addresses known here are followed, for the version the
    // person was shown.
    let target = install::Target::current()?;
    let metadata = latest()?;
    let version = metadata.newer_than(VERSION)?;
    ensure!(
        version.is_some_and(|version| version.to_string() == release.version),
        "Une autre version vient de paraître. Rechercher à nouveau."
    );
    let asset = metadata.asset(target.name)?;
    metadata.asset(SUMS)?;
    let fetch = |name: &str, limit| {
        let url = format!("{RELEASES}/download/{}/{name}", metadata.tag_name);
        download(&url, limit)?.with_context(|| format!("{name} est introuvable"))
    };
    let sums = fetch(SUMS, 64 * 1024)?;
    let bytes = fetch(target.name, LARGEST)?;
    verify(asset, std::str::from_utf8(&sums)?, &bytes)?;
    eprintln!("UPDATE_READY {APP_NAME} {}", release.version);
    target.install(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            changes: vec![],
            obstacle: None,
        }
    }
    /// Lets the thread asked for end, then takes in its answer.
    fn settle(updates: &mut Updates, root: &Path) {
        for _ in 0..200 {
            if updates.follow(Instant::now(), || unreachable!()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no answer about {}", root.display());
    }

    #[test]
    fn an_automatic_check_speaks_only_of_a_new_version() {
        let root = tempfile::tempdir().unwrap();
        let mut updates = Updates::new(root.path());
        let now = Instant::now();
        updates.follow(now, || Err("offline".into()));
        assert_eq!(updates.status, Status::Idle);
        settle(&mut updates, root.path());
        assert_eq!(updates.status, Status::Idle);
        // One check every few hours.
        updates.follow(now + INTERVAL - Duration::from_secs(1), || unreachable!());
        updates.follow(now + INTERVAL, || Ok(Some(release("9.0.0"))));
        settle(&mut updates, root.path());
        assert_eq!(updates.offered().unwrap().version, "9.0.0");
        updates.dismiss();
        assert!(updates.offered().is_none());
        // Set aside, it stays so; a later one is offered.
        let mut updates = Updates::new(root.path());
        updates.status = Status::Available(release("9.0.0"));
        assert!(updates.offered().is_none());
        updates.status = Status::Available(release("9.0.1"));
        assert!(updates.offered().is_some());
    }

    #[test]
    fn a_check_that_ends_during_an_installation_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let mut updates = Updates::new(root.path());
        updates.follow(Instant::now(), || Ok(Some(release("9.0.0"))));
        updates.status = Status::Installing;
        settle(&mut updates, root.path());
        assert_eq!(updates.status, Status::Installing);
        // One that came back is not at once covered by a check.
        updates.came_back();
        updates.follow(Instant::now(), || unreachable!());
        assert!(matches!(updates.status, Status::Failed(_)));
    }

    #[test]
    fn a_check_asked_for_always_answers() {
        let root = tempfile::tempdir().unwrap();
        let mut updates = Updates::new(root.path());
        updates.ask(|| Err("offline".into()));
        assert_eq!(updates.status, Status::Checking);
        settle(&mut updates, root.path());
        assert_eq!(updates.status, Status::Failed("offline".into()));
        updates.ask(|| Ok(None));
        settle(&mut updates, root.path());
        assert_eq!(updates.status, Status::Current);
        // Nothing installs what has not been offered.
        updates.install();
        assert_eq!(updates.status, Status::Current);
    }

    #[test]
    #[ignore = "reads the public release metadata on GitHub"]
    fn live_read_only_release_check() -> Result<()> {
        available()?;
        Ok(())
    }

    #[test]
    fn compares_stable_versions_numerically_and_refuses_downgrades() {
        let mut metadata = Metadata {
            tag_name: "v1.10.0".into(),
            draft: false,
            prerelease: false,
            body: None,
            assets: vec![],
        };
        assert!(metadata.newer_than("1.9.9").unwrap().is_some());
        assert!(metadata.newer_than("1.10.0").unwrap().is_none());
        assert!(metadata.newer_than("2.0.0").unwrap().is_none());
        metadata.draft = true;
        assert!(metadata.newer_than("1.0.0").unwrap().is_none());
        metadata.draft = false;
        metadata.tag_name = "v2.0.0-rc.1".into();
        assert!(metadata.newer_than("1.0.0").unwrap().is_none());
        metadata.tag_name = "v2.0.0/../../".into();
        assert!(metadata.newer_than("1.0.0").is_err());
    }

    #[test]
    fn requires_unique_checksum_for_the_exact_asset_and_checks_github_digest() {
        let hash = format!("{:x}", Sha256::digest(b"binary"));
        let mut asset = Asset {
            name: "portable.exe".into(),
            digest: Some(format!("sha256:{hash}")),
        };
        let sums = format!("{hash}  installer.exe\n{hash}  portable.exe\n");
        verify(&asset, &sums, b"binary").unwrap();
        assert!(verify(&asset, &sums, b"corrupt").is_err());
        assert!(verify(&asset, &sums.repeat(2), b"binary").is_err());
        assert!(verify(&asset, &sums.replace("portable", "other"), b"binary").is_err());
        asset.digest = Some("sha256:unknown".into());
        assert!(verify(&asset, &sums, b"binary").is_err());
    }
}
