//! Locks the `allow(dead_code)` inventory in `dead-code-allowlist.txt`.
//!
//! A new `allow(dead_code)` is a warning someone silenced instead of reading;
//! this test makes adding one a deliberate edit to the list rather than a
//! one-line commit that nobody notices. The list only shrinks.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Directories that never count: build output, VCS metadata, and the golden
/// trees (generated projects are compared byte for byte, not linted).
const SKIP: &[&str] = &["target", "golden", ".git", ".agents"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

fn collect(dir: &Path, root: &Path, found: &mut BTreeMap<String, usize>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => panic!("cannot read {}: {e}", dir.display()),
    };
    for entry in entries {
        let path = entry.expect("readable directory entry").path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') && path.is_dir() {
            continue;
        }
        if path.is_dir() {
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            collect(&path, root, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            // The checker names the pattern in its own diagnostics, so it can
            // never appear in the list it checks.
            if name == "dead_code_allowlist.rs" {
                continue;
            }
            let text = fs::read_to_string(&path).expect("source file is UTF-8");
            // Matched without the closing paren: `ws2812.rs` spells the
            // attribute across several lines.
            let count = text.matches("allow(dead_code").count();
            if count > 0 {
                let rel = path
                    .strip_prefix(root)
                    .expect("walked inside the workspace")
                    .to_string_lossy()
                    .replace('\\', "/");
                found.insert(rel, count);
            }
        }
    }
}

/// Parses `path<TAB>count` lines, ignoring blanks and `#` comments.
fn declared(root: &Path) -> BTreeMap<String, usize> {
    let manifest = root.join("dead-code-allowlist.txt");
    let text = fs::read_to_string(&manifest)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", manifest.display()));
    let mut out = BTreeMap::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let path = parts
            .next()
            .unwrap_or_else(|| panic!("line {} has no path: {line}", number + 1));
        let count: usize = parts
            .next()
            .unwrap_or_else(|| panic!("line {} has no count: {line}", number + 1))
            .parse()
            .unwrap_or_else(|e| panic!("line {} has a bad count: {e}", number + 1));
        assert!(
            parts.next().is_none(),
            "line {} has trailing fields: {line}",
            number + 1
        );
        out.insert(path.to_string(), count);
    }
    out
}

#[test]
fn dead_code_allows_match_the_shrink_only_list() {
    let root = workspace_root();
    let mut found = BTreeMap::new();
    collect(&root, &root, &mut found);
    let declared = declared(&root);

    let added: Vec<_> = found
        .iter()
        .filter(|(path, count)| declared.get(*path) != Some(*count))
        .map(|(path, count)| format!("  {path}: found {count}, declared {:?}", declared.get(path)))
        .collect();
    let removed: Vec<_> = declared
        .iter()
        .filter(|(path, count)| found.get(*path) != Some(*count))
        .map(|(path, count)| format!("  {path}: declared {count}, found {:?}", found.get(path)))
        .collect();

    let added_report = if added.is_empty() {
        "(none added)".to_string()
    } else {
        added.join("\n")
    };
    let removed_report = if removed.is_empty() {
        "(none removed)".to_string()
    } else {
        removed.join("\n")
    };

    assert!(
        added.is_empty() && removed.is_empty(),
        "dead-code allowlist is stale.\n\
         A listed `allow(dead_code)` may only be removed or lowered, never added:\n\
         {added_report}\n\
         Entries that no longer match:\n\
         {removed_report}\n\
         Update `dead-code-allowlist.txt` only if you removed one."
    );
}
