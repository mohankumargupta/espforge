use super::*;

/// A `bus "none"` driver: no bus peripheral, no `bus` attribute, and a
/// constructor that takes only its own pins and mapped values.
const BUSLESS: &str = r##"
driver "hx711" {
    format_version 2
    summary "HX711 load-cell ADC"
    category "sensor"
    dependency "loadcell" { version "0.2.0" }
    bus "none"
    pin "sck" direction="output" default_level="low"
    pin "dout" direction="input" pull="none"
    codegen {
        fallible #false
        map "delay" { "runtime" { expr "espforge_runtime::Delay::new()" } }
        runtime "blocking" {
            type "loadcell::hx711::HX711<espforge_runtime::OutputPin, espforge_runtime::InputPin, espforge_runtime::Delay>"
            constructor "loadcell::hx711::HX711::new({sck}, {dout}, {delay})"
        }
    }
    attr "delay" kind="choice" default="runtime" { choices "runtime" }
    example "minimal" #"<hx711 id="scale" sck="4" dout="5" />"#
}
"##;

/// A dual-bus part declares one `transport` block per bus kind. The
/// element accepts the union of their bus attributes, each optional, and
/// keeps one recipe per kind.
const MULTI: &str = r##"
driver "dual" {
    format_version 2
    summary "Dual-bus sensor"
    category "sensor"
    dependency "dual" { version "1.0.0" }

    transport "i2c" {
        bus { address default="0x76" }
        codegen {
            fallible #false
            runtime "blocking" {
                type "dual::i2c::Dual"
                constructor "dual::i2c::Dual::new({bus_device}, {address})"
            }
        }
        dependency "dual" { features "i2c" }
    }
    transport "spi" {
        bus { mode 3 frequency "10000kHz" }
        codegen {
            fallible #false
            runtime "blocking" {
                type "dual::spi::Dual"
                constructor "dual::spi::Dual::new({spi_device})"
            }
        }
        dependency "dual" { features "spi" }
    }

    example "i2c" #"<dual id="d" bus="$i2c0" address="0x76" />"#
    example "spi" #"<dual id="d" bus="$spi2" cs="10" />"#
}
"##;

const RMT: &str = r##"
driver "rmt_demo" {
    format_version 2
    summary "RMT demo"
    category "display"
    bus "rmt" {
        direction "tx"
        clk_divider 1
    }
    codegen {
        feature "rmt-demo"
        runtime "blocking" {
            type "demo::RmtDemo"
            constructor "demo::RmtDemo::new({bus_device})"
            endpoint "espforge_runtime::BlockingRmtTxEndpoint"
        }
    }
    example "minimal" #"<rmt_demo id="d" bus="$rmt0" pin="8" />"#
}
"##;

#[test]
fn an_rmt_bus_keeps_its_direction_and_synthesizes_pin_and_channel() {
    let schema = load(RMT).expect("the RMT driver loads");
    let element = schema.element("rmt_demo").expect("tag");
    let recipe = element.driver.as_ref().expect("a recipe");
    let rmt = recipe.rmt.expect("the bus keeps its RMT settings");
    assert_eq!(rmt.direction, RmtBusDirection::Tx);
    assert_eq!((rmt.clk_divider, rmt.duty), (1, 50));

    let pin = element
        .attrs
        .iter()
        .find(|attr| attr.name == "pin")
        .expect("the pin attribute");
    assert!(pin.required);
    assert!(matches!(pin.kind, AttrKind::PinOrRef));
    let channel = element
        .attrs
        .iter()
        .find(|attr| attr.name == "channel")
        .expect("the channel attribute");
    assert!(!channel.required);
    assert!(matches!(channel.kind, AttrKind::U32));
    assert!(
        !element.attrs.iter().any(|attr| attr.name == "address"),
        "an RMT bus takes no address"
    );
}

#[test]
fn an_rmt_rx_bus_rejects_the_transmit_only_settings() {
    let bad = RMT
        .replace("direction \"tx\"", "direction \"rx\"")
        .replace("clk_divider 1", "clk_divider 1\n        carrier_hz 38000");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("`carrier_hz` is for an RMT TX bus")),
        "{errors:?}"
    );
}

#[test]
fn an_rmt_bus_without_a_direction_is_a_load_error() {
    let bad = RMT.replace("direction \"tx\"", "");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("has no `direction`")),
        "{errors:?}"
    );
}

#[test]
fn a_multi_transport_driver_loads_one_recipe_per_kind() {
    let schema = load(MULTI).expect("the driver loads");
    let element = schema.element("dual").expect("tag");
    let recipe = element.driver.as_ref().expect("a recipe");
    assert_eq!(
        recipe.bus, "i2c",
        "the first transport is the element's own"
    );
    assert_eq!(recipe.transports.len(), 2);
    assert_eq!(recipe.transports[0].bus, "i2c");
    assert_eq!(recipe.transports[1].bus, "spi");
    assert_eq!(recipe.transports[1].ty, "dual::spi::Dual");
    assert!(recipe.transports[1].spi_config);

    // The union of bus attributes is optional: which one is required is
    // decided by the bus the spec binds to, at lowering time.
    let bus = element
        .attrs
        .iter()
        .find(|attr| attr.name == "bus")
        .expect("the bus attribute");
    assert!(bus.required);
    assert!(matches!(
        &bus.kind,
        AttrKind::Ref { to } if to.as_slice() == ["i2c", "spi"]
    ));
    for name in ["address", "cs", "mode", "frequency"] {
        let attr = element
            .attrs
            .iter()
            .find(|attr| attr.name == name)
            .unwrap_or_else(|| panic!("`{name}` is in the union"));
        assert!(!attr.required, "`{name}` is optional on the element");
    }
    let mode = element
        .attrs
        .iter()
        .find(|attr| attr.name == "mode")
        .expect("mode is in the union");
    assert_eq!(mode.default.as_deref(), Some("3"));

    // Only the selected transport's Cargo features reach the project.
    assert_eq!(recipe.transports[0].dependencies[0].features, ["i2c"]);
    assert_eq!(recipe.transports[1].dependencies[0].features, ["spi"]);
}

#[test]
fn a_multi_transport_driver_keeps_its_bus_and_codegen_in_the_transports() {
    let bad = MULTI.replace(
        "    transport \"i2c\" {",
        "    bus \"i2c\" {}\n    codegen {}\n    transport \"i2c\" {",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("both `transport`")),
        "{errors:?}"
    );
}

#[test]
fn a_single_transport_block_is_not_multi_transport() {
    let text = r##"
driver "dual" {
    format_version 2
    summary "One bus"
    dependency "dual" { version "1.0.0" }
    transport "i2c" {
        bus { address default="0x76" }
        codegen {
            fallible #false
            runtime "blocking" {
                type "dual::i2c::Dual"
                constructor "dual::i2c::Dual::new({bus_device}, {address})"
            }
        }
    }
    example "i2c" #"<dual id="d" bus="$i2c0" />"#
}
"##;
    let errors = load(text).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("only one `transport`")),
        "{errors:?}"
    );
}

#[test]
fn a_transport_kind_must_match_its_bus() {
    let bad = MULTI.replace(
        "    transport \"spi\" {\n        bus { mode 3 frequency \"10000kHz\" }",
        "    transport \"uart\" {\n        bus \"spi\" { mode 3 frequency \"10000kHz\" }",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("declares a `spi` bus")),
        "{errors:?}"
    );
}

#[test]
fn a_duplicate_transport_kind_is_refused() {
    let bad = MULTI
        .replace("    transport \"spi\" {", "    transport \"i2c\" {")
        .replace(
            "bus { mode 3 frequency \"10000kHz\" }",
            "bus { address default=\"0x77\" }",
        );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "duplicate `transport` `i2c`"),
        "{errors:?}"
    );
}

#[test]
fn a_busless_driver_loads_without_a_bus_attribute() {
    let schema = load(BUSLESS).expect("the driver loads");
    let element = schema.element("hx711").expect("tag");
    let recipe = element.driver.as_ref().expect("a recipe");
    assert_eq!(recipe.bus, "none");
    assert_eq!(recipe.new, "loadcell::hx711::HX711::new");
    assert_eq!(recipe.args.len(), 3, "two pins and the delay map");
    assert!(
        !element.attrs.iter().any(|attr| attr.name == "bus"),
        "a busless driver declares no `bus` attribute"
    );
    let sck = element
        .attrs
        .iter()
        .find(|attr| attr.name == "sck")
        .expect("the pin is declared");
    assert!(
        matches!(sck.kind, AttrKind::PinOrRef),
        "a busless driver names its lines by number"
        );
        assert!(element.attrs.iter().any(|attr| attr.name == "delay"));
}

#[test]
fn an_open_drain_pin_is_a_bidirectional_claim() {
    let text = BUSLESS
        .replace(
            "direction=\"output\" default_level=\"low\"",
            "direction=\"open_drain\" default_level=\"high\"",
        )
        .replace(
            "direction=\"input\" pull=\"none\"",
            "direction=\"open_drain\" default_level=\"high\"",
        );
    let schema = load(&text).expect("open-drain pins load");
    let recipe = schema
        .element("hx711")
        .expect("tag")
        .driver
        .clone()
        .expect("a recipe");
    let drains: Vec<_> = recipe
        .args
        .iter()
        .filter_map(|arg| arg.slot())
        .filter(|arg| arg.direction == PinDirection::OpenDrain)
        .collect();
    assert_eq!(drains.len(), 2);
    assert!(drains.iter().all(|arg| arg.open_drain));
}

#[test]
fn a_busless_driver_cannot_take_a_bus() {
    let text = BUSLESS.replace(
        "HX711::new({sck}, {dout}, {delay})",
        "HX711::new({bus_device}, {sck}, {dout}, {delay})",
    );
    let errors = load(&text).unwrap_err();
    assert!(format!("{errors:?}").contains("bus_device"), "{errors:?}");
}

#[test]
fn a_busless_driver_needs_a_pin() {
    let text = BUSLESS
        .replace(
            "    pin \"sck\" direction=\"output\" default_level=\"low\"\n",
            "",
        )
        .replace("    pin \"dout\" direction=\"input\" pull=\"none\"\n", "")
        .replace("HX711::new({sck}, {dout}, {delay})", "HX711::new({delay})");
    let errors = load(&text).unwrap_err();
    assert!(
        format!("{errors:?}").contains("declares no pin"),
        "{errors:?}"
    );
}

#[test]
fn fixed_and_default_addresses_are_mutually_exclusive() {
    let bad = DRIVER.replace(
        "address default=\"0x10\" allowed=\"0x08..=0x77\"",
        "address fixed=\"0x10\" default=\"0x11\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("both `fixed` and `default`")),
        "{errors:?}"
    );
}

