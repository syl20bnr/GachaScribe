//! GachaScribe as it is used: the optimized application and its engine in one
//! folder, to start from the Explorer or pin to the taskbar. `package` makes
//! what a release ships of it.
use crate::engine;
use std::{path::Path, process::Command};
use tracel_xtask::prelude::*;

#[macros::declare_command_args(None, None)]
pub struct BundleArgs {}

pub fn handle(_: BundleArgs) -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = root.join("target");
    let folder = target.join("GachaScribe");
    engine::succeed(
        Command::new("cargo")
            .current_dir(root)
            .args(["build", "--locked", "--release", "--package", "gachascribe"])
            .arg("--target-dir")
            .arg(&target),
    )?;
    let built = target
        .join("release")
        .join(engine::executable("gachascribe"));
    let application = engine::copy(&built, &folder)?;
    engine::install(root, &folder)?;
    println!("{}", application.display());
    Ok(())
}
