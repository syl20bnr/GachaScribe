use anyhow::Context as _;
use std::{
    ffi::OsString,
    path::Path,
    process::{Command, ExitStatus},
};
use tracel_xtask::prelude::*;

#[macros::declare_command_args(None, None)]
pub struct RunArgs {
    /// Build the application with release optimizations.
    #[arg(long)]
    release: bool,
    /// Leave the transcription engine as it is, for what does not use it.
    #[arg(long)]
    without_engine: bool,
    /// Arguments forwarded unchanged to the native application, after --.
    #[arg(last = true)]
    args: Vec<OsString>,
}
/// Everything goes where the engine is put: beside the application.
const TARGET: &str = "target";
fn command(args: RunArgs, root: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(root).args([
        "run",
        "--locked",
        "--package",
        "gachascribe",
        "--bin",
        "gachascribe",
        "--target-dir",
        TARGET,
    ]);
    if args.release {
        command.arg("--release");
    }
    command.arg("--").args(args.args);
    command
}
pub fn handle(args: RunArgs) -> anyhow::Result<ExitStatus> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask must live below the workspace root")?;
    if !args.without_engine {
        let profile = if args.release { "release" } else { "debug" };
        crate::engine::install(root, &root.join(TARGET).join(profile))?;
    }
    command(args, root).status().context("running GachaScribe")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_arguments_stay_after_the_cargo_separator() {
        let command = command(
            RunArgs {
                release: true,
                without_engine: false,
                args: vec![
                    "--mini".into(),
                    "--preview".into(),
                    "C:/a path/preview.png".into(),
                ],
            },
            Path::new("."),
        );
        let args: Vec<_> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            &args[args.iter().position(|a| a == "--").unwrap() - 1..],
            [
                "--release",
                "--",
                "--mini",
                "--preview",
                "C:/a path/preview.png"
            ]
        );
    }
}
