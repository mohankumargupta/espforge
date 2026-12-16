//! Live in-memory generated projects for the invariant suite.
//!
//! This wraps [`crate::cells::generated_cells`] with the reading helpers the
//! structural checks use. Nothing here reads a checked-in generated tree from
//! disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use espforge_schema::Runtime;

use crate::cells::generated_cells;

/// One generated project, held in memory as `(relative path, bytes)`.
pub struct GeneratedProject {
    pub slug: String,
    chip: String,
    runtime: Runtime,
    files: BTreeMap<String, Vec<u8>>,
}

impl GeneratedProject {
    pub fn read(&self, relative: &str) -> Option<String> {
        self.files
            .get(relative)
            .and_then(|bytes| String::from_utf8(bytes.clone()).ok())
    }

    pub fn has(&self, relative: &str) -> bool {
        self.files.contains_key(relative)
    }

    pub fn chip(&self) -> &str {
        &self.chip
    }

    pub fn is_embassy(&self) -> bool {
        self.runtime == Runtime::Embassy
    }

    /// `src/generated.rs` and `src/bin/main.rs`: the code a project compiles,
    /// as opposed to `src/app.rs`, which the user owns.
    pub fn emitted(&self) -> Vec<(&'static str, String)> {
        ["src/generated.rs", "src/bin/main.rs"]
            .into_iter()
            .filter_map(|file| self.read(file).map(|text| (file, text)))
            .collect()
    }

    /// Every Rust file this repository emits (the two above plus `lib.rs`).
    pub fn rust_files(&self) -> Vec<(&'static str, String)> {
        ["src/generated.rs", "src/bin/main.rs", "src/lib.rs"]
            .into_iter()
            .filter_map(|file| self.read(file).map(|text| (file, text)))
            .collect()
    }
}

/// Every declared cell, lowered and emitted in memory.
pub fn generated_projects() -> Vec<GeneratedProject> {
    generated_cells()
        .into_iter()
        .map(|generated| GeneratedProject {
            slug: generated.cell.slug,
            chip: generated.cell.chip,
            runtime: generated.cell.runtime,
            files: generated.files,
        })
        .collect()
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

/// The text between the first `{` at or after `header`, and its matching `}`.
pub fn block_after<'a>(text: &'a str, header: &str) -> Option<&'a str> {
    let start = text.find(header)?;
    let open = start + text[start..].find('{')?;
    brace_body(&text[open..])
}

pub fn brace_body(text: &str) -> Option<&str> {
    let mut depth = 0usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[1..index]);
                }
            }
            _ => {}
        }
    }
    None
}
