//! `check`/`gen`/`build` are offline: a project with a local driver manifest
//! must generate even when every network path is pointed at a dead address.
//!
//! The driver lock lives beside the `.espf`, not in the disposable output:
//! deleting `build/` must not bypass lock verification.

use std::path::Path;
use std::process::Command;

const ACCEL_MANIFEST: &str = r##"driver "fx_accel" {
    format_version 2
    summary "Fixture accelerometer from a project driver package"
    description "A two-byte identity sensor used to prove the package path end to end."
    category "sensor"

    dependency "espforge-driver-fx-accel" {
        path "../fx-accel-driver"
    }
    dependency "embedded-graphics" {
        version "0.8.1"
    }

    bus "i2c" {
        address fixed="0x10"
    }

    codegen {
        runtime "blocking" {
            type "espforge_driver_fx_accel::FxAccel"
            constructor "espforge_driver_fx_accel::FxAccel::new({bus_device}, {address})"
        }
    }

    attr "init" kind="choice" default="boot" {
        choices "boot" "deferred"
        help "boot builds the sensor before setup; deferred builds it when the app calls init()."
    }

    example "minimal" #"<fx_accel id="accel" bus="$i2c0" address="0x10" />"#
    see_also "peripherals/i2c"
}
"##;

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

fn write_minimal_app(root: &Path) {
    write_file(
        &root.join("src/app.rs"),
        "use crate::Context;\n\npub fn setup(_ctx: &mut Context) {}\n\npub fn forever(_ctx: &mut Context) {}\n",
    );
}

/// Stage a project with one local driver manifest and its dummy crate.
fn stage_local_driver(root: &Path) {
    write_file(&root.join("drivers/accel.kdl"), ACCEL_MANIFEST);
    write_file(
        &root.join("fx-accel-driver/Cargo.toml"),
        "[package]\nname = \"espforge-driver-fx-accel\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write_file(
        &root.join("fx-accel-driver/src/lib.rs"),
        "#![no_std]\npub struct FxAccel;\nimpl FxAccel {\n    pub fn new<B>(_bus: B, _address: u8) -> Self {\n        Self\n    }\n}\n",
    );
    write_file(
        &root.join("project.espf"),
        "# espforge\n  <project name=\"local_driver\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n# devices\n  <fx_accel id=\"accel\" bus=\"$i2c0\" address=\"0x10\" />\n# services\n",
    );
    write_minimal_app(root);
}

/// Stage a project with an external peripheral package and its companion driver.
fn stage_external_peripheral(root: &Path) {
    write_file(&root.join("drivers/fx_link.kdl"), FX_LINK_MANIFEST);
    write_file(
        &root.join("drivers/fx_link_sensor.kdl"),
        FX_LINK_SENSOR_MANIFEST,
    );
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the test lives under crates")
        .parent()
        .expect("the test crate is under the workspace root")
        .join("crates/espforge-runtime");
    write_file(
        &root.join("fx-link-crate/Cargo.toml"),
        &format!(
            "[package]\nname = \"espforge-fixture-fx-link\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nname = \"fx_link_crate\"\n\n[dependencies]\ncritical-section = \"1.2\"\nembedded-hal = \"1.0\"\nstatic_cell = \"2.1\"\nespforge-runtime = {{ path = \"{}\" }}\n",
            runtime.display()
        ),
    );
    write_file(&root.join("fx-link-crate/src/lib.rs"), FX_LINK_CRATE_LIB);
    write_file(
        &root.join("project.espf"),
        "# espforge\n  <project name=\"local_peripheral\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <fx_link id=\"fx0\" sda=\"6\" scl=\"7\" />\n# devices\n  <fx_link_sensor id=\"sensor\" bus=\"$fx0\" address=\"0x20\" />\n# services\n",
    );
    write_minimal_app(root);
}

/// Write a local lock for every manifest beside `root/project.espf`, as
/// `espforge driver add --local` does.
fn record_local_locks(root: &Path, manifests: &[(&str, &str, &str)]) {
    let mut lock = espforge_core::drivers::DriversLock::new();
    for (tag, file, text) in manifests {
        let path = root.join("drivers").join(file);
        lock.drivers.insert(
            (*tag).into(),
            espforge_core::drivers::LockEntry {
                kind: "local".into(),
                source: path.display().to_string(),
                manifest_sha256: espforge_core::drivers::sha256_hex(text.as_bytes()),
                ..espforge_core::drivers::LockEntry::default()
            },
        );
    }
    espforge_core::drivers::write_lock(root, &lock).expect("write the local driver lock");
}

/// Generate `root/project.espf` into `out` with every network path dead.
fn generate_offline(root: &Path, out: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_espforge"))
        .args([
            "gen",
            root.join("project.espf").to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ])
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .env("NO_PROXY", "")
        .output()
        .expect("the espforge binary runs");
    assert!(
        output.status.success(),
        "gen failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn generation_does_not_touch_the_network() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    stage_local_driver(root);
    record_local_locks(root, &[("fx_accel", "accel.kdl", ACCEL_MANIFEST)]);

    let out = root.join("out");
    generate_offline(root, &out);
    let generated = std::fs::read_to_string(out.join("src/generated.rs")).unwrap();
    assert!(generated.contains("FxAccel"), "{generated}");

    // The lock is beside the spec, next to the project's `drivers/`, and `gen`
    // verifies it without rewriting it.
    let lock_path = root.join(".espforge/drivers.lock");
    let lock = std::fs::read_to_string(&lock_path).unwrap();
    assert!(lock.contains("\"version\": 2"), "{lock}");
    assert!(!out.join(".espforge/drivers.lock").exists());

    // `build/` is disposable: deleting and regenerating it verifies the same
    // root lock rather than quietly bypassing it.
    std::fs::remove_dir_all(&out).unwrap();
    generate_offline(root, &out);
    assert_eq!(
        std::fs::read_to_string(&lock_path).unwrap(),
        lock,
        "the root lock is verified and left unchanged"
    );
}

#[test]
fn external_peripheral_package_generates_offline() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    stage_external_peripheral(root);
    record_local_locks(
        root,
        &[
            ("fx_link", "fx_link.kdl", FX_LINK_MANIFEST),
            (
                "fx_link_sensor",
                "fx_link_sensor.kdl",
                FX_LINK_SENSOR_MANIFEST,
            ),
        ],
    );

    let out = root.join("out");
    generate_offline(root, &out);
    let generated = std::fs::read_to_string(out.join("src/generated.rs")).unwrap();
    assert!(generated.contains("FxLinkSensor"), "{generated}");
    let cargo = std::fs::read_to_string(out.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("espforge-fixture-fx-link"), "{cargo}");

    // Both the custom peripheral and its driver are recorded in the lock.
    let lock = std::fs::read_to_string(root.join(".espforge/drivers.lock")).unwrap();
    assert!(lock.contains("\"fx_link\""), "{lock}");
    assert!(lock.contains("\"fx_link_sensor\""), "{lock}");

    std::fs::remove_dir_all(&out).unwrap();
    generate_offline(root, &out);
    assert_eq!(
        std::fs::read_to_string(root.join(".espforge/drivers.lock")).unwrap(),
        lock,
        "the lock is verified and left unchanged"
    );
}
