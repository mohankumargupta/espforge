//! Baked catalogue accessors: the bundled schema, chip facts and examples
//! generated at build time into `OUT_DIR/bundled.rs`.

use std::sync::LazyLock;

use crate::l0::chip::ChipDef;
use crate::l0::diag::DiagCode;
use crate::l0::ids::StrId;

#[allow(unused_imports)]
use super::deps::Dependency;
#[allow(unused_imports)]
use super::driver_parse::{
    AddressNeed, AsyncMode, CtorArg, DeviceArg, DriverRecipe, PoolBus, RecipePart, RmtBusConfig,
    RmtBusDirection, RmtBusIdle, Runtimes, Step,
};
#[allow(unused_imports)]
use super::schema::{
    AttrDef, AttrKind, BindingContract, BindingStyle, Codegen, CodegenMode, CodegenRuntime, Compat,
    CsPolarity, DeviceValue, DeviceValueKind, Direction, Element, EndpointTemplate, Example,
    IdLimit, IdRule, Kind, OptValue, OptionDef, ParamKind, PartAttr, PartSource, PeripheralDecl,
    PeripheralKind, PeripheralName, PeripheralParam, PeripheralPin, PeripheralSlot, PinDirection,
    PinUsage, Recipe, Requires, Schema, Section, ServiceField, ServiceRecipe, TlsPolicy,
    UniqueParam,
};

include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// The bundled schema, parsed at build time.
pub fn schema() -> &'static Schema {
    &BUNDLED_SCHEMA
}

/// Every bundled driver manifest tag, sorted by file stem.
pub fn driver_tags() -> &'static [&'static str] {
    BUNDLED_DRIVER_TAGS
}

/// The bundled chip string table blob and offsets.
pub fn chip_string_blob() -> &'static [u8] {
    CHIP_STR_BLOB
}

pub fn chip_string_offsets() -> &'static [u32] {
    CHIP_STR_OFFSETS
}
