//! Layer 2: pure compiler engine.
//!
//! Lowering turns parsed ESPF sections and the schema into a sealed flat
//! `Board`. Nothing here touches the disk, the network, the process or the
//! environment, and no external parser or codegen crate is used.

pub mod board;
pub mod context;
pub mod core;
pub mod devices;
pub mod dispatch;
pub mod dynamic_attrs;
pub mod emit;
pub mod keywords;
pub mod options;
pub mod peripherals;
pub mod pool;
pub mod records;
pub mod resource;
pub mod services;
pub mod session;
pub mod wording;

#[cfg(test)]
mod tests;

pub use self::context::Lowered;
pub use self::core::{
    CoreSettings, LoggerConfig, OtaMeta, Priority, ProjectConfig, core_from_section,
};
pub use self::dispatch::lower;
pub use self::options::{
    Answer, Answers, DerivedInputs, OptionValueState, Origin, Resolved, Why, answers_from_node,
    apply_flag, derived_inputs, resolve, resolve_config, resolve_with,
};
pub use self::session::Session;
pub use crate::l0::diag::{Diagnostic, codes};
