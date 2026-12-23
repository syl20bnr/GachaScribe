//! The Metabolic inference engine as GachaScribe runs it: one Whisper,
//! pulled from the Tracel Console when no store holds it, then every
//! recording GachaScribe hands it transcribed in turn.
//!
//! ```text
//! gachascribe-engine --home <dir> [--model whisper-large-v3-turbo-f16]
//!     [--device vulkan:0] [--language zh]
//! ```
//!
//! It speaks one JSON object a line ([`protocol`]): what it does on its
//! standard output, what it is asked on its standard input. It stops when its
//! standard input closes. A process of its own, so that stopping it gives the
//! GPU's memory back whole.
mod compute_config;
mod console_account;
mod engine_log;
mod package_store;
mod protocol;
mod whisper_server;

use metabolic_platform::ProcessStartup;
use package_store::PackageStore;
use protocol::{DEFAULT_MODEL, EngineSaid, WHISPERS};
use std::io::Write as _;
use std::path::PathBuf;
use whisper_server::{WhisperServer, WhisperWish};

fn main() {
    // SAFETY: first thing in the process, before any thread or device.
    unsafe { ProcessStartup::opt_out_of_deadlocking_vulkan_layers() };
    if let Err(reason) = run() {
        tell(EngineSaid::Failed { reason });
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments = Arguments::read(std::env::args().skip(1))?;
    engine_log::install();
    // Compiled kernels and tunes live in the engine's home, kept between runs.
    compute_config::configure(&arguments.home.join("compute"))?;
    let environments = arguments.home.join("environments");
    std::fs::create_dir_all(&environments).map_err(|error| error.to_string())?;
    metabolic_inference::Runtime::configure_default(metabolic_inference::RuntimeSettings {
        environment_directory: Some(metabolic_inference::EnvironmentDirectory::new(environments)),
        ..metabolic_inference::RuntimeSettings::on_device()
    })
    .map_err(|error| format!("Configuration de Metabolic impossible : {error:?}"))?;
    let metabolic_store =
        std::env::home_dir().map(|home| home.join(".cache").join("metabolic").join("models"));
    let store = PackageStore::new(arguments.home.join("models"), metabolic_store);
    WhisperServer::new(store, tell).serve(
        WhisperWish {
            home: arguments.home,
            model: arguments.model,
            device: arguments.device,
            language: arguments.language,
        },
        whisper_server::asked_on(std::io::stdin()),
    )
}

/// Tells GachaScribe `said`, on a line of its own.
fn tell(said: EngineSaid) {
    let mut line = serde_json::to_string(&said).expect("what the engine says serializes");
    line.push('\n');
    let mut out = std::io::stdout().lock();
    // GachaScribe gone: nobody is left to tell.
    let _ = out.write_all(line.as_bytes()).and_then(|()| out.flush());
}

/// The command line.
#[derive(Debug, PartialEq)]
struct Arguments {
    home: PathBuf,
    model: String,
    device: Option<String>,
    language: Option<String>,
}

impl Arguments {
    fn read(mut arguments: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut home = None;
        let mut model = DEFAULT_MODEL.to_string();
        let mut device = None;
        let mut language = None;
        while let Some(flag) = arguments.next() {
            let value = arguments
                .next()
                .ok_or_else(|| format!("{flag} takes a value"))?;
            match flag.as_str() {
                "--home" => home = Some(PathBuf::from(value)),
                "--model" if WHISPERS.contains(&value.as_str()) => model = value,
                "--model" => return Err(format!("{value} is no Whisper the Console publishes")),
                "--device" => device = Some(value),
                "--language" => language = Some(value),
                _ => return Err(format!("{flag} is no option")),
            }
        }
        Ok(Self {
            home: home.ok_or("--home names the engine's folder")?,
            model,
            device,
            language,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Arguments, String> {
        Arguments::read(line.split_whitespace().map(str::to_string))
    }

    #[test]
    fn the_turbo_is_served_unless_another_whisper_is_named() {
        assert_eq!(read("--home h").unwrap().model, DEFAULT_MODEL);
        let named = read("--home h --model whisper-tiny-f16 --language zh").unwrap();
        assert_eq!(named.model, "whisper-tiny-f16");
        assert_eq!(named.language.as_deref(), Some("zh"));
    }

    #[test]
    fn a_command_line_without_a_home_or_with_a_strange_flag_is_refused() {
        assert!(read("--model whisper-tiny-f16").is_err());
        assert!(read("--home h --loud yes").is_err());
        assert!(read("--home").is_err());
        assert!(read("--home h --model ../elsewhere").is_err());
    }
}
