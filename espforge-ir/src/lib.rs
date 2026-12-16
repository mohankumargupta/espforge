#![cfg_attr(
    not(test),
    deny(
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]
#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_macros))]

//! The sealed intermediate representation: pure data between lowering and
//! emission.
//!
//! This crate has no dependencies. It contains no KDL, no diagnostics, no
//! source spans and no lowering rules.

pub mod model;
pub mod options;

pub use model::{
    Binding, Board, Direction, Init, InitStage, Meta, Node, NodeId, Pin, PinLine, PinMode,
    PinTarget, ReserveDecl, SlotAlloc, Value,
};
pub use options::{OptValue, ResolvedOptions};
