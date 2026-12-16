//! The live generation harness: every declared cell of every embedded example,
//! generated in memory and checked for syntax. No static golden trees live in
//! the repository.
//!
//! The matrix is discovered, not listed: `example.toml` beside each embedded
//! example declares its chips and runtimes, and every declared cell must be
//! generated. The ignored test writes and compiles every generated project for
//! RISC-V.

#[path = "support/cells.rs"]
mod cells;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use espforge_core::answers::Overrides;
use espforge_core::project::generate_with;
use espforge_core::source::resolve_source;

use cells::{Cell, GeneratedCell};

/// The 11 emitted artifacts plus `src/app.rs`, the copy of the ESPF source,
/// and an OTA project's generated `partitions.csv`.
const BASE_FILES: [&str; 13] = [
    "build.rs",
    "Cargo.toml",
    ".cargo/config.toml",
    ".cargo/esp-config.toml",
    "diagram.json",
    ".espforge/source.espf.txt",
    "README.txt",
    "rust-toolchain.toml",
    "src/app.rs",
    "src/bin/main.rs",
    "src/generated.rs",
    "src/lib.rs",
    "wokwi.toml",
];

fn check_files(project: &GeneratedCell) {
    let files: BTreeSet<&str> = project.files.keys().map(String::as_str).collect();
    for path in BASE_FILES {
        assert!(
            files.contains(path),
            "{}: missing `{path}` ({files:?})",
            project.cell.slug
        );
    }
    let extra: Vec<&str> = files
        .iter()
        .copied()
        .filter(|path| {
            !BASE_FILES.contains(path)
                && !matches!(*path, "chip.json" | "chip.wasm" | "partitions.csv")
        })
        .collect();
    assert!(
        extra.is_empty(),
        "{}: unexpected generated files {extra:?}",
        project.cell.slug
    );
}

fn check_syntax(project: &GeneratedCell) {
    for (path, bytes) in &project.files {
        if path.ends_with(".rs") {
            let text = std::str::from_utf8(bytes)
                .unwrap_or_else(|e| panic!("{}: {path} is not UTF-8: {e}", project.cell.slug));
            syn::parse_file(text)
                .unwrap_or_else(|e| panic!("{}: {path} is not valid Rust: {e}", project.cell.slug));
        } else if path.ends_with(".json") {
            let text = std::str::from_utf8(bytes)
                .unwrap_or_else(|e| panic!("{}: {path} is not UTF-8: {e}", project.cell.slug));
            serde_json::from_str::<serde_json::Value>(text)
                .unwrap_or_else(|e| panic!("{}: {path} is not valid JSON: {e}", project.cell.slug));
        } else if path.ends_with(".toml") {
            let text = std::str::from_utf8(bytes)
                .unwrap_or_else(|e| panic!("{}: {path} is not UTF-8: {e}", project.cell.slug));
            toml::from_str::<toml::Value>(text)
                .unwrap_or_else(|e| panic!("{}: {path} is not valid TOML: {e}", project.cell.slug));
        }
    }
}

#[test]
fn every_declared_cell_generates_a_valid_project() {
    let declared = cells::declared_cells().len();
    let projects = cells::generated_cells();
    assert!(!projects.is_empty(), "no generated cells are declared");
    assert_eq!(
        projects.len(),
        declared,
        "every declared cell must be generated"
    );

    let examples: BTreeSet<&str> = projects
        .iter()
        .map(|project| {
            // A slug is `<category>.<example>.<chip>.<runtime>`.
            let slug = &project.cell.slug;
            let cut = slug
                .rfind('.')
                .and_then(|runtime| slug[..runtime].rfind('.').map(|chip| &slug[..chip]));
            cut.expect("slug names category, example, chip and runtime")
        })
        .collect();
    assert_eq!(
        examples.len(),
        espforge_examples::list().len(),
        "every embedded example must be generated at least once"
    );

    for project in &projects {
        check_files(project);
        check_syntax(project);
    }

    // The cell the slice is about, named here so its presence is explicit.
    assert!(
        projects
            .iter()
            .any(|project| { project.cell.slug == "01.Basics.helloworld.esp32c3.blocking" }),
        "the helloworld esp32c3/blocking cell must stay declared"
    );
}

/// Generate one cell into `out`, optionally against a local runtime checkout.
fn generate_cell_with_runtime(cell: &Cell, out: &Path, runtime_path: Option<PathBuf>) {
    let source = resolve_source(None, Some(&cell.example_path()), Path::new("."))
        .unwrap_or_else(|e| panic!("resolving example {}: {e}", cell.example_path()));
    let overrides = Overrides {
        chip: Some(cell.chip.clone()),
        runtime: Some(cell.runtime),
        ..Default::default()
    };
    generate_with(&source, out, &overrides, runtime_path)
        .unwrap_or_else(|e| panic!("generating {}: {e:?}", cell.slug));
}

/// The targets `rustup` has installed, so the gate below can say what it could
/// not compile instead of failing on a missing toolchain.
fn installed_targets() -> BTreeSet<String> {
    let output = std::process::Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .expect("the compile gate needs `rustup` on PATH");
    assert!(
        output.status.success(),
        "`rustup target list --installed` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// The `[build] target = "..."` a generated project compiles for.
fn build_target(project: &Path) -> String {
    let config = std::fs::read_to_string(project.join(".cargo/config.toml"))
        .expect("a generated project has .cargo/config.toml");
    config
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("target = "))
        .map(|value| value.trim_matches('"').to_string())
        .expect("the generated .cargo/config.toml names a build target")
}

/// The compile gate: every generated project typechecks for its chip.
///
/// Ignored in the default run because it shells out to `cargo` per cell: it
/// needs the RISC-V target and the dependencies in the cargo cache. This is
/// what CI's `generated-projects` job runs (`-- --ignored`): an emitter change
/// is compiled here instead of being discovered by a user running
/// `espforge build`.
///
/// Cells whose target is not installed are skipped and named, never silently
/// counted: the `esp32s3` cells are xtensa and need a different toolchain.
#[test]
#[ignore = "compiles every generated project; run with `-- --ignored`"]
fn every_generated_project_compiles() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the espforge crate lives in the workspace root")
        .to_path_buf();
    // Generated projects pin the runtime from crates.io; point them at this
    // checkout so the gate compiles the emitter it is testing.
    let runtime = workspace.join("espforge-runtime");
    // One cache for every cell: the first build compiles the dependencies.
    let target_dir = workspace.join("target/golden-check");
    let installed = installed_targets();

    let mut compiled = Vec::new();
    let mut skipped = Vec::new();
    for cell in &cells::declared_cells() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("project");
        generate_cell_with_runtime(cell, &out, Some(runtime.clone()));

        let target = build_target(&out);
        if !installed.contains(&target) {
            skipped.push(format!("{} ({target})", cell.slug));
            continue;
        }

        let output = std::process::Command::new(env!("CARGO"))
            .args(["build", "--quiet"])
            .current_dir(&out)
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .unwrap_or_else(|e| panic!("running cargo build for {}: {e}", cell.slug));
        assert!(
            output.status.success(),
            "{} does not compile for {target}:\n{}",
            cell.slug,
            String::from_utf8_lossy(&output.stderr)
        );
        compiled.push(cell.slug.clone());
    }

    assert!(
        !compiled.is_empty(),
        "no generated project was compiled; skipped: {skipped:?}"
    );
    eprintln!(
        "compiled {} generated projects; skipped {} for a missing target: {}",
        compiled.len(),
        skipped.len(),
        skipped.join(", ")
    );
}
