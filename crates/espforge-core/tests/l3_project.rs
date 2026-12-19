//! End-to-end L3 checks on a scratch project with a local driver manifest.

use std::path::Path;

use espforge_core::{Overrides, ProjectError, drivers, project, source};

fn manifest() -> &'static str {
    r##"driver "fx_probe" {
    format_version 2
    summary "Fixture probe"
    category "sensor"
    dependency "fixture-crate" { version "0.1.0" }
    bus "i2c" { address default="0x10" allowed="0x08..=0x77" }
    codegen {
        runtime "blocking" {
            type "fixture_crate::Fixture"
            constructor "fixture_crate::Fixture::new({bus_device}, {address})"
        }
    }
    example "minimal" #"<fx_probe id="probe" bus="$i2c0" address="0x10" />"#
}
"##
}

const SPEC: &str = "# espforge\n\
  <project name=\"probe_app\" />\n\
  <chip type=\"esp32c3\" />\n\
  <runtime type=\"blocking\" />\n\
# peripherals\n\
  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
# devices\n\
  <fx_probe id=\"probe\" bus=\"$i2c0\" address=\"0x10\" />\n\
# services\n";

fn scratch_project() -> (tempfile::TempDir, source::Source) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("probe.espf"), SPEC).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/app.rs"),
        "pub fn setup() {}\npub fn forever() {}\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("drivers")).unwrap();
    std::fs::write(dir.path().join("drivers/fx_probe.kdl"), manifest()).unwrap();
    let src = source::from_file(&dir.path().join("probe.espf")).unwrap();
    (dir, src)
}

fn record_local_probe(dir: &Path) -> drivers::DriversLock {
    let manifest_path = dir.join("drivers/fx_probe.kdl");
    let mut lock = drivers::DriversLock::new();
    lock.drivers.insert(
        "fx_probe".into(),
        drivers::LockEntry {
            kind: "local".into(),
            source: manifest_path.display().to_string(),
            manifest_sha256: drivers::sha256_hex(manifest().as_bytes()),
            ..drivers::LockEntry::default()
        },
    );
    drivers::write_lock(dir, &lock).unwrap();
    lock
}

#[test]
fn local_driver_generation_requires_a_lock_and_never_rewrites_it() {
    let (dir, src) = scratch_project();
    let out = dir.path().join("build");

    // Without a lock, `gen` refuses and points at `driver add --local`.
    let err = project::generate(&src, &out).unwrap_err();
    let ProjectError::User(message) = err else {
        panic!("expected a user error, got {err:?}");
    };
    assert!(message.contains("DRIVER_LOCK_MISSING"), "{message}");
    assert!(message.contains("espforge driver add --local"), "{message}");
    assert!(!dir.path().join(".espforge/drivers.lock").exists());

    let lock = record_local_probe(dir.path());
    let written = project::generate(&src, &out).expect("generation succeeds");
    assert_eq!(written.crate_name, "probe_app");
    assert!(
        written
            .drivers
            .iter()
            .any(|line| line.starts_with("fx_probe -> ")),
        "{:?}",
        written.drivers
    );
    let cargo = std::fs::read_to_string(out.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("fixture-crate"), "{cargo}");
    assert!(out.join("src/app.rs").is_file());
    assert_eq!(
        drivers::read_lock(dir.path()).unwrap().expect("a lock"),
        lock,
        "gen must not rewrite the lock"
    );

    project::check(&src, &Overrides::default()).expect("check accepts the project");

    // A changed manifest makes the next generation fail as a user error.
    std::fs::write(
        dir.path().join("drivers/fx_probe.kdl"),
        format!("{}\n// edited\n", manifest()),
    )
    .unwrap();
    let err = project::generate(&src, &out).unwrap_err();
    let ProjectError::User(message) = err else {
        panic!("expected a user error, got {err:?}");
    };
    assert!(message.contains("DRIVER_LOCK_STALE"), "{message}");
    assert_eq!(
        drivers::read_lock(dir.path()).unwrap().expect("a lock"),
        lock,
        "gen must not rewrite the lock even after a stale error"
    );
}

#[test]
fn check_reports_a_broken_driver_manifest_as_a_user_message() {
    let (dir, src) = scratch_project();
    std::fs::write(dir.path().join("drivers/fx_probe.kdl"), "not kdl {{{").unwrap();
    let err = project::check(&src, &Overrides::default()).unwrap_err();
    assert!(matches!(err, ProjectError::User(_)), "{err:?}");
}

#[test]
fn an_embedded_example_generates_and_checks_without_a_project_directory() {
    let src = source::resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let report = project::check(&src, &Overrides::default()).unwrap();
    assert_eq!(report.summary.name, "hello_world");
    let written = project::generate(&src, &dir.path().join("out")).unwrap();
    assert!(written.files.iter().all(|file| !file.sha256.is_empty()));
    assert!(
        written
            .files
            .iter()
            .any(|file| file.path == ".espforge/source.espf.txt")
    );
}
