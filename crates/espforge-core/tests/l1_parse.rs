//! Phase 2 gate tests for the L1 schema loaders and scanners.

use espforge_core::l1::schema;

const CORE: &str = include_str!("../data/espf.schema.kdl");
const SERVICES: &str = include_str!("../data/services.schema.kdl");
const PERIPHERALS: &str = include_str!("../data/peripherals.kdl");

/// Every manifest in `data/manifests/`, read from disk in file-stem order.
fn manifests() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/manifests");
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .expect("data/manifests is readable")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("kdl"))
        .collect();
    entries.sort_by_key(|path| {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("")
            .to_string()
    });
    entries
        .iter()
        .map(|path| {
            (
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("manifest")
                    .to_string(),
                std::fs::read_to_string(path).expect("a manifest file is readable"),
            )
        })
        .collect()
}

#[test]
fn bundled_schema_and_manifests_compose() {
    let manifests = manifests();
    let mut sources = vec![CORE, SERVICES, PERIPHERALS];
    sources.extend(manifests.iter().map(|(_, text)| text.as_str()));
    let loaded = schema::load_all(&sources).expect("the bundled schema and manifests compose");
    assert!(loaded.elements_in("peripherals").count() >= 1);
    assert_eq!(loaded.elements_in("devices").count(), 2 + manifests.len());
    assert!(loaded.elements_in("services").count() >= 1);
    assert!(loaded.element("ssd1306").is_some());
    assert!(loaded.element("led").is_some());
    let names: Vec<&str> = loaded.options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "unstable-hal",
            "alloc",
            "embassy",
            "wifi",
            "ota",
            "probe-rs",
            "stack-smashing-protection",
            "wokwi",
            "keep-zig-source",
        ]
    );
}

#[test]
fn core_schema_has_the_phase_one_vocabulary() {
    let loaded = schema::load_all(&[CORE, SERVICES, PERIPHERALS]).expect("core loads");
    assert!(loaded.element("gpio").is_some());
    assert!(loaded.element("led").is_some());
    assert!(loaded.elements_in("peripherals").count() >= 1);
    assert_eq!(loaded.elements_in("devices").count(), 2);
    assert!(loaded.elements_in("services").count() >= 1);
    assert_eq!(loaded.elements_in("espforge").count(), 7);
    let gpio = loaded.element("gpio").unwrap();
    let names: Vec<&str> = gpio.attrs.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["id", "pin", "direction"]);
    let led = loaded.element("led").unwrap();
    assert_eq!(led.see_also, ["peripherals/gpio"]);
    let station = loaded.element("wifi_station").unwrap();
    assert_eq!(station.provides.as_deref(), Some("network"));
    let wifi = loaded.get("wifi").unwrap();
    assert!(wifi.derived);
    assert_eq!(wifi.requires.options, ["alloc", "unstable-hal", "embassy"]);
}

const ACCEL: &str = r##"driver "fx_accel" {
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

const FX_LINK: &str = r##"peripheral "fx_link" {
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

const FX_LINK_SENSOR: &str = r##"driver "fx_link_sensor" {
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

#[test]
fn external_fixture_packages_compose() {
    let loaded = schema::load_all(&[CORE, SERVICES, PERIPHERALS, FX_LINK, ACCEL, FX_LINK_SENSOR])
        .expect("fixture packages compose");
    assert!(loaded.element("fx_accel").is_some());
    assert!(loaded.element("fx_link").is_some());
    assert!(loaded.element("fx_link_sensor").is_some());
    let link = loaded.element("fx_link").unwrap();
    assert_eq!(link.section, "peripherals");
    assert!(link.peripheral.is_some());
}

#[test]
fn schema_negative_cases_match_the_old_messages() {
    let src = r##"
section "peripherals" { summary "s"; description "d" }
element "gpio" section="peripherals" {
    summary "A pin"
    attr "pin" kind="pin" required=#true default="999"
    attr "speed" kind="u32" range="0..=3" default="9"
    attr "mode" kind="choice" default="sideways" { choices "fast" "slow" }
    example "one" #"<gpio pin="4" />"#
}
"##;
    let errors = schema::load(src).unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(
        errors
            .iter()
            .all(|e| e.message.contains("default is not a value of this kind"))
    );
    let src = format!(
        "{}\nsection \"peripherals\" {{ summary \"s\"; description \"d\" }}\nelement \"spi\" section=\"peripherals\" {{\n summary \"SPI\"\n attr \"mode\" kind=\"u32\" range=\"3..=0\"\n example \"e\" #\"<spi />\"#\n}}\n",
        r#"section "peripherals" { summary "s"; description "d" }"#
    );
    assert!(
        schema::load(&src)
            .unwrap_err()
            .iter()
            .any(|e| e.message.contains("reversed"))
    );
    let src = r##"
section "devices" { summary "s"; description "d" }
element "sensor" section="devices" {
    summary "A sensor"
    device_recipe { bus "i2c" }
    example "minimal" #"<sensor id="air" />"#
}
"##;
    assert!(
        schema::load(src)
            .unwrap_err()
            .iter()
            .any(|e| e.message.contains("removed v1 driver format"))
    );
}

#[test]
fn driver_negative_cases_match_the_old_messages() {
    let base = r##"
driver "demo" {
    format_version 2
    summary "Demo"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "i2c" { address default="0x10" allowed="0x08..=0x77" }
    codegen {
        feature "demo"
        runtime "blocking" {
            type "demo::Demo"
            constructor "demo::Demo::new({bus_device}, {address})"
            endpoint "demo::Endpoint"
        }
    }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<demo id="d" bus="$i2c0" />"#
}
"##;
    let load = |driver: &str| {
        schema::load_all(&[CORE, SERVICES, PERIPHERALS, driver]).expect_err("must fail")
    };
    let errors = load(&base.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, {address}, 2 +)\"",
    ));
    assert!(
        errors
            .iter()
            .any(|e| e.message == "the constructor is not a Rust expression"),
        "{errors:?}"
    );
    let errors = load(&base.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, wrap({init}))\"",
    ));
    assert!(
        errors
            .iter()
            .any(|e| e.message == "`{init}` must be an argument of its own"),
        "{errors:?}"
    );
    let errors = load(&base.replace(
        "feature \"demo\"",
        "feature \"demo\"\n        fallible #false",
    ));
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("`fallible #false` needs a crate"))
    );
    let errors = load(&base.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, {address})\"\n            constructor \"demo::Demo::new({bus_device})\"",
    ));
    // Duplicate constructor is accepted only once; the second one is refused.
    assert!(
        errors
            .iter()
            .any(|e| e.message == "`constructor` given twice"),
        "{errors:?}"
    );
    let errors = load(&base.replace(
        "endpoint \"demo::Endpoint\"",
        "endpoint \"demo::Endpoint<{x}>\"",
    ));
    assert!(
        errors
            .iter()
            .any(|e| e.message == "`endpoint` takes no `{placeholder}`")
    );
}

#[test]
fn driver_accepts_turbofish_literal_csless_and_irq() {
    let turbofish = r##"
driver "tm_demo" {
    format_version 2
    summary "Turbofish constructor"
    category "display"
    dependency "demo" { version "0.1.0" }
    bus "none"
    pin "clk" direction="output"
    codegen {
        fallible #false
        runtime "blocking" {
            type "demo::Chip<4, demo::Blocking>"
            constructor "demo::Chip::<4, demo::Blocking>::new({clk})"
        }
    }
    example "minimal" #"<tm_demo id="d" clk="4" />"#
}
"##;
    let loaded =
        schema::load_all(&[CORE, SERVICES, PERIPHERALS, turbofish]).expect("turbofish loads");
    let recipe = loaded.element("tm_demo").unwrap().driver.as_ref().unwrap();
    assert_eq!(recipe.new, "demo::Chip::<4, demo::Blocking>::new");

    let literal = turbofish.replace("tm_demo", "lit_demo").replace(
        "constructor \"demo::Chip::<4, demo::Blocking>::new({clk})\"",
        "literal \"demo::Chip { clk: {clk} }\"",
    );
    let loaded = schema::load_all(&[CORE, SERVICES, PERIPHERALS, &literal]).expect("literal loads");
    let recipe = loaded.element("lit_demo").unwrap().driver.as_ref().unwrap();
    assert!(recipe.literal);
    assert_eq!(recipe.new, "demo::Chip { clk: __espforge_arg_0 }");

    let csless = r##"
driver "strip" {
    format_version 2
    summary "CS-less SPI"
    category "light"
    dependency "demo" { version "0.1.0" }
    bus "spi" {
        mode 0
        frequency "1000kHz"
        cs_via "none"
    }
    pin "irq" direction="input" pull="up" irq=#true
    codegen {
        runtime "blocking" {
            type "demo::Strip<espforge_runtime::CslessSpiDevice, espforge_runtime::IrqPin>"
            constructor "demo::Strip::new({bus_device}, {irq})"
        }
    }
    example "minimal" #"<strip id="s" bus="$spi2" irq="5" />"#
}
"##;
    let loaded = schema::load_all(&[CORE, SERVICES, PERIPHERALS, csless]).expect("csless loads");
    let element = loaded.element("strip").unwrap();
    assert!(element.attrs.iter().all(|attr| attr.name != "cs"));
    let recipe = element.driver.as_ref().unwrap();
    assert!(recipe.cs_less);
    let pin = recipe
        .args
        .iter()
        .filter_map(|arg| arg.slot())
        .find(|arg| arg.name == "irq")
        .unwrap();
    assert!(pin.irq);
    assert!(pin.pin.as_deref().unwrap().contains("IrqPin"));

    let bad_cs = csless.replace("strip", "strip_bad").replace(
        "constructor \"demo::Strip::new({bus_device}, {irq})\"",
        "constructor \"demo::Strip::new({bus_device}, {cs_pin})\"",
    );
    let errors = schema::load_all(&[CORE, SERVICES, PERIPHERALS, &bad_cs]).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("`{cs_pin}` needs a chip select")),
        "{errors:?}"
    );

    let bad_irq = csless.replace("strip", "strip_out").replace(
        "direction=\"input\" pull=\"up\" irq=#true",
        "direction=\"output\" irq=#true",
    );
    let errors = schema::load_all(&[CORE, SERVICES, PERIPHERALS, &bad_irq]).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("`irq=#true` is for an input line")),
        "{errors:?}"
    );

    let bad_via = csless
        .replace("strip", "strip_via")
        .replace("cs_via \"none\"", "cs_via \"floating\"");
    let errors = schema::load_all(&[CORE, SERVICES, PERIPHERALS, &bad_via]).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("`floating` is not a chip-select form")),
        "{errors:?}"
    );
}

#[test]
fn template_hostile_inputs_never_panic() {
    use espforge_core::l1::template::{HoleStyle, hole_names, pieces, substitute_with};
    for text in [
        "",
        "{",
        "}",
        "{{",
        "}}",
        "\"unterminated {x}",
        "{\u{1F600}}",
        "a {pin:sda} b",
    ] {
        for style in [HoleStyle::DRIVER, HoleStyle::PERIPHERAL] {
            let _ = pieces(text, style);
            let _ = hole_names(text, style);
            let _ = substitute_with(text, style);
        }
    }
}

#[test]
fn tls_policy_is_declared_only_by_the_tls_clients() {
    use espforge_core::l1::schema::TlsPolicy;

    let schema = espforge_core::l1::catalogue::schema();
    let mut tags: Vec<&str> = schema
        .elements
        .iter()
        .filter(|element| {
            element
                .service_recipe
                .as_ref()
                .is_some_and(|recipe| recipe.tls_policy == Some(TlsPolicy::UnverifiedOnly))
        })
        .map(|element| element.tag.as_str())
        .collect();
    tags.sort();
    assert_eq!(tags, ["https_client", "wss_client"]);
    for tag in &tags {
        let element = schema.element(tag).expect("the element exists");
        assert!(
            element.attrs.iter().any(|attr| attr.name == "insecure"
                && matches!(attr.kind, espforge_core::l1::schema::AttrKind::Bool)),
            "`{tag}` declares tls_policy without an insecure bool attribute"
        );
    }
}
