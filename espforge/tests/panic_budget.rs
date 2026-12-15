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
//! The count is taken over tokens, not lines, for two reasons. A `quote! { … }`
//! body is *target* code — it becomes the generated project's `generated.rs` or
//! `build.rs` — so an `expect` there is not a way this host crate can abort, and
//! the walk skips those bodies. And a token cannot be fooled by a doc comment or
//! a string literal that merely mentions `unwrap()`.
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

use proc_macro2::{Delimiter, TokenStream, TokenTree};

/// `(crate directory, production panic sites)`. Shrink-only. Targets per phase
/// are in `rewrite-solidcraft-principles.md` §4: C took every crate but
/// `espforge-elements`, D took that last one, so the table is all zeros.
const BUDGET: [(&str, usize); 8] = [
    ("espf", 0),
    ("espforge-diagnostics", 0),
    ("espforge-ir", 0),
    ("espforge-schema", 0),
    ("espforge-elements", 0),
    ("espforge-core", 0),
    ("espforge-emit", 0),
    ("espforge", 0),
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

/// The counted sites in one file's production half.
///
/// A file that does not tokenise is a broken source file, and the test says so
/// with its path rather than guessing at a count.
fn production_sites(path: &Path, text: &str) -> usize {
    let stream: TokenStream = text
        .parse()
        .unwrap_or_else(|error| panic!("{} is not a token stream: {error}", path.display()));
    count(&stream.into_iter().collect::<Vec<_>>())
}

/// Count the sites in one token slice, skipping `quote!` bodies.
fn count(tokens: &[TokenTree]) -> usize {
    let mut total = 0;
    let mut index = 0;
    while index < tokens.len() {
        if is_quote(tokens, index) {
            // Skip `quote`, `!` and the group: they are target code.
            index += 3;
            continue;
        }
        match &tokens[index] {
            TokenTree::Group(group) => {
                total += count(&group.stream().into_iter().collect::<Vec<_>>());
            }
            TokenTree::Punct(punct) if punct.as_char() == '.' => {
                // `.unwrap()` / `.expect(…)`: a method call with a
                // parenthesised argument list.
                if let (Some(TokenTree::Ident(method)), Some(TokenTree::Group(args))) =
                    (tokens.get(index + 1), tokens.get(index + 2))
                    && args.delimiter() == Delimiter::Parenthesis
                    && matches!(method.to_string().as_str(), "unwrap" | "expect")
                {
                    total += 1;
                }
            }
            TokenTree::Ident(name) => {
                // `panic!`, `unreachable!`, `todo!`, `unimplemented!`.
                if matches!(
                    name.to_string().as_str(),
                    "panic" | "unreachable" | "todo" | "unimplemented"
                ) && matches!(
                    tokens.get(index + 1),
                    Some(TokenTree::Punct(punct)) if punct.as_char() == '!'
                ) {
                    total += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    total
}

/// `quote! { … }` (also `quote::quote!`) and the group it takes.
fn is_quote(tokens: &[TokenTree], index: usize) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Ident(name)) if name.to_string() == "quote")
        && matches!(
            tokens.get(index + 1),
            Some(TokenTree::Punct(punct)) if punct.as_char() == '!'
        )
        && matches!(tokens.get(index + 2), Some(TokenTree::Group(_)))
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
        let sites = production_sites(&file, &text);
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
/// §4's other per-function check (no `.expect` inside a `pub fn` body) is
/// subsumed now that the aggregate above is zero for every crate: no function
/// can hide a site the table does not already count. Keeping the aggregate
/// exact is what makes this half redundant by construction rather than by
/// inspection.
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
