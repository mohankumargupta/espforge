use super::*;
use crate::*;

fn load(text: &str) -> Result<Schema, Vec<SchemaError>> {
    // The catalogue first: a driver's `bus "<kind>"` resolves against
    // the peripherals a real composition has already read.
    load_all(&[
        SCHEMA_KDL,
        SERVICES_SCHEMA_KDL,
        PERIPHERALS_SCHEMA_KDL,
        text,
    ])
}

const DRIVER: &str = r##"
driver "demo" {
    format_version 2
    summary "Demo"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "i2c" { address default="0x10" allowed="0x08..=0x77" }
    codegen {
        feature "demo"
        runtime "blocking" {
            type "demo::Demo"
            constructor "demo::Demo::new({bus_device}, {address})"
            endpoint "demo::Endpoint"
        }
    }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<demo id="d" bus="$i2c0" />"#
}
"##;


mod blocks;
mod bus;
mod codegen;
mod compile;
mod parse;
mod properties;
mod template;
