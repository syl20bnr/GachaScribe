//! What the engine and GachaScribe say to each other: one JSON object a
//! line, the engine's on its standard output, GachaScribe's on its standard
//! input. The application compiles this same file.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The Whisper served unless the settings name another: large-v3-turbo, near
/// large-v3's accuracy at a fraction of its decode.
pub const DEFAULT_MODEL: &str = "whisper-large-v3-turbo-f16";

/// The Whisper packages the Console's Metabolic project publishes, smallest
/// first.
pub const WHISPERS: [&str; 4] = [
    "whisper-tiny-f16",
    "whisper-base-f16",
    "whisper-small-f16",
    DEFAULT_MODEL,
];

/// What the engine tells GachaScribe, as it happens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "said")]
pub enum EngineSaid {
    /// No store holds `model`: the engine waits to be asked to install it.
    /// `problem` says why the last install failed.
    Missing {
        model: String,
        problem: Option<String>,
    },
    /// The Console wants a sign-in: the person enters `code` at `url`.
    SigningIn { code: String, url: String },
    /// `model` is pulled from the Console, zero total while it is unknown.
    Pulling {
        model: String,
        done_bytes: u64,
        total_bytes: u64,
    },
    /// `model` loads on `device`, `done` of `total` of the stage named.
    Loading {
        model: String,
        device: String,
        stage: String,
        done: u64,
        total: u64,
    },
    /// `model` transcribes a first faint clip, so its kernels are compiled
    /// and chosen before a real one comes.
    Tuning { model: String, device: String },
    /// `model` transcribes on `device`, computing at `precision`.
    Ready {
        model: String,
        device: String,
        precision: String,
    },
    /// What the growing recording `id` said so far.
    Hearing { id: u64, text: String },
    /// What the recording `id` says, all of it, empty when it says nothing.
    Heard { id: u64, text: String },
    /// The recording `id` could not be transcribed.
    Refused { id: u64, reason: String },
    /// The engine stops, for `reason`.
    Failed { reason: String },
}

/// What GachaScribe asks of the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "asked")]
pub enum EngineAsked {
    /// Pull the missing Whisper, signing in to the Console when nobody is.
    Install,
    /// Transcribe the finished mono `f32` WAV at `audio`, which is only read.
    Transcribe { id: u64, audio: PathBuf },
    /// Hear the recording `id` as it grows: `samples` holds it from its
    /// start, mono little-endian `f32` at 16 kHz, all of it once `whole`.
    /// The engine only reads the file; its writer removes it.
    Hear {
        id: u64,
        samples: PathBuf,
        whole: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_what_it_says() {
        let said = EngineSaid::Heard {
            id: 3,
            text: "你好".into(),
        };
        let line = serde_json::to_string(&said).unwrap();
        assert_eq!(line, r#"{"said":"heard","id":3,"text":"你好"}"#);
        assert_eq!(serde_json::from_str::<EngineSaid>(&line).unwrap(), said);
    }
}
