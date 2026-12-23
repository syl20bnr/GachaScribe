//! The transcription engine: always optimized, built in its own workspace,
//! and put beside the application, which starts it from there.
use anyhow::Context as _;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// The file `cargo build` makes of the program called `name`.
pub fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub fn succeed(command: &mut Command) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {command:?}"))?;
    anyhow::ensure!(status.success(), "{command:?} failed: {status}");
    Ok(())
}
/// Builds the engine and puts it in `folder`.
pub fn install(root: &Path, folder: &Path) -> anyhow::Result<()> {
    let engine = root.join("engine");
    succeed(Command::new("cargo").current_dir(&engine).args([
        "build",
        "--locked",
        "--release",
        "--target-dir",
        "target",
    ]))?;
    copy(
        &engine
            .join("target/release")
            .join(executable("gachascribe-engine")),
        folder,
    )?;
    Ok(())
}
/// Copies `file` into `folder`, unless the same one is there: a running
/// application holds its own.
pub fn copy(file: &Path, folder: &Path) -> anyhow::Result<PathBuf> {
    let name = file.file_name().context("a file to copy")?;
    let destination = folder.join(name);
    let written = |path: &Path| -> Option<_> {
        let metadata = fs::metadata(path).ok()?;
        Some((metadata.len(), metadata.modified().ok()?))
    };
    let source = written(file).with_context(|| format!("{} is missing", file.display()))?;
    if written(&destination) != Some(source) {
        fs::create_dir_all(folder)?;
        fs::copy(file, &destination).with_context(|| {
            format!(
                "copying to {}: close GachaScribe first",
                destination.display()
            )
        })?;
    }
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_copied_once_and_again_when_it_changes() {
        let root = std::env::temp_dir().join(format!("gachascribe-xtask-{}", std::process::id()));
        let (from, to) = (root.join("from.exe"), root.join("beside"));
        fs::create_dir_all(&root).unwrap();
        assert!(copy(&from, &to).is_err());
        fs::write(&from, b"one").unwrap();
        let copied = copy(&from, &to).unwrap();
        assert_eq!(fs::read(&copied).unwrap(), b"one");
        copy(&from, &to).unwrap();
        fs::write(&from, b"other").unwrap();
        assert_eq!(copy(&from, &to).unwrap(), copied);
        assert_eq!(fs::read(&copied).unwrap(), b"other");
        fs::remove_dir_all(&root).unwrap();
    }
}
