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

//! The schema: one loader over the core file and its fragments.
//!
//! `espf.schema.kdl` is the single source of truth for what an ESPF file may
//! contain (sections, elements, attributes, examples) and for the build
//! options it can turn on. The `# services` elements live beside it in
//! `services.schema.kdl`, and the `# devices` elements live beside it in
//! `manifests/*.kdl`; [`load_all`] composes the fragments into one schema. This
//! crate owns the only code in the workspace that walks KDL; everything else
//! reads the typed model it produces.
//!
//! ```kdl
//! section "peripherals" {
//!     summary "The chip's hardware blocks you use"
//!     description "Each one gets an id devices refer to with $id."
//! }
//! element "i2c" section="peripherals" {
//!     summary "I2C bus controller"
//!     attr "sda" kind="pin" required=#true
//!     example "minimal" #"<i2c id="i2c0" sda="6" scl="7" />"#
//!     see_also "devices/ssd1306"
//! }
//! options {
//!     option "alloc" default=#true {
//!         help "esp-alloc comes with no stability guarantees at this time."
//!     }
//! }
//! ```
//!
//! [`load`] reports every problem with the byte span of the offending node or
//! argument; [`schema`] is the embedded copy, parsed once.

use kdl::{KdlEntry, KdlNode};
use std::ops::Range;
use std::sync::LazyLock;

pub mod capability;
pub mod catalogue;
mod check;
pub mod chips;
mod deps;
mod driver;
mod error;
mod kdl_read;
pub mod manifests;
mod options;
mod peripheral;
mod schema;
mod service;
pub mod syntax;
pub mod vocabulary;

pub use capability::{AttributeDef, CapabilityDef, ValueError, ValueKind};
pub use catalogue::{
    BindingContract, BindingStyle, Codegen, CodegenMode, CodegenRuntime, DeviceValue,
    DeviceValueKind, PinDirection, UniqueParam,
};
pub use chips::SLOT_TABLES;
pub use espforge_ir::{Direction, OptValue};
pub use manifests::DRIVER_MANIFESTS;
pub use peripheral::{
    IdLimit, IdRule, ParamKind, PeripheralDecl, PeripheralKind, PeripheralName, PeripheralParam,
    PeripheralPin, PeripheralSlot, PinUsage,
};
pub use vocabulary::{
    Console, CsPolarity, FlashSize, Framing, LogLevel, LoggerConfig, OtaMeta, Parity, RmtDirection,
    RmtLevel, Runtime, SpiConfig, StopBits,
};

pub use syntax::{
    MappedValue, RustExpr, RustPath, RustType, STEP_RECEIVER, ServiceExprTemplate, TypeTemplate,
    generic, generic_path, literal,
};

pub use error::SchemaError;
pub(crate) use error::err;
pub use kdl_read::hex_byte;
pub(crate) use kdl_read::{
    child_flag, child_string, children, entry_range, is_interface_name, is_rust_path, node_range,
    parse_range, parse_requires_runtime, positional_strings, positional_u32, prop, prop_u32, props,
};

pub use deps::Dependency;
pub(crate) use deps::parse_dependency;
pub use driver::{
    AddressNeed, AsyncMode, CtorArg, DeviceArg, DriverRecipe, PartAttr, PartSource, PoolBus,
    RecipePart, RmtBusConfig, RmtBusDirection, RmtBusIdle, Runtimes, Step, USABLE_I2C_ADDRESSES,
};
pub(crate) use options::parse_options;
pub use options::{Compat, Kind, OptionDef, Requires};
pub(crate) use service::parse_service_recipe;
pub use service::{ServiceField, ServiceRecipe};
pub use check::{load, load_all, load_composed};
pub use schema::{AttrDef, AttrKind, Element, Example, RESERVED_NAMES, Recipe, Schema, Section};
pub(crate) use schema::{parse_attr, parse_example};

/// The core schema text, embedded at compile time.
pub const SCHEMA_KDL: &str = include_str!("espf.schema.kdl");

/// The bundled peripheral catalogue, embedded at compile time.
///
/// An `element` block in [`SCHEMA_KDL`] declares a peripheral's vocabulary; a
/// `peripheral` block here adds the lowering facts (accepted ids, chip table,
/// peripheral name, claimed pins). Compose it after the core schema with
/// [`load_all`]; the block is attached to its element once every source is
/// read, so file order does not matter.
pub const PERIPHERALS_SCHEMA_KDL: &str = include_str!("peripherals.kdl");

/// The `# services` elements, embedded at compile time.
///
/// A service element carries a `service_recipe` rather than a Rust file, so its
/// schema is the whole of its specification; keeping it in its own file keeps
/// the core vocabulary readable. Parse it with [`SCHEMA_KDL`], which declares
/// the `services` section it names.
pub const SERVICES_SCHEMA_KDL: &str = include_str!("services.schema.kdl");

/// The one schema instance, parsed on first use.
///
/// A schema that fails to load is a bug in this crate, not in a user's file:
/// the workspace's own tests parse it before it can ever be shipped.
pub fn schema() -> &'static Schema {
    static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
        match load_all(&[SCHEMA_KDL, SERVICES_SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]) {
            Ok(schema) => schema,
            Err(errors) => {
                // Unreachable in a shipped binary: the workspace tests parse
                // this same composed schema, so a broken catalogue cannot
                // reach a user. A debug build says so loudly; a release build
                // keeps going with an empty vocabulary instead of aborting a
                // command that could still report a plain user error.
                debug_assert!(
                    false,
                    "espf.schema.kdl does not load: {:?}",
                    errors
                        .iter()
                        .map(|error| format!("{}: {}", error.span.start, error.message))
                        .collect::<Vec<_>>()
                );
                Schema::default()
            }
        }
    });
    &SCHEMA
}

