//! Layer 0: pure ingredients shared by every later stage.
//!
//! Nothing here does I/O, uses an external crate, or knows about any layer
//! above `l0`. Every stage reads and writes these types directly.

pub mod board;
pub mod chip;
pub mod consts;
pub mod diag;
pub mod ids;
pub mod options;
pub mod pins;

pub use self::board::{
    Binding, Board, Meta, Node, Param, PinEntry, ReserveDecl, Scalar, SlotEntry, SlotValue,
};
pub use self::chip::ChipDef;
pub use self::consts::{
    BindingStyle, ConsoleKind, FlashSize, Init, InitStage, LOG_RULE_INHERIT, LOG_RULE_UNSET,
    LogLevel, PinLevel, PinPull, RecipeKind, RuntimeKind, ValueKind,
};
pub use self::diag::{
    DiagCode, Diagnostic, Diagnostics, Edit, ExitClass, Fix, Label, LowerError, ParseError,
    PkgError, ProjectError, Severity, Warning, codes,
};
pub use self::ids::{NodeId, Slice, Span, StrId, StringTable};
pub use self::options::Options;
pub use self::pins::{Direction, Pin, PinLine, PinMask, PinMode, PinTarget, PinUse, SlotMask};
