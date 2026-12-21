//! Host compiler for `espforge`.
//!
//! Flat module layout: pure ingredients, formats and catalogue, the pure
//! compiler engine under `compiler`, and session/workspace I/O under
//! `workspace`.

pub mod catalogue;
pub mod chip;
pub mod chips;
pub mod chips_model;
pub mod compiler;
pub mod consts;
pub mod deps;
pub mod diag;
pub mod diag_render;
pub mod driver_parse;
pub mod error;
pub mod examples;
pub mod examples_scan;
pub mod ids;
pub mod kdl_read;
pub mod options;
pub mod parse;
pub mod pins;
pub mod schema;
pub mod template;
pub mod workspace;

pub use crate::diag::ProjectError;
pub use workspace::answers::{self, Console, Overrides, Runtime};
pub use workspace::build::{self, BuildOptions, cargo_build};
pub use workspace::doctor_engine;
pub use workspace::drivers::{self, DriversLock, LockEntry};
pub use workspace::json;
pub use workspace::new::{self, MaterializeError, Materialized, Plan as NewPlan};
pub use workspace::overlays::{OverlayError, OverlayFile, Rendered};
pub use workspace::prepare::{self, Checked, Invalid};
pub use workspace::project::{self, CheckReport, Summary, Written, WrittenFile};
pub use workspace::source::{self, RuntimeSource, Source};
pub use workspace::substitutions;
pub use workspace::write;
pub use workspace::{DiagCode, Diagnostic, Edit, Fix, Label, Severity, to_human};
