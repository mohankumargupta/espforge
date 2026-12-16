//! The pure generation pipeline: one board and its inputs become files.
//!
//! [`generate_from_board`] is the in-memory generation: the typed backends
//! ([`codegen::generate`]), the project's overlay files, then `README.txt`. It
//! reads no global state and touches no disk; [`crate::write`] is the only
//! place a file is written.

use anyhow::Result;
use espforge_ir::{Board, Meta, ResolvedOptions};
use espforge_schema::Schema;
use std::path::Path;

use crate::Generated;
use crate::codegen;
use crate::instantiate;
use crate::naming;
use crate::project;
use crate::project::OverlayFile;
use crate::runtime_source::RuntimeSource;

/// Everything one generation reads.
///
/// A struct rather than six positional arguments: a caller that adds an input
/// names it, and an emitter that needs one reads it from here.
pub struct GenerateInput<'a> {
    /// The lowered board.
    pub board: &'a Board,
    /// The schema the board was lowered against: the recipes live here.
    ///
    /// The same schema, not a global: a project's own drivers are in its
    /// session, and emission must read the recipes lowering used.
    pub schema: &'a Schema,
    /// The project's `<project>`/`<chip>`/`<runtime>` settings.
    pub meta: &'a Meta,
    /// The resolved options after the `<option>` answers.
    pub resolved: &'a ResolvedOptions,
    /// The `espforge-runtime` the generated manifest names.
    pub runtime_source: &'a RuntimeSource,
    /// The files the user controls beside the `.espf`.
    pub overlay: &'a [OverlayFile<'a>],
    /// The directory the `.espf` lives in.
    ///
    /// A driver dependency's relative `path` resolves against its manifest's
    /// directory, and the containment check needs that project root. `None`
    /// means an embedded example, which generation treats as `"."`.
    pub source_dir: Option<&'a Path>,
}

/// The project for `input`: every file from the typed backends
/// ([`codegen::generate`]), the project's overlay files, then `README.txt`.
///
/// Pure: no filesystem access.
pub fn generate_from_board(input: GenerateInput<'_>) -> Result<Generated> {
    // Fill every recipe template once, before any emitter reads the board.
    // The schema and lowering already validated them, so a failure here means
    // the board and the schema disagree: an internal bug (`E1301`).
    let plan = instantiate::instantiate(input.board, input.schema)
        .map_err(|problems| project::internal_error(problems.join("; ")))?;
    let mut rendered = project::Rendered {
        artifacts: codegen::generate(
            input.board,
            input.schema,
            input.meta,
            input.resolved,
            &plan,
            input.runtime_source,
            input.source_dir,
        )?,
        assets: Vec::new(),
        warnings: Vec::new(),
    };
    project::layer_overlay(input.board, input.resolved, &mut rendered, input.overlay)?;
    finish(rendered, input.meta)
}

/// Add the README to a rendered project.
fn finish(rendered: project::Rendered, core: &Meta) -> Result<Generated> {
    let mut artifacts = rendered.artifacts;
    let assets = rendered.assets;
    artifacts.push(project::readme(&naming::crate_name(&core.name)));
    Ok(Generated {
        artifacts,
        assets,
        warnings: rendered.warnings,
    })
}
