mod bundle;
mod engine;
mod icons;
mod package;
#[allow(dead_code, reason = "an icon stands still")]
#[path = "../../src/quill.rs"]
mod quill;
mod run;
mod web;

use tracel_xtask::prelude::*;

#[macros::base_commands]
enum Command {
    /// Build and run GachaScribe. Application arguments follow --.
    Run(run::RunArgs),
    /// Put the optimized application and its engine in target/GachaScribe.
    Bundle(bundle::BundleArgs),
    /// Put what a release ships for this system in dist.
    Package(package::PackageArgs),
    /// Draw the application's and the tray's icons from their SVG.
    Icons(icons::IconsArgs),
    /// Build or check the Ueye egui WebAssembly SPA.
    Web(web::WebArgs),
}

fn main() -> anyhow::Result<()> {
    let (args, environment) = init_xtask::<Command>(parse_args::<Command>()?)?;
    match args.command {
        Command::Bundle(args) => bundle::handle(args),
        Command::Package(args) => package::handle(args),
        Command::Icons(args) => icons::handle(args),
        Command::Web(args) => web::handle(args),
        Command::Run(args) => {
            let status = run::handle(args)?;
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
            Ok(())
        }
        _ => dispatch_base_commands(args, environment),
    }
}
