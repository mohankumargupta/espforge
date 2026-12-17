use super::*;

#[test]
fn the_bundled_catalogue_attaches_i2c() {
    let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
    let decl = schema
        .element("i2c")
        .expect("`<i2c>` is a schema element")
        .peripheral
        .as_ref()
        .expect("`<i2c>` has a catalogue block");
    assert_eq!(decl.provides, "i2c");
    assert_eq!(decl.kind, PeripheralKind::Singleton);
    assert_eq!(decl.ids.family_ids(), ["i2c0", "i2c1", "i2c2"]);
    assert_eq!(decl.invalid_id, codes::I2C_INVALID_ID);
    assert_eq!(decl.pins[0].name, "sda");
    assert_eq!(decl.pins[0].usage, PinUsage::Bidirectional);
    assert_eq!(decl.params[0].kind, ParamKind::Khz);
}

#[test]
fn the_bundled_catalogue_attaches_spi() {
    let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
    let decl = schema
        .element("spi")
        .expect("`<spi>` is a schema element")
        .peripheral
        .as_ref()
        .expect("`<spi>` has a catalogue block");
    assert_eq!(decl.ids.family_ids(), ["spi2", "spi3"]);
    assert_eq!(decl.ids.limit, IdLimit::Offered);
    assert_eq!(decl.invalid_id, codes::SPI_INVALID_ID);
    let miso = decl.pins.iter().find(|pin| pin.name == "miso").unwrap();
    assert!(miso.optional, "a display bus omits MISO");
    let mode = decl
        .params
        .iter()
        .find(|param| param.name == "mode")
        .unwrap();
    assert_eq!(mode.code, Some(codes::SPI_INVALID_MODE));
    let frequency = decl
        .params
        .iter()
        .find(|param| param.name == "frequency")
        .unwrap();
    assert_eq!(frequency.default, Some(1000), "the runtime's 1MHz");
}

/// The contract a device binding reads instead of string-matching a class:
/// one bundled style per class and, for I2C, the value that makes two
/// devices distinct.
#[test]
fn the_bundled_catalogue_declares_its_binding_contracts() {
    let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");

    let i2c = declared(&schema, "i2c");
    assert!(i2c.exclusive, "one element owns the I2C controller");
        assert_eq!(i2c.binding.style, BindingStyle::Address);
        let address = i2c
            .binding
            .unique_param
            .as_ref()
            .expect("i2c names the value that makes two devices distinct");
    assert_eq!(address.name, "address");
    assert_eq!(address.code, codes::CONFLICT_I2C_ADDRESS);
    assert_eq!(address.noun, "I2C address");
    assert!(!i2c.binding.single_peer, "an I2C bus takes many devices");

    let ledc = declared(&schema, "ledc");
    assert!(!ledc.exclusive, "several <ledc> timers share one LEDC");
    assert_eq!(ledc.chip_gate.as_deref(), Some("ledc"));
    assert_eq!(ledc.binding.style, BindingStyle::Pool);
    assert!(ledc.binding.unique_param.is_none());

    let spi = declared(&schema, "spi");
    assert!(spi.exclusive);
    assert_eq!(spi.binding.style, BindingStyle::SpiConfig);
    assert!(
        spi.chip_gate.is_none(),
        "spi is bounded by its instance table"
    );
    assert!(
        spi.runtime_feature.is_none(),
        "spi needs no runtime feature"
    );
}

/// A pooled class exposes no raw handle: an unbound `<ledc>` is a bucket
/// of timers, not something a device can talk through.
#[test]
fn a_pooled_class_declares_no_raw_handle() {
    let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
    let ledc = declared(&schema, "ledc").codegen.as_ref().unwrap();
    for runtime in &ledc.runtimes {
        assert!(runtime.raw.is_none(), "{}", runtime.mode.word());
        assert!(runtime.raw_type.is_none(), "{}", runtime.mode.word());
    }
    let i2c = declared(&schema, "i2c").codegen.as_ref().unwrap();
    assert!(i2c.runtimes.iter().all(|runtime| runtime.raw.is_some()));
}

#[test]
fn a_block_for_an_unknown_element_is_refused() {
    let catalogue = PERIPHERALS_SCHEMA_KDL.replace("peripheral \"i2c\"", "peripheral \"twai\"");
    let errors = load_with(&catalogue).expect_err("there is no `<twai>` element");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("has no `element` block")),
        "{errors:?}"
    );
}

#[test]
fn a_second_block_for_one_element_is_refused() {
    let twice = format!("{PERIPHERALS_SCHEMA_KDL}\n{PERIPHERALS_SCHEMA_KDL}");
    let errors = load_with(&twice).expect_err("one block per element");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("duplicate peripheral")),
        "{errors:?}"
    );
}

#[test]
fn an_external_peripheral_block_carries_its_element_fields() {
    let manifest = r##"peripheral "fx" {
    format_version 2
    summary "Fixture peripheral"
    requires_runtime ">=0.9"
    provides "fx"
    kind "singleton"
    exclusive #true
    ids "fx" fixed="fx0"
    peripheral fixed="I2C0"
    attr "id" kind="ident" required=#true
    example "minimal" #"<fx id="fx0" />"#
    dependency "fixture-crate" { version "1.0.0" }
    diagnostics invalid_id="E0504" invalid_pin="E0505" invalid_frequency="E0506" noun="fixture"
    codegen {
        runtime "blocking" {
            constructor "let {handle} = ();"
            endpoint "{handle}"
        }
    }
}
"##;
    let schema = load_all(&[SCHEMA_KDL, manifest]).expect("the external block loads");
    let element = schema.element("fx").expect("the element is synthesized");
    assert_eq!(element.section, "peripherals");
    assert_eq!(element.summary, "Fixture peripheral");
    assert_eq!(element.examples.len(), 1);
    assert_eq!(element.dependencies.len(), 1);
    assert!(element.peripheral.is_some());
}
