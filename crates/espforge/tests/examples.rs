//! Every bundled example is a project `espforge check` accepts, and every
//! declared example cell generates a valid project.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use espforge_core::Runtime;
use espforge_core::answers::Overrides;
use espforge_core::project::{self, generate_with};
use espforge_core::source::resolve_source;

/// Syntax that was removed and must not come back through the examples.
const RETIRED: [&str; 4] = [
    "# components",
    "component!",
    "async_device!",
    "espforge examples get",
];

#[test]
fn every_example_passes_check() {
    for info in espforge_core::examples::list() {
        let source = espforge_core::source::resolve_source(None, Some(&info.key), Path::new("."))
            .unwrap_or_else(|error| panic!("{}: {error}", info.key));
        espforge_core::project::check(&source, &espforge_core::Overrides::default())
            .unwrap_or_else(|error| panic!("{}: {error:?}", info.key));
    }
}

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
                && !matches!(
                    *path,
                    "chip.json" | "chip.wasm" | "partitions.csv" | ".espforge/generated-files"
                )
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
    assert!(!cells.is_empty(), "at least one declared example cell");
    for cell in &cells {
        assert!(!cell.chip.is_empty(), "{}: empty chip", cell.slug);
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

/// Every bundled manifest that names a `codegen` feature names a feature the
/// drivers crate actually declares.
#[test]
fn driver_manifest_features_exist_in_the_drivers_crate() {
    let manifest = include_str!("../../espforge-drivers/Cargo.toml");
    let features = cargo_features(manifest);
    let schema = espforge_core::l1::catalogue::schema();
    for tag in espforge_core::l1::catalogue::driver_tags() {
        let Some(element) = schema.element(tag) else {
            panic!("bundled manifest `{tag}` is missing from the baked schema");
        };
        let Some(driver) = &element.driver else {
            continue;
        };
        let mut recipes = vec![driver];
        while let Some(recipe) = recipes.pop() {
            for feature in recipe_features(recipe) {
                assert!(
                    features.contains(&feature),
                    "manifest `{tag}` names feature `{feature}` that crates/espforge-drivers/Cargo.toml does not declare"
                );
            }
            for transport in &recipe.transports {
                recipes.push(transport);
            }
        }
    }
}

fn recipe_features(driver: &espforge_core::l1::driver_parse::DriverRecipe) -> Vec<String> {
    let mut out = Vec::new();
    if !driver.feature.is_empty() {
        out.push(driver.feature.clone());
    }
    if let Some(feature) = &driver.async_mode.feature {
        out.push(feature.clone());
    }
    out
}

fn cargo_features(manifest: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_features = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_features = trimmed == "[features]";
            continue;
        }
        if in_features
            && !trimmed.starts_with('#')
            && let Some((name, _)) = trimmed.split_once('=')
            && !name.trim().is_empty()
        {
            out.push(name.trim().to_string());
        }
    }
    out
}

#[test]
fn no_example_uses_a_retired_term() {
    for info in espforge_core::examples::list() {
        let example = espforge_core::examples::find(&info.key).expect("a listed example resolves");
        for file in example.files {
            let Ok(text) = std::str::from_utf8(file.contents) else {
                continue;
            };
            for term in RETIRED {
                assert!(
                    !text.contains(term),
                    "{}: `{}` still uses `{term}`",
                    info.key,
                    file.path
                );
            }
        }
    }
}
