//! Embeds every bundled driver manifest as raw KDL text.
//!
//! This crate is data only: it does not parse or validate the manifests.
//! `espforge-core/build.rs` owns that step.

use std::fmt::Write as _;

fn main() {
    let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=manifests");

    let dir = manifest_dir.join("manifests");
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("kdl"))
        .collect();
    entries.sort_by_key(|path| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    });

    let mut out = String::from("pub const MANIFESTS: &[(&str, &str)] = &[\n");
    for path in entries {
        let tag = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("manifest");
        let _ = writeln!(
            out,
            "    ({tag:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/manifests/{tag}.kdl\"))),"
        );
    }
    out.push_str("];\n");
    std::fs::write(out_dir.join("manifests.rs"), out).unwrap();
}
