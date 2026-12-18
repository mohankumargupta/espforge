//! Layer 2 direct emission: sealed board and schema to generated base files.
//!
//! Nothing here writes files or reads the environment. The caller owns the
//! workspace, stale-file pruning and the app overlay.

pub mod config;
pub mod deps;
pub mod diagram;
pub mod manifest;
pub mod rust;
pub mod templates;
pub mod writer;

use std::fmt;

use crate::l0::board::Board;
use crate::l1::schema::Schema;

use self::config::ota_on;

/// One generated file: a relative path and its complete text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub path: String,
    pub content: String,
}

impl Artifact {
    pub fn new(path: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
        }
    }
}

/// The base files every generated project receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedBase {
    pub artifacts: Vec<Artifact>,
}

impl GeneratedBase {
    /// Look up one generated file by relative path.
    pub fn artifact(&self, path: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|artifact| artifact.path == path)
    }

    /// The relative paths, in sorted order.
    pub fn paths(&self) -> Vec<&str> {
        self.artifacts
            .iter()
            .map(|artifact| artifact.path.as_str())
            .collect()
    }
}

/// An emission failure. `E1301` means a lowered board and schema disagreed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitError {
    pub code: &'static str,
    pub message: String,
}

impl EmitError {
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "E1301",
            message: message.into(),
        }
    }
}

impl fmt::Display for EmitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EmitError {}

/// Emit the generated base file set for one sealed board and schema.
pub fn generate(
    board: &Board,
    schema: &Schema,
    runtime_path: Option<&str>,
    source_dir: Option<&str>,
) -> Result<GeneratedBase, EmitError> {
    let rust = rust::generate(board, schema)?;
    let manifest = manifest::manifest(board, schema, runtime_path, source_dir)?;
    let config = config::cargo_config(board)?;
    let esp_config = config::esp_config(board);
    let toolchain = config::toolchain(board)?;

    let mut artifacts = vec![
        Artifact::new(".cargo/config.toml", config),
        Artifact::new(".cargo/esp-config.toml", esp_config),
        Artifact::new("Cargo.toml", manifest),
        Artifact::new("build.rs", rust.build),
        Artifact::new("rust-toolchain.toml", toolchain),
        Artifact::new("src/bin/main.rs", rust.main),
        Artifact::new("src/generated.rs", rust.generated),
        Artifact::new("src/lib.rs", rust.lib),
    ];
    if board.options.has(crate::l0::options::Options::WOKWI) {
        artifacts.push(Artifact::new("diagram.json", diagram::diagram(board)?));
        artifacts.push(Artifact::new("wokwi.toml", diagram::wokwi(board)?));
    }
    if ota_on(board) {
        artifacts.push(Artifact::new("partitions.csv", diagram::partitions(board)));
    }
    artifacts.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(GeneratedBase { artifacts })
}
