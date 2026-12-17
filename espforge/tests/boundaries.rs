//! The crate ladder, asserted rather than described.
//!
//! `research/16-coupling.md` argues the workspace is layered; this test is what
//! makes that a fact instead of a claim. Three halves:
//!
//! * the dependency graph, read from each member's `Cargo.toml`: a lower layer
//!   never names a higher one, and only the host driver fetcher links `ureq`,
//!   `tar` or `flate2`, so no generated project and no target build pulls a
//!   network crate;
//! * the `espforge-elements` purity ratchet. That crate holds the IR and no
//!   emission: every `esp_hal` path and every `quote!` lives in `espforge-emit`
//!   (G2.4 in the gardening plan). The expected count is zero in every file,
//!   and the check is exact rather than a ceiling: a new occurrence fails
//!   here, in the crate that must not have one;
//! * a shrink-only list of the places a bus class is still compared by
//!   string. Adding a peripheral as data means this list only ever gets
//!   shorter, so a new `== "spi"` fails before it becomes a habit.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const MEMBERS: [&str; 12] = [
    "espf",
    "espforge",
    "espforge-core",
    "espforge-diagnostics",
    "espforge-drivers",
    "espforge-elements",
    "espforge-emit",
    "espforge-examples",
    "espforge-ir",
    "espforge-pkg",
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
    for member in [
        "espf",
        "espforge-schema",
        "espforge-diagnostics",
        "espforge-ir",
    ] {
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

/// The IR is data and nothing else: no parser, no emitter, no schema loader,
/// no KDL, no template macro.
#[test]
fn the_ir_layer_names_no_parser_emitter_or_schema() {
    assert_no_deps(
        "espforge-ir",
        &[
            "espf",
            "syn",
            "quote",
            "kdl",
            "linkme",
            "semver",
            "espforge-elements",
            "espforge-schema",
        ],
    );
}

/// The sealed IR is zero-dependency pure data: no diagnostics, no source
/// spans, and no lowering rules.
#[test]
fn the_ir_layer_is_zero_dependency_pure_data() {
    let deps = normal_deps("espforge-ir");
    assert!(
        deps.is_empty(),
        "espforge-ir must have zero dependencies, but has {deps:?}"
    );
    let mut files = Vec::new();
    rust_sources(
        &workspace_root().join("espforge-ir").join("src"),
        &mut files,
    );
    let mut text = String::new();
    for file in files {
        text.push_str(&fs::read_to_string(&file).expect("IR source is UTF-8"));
        text.push('\n');
    }
    assert!(
        !text.contains("Diagnostic"),
        "espforge-ir must not mention Diagnostic"
    );
    assert!(
        !text.contains("Range<usize>"),
        "espforge-ir must not carry source spans"
    );
    assert!(
        !text.contains("std::ops::Range"),
        "espforge-ir must not carry source spans"
    );
    // The removed source/target vocabulary stays out: the IR is neutral board
    // structure, not source sections, target names or platform settings.
    let forbidden = [
        "Section",
        "Access",
        "BusMode",
        "Runtime",
        "Console",
        "FlashSize",
        "OtaMeta",
        "LogLevel",
        "LoggerConfig",
        "CsPolarity",
        "SpiConfig",
        "RmtDirection",
        "RmtLevel",
        "Parity",
        "StopBits",
        "Framing",
        "crate_name",
        "RESERVED_IDENTS",
        "rust_name",
    ];
    for word in forbidden {
        assert!(
            !contains_word(&text, word),
            "espforge-ir must not name the removed vocabulary word `{word}`"
        );
    }
    // `NodeId::new` takes one spelling, never a second target spelling.
    for call in ["NodeId::new(", "Self::new("] {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(call) {
            let args = &rest[at + call.len()..];
            let mut nesting = 0i32;
            let mut commas = 0;
            for c in args.chars() {
                match c {
                    '(' | '[' | '{' => nesting += 1,
                    ')' | ']' | '}' if nesting == 0 => break,
                    ')' | ']' | '}' => nesting -= 1,
                    ',' if nesting == 0 => commas += 1,
                    _ => {}
                }
            }
            assert_eq!(commas, 0, "`{call}` must take one spelling argument");
            rest = &rest[at + call.len()..];
        }
    }
}

fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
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

/// Fetching a package is host-side only and lives behind `espforge-pkg`.
///
/// The guarantee is crate-level, not binary-level. The `espforge` CLI binary
/// links `espforge-pkg` for `espforge driver`, so the binary contains those
/// crates. What this proves is that `espforge-core` and every crate used by
/// the `check`/`gen`/`build` pipeline have no network or archive dependency,
/// and that only `espforge` depends on `espforge-pkg`, from the driver command.
#[test]
fn only_the_host_package_manager_links_the_network() {
    for member in MEMBERS {
        if member == "espforge-pkg" {
            continue;
        }
        assert_no_deps(member, &["ureq", "tar", "flate2"]);
    }
    let pkg = normal_deps("espforge-pkg");
    for crate_ in ["ureq", "tar", "flate2"] {
        assert!(pkg.contains(crate_), "espforge-pkg owns {crate_}");
    }
    // Only the CLI may depend on the package manager.
    for member in MEMBERS {
        if member == "espforge" {
            continue;
        }
        assert_no_deps(member, &["espforge-pkg"]);
    }
}

/// The driver command is the one place the pipeline crate can call the online
/// package manager. The source scan keeps the narrow guarantee honest: `gen`,
/// `check` and `build` never name `espforge_pkg`.
#[test]
fn only_the_driver_command_calls_espforge_pkg() {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_sources(&root.join("espforge").join("src"), &mut files);
    let mut callers = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("source file is UTF-8");
        if text.contains("espforge_pkg") {
            callers.push(
                file.strip_prefix(&root)
                    .expect("inside workspace")
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    assert_eq!(
        callers,
        ["espforge/src/commands/driver.rs"],
        "only the driver command calls espforge-pkg"
    );
}

/// `(file under `espforge-elements/src`, occurrences)`: the HAL and `quote!`
/// footprint. Both are empty by design: emission moved to `espforge-emit`.
const HAL_PATHS: &[(&str, usize)] = &[];

const QUOTE_MACROS: &[(&str, usize)] = &[];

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

/// Occurrences of `needle` per source file under `base`, relative to `base`,
/// for every file that has at least one.
fn counts_in(base: &Path, needle: &str) -> BTreeMap<String, usize> {
    let mut files = Vec::new();
    rust_sources(base, &mut files);
    let mut out = BTreeMap::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("source file is UTF-8");
        let found = text.matches(needle).count();
        if found > 0 {
            let rel = file
                .strip_prefix(base)
                .expect("walked inside the crate")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, found);
        }
    }
    out
}

fn assert_ratchet(root: &Path, needle: &str, declared: &[(&str, usize)]) {
    let base = root.join("espforge-elements").join("src");
    assert_ratchet_in(&base, "espforge-elements", needle, declared);
}

fn assert_ratchet_in(base: &Path, krate: &str, needle: &str, declared: &[(&str, usize)]) {
    let found = counts_in(base, needle);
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
        "`{needle}` in `{krate}` drifted from the shrink-only list.\n\
         A new occurrence is a regression, not a plan:\n{}\n\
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

/// `(file, occurrences)` of `esp_hal` under `espforge-schema/src`: empty since
/// Phase A moved the catalogue and driver templates to runtime names.
const SCHEMA_HAL_PATHS: &[(&str, usize)] = &[];

/// The remaining `esp_hal` spellings in the emitter, shrink-only.
///
/// Phase 7 moved every HAL *path* into one file: `substrate/esp_hal.rs` owns
/// the handle type, `init`, the `Peripherals` split, the entry-point attribute,
/// the scheduler's `TimerGroup` and the boot wait. A second backend restates
/// that file. See `research/22-substrate-seam.md`.
///
/// What is left elsewhere is not emission: `rust.rs` and `device.rs` name the
/// module path once in a `use`, and `rust.rs`'s tests assert the spelling the
/// generated text still contains; `logger.rs` names `esp_hal` only as a log
/// target prefix, a string the user may filter, not a path.
///
/// `espforge-ir` is covered by `the_ir_layer_names_no_parser_emitter_or_schema`:
/// it cannot name `esp_hal` without a dependency on it, and the manifest check
/// refuses one.
const EMIT_HAL_PATHS: &[(&str, usize)] = &[
    ("codegen/emit/device.rs", 1),
    ("codegen/emit/logger.rs", 6),
    ("codegen/rust.rs", 6),
    ("substrate/esp_hal.rs", 9),
    ("substrate/mod.rs", 1),
];

#[test]
fn the_schema_names_no_hal_and_the_emitter_moves_toward_none() {
    let root = workspace_root();
    assert_ratchet_in(
        &root.join("espforge-schema").join("src"),
        "espforge-schema",
        "esp_hal",
        SCHEMA_HAL_PATHS,
    );
    assert_ratchet_in(
        &root.join("espforge-emit").join("src"),
        "espforge-emit",
        "esp_hal",
        EMIT_HAL_PATHS,
    );
}

/// The bus-class names a comparison may still write literally. `pwm` is the
/// class `ledc` publishes; the rest are the hand-written peripherals.
const CLASSES: [&str; 6] = ["i2c", "spi", "uart", "rmt", "ledc", "pwm"];

/// The files that must become class-blind. An explicit list rather than a
/// directory walk: a file that leaves the list stops being ratcheted, and
/// that has to be a visible edit.
const CLASS_LITERAL_FILES: [&str; 6] = [
    "espforge-elements/src/lower.rs",
    "espforge-elements/src/peripherals/recipe.rs",
    "espforge-elements/src/devices/recipe.rs",
    "espforge-schema/src/driver/parse.rs",
    "espforge-schema/src/peripheral/parse.rs",
    "espforge-emit/src/codegen/cargo.rs",
];

/// `(file, comparisons)`, shrink-only: the switches still to delete.
/// Empty since S2': the manifest parser resolves a bus through one
/// `binding_for` lookup, and `lower.rs`/`devices/recipe.rs` went class-free in
/// S3. A new entry here is a regression, not a plan.
const CLASS_LITERALS: &[(&str, usize)] = &[];

/// Comparison sites against a class name in one file, ignoring `#[cfg(test)]`
/// code: `class() == "spi"`, `kind == "ledc"`, `field == "i2c"`.
///
/// Counting the comparison rather than the bare literal is the point: a
/// `const CLASS_SPI: &str = "spi";` cannot smuggle a switch back in.
fn class_comparisons(path: &Path) -> usize {
    let text =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let text = text
        .find("\n#[cfg(test)]\n")
        .map_or(text.as_str(), |at| &text[..at]);
    CLASSES
        .iter()
        .map(|class| {
            text.matches(&format!("== \"{class}\"")).count()
                + text.matches(&format!("!= \"{class}\"")).count()
        })
        .sum()
}

#[test]
fn class_names_are_compared_in_a_shrinking_number_of_places() {
    let root = workspace_root();
    let found: BTreeMap<String, usize> = CLASS_LITERAL_FILES
        .iter()
        .map(|file| (file.to_string(), class_comparisons(&root.join(file))))
        .filter(|(_, count)| *count > 0)
        .collect();
    let declared: BTreeMap<String, usize> = CLASS_LITERALS
        .iter()
        .map(|(file, count)| ((*file).to_string(), *count))
        .collect();
    let grown: Vec<String> = found
        .iter()
        .filter(|(file, count)| declared.get(*file).is_none_or(|d| *count > d))
        .map(|(file, count)| format!("  {file}: found {count}, declared {:?}", declared.get(file)))
        .collect();
    assert!(
        grown.is_empty(),
        "a class name is compared by string in a new place. Teach \
         `BindingContract` instead, and keep the arm in the one place that \
         knows the shape:\n{}",
        grown.join("\n")
    );
    assert_eq!(
        found, declared,
        "a switch moved or was deleted: update the shrink-only list"
    );
}
