//! Where the engine finds a Whisper package: in its own store, else in the
//! store Metabolic keeps, which it only reads; and how a missing one is
//! pulled from the Console into its own, as Metabolic pulls one.
use crate::console_account::ConsoleAccount;
use metabolic_console::{AcceptedFiles, Console, CredentialSource, Project, PublishedVersion};
use metabolic_contract::{CARD_FILE, ModelId};
use metabolic_inference::{
    Architecture, ConfigFormat, Fileset, MediumMap, ModelResolver, Precision, QuantPlan,
    ResolvedPackage, WrittenArchitecture,
};
use metabolic_models::{WEIGHTS_FILE, WeightsIndex};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tracel::models::VersionSpec;

/// The key of a Console version's metadata holding its card.
const CARD_METADATA_KEY: &str = "metabolic";

/// The file beside a pulled package naming where it came from.
const RECEIPT_FILE: &str = "receipt.json";

/// A package's card, as far as serving it reads it.
#[derive(Deserialize)]
struct Card {
    name: ModelId,
    #[serde(default = "first_format")]
    config_format: ConfigFormat,
    #[serde(default)]
    architecture: Value,
    extends: Option<ModelId>,
    precision: Precision,
    quant: Option<QuantPlan>,
    #[serde(default)]
    storage: Storage,
}

/// How a package's weights are stored: one file, or in parts.
#[derive(Default, Deserialize)]
struct Storage {
    #[serde(default)]
    multi_part: bool,
    #[serde(default)]
    parts: usize,
}

fn first_format() -> ConfigFormat {
    ConfigFormat(0)
}

impl Card {
    fn architecture(&self) -> Result<Architecture, String> {
        Architecture::from_written(WrittenArchitecture {
            config_format: self.config_format,
            architecture: self.architecture.clone(),
        })
        .map_err(|refusal| format!("{} ne se charge pas ici : {refusal}", self.name))
    }

    /// The files besides the card the package holds.
    fn files(&self) -> Result<Vec<String>, String> {
        let architecture = self.architecture()?;
        Ok(architecture
            .files()
            .iter()
            .flat_map(
                |&name| match name == WEIGHTS_FILE && self.storage.multi_part {
                    true => (0..self.storage.parts)
                        .map(|part| WeightsIndex::part_file(name, part, self.storage.parts))
                        .chain([WeightsIndex::file_of_burnpack(name)])
                        .collect(),
                    false => vec![name.to_string()],
                },
            )
            .collect())
    }
}

/// A package held on disk, answering for its own model.
pub struct HeldPackage {
    card: Card,
    folder: PathBuf,
}

impl HeldPackage {
    /// The package in `folder`, when it holds a card and every file it names.
    fn read(folder: &Path) -> Option<Self> {
        let card = std::fs::read(folder.join(CARD_FILE)).ok()?;
        let card: Card = serde_json::from_slice(&card).ok()?;
        let complete = card
            .files()
            .ok()?
            .iter()
            .all(|file| folder.join(file).is_file());
        complete.then(|| Self {
            card,
            folder: folder.to_path_buf(),
        })
    }

    pub fn model_id(&self) -> &ModelId {
        &self.card.name
    }

    /// The precision its weights are stored in.
    pub fn precision(&self) -> Precision {
        self.card.precision
    }
}

impl ModelResolver for HeldPackage {
    fn resolve(&self, model: &ModelId) -> Option<ResolvedPackage> {
        let architecture = self.card.architecture().ok()?;
        (model == &self.card.name).then(|| ResolvedPackage {
            architecture,
            release: self.card.extends.clone().unwrap_or(self.card.name.clone()),
            dialect: None,
            precision: self.card.precision,
            quant: self.card.quant.clone(),
            speculator_head: None,
            encoders: MediumMap::default(),
            ngram_tables: None,
            files: Fileset::from_directory(self.folder.clone()),
        })
    }
}

/// The stores the engine reads packages from, its own first.
pub struct PackageStore {
    /// Where the engine pulls packages to.
    own: PathBuf,
    /// Metabolic's store, read and never written.
    metabolic: Option<PathBuf>,
}

impl PackageStore {
    pub fn new(own: PathBuf, metabolic: Option<PathBuf>) -> Self {
        Self { own, metabolic }
    }

    /// The package of `model` either store holds whole.
    pub fn held(&self, model: &str) -> Option<HeldPackage> {
        std::iter::once(&self.own)
            .chain(self.metabolic.as_ref())
            .find_map(|root| HeldPackage::read(&root.join(model)))
    }

    /// Pulls the newest version of `model` from the Console's Metabolic
    /// project into the engine's own store with `account`'s sign-in, telling
    /// `progress` the bytes pulled of the total, which answers false to stop.
    ///
    /// # Errors
    ///
    /// The Console could not be reached, refused the sign-in, has no such
    /// model, or the disk would not take its files.
    pub fn pull(
        &self,
        model: &str,
        account: ConsoleAccount,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<HeldPackage, String> {
        let credentials = CredentialSource::Explicit(account.credentials()?);
        let connection = Console::open(Project::serving(), credentials)
            .connect()
            .map_err(|error| format!("Tracel Console est injoignable : {error}"))?;
        let published = connection
            .version(model, &VersionSpec::Latest)
            .map_err(|error| format!("Tracel Console ne fournit pas {model} : {error}"))?;
        let card = published_card(model, &published)?;
        let required = card.files()?;
        let required: Vec<&str> = required.iter().map(String::as_str).collect();
        let folder = self.own.join(model);
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let _ = std::fs::remove_file(folder.join(RECEIPT_FILE));
        let exact = VersionSpec::Exact(published.id.clone());
        let landed = connection
            .pull(
                model,
                &exact,
                &folder,
                AcceptedFiles {
                    required: &required,
                    tolerated: &[CARD_FILE],
                },
                progress,
            )
            .map_err(|error| format!("Téléchargement de {model} interrompu : {error}"))?;
        let written = |name: &str, value: &Value| {
            let json = serde_json::to_vec_pretty(value).expect("JSON serializes");
            std::fs::write(folder.join(name), json).map_err(|error| error.to_string())
        };
        written(CARD_FILE, &published.metadata[CARD_METADATA_KEY])?;
        let project = Project::serving();
        written(
            RECEIPT_FILE,
            &serde_json::json!({ "source": { "console": {
                "namespace": project.namespace,
                "project": project.name,
                "model": model,
                "version": landed.id.to_string(),
            }}}),
        )?;
        HeldPackage::read(&folder).ok_or_else(|| format!("{model} est arrivé incomplet"))
    }
}

/// The card `published` carries as its metadata.
fn published_card(model: &str, published: &PublishedVersion) -> Result<Card, String> {
    published
        .metadata
        .get(CARD_METADATA_KEY)
        .cloned()
        .and_then(|card| serde_json::from_value(card).ok())
        .ok_or_else(|| format!("{model} version {} n’a pas de fiche", published.id))
}
