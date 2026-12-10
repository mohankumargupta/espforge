//! The panic budget: how many ways the host crates can still abort, counted
//! rather than hoped about.
//!
//! `rewrite-solidcraft-principles.md` §4 makes "no panics" a ratchet instead of
//! a big-bang `#![deny]`, for the same reason `boundaries.rs` ratchets
//! `esp_hal`: a rule that must be satisfied today gets disabled today, while a
//! number that may only shrink is reviewable in the diff that changes it.
//!
//! Scope: production code only. Files under a `tests/` directory and
//! `test_support.rs` are test-only by convention in this workspace
//! (`#[cfg(test)] mod tests;`), and each remaining file is truncated at its
//! first standalone `#[cfg(test)]` line, so inline unit tests do not pay rent.
//!
//! `assert!`/`debug_assert!` are deliberately not counted: those are the
//! invariants the rewrite keeps. The counted classes are the ones that turn a
//! user's bad input, or our own bug, into an abort with no `Diagnostic`:
//! `unwrap()`, `.expect(`, `panic!(`, `unreachable!`, `todo!`,
//! `unimplemented!`.
//!
//! A count above the table fails, and so does a count below it: removing a
//! site is only banked when the same commit lowers the number.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// `(crate directory, production panic sites)`. Shrink-only. Targets per phase
/// are in `rewrite-solidcraft-principles.md` §4: C takes everything but
/// `espforge-elements`, D takes that one.
const BUDGET: [(&str, usize); 7] = [
    ("espf", 1),
    ("espforge-diagnostics", 0),
    ("espforge-schema", 5),
    ("espforge-elements", 45),
    ("espforge-core", 0),
    // 26 + the two `shared_*` template renders Phase B added (an internal bug
    // there is a panic until Phase C turns it into `E13xx`).
    ("espforge-emit", 28),
    ("espforge", 1),
];

const SITES: [&str; 6] = [
    "unwrap()",
    ".expect(",
    "panic!(",
    "unreachable!",
    "todo!",
    "unimplemented!",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

/// One file's production half: everything before the first standalone
/// `#[cfg(test)]`.
fn production_text(path: &Path) -> String {
    let text =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    match text.find("\n#[cfg(test)]\n") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("readable directory entry").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "tests") {
                continue;
            }
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            if path
                .file_name()
                .is_some_and(|name| name == "test_support.rs")
            {
                continue;
            }
            out.push(path);
        }
    }
}

/// Counted sites per file, relative to the crate directory.
fn sites_by_file(crate_dir: &Path) -> BTreeMap<String, usize> {
    let mut files = Vec::new();
    sources(&crate_dir.join("src"), &mut files);
    let mut out = BTreeMap::new();
    for file in files {
        let text = production_text(&file);
        let sites = text
            .lines()
            .filter(|line| SITES.iter().any(|site| line.contains(site)))
            .count();
        if sites > 0 {
            let relative = file
                .strip_prefix(crate_dir)
                .expect("walked inside the crate")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(relative, sites);
        }
    }
    out
}

#[test]
fn production_panic_sites_match_the_budget() {
    let root = workspace_root();
    let mut failures = Vec::new();

    for (crate_name, budget) in BUDGET {
        let found = sites_by_file(&root.join(crate_name));
        let total: usize = found.values().sum();
        if total == budget {
            continue;
        }
        let detail = found
            .iter()
            .map(|(file, count)| format!("    {file}: {count}"))
            .collect::<Vec<_>>()
            .join("\n");
        failures.push(format!(
            "  {crate_name}: budget {budget}, found {total}\n{detail}"
        ));
    }

    assert!(
        failures.is_empty(),
        "the production panic budget drifted.\n{}\n\
         More than the budget: replace the site with a `Diagnostic` (E13xx for \
         our bugs) or an `Option`, not a bigger number. Fewer than the budget: \
         lower it in this commit so the win cannot regress. The per-phase \
         targets are in `rewrite-solidcraft-principles.md` §4.",
        failures.join("\n")
    );
}

/// A `pub fn` that promises never to return is a panic with a nicer type.
///
/// The rest of §4's per-function check (no `.expect` inside a `pub fn` body) is
/// deferred to Phase C, when the aggregate budget above is zero: until then it
/// would have to duplicate the whole table at function granularity to say
/// anything the aggregate does not.
#[test]
fn no_public_function_promises_to_never_return() {
    let root = workspace_root();
    let mut offenders = Vec::new();

    for (crate_name, _) in BUDGET {
        let crate_dir = root.join(crate_name);
        let mut files = Vec::new();
        sources(&crate_dir.join("src"), &mut files);
        for file in files {
            let text = production_text(&file);
            for (index, line) in text.lines().enumerate() {
                if line.contains("pub fn") && line.contains("-> !") {
                    offenders.push(format!(
                        "  {}:{}: {}",
                        file.strip_prefix(&root).unwrap_or(&file).display(),
                        index + 1,
                        line.trim()
                    ));
                }
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "these public functions diverge instead of returning a `Result` or \
         `Option`:\n{}",
        offenders.join("\n")
    );
}
