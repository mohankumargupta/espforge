use espforge_diagnostics::codes;

use super::*;
use crate::*;

fn load_with(catalogue: &str) -> Result<Schema, Vec<SchemaError>> {
    load_all(&[SCHEMA_KDL, catalogue])
}

fn declared<'a>(schema: &'a Schema, tag: &str) -> &'a PeripheralDecl {
    schema
        .element(tag)
        .unwrap_or_else(|| panic!("`<{tag}>` is a schema element"))
        .peripheral
        .as_ref()
        .unwrap_or_else(|| panic!("`<{tag}>` has a catalogue block"))
}

mod attach;
mod codegen;
mod parse;
mod properties;
