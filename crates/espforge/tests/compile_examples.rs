//! Generated-project compile gate.
//!
//! Every example's `example.toml` chips/runtimes are cells of the live
//! generation harness. The default test in `examples.rs` generates every cell
//! and checks its file set and JSON; the ignored tests here write and compile
//! every generated project for its chip target, and compile a project with an
//! external peripheral package.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use espforge_core::Runtime;
use espforge_core::answers::Overrides;
use espforge_core::project::generate_with;
use espforge_core::source::resolve_source;

struct Cell {
    example: String,
    chip: String,
    runtime: Runtime,
    slug: String,
}

impl Cell {
    fn example_path(&self) -> String {
        self.example.clone()
    }
}

fn runtime_from(name: &str) -> Runtime {
    match name {
        "blocking" => Runtime::Blocking,
        "embassy" => Runtime::Embassy,
        other => panic!("example.toml names unknown runtime `{other}`"),
    }
}

fn declared_cells() -> Vec<Cell> {
    let mut cells = Vec::new();
    for category in espforge_core::examples::categories() {
        for example in category.examples {
            for chip in example.chips {
                for runtime in example.runtimes {
                    cells.push(Cell {
                        example: format!("{}/{}", category.name, example.name),
                        chip: (*chip).to_string(),
                        runtime: runtime_from(runtime),
                        slug: format!("{}.{}.{}.{}", category.name, example.name, chip, runtime),
                    });
                }
            }
        }
    }
    cells
}

fn generate_cell(cell: &Cell, out: &Path, runtime_path: Option<PathBuf>) {
    let example_path = cell.example_path();
    let source = resolve_source(None, Some(&example_path), Path::new("."))
        .unwrap_or_else(|e| panic!("resolving example {example_path}: {e}"));
    let overrides = Overrides {
        chip: Some(cell.chip.clone()),
        runtime: Some(cell.runtime),
        ..Default::default()
    };
    generate_with(&source, out, &overrides, runtime_path)
        .unwrap_or_else(|e| panic!("generating {}: {e:?}", cell.slug));
}

/// The targets `rustup` has installed, so the gate can say what it could not
/// compile instead of failing on a missing toolchain.
fn installed_targets() -> BTreeSet<String> {
    let output = std::process::Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .expect("the compile gate needs `rustup` on PATH");
    assert!(
        output.status.success(),
        "`rustup target list --installed` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn build_target(project: &Path) -> String {
    let config = std::fs::read_to_string(project.join(".cargo/config.toml"))
        .expect("a generated project has .cargo/config.toml");
    config
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("target = "))
        .map(|value| value.trim_matches('"').to_string())
        .expect("the generated .cargo/config.toml names a build target")
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the espforge crate lives under crates")
        .parent()
        .expect("the crates directory is under the workspace root")
        .to_path_buf()
}

#[test]
#[ignore = "compiles every generated project; run with `-- --ignored`"]
fn every_generated_project_compiles() {
    let workspace = workspace_root();
    let runtime = workspace.join("crates/espforge-runtime");
    let target_dir = workspace.join("target/compile-check");
    let installed = installed_targets();

    let mut compiled = Vec::new();
    let mut skipped = Vec::new();
    for cell in &declared_cells() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("project");
        generate_cell(cell, &out, Some(runtime.clone()));

        let target = build_target(&out);
        if !installed.contains(&target) {
            skipped.push(format!("{} ({target})", cell.slug));
            continue;
        }
        let output = std::process::Command::new(env!("CARGO"))
            .args(["build", "--quiet"])
            .current_dir(&out)
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .unwrap_or_else(|e| panic!("running cargo build for {}: {e}", cell.slug));
        assert!(
            output.status.success(),
            "{} does not compile for {target}:\n{}",
            cell.slug,
            String::from_utf8_lossy(&output.stderr)
        );
        compiled.push(cell.slug.clone());
    }
    assert!(
        !compiled.is_empty(),
        "no generated project was compiled; skipped: {skipped:?}"
    );
    eprintln!(
        "compiled {} generated projects; skipped {} for a missing target: {}",
        compiled.len(),
        skipped.len(),
        skipped.join(", ")
    );
}

const FX_LINK_MANIFEST: &str = r##"peripheral "fx_link" {
    format_version 2
    summary "Fixture link bus controller"
    description "A user-supplied I2C-shaped bus that proves external peripheral packages compose, lower and emit without core changes."
    requires_runtime ">=0.9.5, <0.10"
    provides "fx_link"
    kind "singleton"
    exclusive #true
    ids "fx" fixed="fx0"
    peripheral fixed="I2C0"

    attr "id" kind="ident" required=#true
    attr "sda" kind="pin" required=#true
    attr "scl" kind="pin" required=#true
    attr "frequency" kind="freq" default="400kHz"

    example "minimal" #"<fx_link id="fx0" sda="6" scl="7" />"#

    dependency "espforge-fixture-fx-link" {
        path "../fx-link-crate"
    }

    pin "sda" attr="sda" usage="bidirectional"
    pin "scl" attr="scl" usage="bidirectional"
    param "frequency" attr="frequency" kind="khz"
    diagnostics invalid_id="E0504" invalid_pin="E0505" invalid_frequency="E0506" noun="fixture link"

    binding {
        style "address"
        unique_param "address" code="E0708" noun="fixture address"
    }

    codegen {
        runtime "blocking" {
            constructor #"let {handle}: fx_link_crate::I2cBus = fx_link_crate::I2cBus::build_in(&{storage}, {peripheral}, {pin:sda}, {pin:scl}, fx_link_crate::I2cConfig {{ frequency: fx_link_crate::Frequency::from_khz({param:frequency}) }}).expect("fixture link configuration failed");"#
            storage #"static {storage}: fx_link_crate::I2cBusStorage = fx_link_crate::I2cBusStorage::new();"#
            endpoint #"espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice::new({handle}.cs_cell())"#
            raw_type "fx_link_crate::I2cBus"
            raw "{handle}"
        }
    }
}
"##;

const FX_LINK_SENSOR_MANIFEST: &str = r##"driver "fx_link_sensor" {
    format_version 2
    summary "Fixture sensor on the external fx_link bus"
    description "Binds to the external peripheral package by its bus tag."
    category "sensor"

    dependency "espforge-fixture-fx-link" {
        path "../fx-link-crate"
    }

    bus "fx_link" {
        address fixed="0x20"
    }

    codegen {
        runtime "blocking" {
            type "fx_link_crate::FxLinkSensor"
            constructor "fx_link_crate::FxLinkSensor::new({bus_device}, {address})"
        }
    }

    example "minimal" #"<fx_link_sensor id="sensor" bus="$fx0" address="0x20" />"#
}
"##;

const FX_LINK_CRATE_LIB: &str = r##"#![no_std]
use core::cell::RefCell;
use critical_section::Mutex;

#[derive(Clone, Copy)]
pub struct Frequency;
impl Frequency {
    pub fn from_khz(_khz: u32) -> Self {
        Self
    }
}

pub struct I2cConfig {
    pub frequency: Frequency,
}

pub struct DummyI2c;
impl embedded_hal::i2c::ErrorType for DummyI2c {
    type Error = core::convert::Infallible;
}
impl embedded_hal::i2c::I2c for DummyI2c {
    fn transaction(
        &mut self,
        _address: u8,
        _operations: &mut [embedded_hal::i2c::Operation<'_>],
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

pub type BusCell = Mutex<RefCell<DummyI2c>>;

pub struct I2cBusStorage {
    cell: static_cell::StaticCell<BusCell>,
}
impl I2cBusStorage {
    pub const fn new() -> Self {
        Self {
            cell: static_cell::StaticCell::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct I2cBus {
    inner: &'static BusCell,
}
impl I2cBus {
    pub fn build_in<P, S, D>(
        storage: &'static I2cBusStorage,
        _peripheral: P,
        _sda: S,
        _scl: D,
        _config: I2cConfig,
    ) -> Result<Self, &'static str> {
        let inner = storage.cell.init(Mutex::new(RefCell::new(DummyI2c)));
        Ok(Self { inner })
    }

    pub fn cs_cell(&self) -> &'static BusCell {
        self.inner
    }
}

pub struct FxLinkSensor {
    _bus: espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice<'static, DummyI2c>,
    _address: u8,
}
impl FxLinkSensor {
    pub fn new(
        bus: espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice<'static, DummyI2c>,
        address: u8,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            _bus: bus,
            _address: address,
        })
    }
}
"##;

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

/// A project using an external `peripheral "<tag>"` package plus a companion
/// driver crate compiles on the target.
#[test]
#[ignore = "spawns cargo; needs the example's target installed"]
fn external_peripheral_package_compiles() {
    let root = workspace_root();
    let runtime = root.join("crates/espforge-runtime");
    let scratch = tempfile::tempdir().expect("create scratch dir");
    let project = scratch.path();

    write_file(&project.join("drivers/fx_link.kdl"), FX_LINK_MANIFEST);
    write_file(
        &project.join("drivers/fx_link_sensor.kdl"),
        FX_LINK_SENSOR_MANIFEST,
    );
    write_file(
        &project.join("fx-link-crate/Cargo.toml"),
        &format!(
            "[package]\nname = \"espforge-fixture-fx-link\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"fx_link_crate\"\n\n[dependencies]\ncritical-section = \"1.2\"\nembedded-hal = \"1.0\"\nstatic_cell = \"2.1\"\nespforge-runtime = {{ path = \"{}\" }}\n",
            runtime.display()
        ),
    );
    write_file(&project.join("fx-link-crate/src/lib.rs"), FX_LINK_CRATE_LIB);
    write_file(
        &project.join("src/app.rs"),
        "use crate::Context;\n\npub fn setup(_ctx: &mut Context) {}\n\npub fn forever(_ctx: &mut Context) {}\n",
    );
    let spec = project.join("project.espf");
    write_file(
        &spec,
        "# espforge\n  <project name=\"local_peripheral\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <fx_link id=\"fx0\" sda=\"6\" scl=\"7\" />\n# devices\n  <fx_link_sensor id=\"sensor\" bus=\"$fx0\" address=\"0x20\" />\n# services\n",
    );

    let mut lock = espforge_core::drivers::DriversLock::new();
    for (tag, text) in [
        ("fx_link", FX_LINK_MANIFEST),
        ("fx_link_sensor", FX_LINK_SENSOR_MANIFEST),
    ] {
        let path = project.join(format!("drivers/{tag}.kdl"));
        lock.drivers.insert(
            tag.into(),
            espforge_core::drivers::LockEntry {
                kind: "local".into(),
                source: path.display().to_string(),
                manifest_sha256: espforge_core::drivers::sha256_hex(text.as_bytes()),
                ..espforge_core::drivers::LockEntry::default()
            },
        );
    }
    espforge_core::drivers::write_lock(project, &lock).expect("write the driver lock");

    let out = project.join("out");
    let source = resolve_source(Some(&spec), None, Path::new(".")).expect("project source");
    generate_with(
        &source,
        &out,
        &Overrides::default(),
        Some(runtime.to_path_buf()),
    )
    .unwrap_or_else(|e| panic!("generate external peripheral: {e:?}"));

    let target = build_target(&out);
    let installed = installed_targets();
    if !installed.contains(&target) {
        eprintln!("skipped external peripheral: `{target}` is not installed");
        return;
    }
    let target_dir = root.join("target/compile-check");
    let output = std::process::Command::new(env!("CARGO"))
        .args(["check", "--quiet"])
        .current_dir(&out)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("run cargo check");
    assert!(
        output.status.success(),
        "generated external peripheral does not compile:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
