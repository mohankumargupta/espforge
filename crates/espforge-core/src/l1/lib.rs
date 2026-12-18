//! Layer 1: schemas, catalogues, diagnostics rendering and ESPF syntax.

pub mod catalogue;
pub mod chips;
pub mod chips_model;
pub mod deps;
pub mod diag_render;
pub mod driver_parse;
pub mod error;
pub mod espf;
pub mod examples;
pub mod examples_scan;
pub mod kdl_read;
pub mod schema;
pub mod template;

pub use self::error::SchemaError;
pub use self::schema::{
    AttrDef, AttrKind, Element, OptValue, OptionDef, Schema, load, load_all, load_composed,
};
