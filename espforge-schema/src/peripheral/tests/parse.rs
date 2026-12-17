use super::*;

#[test]
fn requires_runtime_checks_the_workspace_version() {
    let passing = PERIPHERALS_SCHEMA_KDL.replacen(
        "provides \"i2c\"",
        "requires_runtime \">=0.9\"\n    provides \"i2c\"",
        1,
    );
    load_all(&[SCHEMA_KDL, &passing]).expect("the workspace version satisfies it");

    let failing = PERIPHERALS_SCHEMA_KDL.replacen(
        "provides \"i2c\"",
        "requires_runtime \">=9.0.0\"\n    provides \"i2c\"",
        1,
    );
    let errors = load_all(&[SCHEMA_KDL, &failing]).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("does not satisfy")),
        "{errors:?}"
    );
}

#[test]
fn an_unknown_slot_table_is_refused() {
    let catalogue =
        PERIPHERALS_SCHEMA_KDL.replace("table=\"ledc_channels\"", "table=\"counter_units\"");
    let errors = load_with(&catalogue).expect_err("`counter_units` is not a chip slot table");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("is not a chip slot table")),
        "{errors:?}"
    );
}

#[test]
fn a_peripheral_without_exclusive_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace("    exclusive #false\n", "");
    let errors = load_with(&catalogue).expect_err("`ledc` lost its `exclusive`");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("has no `exclusive`")),
        "{errors:?}"
    );
}

#[test]
fn a_chip_gate_carrying_its_prefix_is_refused() {
    let catalogue =
        PERIPHERALS_SCHEMA_KDL.replace("chip_gate \"ledc\"", "chip_gate \"soc_has_ledc\"");
    let errors = load_with(&catalogue).expect_err("the prefix is not written twice");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("is not a chip gate")),
        "{errors:?}"
    );
}

#[test]
fn a_pin_reading_an_undeclared_attribute_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace("attr=\"sda\"", "attr=\"data\"");
    let errors = load_with(&catalogue).expect_err("`data` is not an i2c attribute");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("does not declare")),
        "{errors:?}"
    );
}

#[test]
fn a_half_declared_raw_handle_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replacen("            raw \"{handle}\"\n", "", 1);
    let errors = load_with(&catalogue).expect_err("`raw_type` without `raw` is half a handle");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("separately")),
        "{errors:?}"
    );
}
