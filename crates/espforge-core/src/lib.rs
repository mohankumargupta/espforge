//! Host compiler for `espforge`.
//!
//! Layers (one way only): `l0` pure ingredients, `l1` formats and baked
//! catalogue, `l2` pure lowering and emission, `l3` session and workspace I/O.
//! Only the `l3` API is re-exported here.
//!
//! Phase 0 scaffold: the layers land phase by phase.

/// Layer 0: pure ingredients.
#[path = "l0/lib.rs"]
pub mod l0;
/// Layer 1: formats and catalogue.
#[path = "l1/lib.rs"]
pub mod l1;
/// Layer 2: pure compiler engine.
pub mod l2;
/// Layer 3: session and workspace I/O.
pub mod l3;

pub use crate::l0::diag::ProjectError;
pub use l3::answers::{self, Console, Overrides, Runtime};
pub use l3::build::{self, BuildOptions, cargo_build};
pub use l3::doctor_engine;
pub use l3::drivers::{self, DriversLock, LockEntry};
pub use l3::json;
pub use l3::new::{self, MaterializeError, Materialized, Plan as NewPlan};
pub use l3::overlays::{OverlayError, OverlayFile, Rendered};
pub use l3::prepare::{self, Checked, Invalid};
pub use l3::project::{self, CheckReport, Summary, Written, WrittenFile};
pub use l3::source::{self, RuntimeSource, Source};
pub use l3::substitutions;
pub use l3::write;
pub use l3::{DiagCode, Diagnostic, Edit, Fix, Label, Severity, examples, to_human};
