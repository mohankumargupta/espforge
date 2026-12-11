//! Shared discovery for the suites that read `tests/golden/`.
//!
//! `emit_invariants.rs` asserts structure over these trees and
//! `golden_coverage.rs` proves they are all reachable from the archetype
//! matrix. Both walk the directory the same way, so a renamed cell cannot be
//! seen by one suite and missed by the other.

use std::fs;
use std::path::{Path, PathBuf};

/// One checked-in generated project. Its directory name is its slug,
/// `<category>.<example>.<chip>.<runtime>`.
pub struct Golden {
    pub slug: String,
    pub dir: PathBuf,
}

impl Golden {
    pub fn read(&self, relative: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(relative)).ok()
    }

    pub fn has(&self, relative: &str) -> bool {
        self.dir.join(relative).is_file()
    }

    pub fn chip(&self) -> &str {
        let parts = self.parts();
        parts[parts.len() - 2]
    }

    pub fn runtime(&self) -> &str {
        let parts = self.parts();
        parts[parts.len() - 1]
    }

    pub fn is_embassy(&self) -> bool {
        self.runtime() == "embassy"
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

    fn parts(&self) -> Vec<&str> {
        self.slug.split('.').collect()
    }
}

pub fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

/// Every golden directory, sorted by slug so a failure names a case, not an
/// index.
pub fn goldens() -> Vec<Golden> {
    let root = golden_root();
    let mut out: Vec<Golden> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", root.display()))
        .map(|entry| {
            let dir = entry.expect("readable directory entry").path();
            let slug = dir
                .file_name()
                .expect("a golden directory has a name")
                .to_string_lossy()
                .to_string();
            Golden { slug, dir }
        })
        .filter(|golden| golden.dir.is_dir())
        .collect();
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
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
