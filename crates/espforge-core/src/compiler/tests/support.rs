//! Fixtures shared by the lowering suites: the `.espf` sources the cases
//! rewrite and the wrappers that run them against the bundled catalogue.

use super::super::*;
use crate::parse::parse_espf;
use crate::compiler::core::{Console, Runtime};
use crate::compiler::dispatch::{RawLowered, TestBoard, lower_raw};
use crate::compiler::records::ProtocolService;

/// The catalogue in an unknown-element message, checked against the schema
/// rather than a hand-kept string.
///
/// Pinning the list is what made adding a peripheral break unrelated tests:
/// the message is built from the schema, so the expectation must be too. This
/// still pins the wording and the order (the catalogue's), which a message
/// that dropped or duplicated a tag would fail.
pub(super) fn assert_known_list(message: &str, tag: &str, section: &str) {
    let prefix = format!("`<{tag}>` is not a known element in `# {section}`; known: ");
    let listed = message
        .strip_prefix(prefix.as_str())
        .unwrap_or_else(|| panic!("`{message}` does not open with `{prefix}`"));
    let known: Vec<String> = Session::bundled()
        .known_tags(section)
        .iter()
        .map(|tag| format!("`<{tag}>`"))
        .collect();
    assert!(!known.is_empty(), "`{section}` has a catalogue");
    assert_eq!(
        listed,
        known.join(", "),
        "`{section}`'s catalogue, in order"
    );
}

pub(super) const BLINK: &str = "# espforge\n\
        \x20 <project name=\"blink\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio18\" />\n\
        # services\n";

pub(super) const BUTTON: &str = "# espforge\n\
        \x20 <project name=\"button\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio7\" pin=\"7\" direction=\"output\" />\n\
        \x20 <gpio id=\"gpio9\" pin=\"9\" direction=\"input\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio7\" active_low=\"false\" />\n\
        \x20 <button id=\"button\" gpio=\"$gpio9\" pull_up=\"true\" />\n\
        # services\n";

pub(super) fn meta() -> crate::compiler::core::CoreSettings {
    crate::compiler::core::CoreSettings {
        name: "blink".into(),
        description: None,
        chip: "esp32c3".into(),
        runtime: Runtime::Blocking,
        console: Console::Uart,
        ota: None,
        logger: None,
    }
}

pub(super) fn lower_src(src: &str) -> Result<TestBoard, Vec<Diagnostic>> {
    lower_src_with(src, meta())
}

pub(super) fn lower_src_lowered(
    src: &str,
    meta: crate::compiler::core::CoreSettings,
) -> Result<RawLowered, Vec<Diagnostic>> {
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    lower_raw(
        meta,
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &Session::bundled(),
    )
}

pub(super) fn lower_src_with(
    src: &str,
    meta: crate::compiler::core::CoreSettings,
) -> Result<TestBoard, Vec<Diagnostic>> {
    lower_src_lowered(src, meta).map(|lowered| lowered.board)
}
/// The public lowering entry point: resolves options and returns the sealed
/// neutral board.
pub(super) fn lower_sealed_with(
    src: &str,
    meta: crate::compiler::core::CoreSettings,
    session: &Session,
) -> Result<crate::compiler::board::ResolvedBoard, Vec<Diagnostic>> {
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let resolved = crate::compiler::options::resolve(
        &meta,
        &crate::compiler::options::Answers::empty(0..0),
        &crate::compiler::options::DerivedInputs::default(),
    )
    .unwrap_or_else(|problems| panic!("options resolve: {problems:#?}"));
    lower(
        meta,
        resolved,
        section("peripherals"),
        section("devices"),
        section("services"),
        session,
    )
    .map(|lowered| lowered.board)
}

pub(super) fn lower_sealed(src: &str) -> Result<crate::compiler::board::ResolvedBoard, Vec<Diagnostic>> {
    lower_sealed_with(src, meta(), &Session::bundled())
}

/// The same, against a named chip: the caller's `Meta` chooses the pin
/// table, not the `<chip>` text inside the spec.
pub(super) fn lower_on(chip: &str, src: &str) -> Result<TestBoard, Vec<Diagnostic>> {
    let mut meta = meta();
    meta.chip = chip.into();
    lower_src_with(src, meta)
}

pub(super) const I2C: &str = "# espforge\n\
        \x20 <project name=\"i2c\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n\
        # devices\n\
        # services\n";

pub(super) const SPI: &str = "# espforge\n\
        \x20 <project name=\"spi\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"6\" mode=\"0\" frequency=\"100kHz\" cs=\"9\" />\n\
        # devices\n\
        # services\n";

pub(super) const UART: &str = "# espforge\n\
        \x20 <project name=\"uart\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n\
        # devices\n\
        # services\n";

pub(super) const RMT: &str = "# espforge\n\
        \x20 <project name=\"rmt\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <rmt id=\"rmt0\" />\n\
        # devices\n\
        # services\n";

/// A minimal project with one `<rmt>` and the given `# devices` body.
pub(super) fn rmt_source(devices: &str) -> String {
    format!(
        "# espforge\n  <project name=\"rmt\" />\n  <chip type=\"esp32c3\" />\n  \
             <runtime type=\"blocking\" />\n# peripherals\n  <rmt id=\"rmt0\" />\n\
             # devices\n{devices}\n# services\n"
    )
}

/// Two drivers on one RMT block cannot disagree about the block's mode:
/// `Rmt::new` is blocking or async for the whole block.
pub(super) const RMT_MODE_PROBE: &str = r##"
driver "rmt_blocking" {
    format_version 2
    summary "blocking strip"
    category "display"
    bus "rmt" { direction "tx" }
    codegen {
        feature "rmt-blocking"
        runtime "blocking" {
            type "demo::BlockingStrip"
            constructor "demo::BlockingStrip::new({bus_device})"
            endpoint "espforge_runtime::BlockingRmtTxEndpoint"
        }
    }
    example "minimal" #"<rmt_blocking id="b" bus="$rmt0" pin="4" />"#
}

driver "rmt_async" {
    format_version 2
    summary "async strip"
    category "display"
    bus "rmt" { direction "tx" }
    codegen {
        feature "rmt-async"
        runtime "async" {
            type "demo::AsyncStrip"
            constructor "demo::AsyncStrip::new({bus_device})"
            endpoint "espforge_runtime::AsyncRmtTxEndpoint"
        }
    }
    example "minimal" #"<rmt_async id="a" bus="$rmt0" pin="5" />"#
}
"##;

/// A station on an esp32c3 radio: the base every service test replaces a
/// line of.
pub(super) const WIFI_STATION: &str = "# espforge\n\
        \x20 <project name=\"wifi\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"embassy\" />\n\
        # peripherals\n\
        \x20 <wifi id=\"radio\" />\n\
        # devices\n\
        # services\n\
        \x20 <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n";

pub(super) fn embassy_meta() -> crate::compiler::core::CoreSettings {
    crate::compiler::core::CoreSettings {
        runtime: Runtime::Embassy,
        ..meta()
    }
}

/// Put one client after the station in [`WIFI_STATION`]'s `# services`:
/// a client names the provider, so the provider must lower first.
pub(super) fn with_service(service: &str) -> String {
    WIFI_STATION.replace(
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
            &format!(
                "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  {service}\n"
            ),
        )
}

/// The text of the value `service` holds for `name`.
pub(super) fn spelling_of(service: &ProtocolService, name: &str) -> String {
    match service.attrs.get(name).map(|value| &value.value) {
        Some(crate::compiler::records::AttrKind::Text(text)) => text.clone(),
        Some(crate::compiler::records::AttrKind::Number(number)) => number.to_string(),
        Some(crate::compiler::records::AttrKind::Flag(flag)) => flag.to_string(),
        None => panic!("`{name}` is not recorded on <{}>", service.tag),
    }
}

pub(super) const OLED: &str = "# espforge\n\
        \x20 <project name=\"oled\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
        # devices\n\
        \x20 <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />\n\
        # services\n";

/// A composite and its companion: one spec element, two devices.
pub(super) const COMPOSED_DRIVERS: &str = r##"
driver "panel" {
    format_version 2
    summary "Panel with a touch companion"
    category "display"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "spi" { }
    pin "dc" direction="output"
    pin "touch_cs" direction="output"
    pin "touch_irq" direction="input" pull="up"
    compose "touch" {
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
    example "minimal" #"<panel id="tft" bus="$spi2" cs="9" dc="$gpio4" />"#
}

driver "touch" {
    format_version 2
    summary "Touch controller"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }
    bus "spi" { }
    pin "irq" direction="input" pull="up"
    codegen {
        feature "touch"
        runtime "blocking" {
            type "touch::Touch"
            constructor "touch::Touch::new({bus_device}, {cs_pin}, {irq}, {init})"
        }
        map "init" {
            "boot" { expr "touch::Init::Boot" }
            "deferred" { expr "touch::Init::Deferred" }
        }
    }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<touch id="t" bus="$spi2" cs="10" irq="$gpio5" />"#
}
"##;

pub(super) const COMPOSED: &str = "# espforge\n\
        \x20 <project name=\"panel\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" />\n\
        \x20 <gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />\n\
        \x20 <gpio id=\"gpio5\" pin=\"5\" direction=\"output\" />\n\
        \x20 <gpio id=\"gpio10\" pin=\"10\" direction=\"input\" />\n\
        # devices\n\
        \x20 <panel id=\"tft\" bus=\"$spi2\" cs=\"9\" dc=\"$gpio4\" touch_cs=\"$gpio5\" touch_irq=\"$gpio10\" />\n\
        # services\n";

pub(super) fn lower_composed() -> Result<TestBoard, Vec<Diagnostic>> {
    let session = Session::compose(&[(
        "test/composed.kdl".to_string(),
        COMPOSED_DRIVERS.to_string(),
    )])
    .expect("the fixture drivers load");
    let parsed = parse_espf(COMPOSED);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    lower_raw(
        meta(),
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .map(|lowered| lowered.board)
}

pub(super) const MODE_PROBE: &str = r##"
driver "mode_probe" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "mode-crate" {
        version "1.0.0"
        features "blocking"
        async_features "async"
        default_features #false
        async_default_features #true
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x40" allowed="0x08..=0x77" }
    codegen {
        map "delay" { "runtime" { expr "espforge_runtime::Delay::new()" } }
        runtime "blocking" {
            type "mode_crate::Probe<espforge_runtime::BlockingI2cEndpoint, espforge_runtime::Delay>"
            constructor "mode_crate::Probe::new({bus_device}, {address}, {delay})"
            endpoint "espforge_runtime::BlockingI2cEndpoint"
        }
        runtime "async" {
            type "mode_crate::AsyncProbe<espforge_runtime::AsyncI2cBus, espforge_runtime::Delay>"
            constructor "mode_crate::AsyncProbe::new({bus_device}, {address}, {delay})"
            endpoint "espforge_runtime::AsyncI2cBus"
        }
    }
    attr "delay" kind="choice" default="runtime" { choices "runtime" }
    example "minimal" #"<mode_probe id="probe" bus="$i2c0" address="0x40" />"#
}
"##;

/// A blocking-only driver of the same crate as [`MODE_PROBE`], so one project
/// can name both halves of the crate.
pub(super) const MODE_BLOCKING: &str = r##"
driver "mode_blocking" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "mode-crate" {
        version "1.0.0"
        features "blocking"
        async_features "async"
        default_features #false
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x42" allowed="0x08..=0x77" }
    codegen {
        runtime "blocking" {
            type "mode_crate::Blocking<espforge_runtime::BlockingI2cEndpoint>"
            constructor "mode_crate::Blocking::new({bus_device}, {address})"
        }
    }
    example "minimal" #"<mode_blocking id="plain" bus="$i2c0" address="0x42" />"#
}
"##;

pub(super) const SHARED_BLOCKING: &str = r##"
driver "shared_blocking" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "shared-crate" {
        version "1.0.0"
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x40" allowed="0x08..=0x77" }
    codegen {
        runtime "blocking" {
            type "shared_crate::Blocking"
            constructor "shared_crate::Blocking::new({bus_device}, {address})"
        }
    }
    example "minimal" #"<shared_blocking id="a" bus="$i2c0" address="0x40" />"#
}
"##;

pub(super) const SHARED_ASYNC: &str = r##"
driver "shared_async" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "shared-crate" {
        version "1.0.0"
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x41" allowed="0x08..=0x77" }
    codegen {
        runtime "async" {
            type "shared_crate::Async"
            constructor "shared_crate::Async::new({bus_device}, {address})"
            endpoint "espforge_runtime::AsyncI2cBus"
        }
    }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<shared_async id="b" bus="$i2c0" address="0x41" init="deferred" />"#
}
"##;

pub(super) const TFT: &str = "# espforge\n\
        \x20 <project name=\"tft\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" mode=\"0\" />\n\
        \x20 <gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />\n\
        \x20 <gpio id=\"gpio5\" pin=\"5\" direction=\"output\" />\n\
        \x20 <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n\
        # devices\n\
        \x20 <ili9341 id=\"tft\" bus=\"$spi2\" cs=\"9\" dc=\"$gpio4\" reset=\"$gpio5\" backlight=\"$gpio6\" rotation=\"90\" />\n\
        # services\n";

pub(super) const UART_PROBE_BLOCKING: &str = r##"
        driver "uart_probe" {
            format_version 2
            summary "test"
            category "sensor"
            bus "uart"
            codegen {
                feature "uart-probe"
                runtime "blocking" {
                    type "test::UartProbe"
                    constructor "test::UartProbe::new({bus_device})"
                }
            }
            example "minimal" #"<uart_probe id="probe" bus="$uart1" />"#
        }
    "##;

pub(super) const UART_PROBE_ASYNC: &str = r##"
        driver "uart_probe" {
            format_version 2
            summary "test"
            category "sensor"
            bus "uart"
            codegen {
                feature "uart-probe"
                runtime "async" {
                    type "test::UartProbe"
                    constructor "test::UartProbe::new({bus_device})"
                }
            }
            attr "init" kind="choice" default="boot" {
                choices "boot" "deferred"
            }
            example "minimal" #"<uart_probe id="probe" bus="$uart1" />"#
        }
    "##;

/// Lower one UART probe project against a probe manifest.
pub(super) fn lower_uart_probe(
    manifest: &str,
    devices: &str,
) -> Result<TestBoard, Vec<Diagnostic>> {
    let session = Session::compose(&[("uart-probe.schema.kdl".to_string(), manifest.to_string())])
        .expect("the probe schema loads");
    let src = format!(
        "# espforge\n\
             \x20 <project name=\"probe\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <uart id=\"uart1\" tx=\"6\" rx=\"5\" />\n\
             # devices\n\
             {devices}\
             # services\n"
    );
    let parsed = parse_espf(&src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    lower_raw(
        meta(),
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .map(|lowered| lowered.board)
}

/// A dual-bus driver picks the recipe its `bus=` reference names: the
/// other transport's attributes and Cargo features are not part of that
/// build.
pub(super) const DUAL_PROBE: &str = r##"
driver "dual_probe" {
    format_version 2
    summary "Dual-bus probe"
    category "sensor"
    dependency "embedded-graphics" { version "0.8.1" }

    transport "i2c" {
        bus { address default="0x76" }
        codegen {
            fallible #false
            runtime "blocking" {
                type "dual::i2c::Dual"
                constructor "dual::i2c::Dual::new({bus_device}, {address})"
            }
        }
        dependency "embedded-graphics" { features "i2c" }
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
        dependency "embedded-graphics" { features "spi" }
    }

    example "i2c" #"<dual_probe id="p" bus="$i2c0" />"#
    example "spi" #"<dual_probe id="p" bus="$spi2" cs="10" />"#
}
"##;

pub(super) fn lower_dual_probe(
    peripherals: &str,
    device: &str,
) -> Result<TestBoard, Vec<Diagnostic>> {
    let session =
        Session::compose(&[("dual-probe.schema.kdl".to_string(), DUAL_PROBE.to_string())])
            .expect("the probe schema loads");
    let src = format!(
        "# espforge\n\
             \x20 <project name=\"probe\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             {peripherals}\
             # devices\n\
             {device}\
             # services\n"
    );
    let parsed = parse_espf(&src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    lower_raw(
        meta(),
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .map(|lowered| lowered.board)
}

// ---- WS-D: the chip's pin table ----
/// One `<gpio>` and one `<led>` that claims it, so the pin rules are the
/// only thing a test has to change.
pub(super) const LED_ON_PIN: &str = "# espforge\n\
        \x20 <project name=\"pins\" />\n\
        \x20 <chip type=\"esp32\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio34\" pin=\"34\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio34\" />\n\
        # services\n";
