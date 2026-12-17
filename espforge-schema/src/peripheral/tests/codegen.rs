use super::*;

#[test]
fn the_bundled_catalogue_attaches_emission_templates() {
    let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
    let i2c = schema
        .element("i2c")
        .and_then(|element| element.peripheral.as_ref())
        .and_then(|decl| decl.codegen.as_ref())
        .expect("`<i2c>` declares codegen");
    assert_eq!(i2c.runtimes.len(), 2, "one block per driver mode");
    assert!(i2c.device.is_empty(), "an I2C device names no bus value");
    let blocking = i2c
        .runtimes
        .iter()
        .find(|runtime| runtime.mode == CodegenMode::Blocking)
        .expect("a blocking block");
    assert_eq!(blocking.constructors.len(), 1);
    assert!(blocking.storage.is_some(), "the bus borrows a static");

    let spi = schema
        .element("spi")
        .and_then(|element| element.peripheral.as_ref())
        .and_then(|decl| decl.codegen.as_ref())
        .expect("`<spi>` declares codegen");
    let blocking = spi
        .runtimes
        .iter()
        .find(|runtime| runtime.mode == CodegenMode::Blocking)
        .expect("a blocking block");
    assert_eq!(
        blocking.constructors.len(),
        2,
        "full duplex first, then write-only"
    );
    assert!(
        blocking.constructors[0].contains("{pin:miso}"),
        "the first spelling is the one that needs MISO"
    );
    let names: Vec<&str> = spi.device.iter().map(|value| value.name.as_str()).collect();
    assert_eq!(
        names,
        ["cs", "spi_khz", "spi_mode", "cs_idle", "cs_polarity"]
    );
    assert_eq!(spi.device[1].from.as_deref(), Some("frequency"));
}

#[test]
fn a_hole_naming_an_undeclared_pin_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace("{pin:sda}", "{pin:data}");
    let errors = load_with(&catalogue).expect_err("`data` is not a declared pin");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("not a codegen hole")),
        "{errors:?}"
    );
}

#[test]
fn a_bind_hole_without_a_device_value_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace("{bind:cs_idle}", "{bind:cs_level}");
    let errors = load_with(&catalogue).expect_err("`cs_level` is not a device value");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("not a codegen hole")),
        "{errors:?}"
    );
}

#[test]
fn a_malformed_codegen_template_fails_at_load() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace(
        "let {handle}: espforge_runtime::I2cBus = ",
        "let {handle}: espforge_runtime::I2cBus = ;",
    );
    let errors = load_with(&catalogue).expect_err("the constructor is not Rust");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("not a Rust statement")),
        "{errors:?}"
    );
}
