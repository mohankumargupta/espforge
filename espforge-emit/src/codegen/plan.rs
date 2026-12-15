//! The emitted-file plan, in Rust.
//!
//! One list of output paths and the named function that produces each, with
//! conditions as Rust predicates over [`ResolvedOptions`]. This replaced
//! `metadata.toml` + the template planner, and is the only place the emitted
//! file list exists ([`super::generate`] walks it; a unit test pins that the
//! output matches).
//!
//! The optional files the old `metadata.toml` listed (`ci`, editor configs,
//! `Embed.toml`, `hello_test.rs`) never existed in the template tree, so they
//! were never emitted. They are not here either; inventing them would change
//! the output.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use espforge_ir::{Board, Meta, ResolvedOptions};

use super::chip::Chip;
use super::{cargo_config, diagram, esp_config, firmware, manifest, partitions, toolchain, wokwi};
use crate::instantiate::EmitPlan;
use crate::runtime_source::RuntimeSource;

/// Everything a file builder reads: the lowered board and the inputs of one
/// generation, by reference.
pub struct BuildContext<'a> {
    pub board: &'a Board,
    pub meta: &'a Meta,
    pub opts: &'a ResolvedOptions,
    pub plan: &'a EmitPlan,
    pub runtime: &'a RuntimeSource,
    pub chip: &'a Chip,
    /// The four Rust files, produced once by the Rust backend.
    pub rust: &'a BTreeMap<String, String>,
    pub source_dir: Option<&'a Path>,
}

/// How one planned file is produced: a named function, not a trait object.
pub type FileBuilder = fn(&BuildContext<'_>, &'static str) -> Result<String>;

/// One file the project emits: its path and the function that builds it.
#[derive(Debug, Clone, Copy)]
pub struct PlannedFile {
    /// Path relative to the generated project root.
    pub out_path: &'static str,
    pub build: FileBuilder,
}

/// Every file this project emits, sorted by output path.
#[derive(Debug, Clone)]
pub struct FilePlan {
    pub files: Vec<PlannedFile>,
}

impl FilePlan {
    /// Plan for `opts`. The only live condition is `wokwi`.
    pub fn for_project(opts: &ResolvedOptions) -> Self {
        let mut files = vec![
            PlannedFile {
                out_path: ".cargo/config.toml",
                build: cargo_config,
            },
            PlannedFile {
                out_path: ".cargo/esp-config.toml",
                build: esp_config,
            },
            PlannedFile {
                out_path: "Cargo.toml",
                build: manifest,
            },
            PlannedFile {
                out_path: "build.rs",
                build: firmware,
            },
            PlannedFile {
                out_path: "rust-toolchain.toml",
                build: toolchain,
            },
            PlannedFile {
                out_path: "src/bin/main.rs",
                build: firmware,
            },
            PlannedFile {
                out_path: "src/generated.rs",
                build: firmware,
            },
            PlannedFile {
                out_path: "src/lib.rs",
                build: firmware,
            },
        ];
        if opts.is_on("wokwi") {
            files.push(PlannedFile {
                out_path: "diagram.json",
                build: diagram,
            });
            files.push(PlannedFile {
                out_path: "wokwi.toml",
                build: wokwi,
            });
        }
        // `<ota />` owns the layout the updater writes into. A project with
        // its own `partitions.csv` replaces this file in the overlay layer.
        if opts.is_on("ota") {
            files.push(PlannedFile {
                out_path: "partitions.csv",
                build: partitions,
            });
        }
        files.sort_by_key(|file| file.out_path);
        Self { files }
    }

    pub fn paths(&self) -> impl Iterator<Item = &'static str> {
        self.files.iter().map(|file| file.out_path)
    }

    pub fn get(&self, out_path: &str) -> Option<&PlannedFile> {
        self.files.iter().find(|file| file.out_path == out_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::test_support::case;
    use espforge_ir::model::Runtime;

    fn options(defaults: bool, flags: &[(&str, &str)]) -> ResolvedOptions {
        case("esp32c3", Runtime::Blocking, defaults, flags, &[]).opts
    }

    #[test]
    fn the_plan_has_every_live_output_and_a_source_for_each() {
        let opts = options(true, &[("wokwi", "true")]);
        let plan = FilePlan::for_project(&opts);
        let paths: Vec<_> = plan.paths().collect();
        for path in [
            ".cargo/config.toml",
            ".cargo/esp-config.toml",
            "Cargo.toml",
            "build.rs",
            "diagram.json",
            "rust-toolchain.toml",
            "src/bin/main.rs",
            "src/generated.rs",
            "src/lib.rs",
            "wokwi.toml",
        ] {
            assert!(paths.contains(&path), "missing {path}: {paths:?}");
            assert!(plan.get(path).is_some(), "no source for {path}");
        }
        assert_eq!(paths.len(), 10);
        assert!(
            std::ptr::fn_addr_eq(
                plan.get("Cargo.toml").unwrap().build,
                manifest as FileBuilder
            ),
            "Cargo.toml comes from the typed backend"
        );
    }

    /// `<ota />` adds the partition table, and only then.
    #[test]
    fn ota_adds_the_partition_table() {
        let off = FilePlan::for_project(&options(true, &[]));
        assert!(off.get("partitions.csv").is_none(), "no <ota />, no table");

        let mut meta = crate::codegen::test_support::meta("esp32c3");
        meta.ota = Some(espforge_ir::model::OtaMeta {
            flash_size: espforge_ir::model::FlashSize::Mb4,
            rollback: true,
        });
        let opts = espforge_elements::resolve(
            &meta,
            &espforge_ir::options::Answers::empty(0..0),
            &espforge_ir::options::DerivedInputs::default(),
        )
        .unwrap();
        let on = FilePlan::for_project(&opts);
        let build = on.get("partitions.csv").map(|file| file.build);
        assert!(
            build.is_some_and(|build| std::ptr::fn_addr_eq(build, partitions as FileBuilder)),
            "`<ota />` adds the partition table builder"
        );
    }

    #[test]
    fn wokwi_off_drops_the_two_wokwi_files() {
        let plan = FilePlan::for_project(&options(true, &[("wokwi", "false")]));
        assert!(plan.get("diagram.json").is_none());
        assert!(plan.get("wokwi.toml").is_none());
        assert!(plan.get("src/lib.rs").is_some());
    }

    #[test]
    fn the_plan_is_sorted_by_output_path() {
        let plan = FilePlan::for_project(&options(true, &[]));
        let mut sorted: Vec<_> = plan.paths().collect();
        sorted.sort_unstable();
        assert_eq!(plan.paths().collect::<Vec<_>>(), sorted);
    }
}
