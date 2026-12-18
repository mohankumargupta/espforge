//! Generated-project compile gate.
//!
//! The name stays `golden_projects` because the existing CI workflow runs
//! `cargo test -p espforge --test golden_projects -- --ignored`.
//!
//! The matrix is discovered, not listed: every example's `example.toml`
//! chips/runtimes are cells of the live generation harness. The default test
//! generates every cell and checks its file set and JSON; the ignored test
//! writes and compiles every generated project for its chip target.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use espforge_core::Runtime;
use espforge_core::answers::Overrides;
use espforge_core::project::{self, generate_with};
use espforge_core::source::resolve_source;

/// The generated artifacts plus `src/app.rs`, the copied ESPF source, and an
/// OTA project's generated `partitions.csv`.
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

struct Cell {
    example: String,
    chip: String,
    runtime: Runtime,
    slug: String,
}

impl Cell {
    fn example_path(&self) -> String {
        self.example.clone()
    }
}

fn runtime_from(name: &str) -> Runtime {
    match name {
        "blocking" => Runtime::Blocking,
        "embassy" => Runtime::Embassy,
        other => panic!("example.toml names unknown runtime `{other}`"),
    }
}

fn declared_cells() -> Vec<Cell> {
    let mut cells = Vec::new();
    for category in espforge_core::examples::categories() {
        for example in category.examples {
            assert!(
                !example.chips.is_empty(),
                "example {}/{} has no chips in example.toml",
                category.name,
                example.name
            );
            assert!(
                !example.runtimes.is_empty(),
                "example {}/{} has no runtimes in example.toml",
                category.name,
                example.name
            );
            for chip in example.chips {
                for runtime in example.runtimes {
                    cells.push(Cell {
                        example: format!("{}/{}", category.name, example.name),
                        chip: (*chip).to_string(),
                        runtime: runtime_from(runtime),
                        slug: format!("{}.{}.{}.{}", category.name, example.name, chip, runtime),
                    });
                }
            }
        }
    }
    cells
}

fn generate_cell(cell: &Cell, out: &Path, runtime_path: Option<PathBuf>) {
    let example_path = cell.example_path();
    let source = resolve_source(None, Some(&example_path), Path::new("."))
        .unwrap_or_else(|e| panic!("resolving example {example_path}: {e}"));
    let overrides = Overrides {
        chip: Some(cell.chip.clone()),
        runtime: Some(cell.runtime),
        ..Default::default()
    };
    generate_with(&source, out, &overrides, runtime_path)
        .unwrap_or_else(|e| panic!("generating {}: {e:?}", cell.slug));
}

fn check_files(cell: &Cell, out: &Path) {
    let mut files = BTreeSet::new();
    fn walk(root: &Path, dir: &Path, files: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).expect("a readable generated directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("a path under the output")
                    .to_string_lossy()
                    .replace('\\', "/");
                files.insert(relative);
            }
        }
    }
    walk(out, out, &mut files);
    for path in BASE_FILES {
        assert!(
            files.contains(path),
            "{}: missing `{path}` ({files:?})",
            cell.slug
        );
    }
    let extra: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|path| {
            !BASE_FILES.contains(path)
                && !matches!(*path, "chip.json" | "chip.wasm" | "partitions.csv")
        })
        .collect();
    assert!(
        extra.is_empty(),
        "{}: unexpected generated files {extra:?}",
        cell.slug
    );
    for path in &files {
        if path.ends_with(".json") {
            let text = std::fs::read_to_string(out.join(path))
                .unwrap_or_else(|e| panic!("{}: reading {path}: {e}", cell.slug));
            serde_json::from_str::<serde_json::Value>(&text)
                .unwrap_or_else(|e| panic!("{}: {path} is not valid JSON: {e}", cell.slug));
        }
    }
}

#[test]
fn every_declared_cell_generates_a_valid_project() {
    let cells = declared_cells();
    assert_eq!(cells.len(), 61, "61 declared example cells");
    for cell in &cells {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("project");
        generate_cell(cell, &out, None);
        check_files(cell, &out);
        project::check(
            &resolve_source(None, Some(&cell.example_path()), Path::new(".")).unwrap(),
            &Overrides {
                chip: Some(cell.chip.clone()),
                runtime: Some(cell.runtime),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{}: check failed: {e:?}", cell.slug));
    }
}

/// The targets `rustup` has installed, so the gate can say what it could not
/// compile instead of failing on a missing toolchain.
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

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the espforge crate lives under crates")
        .parent()
        .expect("the crates directory is under the workspace root")
        .to_path_buf()
}

#[test]
#[ignore = "compiles every generated project; run with `-- --ignored`"]
fn every_generated_project_compiles() {
    let workspace = workspace_root();
    let runtime = workspace.join("crates/espforge-runtime");
    let target_dir = workspace.join("target/golden-check");
    let installed = installed_targets();

    let mut compiled = Vec::new();
    let mut skipped = Vec::new();
    for cell in &declared_cells() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("project");
        generate_cell(cell, &out, Some(runtime.clone()));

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

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// A project using an external `peripheral "<tag>"` package plus a companion
/// driver crate compiles on the target.
#[test]
#[ignore = "spawns cargo; needs the example's target installed"]
fn external_peripheral_package_compiles() {
    let root = workspace_root();
    let runtime = root.join("crates/espforge-runtime");
    let scratch = tempfile::tempdir().expect("create scratch dir");
    let project = scratch.path();
    std::fs::create_dir_all(project.join("drivers")).unwrap();
    std::fs::copy(
        root.join("old/testing/fixtures/peripherals/fx_link.kdl"),
        project.join("drivers/fx_link.kdl"),
    )
    .unwrap();
    std::fs::copy(
        root.join("old/testing/fixtures/drivers/fx_link_sensor.kdl"),
        project.join("drivers/fx_link_sensor.kdl"),
    )
    .unwrap();
    copy_dir(
        &root.join("old/testing/fixtures/fx-link-crate"),
        &project.join("fx-link-crate"),
    );
    let fixture_cargo = project.join("fx-link-crate/Cargo.toml");
    let text = std::fs::read_to_string(&fixture_cargo)
        .unwrap()
        .replace("../../../espforge-runtime", &runtime.display().to_string());
    std::fs::write(&fixture_cargo, text).unwrap();
    copy_dir(
        &root.join("old/testing/fixtures/local-peripheral/app"),
        &project.join("app"),
    );
    let spec = project.join("project.espf");
    std::fs::copy(
        root.join("old/testing/fixtures/local-peripheral/project.espf"),
        &spec,
    )
    .unwrap();

    let out = project.join("out");
    let source = resolve_source(Some(&spec), None, Path::new(".")).expect("project source");
    generate_with(
        &source,
        &out,
        &Overrides::default(),
        Some(runtime.to_path_buf()),
    )
    .unwrap_or_else(|e| panic!("generate external peripheral: {e:?}"));

    let target = build_target(&out);
    let installed = installed_targets();
    if !installed.contains(&target) {
        eprintln!("skipped external peripheral: `{target}` is not installed");
        return;
    }
    let target_dir = root.join("target/golden-check");
    let output = std::process::Command::new(env!("CARGO"))
        .args(["check", "--quiet"])
        .current_dir(&out)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("run cargo check");
    assert!(
        output.status.success(),
        "generated external peripheral does not compile:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
