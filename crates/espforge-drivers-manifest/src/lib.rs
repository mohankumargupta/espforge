//! Bundled driver manifests, embedded as raw KDL text.
//!
//! The crate is data only and has no dependencies. Each entry is
//! `(tag, manifest_text)` in sorted file-stem order. `espforge-core/build.rs`
//! parses and validates the text when it bakes the compiler catalogue; this
//! crate never parses it itself.

include!(concat!(env!("OUT_DIR"), "/manifests.rs"));
