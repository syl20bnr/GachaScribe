//! What a release ships for the system this runs on, in `dist`: the optimized
//! application, its engine, the browser reader and the licenses. The scripts
//! in `packaging` sign it and make the installers.
use crate::{bundle, engine, web};
use anyhow::{Context as _, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tracel_xtask::prelude::*;

#[macros::declare_command_args(None, None)]
pub struct PackageArgs {}

pub fn handle(_: PackageArgs) -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    web::handle(web::WebArgs {
        release: true,
        command: web::WebCommand::Build,
    })?;
    bundle::handle(bundle::BundleArgs {})?;
    let (built, dist) = (root.join("target/GachaScribe"), root.join("dist"));
    let package = if cfg!(target_os = "macos") {
        let app = dist.join("GachaScribe.app");
        remove(&app)?;
        mac_bundle(root, &built, &app, &version(root)?)?;
        sign(&app)?;
        app
    } else {
        let folder = dist.join("GachaScribe");
        remove(&folder)?;
        portable(root, &built, &folder)?;
        folder
    };
    println!("{}", package.display());
    Ok(())
}
fn remove(folder: &Path) -> anyhow::Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder).with_context(|| folder.display().to_string())?;
    }
    Ok(())
}
fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(to.parent().context("a folder to copy to")?)?;
    fs::copy(from, to).with_context(|| format!("{} to {}", from.display(), to.display()))?;
    Ok(())
}
/// The two programs, side by side as the application looks for its engine.
fn programs(built: &Path, folder: &Path) -> anyhow::Result<()> {
    for name in ["gachascribe", "gachascribe-engine"] {
        let name = engine::executable(name);
        copy(&built.join(&name), &folder.join(&name))?;
    }
    Ok(())
}
/// The browser reader and the licenses of what is embedded.
fn resources(root: &Path, folder: &Path) -> anyhow::Result<()> {
    let reader = root.join("web/dist");
    for entry in fs::read_dir(&reader).with_context(|| reader.display().to_string())? {
        let entry = entry?;
        ensure!(entry.file_type()?.is_file(), "{:?}", entry.path());
        copy(&entry.path(), &folder.join("web").join(entry.file_name()))?;
    }
    for (from, to) in [
        ("THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md"),
        ("licenses/OpenCC-LICENSE.txt", "OpenCC-LICENSE.txt"),
        ("assets/fonts/OFL.txt", "NotoSansSC-OFL.txt"),
    ] {
        copy(&root.join(from), &folder.join("licenses").join(to))?;
    }
    Ok(())
}
/// The folder Windows and Linux run the application from.
fn portable(root: &Path, built: &Path, folder: &Path) -> anyhow::Result<()> {
    programs(built, folder)?;
    resources(root, folder)
}
fn mac_bundle(root: &Path, built: &Path, app: &Path, version: &str) -> anyhow::Result<()> {
    let contents = app.join("Contents");
    programs(built, &contents.join("MacOS"))?;
    resources(root, &contents.join("Resources"))?;
    copy(
        &root.join("assets/brand/gachascribe.icns"),
        &contents.join("Resources/GachaScribe.icns"),
    )?;
    let about = include_str!("../../packaging/Info.plist").replace("@VERSION@", version);
    fs::write(contents.join("Info.plist"), about)?;
    Ok(())
}
/// Signs for this Mac alone: Apple silicon runs nothing unsigned. A release
/// signs over it when it has a certificate.
fn sign(app: &Path) -> anyhow::Result<()> {
    engine::succeed(
        Command::new("plutil")
            .arg("-lint")
            .arg(app.join("Contents/Info.plist")),
    )?;
    let inner: PathBuf = app.join("Contents/MacOS/gachascribe-engine");
    for signed in [inner.as_path(), app] {
        engine::succeed(
            Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(signed),
        )?;
    }
    engine::succeed(
        Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app),
    )
}
/// The application's version: `CARGO_PKG_VERSION` is this task's own.
fn version(root: &Path) -> anyhow::Result<String> {
    let output = Command::new("cargo")
        .current_dir(root)
        .args(["pkgid", "--locked", "--package", "gachascribe"])
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id = String::from_utf8(output.stdout)?;
    let (_, version) = id
        .trim()
        .rsplit_once(['@', '#'])
        .context("cargo pkgid names no version")?;
    ensure!(
        version.split('.').count() == 3
            && version.split('.').all(|part| part.parse::<u64>().is_ok()),
        "{version} is not a release's version"
    );
    Ok(version.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source tree with what a package takes from it.
    fn sources(root: &Path) -> PathBuf {
        for file in [
            "web/dist/index.html",
            "THIRD_PARTY_NOTICES.md",
            "licenses/OpenCC-LICENSE.txt",
            "assets/fonts/OFL.txt",
            "assets/brand/gachascribe.icns",
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        let built = root.join("built");
        fs::create_dir_all(&built).unwrap();
        for name in ["gachascribe", "gachascribe-engine"] {
            fs::write(built.join(engine::executable(name)), name).unwrap();
        }
        built
    }

    #[test]
    fn a_package_holds_the_engine_the_reader_and_the_licenses() {
        let root = std::env::temp_dir().join(format!("gachascribe-package-{}", std::process::id()));
        let built = sources(&root);
        let folder = root.join("GachaScribe");
        portable(&root, &built, &folder).unwrap();
        let app = root.join("GachaScribe.app");
        mac_bundle(&root, &built, &app, "1.2.3").unwrap();
        let contents = app.join("Contents");
        for (programs, resources) in [
            (folder.clone(), folder),
            (contents.join("MacOS"), contents.join("Resources")),
        ] {
            assert!(programs.join(engine::executable("gachascribe")).is_file());
            assert!(
                programs
                    .join(engine::executable("gachascribe-engine"))
                    .is_file()
            );
            assert!(resources.join("web/index.html").is_file());
            assert!(resources.join("licenses/OpenCC-LICENSE.txt").is_file());
        }
        assert!(contents.join("Resources/GachaScribe.icns").is_file());
        let about = fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert_eq!(about.matches("<string>1.2.3</string>").count(), 2);
        assert!(about.contains("NSAudioCaptureUsageDescription"));
        fs::remove_dir_all(&root).unwrap();
    }
}
