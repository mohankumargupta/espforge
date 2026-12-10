//! The properties the golden diff was really guarding, asserted directly.
//!
//! `espforge/tests/golden_projects.rs` compares 61 generated trees byte for
//! byte. That catches everything and explains nothing. This suite states the
//! structure those bytes are supposed to have, so Phase F can retire the
//! goldens on evidence rather than on confidence.
//!
//! Phase 0 scope (`rewrite-solidcraft-principles.md` §5.2): invariants 1–7.
//! Invariants 1 and 2 are the two that Phase B removes, so they are
//! *shrink-only counts*: growth fails, and so does a drop that was not banked
//! in the table. Invariants 3–7 are exact and must be true today and after.
//!
//! Parsing is textual on purpose: the goldens are the emitted text, and a
//! textual assertion fails on the exact bytes a reviewer would see. Phase B
//! replaces the brace walks with `syn` once the shapes stop moving.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives one directory below the workspace root")
        .to_path_buf()
}

/// `(slug, directory)`, sorted by slug so a failure names a case, not an index.
fn goldens() -> Vec<(String, PathBuf)> {
    let root = golden_root();
    let mut out: Vec<(String, PathBuf)> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", root.display()))
        .map(|entry| {
            let path = entry.expect("readable directory entry").path();
            let slug = path
                .file_name()
                .expect("a golden directory has a name")
                .to_string_lossy()
                .to_string();
            (slug, path)
        })
        .filter(|(_, path)| path.is_dir())
        .collect();
    out.sort();
    out
}

fn read(dir: &Path, relative: &str) -> Option<String> {
    fs::read_to_string(dir.join(relative)).ok()
}

/// The text between the first `{` at or after `header`, and its matching `}`.
fn block_after<'a>(text: &'a str, header: &str) -> Option<&'a str> {
    let start = text.find(header)?;
    let open = start + text[start..].find('{')?;
    brace_body(&text[open..])
}

fn brace_body(text: &str) -> Option<&str> {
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

fn emitted() -> impl Iterator<Item = (String, String)> {
    goldens().into_iter().flat_map(|(slug, dir)| {
        ["src/generated.rs", "src/bin/main.rs"]
            .into_iter()
            .filter_map(move |file| read(&dir, file).map(|text| (format!("{slug}/{file}"), text)))
    })
}

fn count_all(needle: &str) -> usize {
    emitted()
        .map(|(_, text)| text.matches(needle).count())
        .sum()
}

// Invariant 1. Phase B closes the HAL seam; after that this is 0 and the
// constant is deleted in favour of `assert_eq!(count_all("unsafe"), 0)`.
const UNSAFE: usize = 154;

// Invariant 2. The `PeripheralRegistry` funnel: raw `esp_hal` instances are
// cloned out with `unsafe`. Phase B moves them into the runtime by value.
const CLONE_UNCHECKED: usize = 154;
const REGISTRY_PERIPHERALS: usize = 238;

#[test]
fn emitted_code_carries_no_unsafe_tokens() {
    let found = count_all("unsafe");
    assert_eq!(
        found, UNSAFE,
        "`unsafe` in emitted code moved: {found} vs {UNSAFE}. More is Phase B \
         regressing; fewer must be banked here, and Phase B's target is 0."
    );
}

#[test]
fn emitted_code_does_not_clone_raw_peripherals() {
    let cloned = count_all("clone_unchecked");
    assert_eq!(
        cloned, CLONE_UNCHECKED,
        "`clone_unchecked` in emitted code moved: {cloned} vs \
         {CLONE_UNCHECKED}. Phase B removes all of them."
    );
    let registry = count_all("registry.peripherals");
    assert_eq!(
        registry, REGISTRY_PERIPHERALS,
        "`registry.peripherals` in emitted code moved: {registry} vs \
         {REGISTRY_PERIPHERALS}. The boot site keeps a few; device \
         construction must not grow any."
    );
}

// Invariant 3.
#[test]
fn every_bound_resource_has_exactly_one_storage() {
    let mut failures = Vec::new();
    for (slug, dir) in goldens() {
        let Some(text) = read(&dir, "src/generated.rs") else {
            continue;
        };
        let names: Vec<&str> = text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("static "))
            .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()))
            .collect();
        let mut seen = BTreeSet::new();
        for name in names {
            if !seen.insert(name.to_string()) {
                failures.push(format!("  {slug}: {name} declared twice"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a storage static is declared more than once:\n{}",
        failures.join("\n")
    );
}

// Invariant 4.
#[test]
fn the_station_is_built_before_the_client_that_borrows_it() {
    let mut failures = Vec::new();
    for (slug, dir) in goldens() {
        let Some(text) = read(&dir, "src/generated.rs") else {
            continue;
        };
        let Some(services) = block_after(&text, "impl Services") else {
            continue;
        };
        let clients: Vec<usize> = ["Client::new_in(", "Client::new("]
            .into_iter()
            .filter_map(|needle| services.find(needle))
            .collect();
        let Some(&client) = clients.iter().min() else {
            continue;
        };
        let Some(station) = services.find("WifiStation::new(") else {
            failures.push(format!("  {slug}: a client is built with no station"));
            continue;
        };
        if station > client {
            failures.push(format!(
                "  {slug}: the client is constructed before `WifiStation::new`"
            ));
        }
        if !services[client..].contains("home.") {
            failures.push(format!(
                "  {slug}: the client does not read the station it was built after"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "station/client construction order is wrong:\n{}",
        failures.join("\n")
    );
}

// Invariant 5.
#[test]
fn every_deferred_factory_reads_every_field() {
    let mut failures = Vec::new();
    for (slug, dir) in goldens() {
        let Some(text) = read(&dir, "src/generated.rs") else {
            continue;
        };
        for chunk in text.split("pub struct ").skip(1) {
            let name: String = chunk
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.ends_with("Factory") {
                continue;
            }
            let Some(fields) = block_after(chunk, &name) else {
                failures.push(format!("  {slug}: {name} has no body"));
                continue;
            };
            let fields: Vec<&str> = fields
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    let (field, _) = line.split_once(':')?;
                    (!field.contains(char::is_whitespace)).then_some(field)
                })
                .collect();
            let impl_header = format!("DeferredInit for {name}");
            let Some(init) = block_after(&text, &impl_header) else {
                failures.push(format!("  {slug}: {name} has no DeferredInit impl"));
                continue;
            };
            for field in fields {
                if !init.contains(&format!("self.{field}")) {
                    failures.push(format!("  {slug}: {name}::init never reads `self.{field}`"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a factory dropped one of its endpoint fields:\n{}",
        failures.join("\n")
    );
}

// Invariant 6.
#[test]
fn deferred_devices_are_wrapped_by_the_runtime() {
    let mut failures = Vec::new();
    for (slug, dir) in goldens() {
        let Some(text) = read(&dir, "src/generated.rs") else {
            continue;
        };
        let Some(devices) = block_after(&text, "pub struct Devices") else {
            failures.push(format!("  {slug}: no `Devices` struct"));
            continue;
        };
        let embassy = slug.ends_with(".embassy");
        for field in devices.split("pub ").skip(1) {
            let Some((name, ty)) = field.split_once(':') else {
                continue;
            };
            let name = name.trim();
            if !ty.contains("Deferred") {
                continue;
            }
            if embassy && !(ty.contains("AsyncMutex<") && ty.contains("AsyncDeferred<")) {
                failures.push(format!(
                    "  {slug}: embassy deferred `{name}` is not an AsyncMutex<AsyncDeferred<..>>"
                ));
            }
            if !embassy && (ty.contains("AsyncMutex") || !ty.contains("Deferred<")) {
                failures.push(format!(
                    "  {slug}: blocking deferred `{name}` took an async wrapper"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a deferred device has the wrong wrapper:\n{}",
        failures.join("\n")
    );
}

// Invariant 7, golden-level half: every manifest is a manifest, and every
// runtime feature it asks for exists. The merge behaviour itself
// (`Cargo.extra.toml` keys preserved, managed keys restored) is unit-tested in
// `espforge-emit/src/codegen/cargo.rs`; this catches a generated manifest that
// a user could not have written by hand.
#[test]
fn every_manifest_matches_the_runtime_it_links() {
    let runtime = fs::read_to_string(workspace_root().join("espforge-runtime/Cargo.toml"))
        .expect("the runtime manifest exists");
    let runtime: toml::Value = toml::from_str(&runtime).expect("the runtime manifest parses");
    let known: BTreeSet<&str> = runtime["features"]
        .as_table()
        .expect("the runtime declares `[features]`")
        .keys()
        .map(String::as_str)
        .collect();

    let mut failures = Vec::new();
    for (slug, dir) in goldens() {
        let Some(text) = read(&dir, "Cargo.toml") else {
            failures.push(format!("  {slug}: no Cargo.toml"));
            continue;
        };
        let manifest: toml::Value = match toml::from_str(&text) {
            Ok(manifest) => manifest,
            Err(error) => {
                failures.push(format!("  {slug}: Cargo.toml does not parse: {error}"));
                continue;
            }
        };
        if manifest["package"]["name"].as_str().is_none() {
            failures.push(format!("  {slug}: no `[package] name`"));
        }
        let Some(runtime_dep) = manifest["dependencies"]["espforge-runtime"].as_table() else {
            failures.push(format!("  {slug}: does not depend on the runtime"));
            continue;
        };
        for feature in runtime_dep
            .get("features")
            .and_then(|features| features.as_array())
            .into_iter()
            .flatten()
            .filter_map(|feature| feature.as_str())
        {
            if !known.contains(feature) {
                failures.push(format!(
                    "  {slug}: asks for runtime feature `{feature}`, which does not exist"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a generated manifest is not linkable:\n{}",
        failures.join("\n")
    );
}
