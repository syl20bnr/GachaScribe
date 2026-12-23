use crate::engine::{executable, succeed};
use std::{path::Path, process::Command};
use tracel_xtask::prelude::*;
#[macros::declare_command_args(None, None)]
pub struct WebArgs {
    /// Optimize the WebAssembly bundle (also accepted after the subcommand).
    #[arg(long, global = true)]
    pub release: bool,
    #[command(subcommand)]
    pub command: WebCommand,
}
#[derive(Clone, clap::Subcommand)]
pub enum WebCommand {
    Check,
    Build,
    Lint,
}
pub fn handle(args: WebArgs) -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // A workspace of its own: its Ueye backend is the browser's.
    let web = root.join("web");
    let build = matches!(args.command, WebCommand::Build);
    let mut cargo = Command::new("cargo");
    cargo.current_dir(&web).args([
        match args.command {
            WebCommand::Build => "build",
            WebCommand::Check => "check",
            WebCommand::Lint => "clippy",
        },
        "--locked",
        "--target",
        "wasm32-unknown-unknown",
    ]);
    if args.release {
        cargo.arg("--release");
    }
    if matches!(args.command, WebCommand::Lint) {
        cargo.args(["--no-deps", "--", "--deny", "warnings"]);
    }
    succeed(&mut cargo)?;
    if build {
        let metadata = Command::new("cargo")
            .current_dir(&web)
            .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
            .output()?;
        anyhow::ensure!(
            metadata.status.success(),
            "Impossible de résoudre le dossier cible Cargo"
        );
        let metadata: serde_json::Value = serde_json::from_slice(&metadata.stdout)?;
        let target = Path::new(
            metadata["target_directory"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Dossier cible absent"))?,
        )
        .join("wasm32-unknown-unknown")
        .join(if args.release { "release" } else { "debug" })
        .join("gachascribe_web.wasm");
        let tool = root
            .join("target/web-tools/bin")
            .join(executable("wasm-bindgen"));
        let mut command = Command::new(if tool.is_file() {
            tool
        } else {
            std::path::PathBuf::from("wasm-bindgen")
        });
        command.current_dir(root).args([
            "--target",
            "web",
            "--no-typescript",
            "--out-dir",
            "web/dist",
        ]);
        command.arg(target);
        succeed(&mut command)?;
        for file in ["index.html", "app.js"] {
            std::fs::copy(
                root.join("web").join(file),
                root.join("web/dist").join(file),
            )?;
        }
    }
    Ok(())
}
