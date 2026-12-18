//! Layer 3: session and workspace I/O.
//!
//! Reads project directories, resolves substitutions and driver manifests,
//! layers overlays, writes generated projects and runs host commands. Only
//! this layer touches the filesystem, environment, network-free process
//! execution and the package cache.

pub mod answers;
pub mod build;
pub mod doctor_engine;
pub mod drivers;
pub mod examples;
pub mod json;
pub mod new;
pub mod overlays;
pub mod prepare;
pub mod project;
pub mod source;
pub mod substitutions;
pub mod write;

pub use crate::l0::diag::{DiagCode, Diagnostic, Edit, Fix, Label, Severity};
pub use crate::l1::diag_render::to_human;
