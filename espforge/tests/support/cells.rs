//! Declared example cells and their live in-memory generation.
//!
//! Every declared cell of every embedded example is lowered and emitted in
//! memory. Nothing here reads a checked-in generated tree from disk.

use std::collections::BTreeMap;
use std::path::Path;

use espforge_core::answers::Overrides;
use espforge_core::pipeline;
use espforge_core::source::{self, resolve_source};
use espforge_emit::{GenerateInput, OverlayFile, RuntimeSource};
use espforge_schema::Runtime;

/// One declared example cell: `<category>.<example>.<chip>.<runtime>`.
pub struct Cell {
    pub category: String,
    pub example: String,
    pub chip: String,
    pub runtime: Runtime,
    pub slug: String,
}

impl Cell {
    /// `category/example`, the address `resolve_source` takes.
    pub fn example_path(&self) -> String {
        format!("{}/{}", self.category, self.example)
    }
}

fn runtime_from(name: &str) -> Runtime {
    match name {
        "blocking" => Runtime::Blocking,
        "embassy" => Runtime::Embassy,
        other => panic!("example.toml names unknown runtime `{other}`"),
    }
}

/// Every declared cell, read from each example's own `example.toml`.
pub fn declared_cells() -> Vec<Cell> {
    let mut cells = Vec::new();
    for category in espforge_examples::categories() {
        for example in &category.examples {
            assert!(
                !example.chips.is_empty(),
                "example {}/{} has no chips in example.toml; the harness cannot know its cells",
                category.name,
                example.name
            );
            assert!(
                !example.runtimes.is_empty(),
                "example {}/{} has no runtimes in example.toml; the harness cannot know its cells",
                category.name,
                example.name
            );
            for chip in &example.chips {
                for runtime in &example.runtimes {
                    cells.push(Cell {
                        category: category.name.clone(),
                        example: example.name.clone(),
                        chip: chip.clone(),
                        runtime: runtime_from(runtime),
                        slug: format!("{}.{}.{}.{}", category.name, example.name, chip, runtime),
                    });
                }
            }
        }
    }
    cells
}

/// One generated cell, held in memory as `(relative path, bytes)`.
pub struct GeneratedCell {
    pub cell: Cell,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Every declared cell, lowered and emitted in memory.
pub fn generated_cells() -> Vec<GeneratedCell> {
    declared_cells().into_iter().map(generate_cell).collect()
}

fn generate_cell(cell: Cell) -> GeneratedCell {
    let example_path = cell.example_path();
    let source = resolve_source(None, Some(&example_path), Path::new("."))
        .unwrap_or_else(|e| panic!("resolving example {example_path}: {e}"));
    let overrides = Overrides {
        chip: Some(cell.chip.clone()),
        runtime: Some(cell.runtime),
        ..Default::default()
    };
    let checked = pipeline::validate_source(&source, &overrides, &[])
        .unwrap_or_else(|e| panic!("validating {}: {e:?}", cell.slug));
    let overlay_owned = source::overlay_files(&source, checked.resolved.is_on("keep-zig-source"))
        .unwrap_or_else(|e| panic!("reading overlay files for {}: {e}", cell.slug));
    let overlay: Vec<OverlayFile> = overlay_owned
        .iter()
        .map(|(path, contents)| OverlayFile {
            path: path.as_str(),
            contents: contents.as_slice(),
        })
        .collect();
    let runtime_source = RuntimeSource::Published;
    let generated = espforge_emit::generate_from_board(GenerateInput {
        board: &checked.board,
        schema: checked.session.schema(),
        meta: &checked.meta.meta(),
        resolved: &checked.resolved,
        runtime_source: &runtime_source,
        overlay: &overlay,
        source_dir: None,
    })
    .unwrap_or_else(|e| panic!("generating {}: {e}", cell.slug));

    let mut files = BTreeMap::new();
    for artifact in generated.artifacts {
        files.insert(artifact.path, artifact.content.into_bytes());
    }
    for asset in generated.assets {
        files.insert(asset.path, asset.bytes);
    }
    let app = source::app_logic(&source)
        .unwrap_or_else(|e| panic!("reading app logic for {}: {e}", cell.slug));
    files.insert("src/app.rs".to_string(), app);
    files.insert(
        ".espforge/source.espf.txt".to_string(),
        source.text.clone().into_bytes(),
    );

    GeneratedCell { cell, files }
}
