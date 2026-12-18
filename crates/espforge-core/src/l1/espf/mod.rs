//! The ESPF syntax: a small, line-oriented tag language with four sections.

pub mod parse;
pub mod subst;

pub use self::parse::{
    Ast, AttrOp, JunkKind, JunkSpan, ParsedNode, REQUIRED_SECTIONS, TagAttribute, attr_span,
    attr_val_span, junk_diagnostics, key_span, line_number_for_offset, node_span, parse_espf,
};
pub use self::subst::{FILE_NAME, Table, resolve};
