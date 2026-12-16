//! The typed codegen: one file plan, one named builder per file.
//!
//! [`plan::FilePlan`] is the single list of emitted files and their builders;
//! [`generate`] walks it and calls each file's named function for the
//! content. [`emit`] is the one place a `Board` becomes Rust tokens: every
//! device and service field, bus constructor and startup statement is built
//! there. [`equiv`] is the semantic comparator used while debugging a golden
//! diff.

use anyhow::{Context, Result};
use espforge_ir::{Board, Meta, ResolvedOptions};
use espforge_schema::Schema;
use std::collections::BTreeMap;
use std::path::Path;

use crate::artifact::Artifact;
use crate::instantiate::EmitPlan;
use crate::runtime_source::RuntimeSource;
use plan::{BuildContext, FilePlan};

pub mod cargo;
pub mod chip;
pub mod config;
pub mod diagram;
pub mod emit;
pub mod equiv;
pub mod overlay;
pub mod partitions;
pub mod plan;
pub mod rust;
#[cfg(test)]
pub mod test_support;
pub mod values;
pub mod wokwi;

/// Every file of the project, in [`FilePlan`] order.
///
/// The Rust backend resolves its own chip for `build.rs`; the data backends
/// share one [`chip::Chip`], so `esp-metadata-generated` is consulted twice per
/// build rather than once per file.
///
/// `source_dir` is the directory the `.espf` lives in: the Cargo backend
/// resolves each driver dependency's relative `path` against it.
pub fn generate(
    board: &Board,
    schema: &Schema,
    meta: &Meta,
    opts: &ResolvedOptions,
    plan: &EmitPlan,
    runtime: &RuntimeSource,
    source_dir: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let chip = chip::Chip::resolve(&meta.chip)?;
    let rust: BTreeMap<String, String> = rust::generate(board, schema, meta, opts, plan)?
        .into_iter()
        .map(|artifact| (artifact.path, artifact.content))
        .collect();

    let context = BuildContext {
        board,
        schema,
        meta,
        opts,
        plan,
        runtime,
        chip: &chip,
        rust: &rust,
        source_dir,
    };
    let files = FilePlan::for_project(opts);
    let mut artifacts = Vec::with_capacity(files.files.len());
    for file in &files.files {
        let content = (file.build)(&context, file.out_path)?;
        artifacts.push(Artifact::new(file.out_path, content));
    }
    Ok(artifacts)
}

/// The four Rust files, produced once by [`rust::generate`] and looked up
/// here by output path.
fn firmware(ctx: &BuildContext<'_>, out_path: &'static str) -> Result<String> {
    ctx.rust
        .get(out_path)
        .with_context(|| format!("the Rust backend has no `{out_path}`"))
        .cloned()
}

/// `Cargo.toml`.
fn manifest(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    cargo::manifest_at(
        ctx.meta,
        ctx.opts,
        ctx.runtime,
        ctx.chip,
        ctx.board,
        ctx.plan,
        ctx.schema,
        ctx.source_dir,
    )
}

/// `.cargo/config.toml`.
fn cargo_config(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    config::cargo_config(ctx.opts, ctx.chip)
}

/// `.cargo/esp-config.toml`.
fn esp_config(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    Ok(config::esp_config(ctx.opts))
}

/// `rust-toolchain.toml`.
fn toolchain(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    config::toolchain(ctx.chip)
}

/// `wokwi.toml`.
fn wokwi(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    wokwi::build(ctx.meta, ctx.chip)
}

/// `diagram.json`.
fn diagram(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    diagram::build(ctx.chip)
}

/// `partitions.csv`.
fn partitions(ctx: &BuildContext<'_>, _out_path: &'static str) -> Result<String> {
    Ok(partitions::build(ctx.opts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_elements::CoreSettings;
    use espforge_elements::resolve;
    use espforge_elements::schema::schema;
    use espforge_elements::{Answers, DerivedInputs};
    use espforge_schema::{Console, Runtime};

    /// A project with no hardware: enough for the dispatcher and the data
    /// backends, which do not read devices.
    fn hello() -> (Board, Meta, ResolvedOptions) {
        let core = CoreSettings {
            name: "hello world".into(),
            description: None,
            chip: "esp32c3".into(),
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
        };
        let opts = resolve(&core, &Answers::empty(0..0), &DerivedInputs::default()).unwrap();
        let meta = core.meta();
        let board = Board {
            meta: meta.clone(),
            options: opts.clone(),
            reserves: Vec::new(),
            nodes: Vec::new(),
        };
        (board, meta, opts)
    }

    #[test]
    fn every_planned_file_is_produced() {
        let (board, meta, opts) = hello();
        let plan = EmitPlan::default();
        let generated = generate(
            &board,
            schema(),
            &meta,
            &opts,
            &plan,
            &RuntimeSource::Published,
            None,
        )
        .unwrap();
        let paths: Vec<&str> = generated.iter().map(|a| a.path.as_str()).collect();
        let plan = FilePlan::for_project(&opts);
        let planned: Vec<&str> = plan.paths().collect();
        assert_eq!(paths, planned, "the plan and the output agree");
    }

    #[test]
    fn the_generated_files_parse() {
        let (board, meta, opts) = hello();
        let plan = EmitPlan::default();
        let generated = generate(
            &board,
            schema(),
            &meta,
            &opts,
            &plan,
            &RuntimeSource::Published,
            None,
        )
        .unwrap();
        for artifact in &generated {
            match artifact.path.as_str() {
                "diagram.json" => {
                    serde_json::from_str::<serde_json::Value>(&artifact.content).unwrap();
                }
                path if path.ends_with(".rs") => {
                    syn::parse_file(&artifact.content).unwrap();
                }
                path if path.ends_with(".toml") => {
                    artifact
                        .content
                        .parse::<toml_edit::DocumentMut>()
                        .unwrap_or_else(|e| panic!("{path}: {e}"));
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_missing_rust_file_from_the_backend_is_an_error_not_a_gap() {
        // The plan asks for all four Rust files; `rust::generate` must supply
        // them. This pins the contract the dispatcher relies on.
        let (board, meta, opts) = hello();
        let rust = rust::generate(&board, schema(), &meta, &opts, &EmitPlan::default()).unwrap();
        let paths: Vec<&str> = rust.iter().map(|a| a.path.as_str()).collect();
        let plan = FilePlan::for_project(&opts);
        for file in plan
            .files
            .iter()
            .filter(|f| std::ptr::fn_addr_eq(f.build, firmware as plan::FileBuilder))
        {
            assert!(paths.contains(&file.out_path), "missing {}", file.out_path);
        }
    }
}
