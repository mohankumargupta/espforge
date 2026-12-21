//! The lowering suite, split by section so one file can be read at a time.
//!
//! Each module lowers a full `.espf` source through the public [`lower`]
//! entry point; the fixtures they rewrite live in [`support`]. The section a
//! case belongs to is the section of the spec it is mostly about, not the
//! module it exercises: `check_i2c_addresses` is a device rule, so those cases
//! read under `devices`.

mod devices;
mod invariants;
mod peripherals;
mod services;
mod support;
