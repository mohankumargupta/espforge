use super::*;

/// A driver with one output line and one input line.
const PINNED: &str = r##"
driver "pinned" {
    format_version 2
    summary "Pinned"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "i2c" { address fixed="0x10" }
    pin "dc" direction="output" default_level="low"
    pin "ready" direction="input" pull="up"
    codegen {
        feature "pinned"
        runtime "blocking" {
            type "pinned::Pinned"
            constructor "pinned::Pinned::new({bus_device}, {address}, {dc_pin}, {ready})"
        }
    }
    example "minimal" #"<pinned id="p" bus="$i2c0" address="0x10" dc="$gpio4" ready="$gpio5" />"#
}
"##;

fn arg<'a>(recipe: &'a DriverRecipe, name: &str) -> &'a DeviceArg {
    recipe
        .args
        .iter()
        .filter_map(|arg| arg.slot())
        .find(|arg| arg.name == name)
        .unwrap_or_else(|| panic!("`{name}` is an argument"))
}

#[test]
fn an_input_pin_is_wrapped_as_an_input_with_its_pull() {
    let schema = load(PINNED).expect("the driver loads");
    let recipe = schema
        .element("pinned")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();

    let ready = arg(recipe, "ready");
    assert!(matches!(ready.direction, PinDirection::Input));
    let template = ready.pin.as_deref().expect("a pin slot");
    assert!(
        template.contains("espforge_runtime::input_pin"),
        "{template}"
    );
    assert!(
        template.contains("espforge_runtime::Pull::Up"),
        "{template}"
    );

    // The output line keeps its level and is still claimed as an output.
    let dc = arg(recipe, "dc");
    assert!(matches!(dc.direction, PinDirection::Output));
    assert!(
        dc.pin
            .as_deref()
            .unwrap()
            .contains("espforge_runtime::Level::Low")
    );
}

/// A bidirectional line is the flex wrapper: it reads through the
/// manifest's pull and starts released, so no level is rendered.
#[test]
fn a_bidirectional_pin_is_a_flex_line_with_its_pull() {
    let source = PINNED
        .replace(
            "pin \"ready\" direction=\"input\" pull=\"up\"",
            "pin \"line\" direction=\"bidirectional\" pull=\"up\"",
        )
        .replace("{ready}", "{line}")
        .replace("ready=\"$gpio5\"", "line=\"$gpio5\"");
    let schema = load(&source).expect("the driver loads");
    let recipe = schema
        .element("pinned")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();

    let line = arg(recipe, "line");
    assert!(matches!(line.direction, PinDirection::Bidirectional));
    let template = line.pin.as_deref().expect("a pin slot");
    assert!(
        template.contains("espforge_runtime::Bidirectional::new"),
        "{template}"
    );
    assert!(
        template.contains("espforge_runtime::Pull::Up"),
        "{template}"
    );
    assert!(!template.contains("Level::"), "{template}");
}

#[test]
fn a_bidirectional_line_cannot_declare_a_level() {
    let bad = PINNED.replace(
        "pin \"ready\" direction=\"input\" pull=\"up\"",
        "pin \"ready\" direction=\"bidirectional\" default_level=\"high\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`default_level` is for a driven pin")),
        "{errors:?}"
    );
}

#[test]
fn a_sideways_direction_is_refused() {
    let bad = PINNED.replace("direction=\"input\"", "direction=\"sideways\"");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`sideways` is not a pin direction"),
        "{errors:?}"
    );
}

#[test]
fn a_pull_needs_an_input_and_a_level_needs_an_output() {
    let bad = PINNED.replace(
        "direction=\"output\" default_level=\"low\"",
        "direction=\"output\" default_level=\"low\" pull=\"up\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`pull` is for an input or bidirectional line")),
        "{errors:?}"
    );

    let bad = PINNED.replace(
        "direction=\"input\" pull=\"up\"",
        "direction=\"input\" pull=\"up\" default_level=\"high\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`default_level` is for a driven pin")),
        "{errors:?}"
    );
}

#[test]
fn a_pin_colliding_with_an_attr_is_refused() {
    let bad = DRIVER.replace(
        "    attr \"init\"",
        "    pin \"dc\"\n    attr \"dc\" kind=\"bool\" default=\"false\"\n    attr \"init\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("duplicate attribute")),
        "{errors:?}"
    );
}

/// A companion chip: SPI, a chip select, an input line and a choice.
const PART: &str = r##"
driver "part" {
    format_version 2
    summary "Companion part"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "spi" { }
    pin "irq" direction="input" pull="up"
    codegen {
        feature "part"
        runtime "blocking" {
            type "part::Part"
            constructor "part::Part::new({bus_device}, {cs_pin}, {irq}, {init})"
        }
        map "init" {
            "boot" { expr "part::Init::Boot" }
            "deferred" { expr "part::Init::Deferred" }
        }
    }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<part id="p" bus="$spi2" cs="9" irq="$gpio5" />"#
}
"##;

const COMPOSITE: &str = r##"
driver "panel" {
    format_version 2
    summary "Panel with a companion"
    category "display"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "spi" { }
    pin "dc" direction="output"
    pin "touch_cs" direction="output"
    pin "touch_irq" direction="input" pull="up"
    compose "part" {
        attr "cs" from="touch_cs"
        attr "irq" from="touch_irq"
        attr "init" value="deferred"
    }
    codegen {
        feature "panel"
        runtime "blocking" {
            type "panel::Panel"
            constructor "panel::Panel::new({bus_device}, {cs_pin}, {dc})"
        }
    }
    example "minimal" #"<panel id="p" bus="$spi2" cs="9" dc="$gpio4" />"#
}
"##;

#[test]
fn a_driver_declares_a_composed_part() {
    let schema = load(&format!("{PART}{COMPOSITE}")).expect("the pair loads");
    let recipe = schema
        .element("panel")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.parts.len(), 1);
    let part = &recipe.parts[0];
    assert_eq!(part.tag, "part");
    let mapped = |name: &str| {
        part.attrs
            .iter()
            .find(|attr| attr.name == name)
            .map(|attr| attr.source.clone())
    };
    assert_eq!(mapped("cs"), Some(PartSource::From("touch_cs".into())));
    assert_eq!(mapped("irq"), Some(PartSource::From("touch_irq".into())));
    assert_eq!(mapped("init"), Some(PartSource::Value("deferred".into())));

    // The mapped lines are the composite's own attributes, so the spec
    // writes `touch_cs=` and the part never appears in it.
    let panel = schema.element("panel").unwrap();
    for name in ["touch_cs", "touch_irq"] {
        assert!(
            panel.attrs.iter().any(|attr| attr.name == name),
            "{name} is declared on the composite"
        );
    }
    // Every bundled driver is one part.
    assert!(
        schema
            .elements
            .iter()
            .filter(|element| element.driver.is_some())
            .all(|element| element.tag == "panel"
                || element.driver.as_ref().unwrap().parts.is_empty())
    );
}

#[test]
fn a_composition_needs_a_known_driver_on_the_same_bus() {
    let unknown = COMPOSITE.replace("compose \"part\"", "compose \"nope\"");
    let errors = load(&format!("{PART}{unknown}")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("unknown driver `nope`")),
        "{errors:?}"
    );

    // `<led>` is a pin device, not a driver.
    let not_a_driver = COMPOSITE.replace("compose \"part\"", "compose \"led\"");
    let errors = load(&format!("{PART}{not_a_driver}")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("`<led>` is not a driver")),
            "{errors:?}"
    );

    // `demo` is an I2C driver and `panel` is an SPI composite.
    let other_bus = COMPOSITE.replace("compose \"part\"", "compose \"demo\"");
    let errors = load(&format!("{PART}{DRIVER}{other_bus}")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("drives an <i2c> bus")),
        "{errors:?}"
    );
}

/// A driver that composes another driver, which composes another.
fn layered(driver: &str, part: &str) -> String {
    format!(
        r##"
driver "{driver}" {{
    format_version 2
    summary "Layered"
    category "sensor"
    dependency "embedded-graphics" {{ version "0.8.1" }}
    bus "i2c" {{ address default="0x10" }}
    compose "{part}" {{ }}
    codegen {{
        feature "{driver}"
        runtime "blocking" {{
            type "{driver}::{driver}"
            constructor "{driver}::{driver}::new({{bus_device}}, {{address}})"
        }}
    }}
    example "minimal" #"<{driver} id="d" bus="$i2c0" />"#
}}
"##
    )
}

#[test]
fn a_composed_driver_cannot_compose_again() {
    let source = format!(
        "{}{}{}",
        layered("inner", "demo"),
        layered("middle", "inner"),
            layered("outer", "middle")
    );
    let errors = load(&source).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("composes `<inner>` too")),
        "{errors:?}"
    );
}

/// A `value=` literal stands where a spec attribute would, so it must be a
/// value that attribute allows: a typo must not become the first choice.
#[test]
fn a_composition_literal_must_fit_its_attribute() {
    let typo = COMPOSITE.replace("value=\"deferred\"", "value=\"defred\"");
    let errors = load(&format!("{PART}{typo}")).unwrap_err();
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`value=\"defred\"` is not a valid `init` for `<part>`")),
        "{errors:?}"
    );
}

#[test]
fn a_composition_must_fill_every_required_attribute() {
    let missing_cs = COMPOSITE.replace("        attr \"cs\" from=\"touch_cs\"\n", "");
    let errors = load(&format!("{PART}{missing_cs}")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`compose \"part\"` does not fill `cs`"),
        "{errors:?}"
    );
}

