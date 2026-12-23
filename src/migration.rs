//! Resumable copy-and-publish migration. The old root is never removed.
use crate::{database, storage};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

/// Where the system keeps an application's data, for this user.
#[cfg(windows)]
fn data_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}
#[cfg(target_os = "macos")]
fn data_folder() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Library/Application Support"))
}
#[cfg(target_os = "linux")]
fn data_folder() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        // The specification passes over a relative one.
        .filter(|folder| folder.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
}
/// The application's folder there, named as each system does.
const FOLDER: &str = if cfg!(target_os = "linux") {
    "gachascribe"
} else {
    "GachaScribe"
};
pub fn root_path() -> PathBuf {
    std::env::var_os("GACHASCRIBE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_folder().unwrap_or_default().join(FOLDER))
}
pub struct Root {
    pub path: PathBuf,
    _locks: Vec<File>,
}
fn lock(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("instance.lock"))?;
    f.try_lock().with_context(||format!("{} est utilisé. Fermez normalement l’application avant la migration ; aucune capture n’a été interrompue.",root.display()))?;
    Ok(f)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Inventory {
    source: PathBuf,
    files: Vec<(PathBuf, String)>,
}
fn plain_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(path)?;
    let linked = metadata.file_type().is_symlink();
    // A junction is a reparse point without being a symbolic link.
    #[cfg(windows)]
    let linked =
        linked || std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
    ensure!(
        !linked,
        "Lien ou jonction à examiner avant migration : {}",
        path.display()
    );
    Ok(())
}
fn inventory(source: &Path) -> Result<Inventory> {
    fn visit(base: &Path, dir: &Path, result: &mut Vec<(PathBuf, String)>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            plain_path(&path)?;
            let kind = entry.file_type()?;
            ensure!(
                !kind.is_symlink(),
                "Lien de répertoire à examiner avant migration : {}",
                path.display()
            );
            if kind.is_dir() {
                visit(base, &path, result)?;
            } else if entry.file_name() != "instance.lock" {
                result.push((
                    path.strip_prefix(base)?.into(),
                    database::digest_file(&path)?,
                ));
            }
        }
        Ok(())
    }
    let mut files = vec![];
    visit(source, source, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Inventory {
        source: source.into(),
        files,
    })
}
impl Root {
    pub fn isolated(path: PathBuf) -> Result<Self> {
        let guard = lock(&path)?;
        Ok(Self {
            path,
            _locks: vec![guard],
        })
    }
    pub fn prepare() -> Result<Self> {
        if std::env::var_os("GACHASCRIBE_DATA_DIR").is_some() {
            return Self::isolated(root_path());
        }
        let parent = data_folder()
            .context("Dossier de données introuvable : définissez GACHASCRIBE_DATA_DIR")?;
        // The application was only ever called Eclats on Windows.
        if cfg!(windows) {
            Self::prepare_at(&parent)
        } else {
            Self::isolated(parent.join(FOLDER))
        }
    }
    pub fn prepare_at(parent: &Path) -> Result<Self> {
        fs::create_dir_all(parent)?;
        let coordinator = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join("GachaScribe.migration.lock"))?;
        coordinator
            .try_lock()
            .context("Une migration ou instance GachaScribe est déjà ouverte")?;
        let old = parent.join("Eclats");
        let new = parent.join("GachaScribe");
        let stage = parent.join(".GachaScribe.migrating");
        for path in [&old, &new, &stage] {
            plain_path(path)?;
            ensure!(
                !path.exists() || path.is_dir(),
                "Un fichier bloque le dossier de stockage : {}",
                path.display()
            );
        }
        let mut locks = vec![coordinator];
        if old.is_dir() {
            locks.push(lock(&old)?);
            let snapshot = inventory(&old)?;
            if !snapshot.files.is_empty() {
                if new.exists() {
                    ensure!(
                        new.join("migration-inventory.json").is_file(),
                        "Collision : Eclats et GachaScribe contiennent des données indépendantes. Aucun dossier n’a été fusionné ni remplacé."
                    );
                    let previous: Inventory = storage::load(&new.join("migration-inventory.json"))?;
                    ensure!(
                        previous == snapshot,
                        "L’ancien dossier Eclats a changé depuis sa migration. Copies conservées ; un import explicite est nécessaire."
                    );
                } else {
                    if stage.exists() && !stage.join("migration-inventory.json").is_file() {
                        ensure!(
                            fs::read_dir(&stage)?.next().is_none(),
                            "Collision dans la préparation de migration : dossier inconnu conservé sans modification"
                        );
                    }
                    fs::create_dir_all(&stage)?;
                    let journal = stage.join("migration-inventory.json");
                    if journal.exists() {
                        let previous: Inventory = storage::load(&journal)?;
                        ensure!(
                            previous == snapshot,
                            "La source a changé pendant une migration interrompue. Préparation conservée pour récupération."
                        );
                    } else {
                        storage::save(&journal, &snapshot)?;
                    }
                    for (relative, hash) in &snapshot.files {
                        ensure!(
                            !relative.is_absolute()
                                && !relative
                                    .components()
                                    .any(|c| matches!(c, std::path::Component::ParentDir)),
                            "Chemin de migration invalide"
                        );
                        let target = stage.join(relative);
                        if !target.is_file() || database::digest_file(&target)? != *hash {
                            storage::atomic_copy(&old.join(relative), &target)?;
                        }
                    }
                    storage::save(&stage.join("migration-source.json"), &old)?;
                    database::initialize(&stage, None)?;
                    database::with(&stage, |s| {
                        s.check()?;
                        s.query("PRAGMA wal_checkpoint(TRUNCATE)", (), |r| r.get::<i64>(0))?;
                        Ok(())
                    })?;
                    ensure!(
                        inventory(&old)? == snapshot,
                        "La source a changé : publication annulée, copies conservées"
                    );
                    for (relative, hash) in &snapshot.files {
                        ensure!(
                            database::digest_file(&stage.join(relative))? == *hash,
                            "Copie différente : {}",
                            relative.display()
                        );
                    }
                    fs::rename(&stage, &new).context(
                        "Publication interrompue : préparation conservée ; relancez pour reprendre",
                    )?;
                    eprintln!(
                        "STORAGE_MIGRATED {} -> {}; {} fichiers vérifiés; ancien dossier conservé",
                        old.display(),
                        new.display(),
                        snapshot.files.len()
                    );
                }
            }
        }
        locks.push(lock(&new)?);
        Ok(Self {
            path: new,
            _locks: locks,
        })
    }
}
