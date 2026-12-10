//! The crate ladder, asserted rather than described.
//!
//! `research/16-coupling.md` argues the workspace is layered; this test is what
//! makes that a fact instead of a claim. Two halves:
//!
//! * the dependency graph, read from each member's `Cargo.toml`: a lower layer
//!   never names a higher one, and only the host driver fetcher links `ureq`,
//!   `tar` or `flate2`, so no generated project and no target build pulls a
//!   network crate;
//! * the `espforge-elements` purity ratchet. That crate is meant to hold no HAL
//!   paths and no `quote!`, but it does: a deferred factory's control line is
//!   built during lowering, so lowering itself needs both. Until that moves to
//!   emission (G2.4 in the gardening plan), this file records the current count
//!   per file and fails when one grows — the way `dead-code-allowlist.txt`
//!   does. A file that shrinks must lower its number, so the list only shrinks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const MEMBERS: [&str; 10] = [
    "espf",
    "espforge",
    "espforge-core",
    "espforge-diagnostics",
    "espforge-drivers",
    "espforge-elements",
    "espforge-emit",
    "espforge-examples",
    "espforge-runtime",
    "espforge-schema",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

/// `(dependencies, dev-dependencies)` by name. Dev-only edges do not ship, so
/// they are collected separately and left out of the ladder assertions.
fn dependencies(root: &Path, member: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let manifest = root.join(member).join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", manifest.display()));
    let mut normal = BTreeSet::new();
    let mut dev = BTreeSet::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.to_string();
            continue;
        }
        if section != "dependencies" && section != "dev-dependencies" {
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        if section == "dependencies" {
            normal.insert(key.to_string());
        } else {
            dev.insert(key.to_string());
        }
    }
    (normal, dev)
}

fn normal_deps(member: &str) -> BTreeSet<String> {
    dependencies(&workspace_root(), member).0
}

fn assert_no_deps(member: &str, forbidden: &[&str]) {
    let deps = normal_deps(member);
    for name in forbidden {
        assert!(
            !deps.contains(*name),
            "{member} must not depend on {name} (dependencies: {deps:?})"
        );
    }
}

#[test]
fn the_parser_and_schema_layers_do_not_reach_the_emitters() {
    for member in ["espf", "espforge-schema", "espforge-diagnostics"] {
        assert_no_deps(
            member,
            &[
                "espforge-elements",
                "espforge-emit",
                "espforge-runtime",
                "espforge-core",
                "espforge",
            ],
        );
    }
}

#[test]
fn the_elements_layer_does_not_reach_ahead() {
    assert_no_deps(
        "espforge-elements",
        &[
            "espforge-emit",
            "espforge-runtime",
            "espforge-core",
            "espforge",
            // The bundled driver manifests live in `espforge-schema`, so this
            // crate never links the target driver crate to compose a schema.
            "espforge-drivers",
        ],
    );
}

#[test]
fn the_emitter_does_not_link_the_runtime() {
    assert_no_deps(
        "espforge-emit",
        &["espforge-runtime", "espforge-core", "espforge"],
    );
}

/// The runtime is the leaf: generated code links it, it links no workspace
/// crate. This is why a target build needs nothing but its features.
#[test]
fn the_runtime_depends_on_no_workspace_crate() {
    let workspace: Vec<_> = normal_deps("espforge-runtime")
        .into_iter()
        .filter(|name| name.starts_with("esp"))
        .collect();
    assert!(
        workspace.is_empty(),
        "espforge-runtime must stay a leaf, but depends on {workspace:?}"
    );
}

/// The driver crate sees the runtime and nothing above it.
#[test]
fn the_driver_crate_only_sees_the_runtime() {
    let workspace: BTreeSet<String> = normal_deps("espforge-drivers")
        .into_iter()
        .filter(|name| name.starts_with("esp"))
        .collect();
    assert_eq!(
        workspace,
        BTreeSet::from(["espforge-runtime".to_string()]),
        "espforge-drivers may depend on the runtime and nothing else of ours"
    );
}

/// Fetching a driver is host-side only.
#[test]
fn only_the_host_driver_fetcher_links_the_network() {
    for member in MEMBERS {
        if member == "espforge-core" {
            continue;
        }
        assert_no_deps(member, &["ureq", "tar", "flate2"]);
    }
    assert_no_deps("espforge-core", &[]);
    let core = normal_deps("espforge-core");
    for crate_ in ["ureq", "tar", "flate2"] {
        assert!(core.contains(crate_), "espforge-core owns {crate_}");
    }
}

/// `(file under `espforge-elements/src`, occurrences)`: the current HAL and
/// `quote!` footprint, shrink-only. Lower a number when the file shrinks;
/// deleting the entry is progress.
const HAL_PATHS: &[(&str, usize)] = &[
    ("bus_emit.rs", 23),
    ("lower.rs", 10),
    ("model.rs", 17),
    ("raw_bus.rs", 7),
];

const QUOTE_MACROS: &[(&str, usize)] = &[
    ("bus_emit.rs", 54),
    ("devices/pin.rs", 5),
    ("devices/recipe.rs", 2),
    ("devices/rmt.rs", 8),
    ("element.rs", 3),
    ("model.rs", 105),
    ("raw_bus.rs", 22),
    ("services/mod.rs", 1),
    ("services/wifi_station.rs", 7),
];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("readable directory entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Occurrences of `needle` per source file, relative to
/// `espforge-elements/src`, for every file that has at least one.
fn counts(root: &Path, needle: &str) -> BTreeMap<String, usize> {
    let base = root.join("espforge-elements").join("src");
    let mut files = Vec::new();
    rust_sources(&base, &mut files);
    let mut out = BTreeMap::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("source file is UTF-8");
        let found = text.matches(needle).count();
        if found > 0 {
            let rel = file
                .strip_prefix(&base)
                .expect("walked inside the crate")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, found);
        }
    }
    out
}

fn assert_ratchet(root: &Path, needle: &str, declared: &[(&str, usize)]) {
    let found = counts(root, needle);
    let declared: BTreeMap<String, usize> = declared
        .iter()
        .map(|(file, count)| ((*file).to_string(), *count))
        .collect();

    let grown: Vec<String> = found
        .iter()
        .filter(|(file, count)| declared.get(*file).is_none_or(|d| *count > d))
        .map(|(file, count)| format!("  {file}: found {count}, declared {:?}", declared.get(file)))
        .collect();
    let stale: Vec<String> = declared
        .iter()
        .filter(|(file, count)| found.get(*file) != Some(count))
        .map(|(file, count)| format!("  {file}: declared {count}, found {:?}", found.get(file)))
        .collect();

    assert!(
        grown.is_empty() && stale.is_empty(),
        "`{needle}` in `espforge-elements` drifted from the shrink-only list.\n\
         New occurrences belong in `espforge-emit`, not here (G2.4):\n{}\n\
         Entries that no longer match (lower or delete them):\n{}",
        if grown.is_empty() {
            "  (none added)".to_string()
        } else {
            grown.join("\n")
        },
        if stale.is_empty() {
            "  (none stale)".to_string()
        } else {
            stale.join("\n")
        }
    );
}

#[test]
fn the_elements_crate_has_not_grown_a_new_hal_string() {
    let root = workspace_root();
    assert_ratchet(&root, "esp_hal", HAL_PATHS);
    assert_ratchet(&root, "quote!", QUOTE_MACROS);
}
