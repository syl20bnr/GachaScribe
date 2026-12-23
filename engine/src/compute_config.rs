//! The compute configuration the engine runs on, installed before any device
//! work as Metabolic's app installs its own.
//!
//! cubecl and burn resolve theirs once, on first read, by walking up from the
//! working directory for a `burn.toml`; the engine runs far from Metabolic's
//! checkout, so it installs Metabolic's compiled-in copy instead, its
//! environment database (compiled kernels, autotune results) in the engine's
//! home. Without it every start compiles and tunes Whisper's kernels again.
use burn::BurnConfig;
use burn::cubecl::config::{CacheConfig, CubeClRuntimeConfig, RuntimeConfig};
use metabolic_extension::ExtensionConfig;
use std::path::Path;

/// Metabolic's `burn.toml` and `metabolic.toml`: its caches on, its autotune
/// level, and the kernel extension's tables.
const BURN_TOML: &str = include_str!("../../../../tracel/metabolic/burn.toml");
const METABOLIC_TOML: &str = include_str!("../../../../tracel/metabolic/metabolic.toml");

/// Installs the configuration, its environment database in `environment`.
///
/// # Errors
///
/// The folder could not be made, Metabolic's `burn.toml` does not parse, or
/// something read a configuration first.
pub fn configure(environment: &Path) -> Result<(), String> {
    std::fs::create_dir_all(environment).map_err(|error| error.to_string())?;
    let table: toml::Table = toml::from_str(BURN_TOML).map_err(|error| error.to_string())?;
    let mut cubecl: CubeClRuntimeConfig = table
        .get("cubecl")
        .cloned()
        .ok_or("burn.toml has no [cubecl] section")?
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    cubecl.environment.path = CacheConfig::Directory(environment.to_path_buf());
    let burn: BurnConfig = toml::Value::Table(table)
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let installed = CubeClRuntimeConfig::try_set(cubecl.override_from_env())
        & BurnConfig::try_set(burn.override_from_env())
        & ExtensionConfig::try_set(ExtensionConfig::from_toml(METABOLIC_TOML));
    match installed {
        true => Ok(()),
        false => Err("the compute configuration was read before the engine installed it".into()),
    }
}
