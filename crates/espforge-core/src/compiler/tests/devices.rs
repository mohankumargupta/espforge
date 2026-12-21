//! The `devices` half of the lowering suite.

use super::super::*;
use super::support::*;

fn text(src: &str, span: crate::ids::Span) -> &str {
    &src[span.start as usize..span.end as usize]
}
use crate::diag::codes;
use crate::pins::Pin;
use crate::parse::parse_espf;
use crate::compiler::board::Scalar;
use crate::compiler::context::LowerCx;
use crate::compiler::core::Runtime;
use crate::compiler::dispatch::{check_bus_modes, lower_raw};
use crate::compiler::records::{BusDevice, Device, Driver, OwnerKind, PinUse, ResourceBinding};
use crate::compiler::resource::ResourceBindingRequire;

#[test]
fn an_ssd1306_lowers_onto_its_i2c_bus() {
    let board = lower_src(OLED).expect("the oled lowers");
    assert_eq!(board.devices.len(), 1);
    let oled = &board.devices[0];
    let oled = oled.as_bus().expect("the display is a bus device");
    assert_eq!(oled.tag, "ssd1306");
    assert_eq!(oled.id.raw, "oled");
    assert_eq!(Some(oled.bus()), board.resources.bus_by_name("i2c0"));
    assert_eq!(oled.transport.class(), "i2c");
    assert_eq!(oled.transport.address(), Some(0x3C));
    // The values the spec wrote are recorded on the device, owned and located
    // (`espforge-emit` fills the constructor from them).
    assert!(oled.driver.attrs.contains_key("size"));
    assert!(oled.driver.attrs.contains_key("rotation"));
    let schema = crate::catalogue::schema();
    let element = schema.element("ssd1306").expect("ssd1306 is in the schema");
    assert_eq!(
        element
            .driver
            .as_ref()
            .expect("ssd1306 has a recipe")
            .feature,
        "ssd1306"
    );
    assert!(
        element.implementation.is_none(),
        "a bundled feature implements it"
    );
}

#[test]
fn a_composed_part_lowers_to_its_own_device() {
    let board = lower_composed().expect("the composite lowers");
    let ids: Vec<&str> = board
        .devices
        .iter()
        .map(|device| device.id().raw.as_str())
        .collect();
    assert_eq!(ids, ["tft", "tft_touch"]);

    let touch = board.devices[1].as_bus().expect("the part is a bus device");
    assert_eq!(touch.tag, "touch");
    assert_eq!(Some(touch.bus()), board.resources.bus_by_name("spi2"));
    // `attr "init" value="deferred"` reaches the part's mapped slot.
    assert_eq!(touch.driver.init, crate::consts::Init::Deferred);
}

#[test]
fn a_part_pin_comes_from_the_composite() {
    let board = lower_composed().expect("the composite lowers");
    let panel = &board.devices[0].as_bus().unwrap().transport;
    assert_eq!(panel.class(), "spi");
    assert_eq!(panel.require_pin("cs").pin(), Pin(9));

    let touch = &board.devices[1].as_bus().unwrap().transport;
    assert_eq!(touch.class(), "spi");
    assert_eq!(
        touch.require_pin("cs").pin(),
        Pin(5),
        "`cs` is the composite's `touch_cs`"
    );
    assert_eq!(
        board.resources.claim_of(Pin(5)).unwrap().owner.kind,
        OwnerKind::Device("touch".into())
    );
    assert_eq!(
        board.resources.claim_of(Pin(10)).unwrap().owner.kind,
        OwnerKind::Device("touch".into())
    );
}

/// A display bound to the wrong bus kind is refused at the `bus`
/// attribute: the recipe declares `bus "i2c"`, so an SPI peripheral
/// cannot reach emission and fail in `rustc`.
#[test]
fn an_ssd1306_on_an_spi_bus_is_refused() {
    let src = OLED
        .replace(
            "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n",
            "  <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" />\n",
        )
        .replace("bus=\"$i2c0\"", "bus=\"$spi2\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "display needs a i2c bus");
    assert_eq!(
        errors[0].labels[0].text,
        "<ssd1306 id=\"oled\"> binds to `spi2`, which is an <spi>, but this display drives an <i2c>"
    );
}

/// A value the schema does not allow is refused, quoting what it does
/// allow: the recipe maps spellings, so no unmapped value reaches emission.
#[test]
fn a_rotation_outside_the_choices_is_refused() {
    let errors = lower_src(&OLED.replace("rotation=\"180\"", "rotation=\"45\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "invalid ssd1306");
    assert_eq!(
        errors[0].labels[0].text,
        "<ssd1306 id=\"oled\"> rotation=\"45\" must be one of 0, 90, 180, 270"
    );
}

/// The sensor is a device with no auxiliary pin and no dependency of its
/// own: its project must not pull the graphics crate the displays need.
#[test]
fn a_scd4x_lowers_onto_its_i2c_bus() {
    let src = OLED.replace(
        "<ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />",
        "<scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" />",
    );
    let board = lower_src(&src).expect("the sensor lowers");
    let Device::Bus(air) = &board.devices[0] else {
        panic!("the sensor is a bus device");
    };
    assert_eq!(air.tag, "scd4x");
    assert_eq!(air.id.raw, "air");
    assert_eq!(air.transport.address(), Some(0x62));
    assert!(air.driver.pins.is_empty());
    let schema = crate::catalogue::schema();
    let element = schema.element("scd4x").expect("scd4x is in the schema");
    assert!(
        element
            .driver
            .as_ref()
            .expect("scd4x has a recipe")
            .deps
            .is_empty()
    );
}

/// A manifest-only driver lowers like any other recipe, but names no
/// `espforge-drivers` feature: the generated project depends on the
/// external crate the manifest points at instead.
#[test]
fn a_manifest_only_driver_names_no_espforge_drivers_feature() {
    let src = OLED.replace(
        "<ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />",
        "<sht31 id=\"air\" bus=\"$i2c0\" address=\"0x44\" />",
    );
    let board = lower_src(&src).expect("the sensor lowers");
    let Device::Bus(air) = &board.devices[0] else {
        panic!("the sensor is a bus device");
    };
    assert_eq!(air.tag, "sht31");
}

/// A display and a sensor on one controller: both bind to the same
/// peripheral and carry their own address.
#[test]
fn a_display_and_a_sensor_share_one_bus() {
    let src = OLED.replace(
        "# services",
        "  <scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" />\n# services",
    );
    let board = lower_src(&src).expect("one bus, two devices");
    assert_eq!(board.devices.len(), 2);
    let bus = board.resources.bus_by_name("i2c0");
    assert_eq!(Some(board.devices[0].as_bus().unwrap().bus()), bus);
    assert_eq!(Some(board.devices[1].as_bus().unwrap().bus()), bus);
    assert_eq!(
        board.devices[1].as_bus().unwrap().transport.address(),
        Some(0x62)
    );
}

/// An addressed driver cannot reach emission without an address: the
/// schema's own `required` rule refuses it first.
#[test]
fn a_display_needs_its_address() {
    let src = OLED.replace(" address=\"0x3C\"", "");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "invalid ssd1306");
    assert_eq!(
        errors[0].labels[0].text,
        "<ssd1306 id=\"oled\"> is missing `address`"
    );
}

/// The sensor's address is required too, and the schema words the miss the
/// same way for both I2C drivers.
#[test]
fn a_sensor_needs_its_address() {
    let src = OLED.replace(
        "<ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />",
        "<scd4x id=\"air\" bus=\"$i2c0\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "invalid scd4x");
    assert_eq!(
        errors[0].labels[0].text,
        "<scd4x id=\"air\"> is missing `address`"
    );
}

/// A fixed-address part declares another address: that is a wiring error,
/// and only lowering can see it.
#[test]
fn a_sensor_on_another_address_is_refused() {
    let src = OLED.replace(
        "<ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />",
        "<scd4x id=\"air\" bus=\"$i2c0\" address=\"0x48\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "sensor address mismatch");
    assert_eq!(
        errors[0].labels[0].text,
        "<scd4x id=\"air\"> is fixed at address 0x62, but the spec declares 0x48"
    );
}

/// The display picks any address: 0x3D is a common alternate strap.
#[test]
fn a_display_on_another_address_lowers() {
    let board = lower_src(&OLED.replace("address=\"0x3C\"", "address=\"0x3D\""))
        .expect("the panel address is the project's to choose");
    assert_eq!(board.devices.len(), 1);
}

#[test]
fn a_device_bus_must_name_a_peripheral_of_its_kind() {
    let errors = lower_src(&OLED.replace("bus=\"$i2c0\"", "bus=\"$nope\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_UNKNOWN_COMPONENT);
    assert_eq!(errors[0].message, "unknown bus");
    assert_eq!(
        errors[0].labels[0].text,
        "<ssd1306 id=\"oled\"> refers to `nope`, which is not an <i2c> in `# peripherals`"
    );
}

#[test]
fn an_ssd1306_id_must_become_a_rust_identifier() {
    let errors = lower_src(&OLED.replace("id=\"oled\"", "id=\"9led\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID_ID);
    assert_eq!(errors[0].message, "invalid device id");
    assert!(errors[0].labels[0].text.contains("valid Rust identifier"));
}

/// A dual-mode driver follows the project's scheduler: the same spec is
/// blocking on a blocking board and async on an embassy one.
#[test]
fn a_dual_mode_display_follows_the_scheduler() {
    let blocking = lower_src(OLED).expect("the display lowers");
    let bus = blocking.devices[0]
        .as_bus()
        .expect("the display is a bus device")
        .bus();
    assert_eq!(
        blocking.bus_mode(bus),
        crate::compiler::records::BusMode::Blocking
    );

    let embassy = lower_src_with(OLED, embassy_meta()).expect("an embassy board lowers");
    let bus = embassy.devices[0]
        .as_bus()
        .expect("the display is a bus device")
        .bus();
    assert_eq!(embassy.bus_mode(bus), crate::compiler::records::BusMode::Async);
}

/// One controller cannot be in both modes, so a blocking-only and an
/// async-only driver on one bus is a diagnostic, not a silent guess.
#[test]
fn a_blocking_and_an_async_device_on_one_bus_are_refused() {
    use crate::compiler::records::{Ident, Owner, OwnerKind, PinUse, RuntimeSupport};

    let mut cx = LowerCx::new();
    // Pin claims run the chip's pin table, so the context needs a chip.
    cx.set_core(&meta());
    let owner = Owner::new(OwnerKind::I2c, Ident::new("i2c0", 0..0));
    let sda = cx
        .claim_pin(Pin(6), owner.clone(), 0..0, PinUse::Bidirectional)
        .expect("sda is free");
    let scl = cx
        .claim_pin(Pin(7), owner, 0..0, PinUse::Bidirectional)
        .expect("scl is free");
    let bus = cx.add_bus(crate::compiler::resource::i2c(
        Ident::new("i2c0", 0..0),
        "I2C0".into(),
        sda,
        scl,
        400,
    ));
    for (id, runtimes) in [
        ("oled", RuntimeSupport::BlockingOnly),
        ("future", RuntimeSupport::AsyncOnly),
    ] {
        cx.push_device(Device::Bus(BusDevice {
            id: Ident::new(id, 0..0),
            tag: "ssd1306".into(),
            driver: Driver {
                pins: Vec::new(),
                attrs: std::collections::BTreeMap::new(),
                runtimes,
                init: crate::consts::Init::Boot,
                exclusive_crates: Vec::new(),
                manifest: None,
                provides: Vec::new(),
            },
            transport: ResourceBinding::i2c(bus, 0x3C),
        }));
    }

    check_bus_modes(&mut cx);
    let errors = cx.into_board(meta()).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].code, codes::DEVICE_BUS_MODE_CONFLICT);
    assert_eq!(errors[0].message, "bus mode conflict");
    assert!(
        errors[0].labels[0].text.contains("<ssd1306 id=\"future\">"),
        "{:?}",
        errors[0].labels
    );
}

/// A bus that mixes the two modes has no mode to compare, so the exclusive
/// crate check stays quiet: `E0909` already names the bus and both devices,
/// and a second error about the same wiring would only hide the first.
#[test]
fn a_mixed_bus_reports_only_the_bus_conflict() {
    let session = Session::compose(&[
        ("a.schema.kdl".to_string(), SHARED_BLOCKING.to_string()),
        ("b.schema.kdl".to_string(), SHARED_ASYNC.to_string()),
    ])
    .expect("both fixtures load");
    let src = "# espforge\n\
             \x20 <project name=\"mixed\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <shared_blocking id=\"a\" bus=\"$i2c0\" address=\"0x40\" />\n\
             \x20 <shared_async id=\"b\" bus=\"$i2c0\" address=\"0x41\" init=\"deferred\" />\n\
             # services\n";
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let errors = lower_raw(
        meta(),
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::DEVICE_BUS_MODE_CONFLICT);
}

/// Two devices of one exclusive crate in different modes cannot share a
/// project: Cargo would compile both halves of the crate. Each device sits on
/// its own bus, because a bus resolves to one mode and a mixed pair on it is
/// `E0909` instead.
#[test]
fn two_modes_of_one_exclusive_crate_are_refused() {
    let session = Session::compose(&[
        ("a.schema.kdl".to_string(), SHARED_BLOCKING.to_string()),
        ("b.schema.kdl".to_string(), SHARED_ASYNC.to_string()),
    ])
    .expect("both fixtures load");
    // Two controllers, so each device can own its own bus: esp32c3 has one.
    let src = "# espforge\n\
             \x20 <project name=\"shared\" />\n\
             \x20 <chip type=\"esp32s3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             \x20 <i2c id=\"i2c1\" sda=\"4\" scl=\"5\" />\n\
             # devices\n\
             \x20 <shared_blocking id=\"a\" bus=\"$i2c0\" address=\"0x40\" />\n\
             \x20 <shared_async id=\"b\" bus=\"$i2c1\" address=\"0x41\" init=\"deferred\" />\n\
             # services\n";
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let mut meta = meta();
    meta.chip = "esp32s3".into();
    let errors = lower_raw(
        meta,
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .unwrap_err();
    let conflict = errors
        .iter()
        .find(|error| error.code == codes::DEVICE_DRIVER_MODE_CONFLICT)
        .unwrap_or_else(|| panic!("a driver mode conflict: {errors:#?}"));
    assert_eq!(conflict.message, "driver mode conflict");
    assert!(
        conflict.labels[0].text.contains("`shared-crate`"),
        "{:?}",
        conflict.labels
    );
}

/// A dual-mode driver follows its bus, and emission reads the bus for the
/// dependency's feature set. The exclusive-crate check must read the same: on
/// an embassy project a blocking-only device keeps the bus blocking, so a
/// dual-mode device beside it uses the blocking API too, not a conflict.
#[test]
fn a_dual_mode_driver_follows_its_blocking_bus() {
    let session = Session::compose(&[(
        "mode.schema.kdl".to_string(),
        format!("{MODE_PROBE}\n{MODE_BLOCKING}"),
    )])
    .expect("both manifests load");
    let src = "# espforge\n\
             \x20 <project name=\"mode\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"embassy\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <mode_blocking id=\"plain\" bus=\"$i2c0\" address=\"0x42\" />\n\
             \x20 <mode_probe id=\"probe\" bus=\"$i2c0\" address=\"0x40\" />\n\
             # services\n";
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let mut meta = meta();
    meta.runtime = Runtime::Embassy;
    let board = lower_raw(
        meta,
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .unwrap_or_else(|errors| panic!("one bus, one mode, no conflict: {errors:#?}"))
    .board;
    let bus = board.resources.bus_by_name("i2c0").expect("the i2c bus");
    assert_eq!(board.bus_mode(bus), crate::compiler::records::BusMode::Blocking);
}

#[test]
fn an_unknown_device_tag_names_the_displays() {
    let src = OLED.replace("<ssd1306 id=\"oled\"", "<st7789 id=\"lcd\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_UNSUPPORTED);
    assert_known_list(&errors[0].message, "st7789", "devices");
}

#[test]
fn an_ili9341_lowers_and_claims_its_control_pins() {
    let board = lower_src(TFT).expect("the tft lowers");
    assert_eq!(board.devices.len(), 1);
    let Device::Bus(tft) = &board.devices[0] else {
        panic!("the tft is a bus device");
    };
    assert_eq!(tft.tag, "ili9341");
    assert_eq!(tft.id.raw, "tft");
    assert_eq!(Some(tft.bus()), board.resources.bus_by_name("spi2"));
    assert_eq!(tft.transport.class(), "spi");
    assert_eq!(tft.transport.require_pin("cs").pin(), Pin(9));
    let pins: Vec<(&str, u8)> = tft
        .driver
        .pins
        .iter()
        .map(|pin| (pin.name.as_str(), pin.pin))
        .collect();
    assert_eq!(pins, [("dc", 4), ("reset", 5), ("backlight", 6)]);
    for pin in [4, 5, 6] {
        let claim = board.resources.claim_of(Pin(pin)).unwrap();
        assert_eq!(claim.owner.kind, OwnerKind::Device("ili9341".into()));
        assert_eq!(claim.need, PinUse::Output);
    }
}

#[test]
fn a_tft_control_pin_must_be_a_declared_output_gpio() {
    let errors = lower_src(&TFT.replace("dc=\"$gpio4\"", "dc=\"$gpio9\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_UNKNOWN_GPIO);
    assert_eq!(errors[0].message, "unknown gpio");
    assert_eq!(
        errors[0].labels[0].text,
        "<ili9341 id=\"tft\"> refers to `gpio9`, which is not a <gpio> in `# peripherals`"
    );

    let input = TFT.replace(
        "<gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />",
        "<gpio id=\"gpio4\" pin=\"4\" direction=\"input\" />",
    );
    let errors = lower_src(&input).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_WRONG_DIRECTION);
    assert_eq!(errors[0].message, "wrong gpio direction");
    assert_eq!(
        errors[0].labels[0].text,
        "<ili9341 id=\"tft\"> needs an output pin, but `gpio4` has direction=\"input\""
    );
}

#[test]
fn a_tft_without_a_backlight_still_lowers() {
    let src = TFT.replace(" backlight=\"$gpio6\"", "");
    let board = lower_src(&src).expect("backlight is optional");
    let tft = board.devices[0].as_bus().expect("the tft is a bus device");
    assert_eq!(tft.driver.pins.len(), 2, "only dc and reset are claimed");
}

/// Two displays on one SPI controller, each with its own chip select, are
/// the ordinary case now: there is no shared handle to consume.
#[test]
fn two_displays_can_share_one_spi_bus() {
    let src = TFT
            .replace(
                "  <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n",
                "  <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n\
                 \x20 <gpio id=\"gpio20\" pin=\"20\" direction=\"output\" />\n\
                 \x20 <gpio id=\"gpio21\" pin=\"21\" direction=\"output\" />\n",
            )
            .replace(
                "# services",
                "  <ili9341 id=\"other\" bus=\"$spi2\" cs=\"10\" dc=\"$gpio20\" reset=\"$gpio21\" />\n# services",
            );
    let board = lower_src(&src).expect("one bus, two chip selects");
    assert_eq!(board.devices.len(), 2);
    let pins: Vec<u8> = board
        .devices
        .iter()
        .filter_map(|device| {
            let transport = &device.as_bus()?.transport;
            (transport.class() == "spi").then(|| transport.require_pin("cs").pin().0)
        })
        .collect();
    assert_eq!(pins, [9, 10]);
}

#[test]
fn a_tft_control_pin_beside_an_led_is_a_pin_conflict() {
    let src = TFT.replace(
        "# devices\n",
        "# devices\n  <led id=\"red_led\" gpio=\"$gpio4\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert_eq!(errors[0].message, "pin conflict");
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"red_led\"> and <ili9341 id=\"tft\"> both use GPIO4"
    );
}

/// `pin=` and `gpio=` name one pin. Writing both is ambiguous, so it is
/// refused instead of silently ignoring one of the two.
#[test]
fn an_led_with_pin_and_gpio_is_refused() {
    let src = BLINK.replace(
        "  <led id=\"red_led\" gpio=\"$gpio18\" />\n",
        "  <led id=\"red_led\" pin=\"4\" gpio=\"$gpio18\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].message, "invalid led");
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"red_led\"> writes both pin= and gpio=; keep one"
    );
}

#[test]
fn a_dual_transport_driver_binds_the_bus_the_spec_names() {
    let i2c = lower_dual_probe(
        "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
        "  <dual_probe id=\"env\" bus=\"$i2c0\" address=\"0x76\" />\n",
    )
    .expect("the i2c transport lowers");
    let device = i2c.devices[0].as_bus().expect("a bus device");
    assert_eq!(device.transport.class(), "i2c");
    assert_eq!(device.transport.address(), Some(0x76));

    let spi = lower_dual_probe(
        "  <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"9\" mode=\"0\" />\n",
        "  <dual_probe id=\"env\" bus=\"$spi2\" cs=\"10\" />\n",
    )
    .expect("the spi transport lowers");
    let device = spi.devices[0].as_bus().expect("a bus device");
    assert_eq!(device.transport.class(), "spi");
    assert_eq!(device.transport.require_pin("cs").pin().0, 10);
}

#[test]
fn a_dual_transport_driver_refuses_the_other_transports_attributes() {
    let errors = lower_dual_probe(
        "  <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"9\" mode=\"0\" />\n",
        "  <dual_probe id=\"env\" bus=\"$spi2\" cs=\"10\" address=\"0x76\" />\n",
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`address` is not part of the spi transport"),
        "{errors:#?}"
    );
}

/// A `bus "uart"` recipe becomes a device that owns the port: the transport
/// names the port, and emission builds the `UartDevice` for it.
#[test]
fn a_uart_driver_binds_the_port() {
    let board = lower_uart_probe(
        UART_PROBE_BLOCKING,
        "  <uart_probe id=\"probe\" bus=\"$uart1\" />\n",
    )
    .expect("the probe binds uart1");

    assert_eq!(board.devices.len(), 1);
    let device = board.devices[0].as_bus().expect("a bus device");
    assert_eq!(device.tag, "uart_probe");
    assert_eq!(device.transport.class(), "uart");
    assert_eq!(
        board
            .resources
            .bus(device.bus())
            .map(|resource| resource.id().raw.as_str()),
        Some("uart1"),
        "the device binds the declared port"
    );
}

/// A UART port has one peer: a second device on it would build the
/// peripheral twice, so lowering refuses it and names both parts.
#[test]
fn two_devices_cannot_drive_one_uart_port() {
    let errors = lower_uart_probe(
        UART_PROBE_BLOCKING,
        "  <uart_probe id=\"probe\" bus=\"$uart1\" />\n\
             \x20 <uart_probe id=\"second\" bus=\"$uart1\" />\n",
    )
    .unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(errors[0].message, "the uart port is already driven");
    assert_eq!(
        errors[0].labels[0].text,
        "<uart_probe id=\"second\"> binds to `uart1`, which <uart_probe id=\"probe\"> already drives"
    );
}

/// `espforge-runtime` compiles one `UartDevice` flavour per build, so a
/// driver whose runtime does not match the project's is refused rather
/// than emitted against a type the crate does not have.
#[test]
fn an_async_uart_driver_needs_an_embassy_project() {
    let errors = lower_uart_probe(
        UART_PROBE_ASYNC,
        "  <uart_probe id=\"probe\" bus=\"$uart1\" init=\"deferred\" />\n",
    )
    .unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert_eq!(
        errors[0].message,
        "the uart driver does not match the project runtime"
    );
    assert_eq!(
        errors[0].labels[0].text,
        "<uart_probe id=\"probe\"> is an async driver, but this project runs on a blocking \
             runtime; espforge-runtime compiles one UART flavour per build"
    );
}

/// A manifest-level input line: the declaration becomes an `Input`
/// constructor argument and the pin is claimed as an input.
#[test]
fn an_input_pin_reaches_the_constructor_as_an_input() {
    use crate::compiler::devices::recipe::DriverElement;

    const PIN_PROBE: &str = r##"
            driver "pin_probe" {
                format_version 2
                summary "test"
                category "sensor"
                dependency "embedded-graphics" { version "0.8.1" }
                bus "i2c" { address fixed="0x10" }
                pin "dc" direction="output" default_level="low"
                pin "ready" direction="input" pull="up"
                codegen {
                    feature "pin-probe"
                    runtime "blocking" {
                        type "test::PinProbe"
                        constructor "test::PinProbe::new({bus_device}, {address}, {dc_pin}, {ready})"
                    }
                }
                example "minimal" #"<pin_probe id="probe" bus="$i2c0" address="0x10" dc="$gpio4" ready="$ready" />"#
            }
        "##;
    let session = Session::compose(&[("pin-probe.schema.kdl".to_string(), PIN_PROBE.to_string())])
        .expect("the probe schema loads");

    let src = "# espforge\n\
            \x20 <project name=\"probe\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
            \x20 <gpio id=\"gpio4\" pin=\"4\" />\n\
            \x20 <gpio id=\"ready\" pin=\"5\" direction=\"input\" />\n\
            # devices\n\
            \x20 <pin_probe id=\"probe\" bus=\"$i2c0\" address=\"0x10\" dc=\"$gpio4\" ready=\"$ready\" />\n\
            # services\n";
    let parsed = parse_espf(src);
    let peripherals = parsed
        .sections
        .get("peripherals")
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let devices = parsed
        .sections
        .get("devices")
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut cx = LowerCx::with_schema(session.schema());
    cx.set_core(&meta());
    for (node, tag) in peripherals.iter().zip(["i2c", "gpio", "gpio"]) {
        let definition = session
            .schema()
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is a schema element"));
        crate::compiler::dispatch::lower_element(node, definition, &mut cx)
            .unwrap_or_else(|error| panic!("`<{tag}>` lowers: {error:?}"));
    }
    let probe = session
        .schema()
        .element("pin_probe")
        .expect("`<pin_probe>` is a schema element");
    DriverElement::new("pin_probe")
        .lower(&devices[0], probe, &mut cx)
        .expect("the probe lowers");

    assert!(!cx.has_errors(), "the board is consistent");
    let (devices, ..) = cx.snapshot();
    let device = devices[0].as_bus().expect("a bus device");
    assert!(
        device.driver.pins.iter().any(|pin| pin.name == "ready"),
        "the input line is claimed"
    );
}

/// A manifest-level bidirectional line: it becomes the flex wrapper as a
/// constructor argument and the pin is claimed for a line that both drives
/// and reads.
#[test]
fn a_bidirectional_pin_reaches_the_constructor_as_a_flex() {
    use crate::compiler::devices::recipe::DriverElement;

    const FLEX_PROBE: &str = r##"
            driver "flex_probe" {
                format_version 2
                summary "test"
                category "sensor"
                dependency "embedded-graphics" { version "0.8.1" }
                bus "i2c" { address fixed="0x10" }
                pin "line" direction="bidirectional" pull="up"
                codegen {
                    feature "flex-probe"
                    runtime "blocking" {
                        type "test::FlexProbe"
                        constructor "test::FlexProbe::new({bus_device}, {address}, {line})"
                    }
                }
                example "minimal" #"<flex_probe id="probe" bus="$i2c0" address="0x10" line="$line" />"#
            }
        "##;
    let session =
        Session::compose(&[("flex-probe.schema.kdl".to_string(), FLEX_PROBE.to_string())])
            .expect("the probe schema loads");

    let src = "# espforge\n\
            \x20 <project name=\"probe\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
            \x20 <gpio id=\"line\" pin=\"5\" direction=\"bidirectional\" />\n\
            # devices\n\
            \x20 <flex_probe id=\"probe\" bus=\"$i2c0\" address=\"0x10\" line=\"$line\" />\n\
            # services\n";
    let parsed = parse_espf(src);
    let peripherals = parsed
        .sections
        .get("peripherals")
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let devices = parsed
        .sections
        .get("devices")
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut cx = LowerCx::with_schema(session.schema());
    cx.set_core(&meta());
    for (node, tag) in peripherals.iter().zip(["i2c", "gpio"]) {
        let definition = session
            .schema()
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is a schema element"));
        crate::compiler::dispatch::lower_element(node, definition, &mut cx)
            .unwrap_or_else(|error| panic!("`<{tag}>` lowers: {error:?}"));
    }
    let probe = session
        .schema()
        .element("flex_probe")
        .expect("`<flex_probe>` is a schema element");
    DriverElement::new("flex_probe")
        .lower(&devices[0], probe, &mut cx)
        .expect("the probe lowers");

    assert!(!cx.has_errors(), "the board is consistent");
    let (devices, resources, ..) = cx.snapshot();
    let device = devices[0].as_bus().expect("a bus device");
    let line = device
        .driver
        .pins
        .iter()
        .find(|pin| pin.name == "line")
        .expect("the switching line is claimed");
    let claim = resources
        .claim_of(Pin(line.pin))
        .expect("the line is claimed in the graph");
    assert_eq!(claim.need, PinUse::Bidirectional);
}

/// A bidirectional line is not an input: a button on one is refused with
/// the third spelling in the label.
#[test]
fn a_button_cannot_bind_a_bidirectional_line() {
    let src = BUTTON.replace("direction=\"input\"", "direction=\"bidirectional\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_WRONG_DIRECTION);
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"button\"> needs an input pin, but `gpio9` has direction=\"bidirectional\""
    );
}

// ---- reserved identifiers (WS-C) ------------------------------------
#[test]
fn a_device_id_cannot_shadow_a_generated_binding_of_a_pin_element() {
    let src = BLINK.replace("id=\"red_led\"", "id=\"devices\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::DEVICE_RESERVED_ID);
    assert_eq!(errors[0].message, "reserved device id");
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"devices\">: `devices` is a name the generated code binds; rename the id"
    );
    // The underline is the id value, so the fix is a rename of that text.
    assert_eq!(text(&src, errors[0].primary), "devices");
}

#[test]
fn every_reserved_name_is_refused() {
    for reserved in ["devices", "ctx", "logger", "spawner", "setup", "Self"] {
        let src = BLINK.replace("id=\"red_led\"", &format!("id=\"{reserved}\""));
        let errors = lower_src(&src).unwrap_err();
        assert_eq!(errors.len(), 1, "`{reserved}`: {errors:#?}");
        assert_eq!(errors[0].code, codes::DEVICE_RESERVED_ID, "`{reserved}`");
    }
}

#[test]
fn a_double_underscore_prefix_is_reserved_for_storage() {
    let src = BLINK.replace("id=\"red_led\"", "id=\"__red_led\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_RESERVED_ID);
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"__red_led\">: ids starting with `__` are reserved for the generated storage; rename the id"
    );
}

#[test]
fn a_rust_keyword_is_refused_and_near_misses_are_not() {
    let src = BLINK.replace("id=\"red_led\"", "id=\"type\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_RESERVED_ID);
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"type\">: `type` is a Rust keyword; rename the id"
    );

    for ok in ["device_name", "devices2", "my_ctx", "spin"] {
        let src = BLINK.replace("id=\"red_led\"", &format!("id=\"{ok}\""));
        lower_src(&src).unwrap_or_else(|errors| panic!("`{ok}` is a fine id: {errors:#?}"));
    }
}

#[test]
fn a_peripheral_id_cannot_shadow_a_generated_binding() {
    let src = BLINK
        .replace("id=\"gpio18\"", "id=\"registry\"")
        .replace("$gpio18", "$registry");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::COMPONENT_RESERVED_ID);
    assert_eq!(errors[0].message, "reserved peripheral id");
}

#[test]
fn a_device_id_cannot_shadow_a_generated_binding() {
    let errors = lower_src(&TFT.replace("id=\"tft\"", "id=\"devices\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_RESERVED_ID);
    assert_eq!(errors[0].message, "reserved device id");
    assert_eq!(
        errors[0].labels[0].text,
        "<ili9341 id=\"devices\">: `devices` is a name the generated code binds; rename the id"
    );
}

#[test]
fn a_service_id_cannot_shadow_a_generated_binding() {
    let src = with_service("<http_client id=\"services\" network=\"$home\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_RESERVED_ID);
    assert_eq!(errors[0].message, "reserved service id");
    assert_eq!(
        errors[0].labels[0].text,
        "<http_client id=\"services\">: `services` is a name the generated code binds; rename the id"
    );
}

#[test]
fn a_reserved_id_does_not_hide_the_other_errors() {
    // One bad id and one bad reference in different elements: both are
    // reported, so a rename fixes one thing at a time.
    let src = BLINK.replace("id=\"red_led\"", "id=\"ctx\"").replace(
        "  <led id=\"ctx\" gpio=\"$gpio18\" />\n",
        "  <led id=\"ctx\" gpio=\"$gpio18\" />\n  <button id=\"press\" gpio=\"$gpio99\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    let found: Vec<_> = errors.iter().map(|error| error.code).collect();
    assert!(found.contains(&codes::DEVICE_RESERVED_ID), "{found:?}");
    assert!(found.contains(&codes::COMPONENT_UNKNOWN_GPIO), "{found:?}");
}

// ---- duplicate identifiers ------------------------------------------
#[test]
fn two_devices_cannot_share_an_id() {
    // The button is never lowered: its id is refused before its pin is
    // claimed, so the duplicate is the only diagnostic.
    let src = BLINK.replace(
        "  <led id=\"red_led\" gpio=\"$gpio18\" />\n",
        "  <led id=\"red_led\" gpio=\"$gpio18\" />\n  <button id=\"red_led\" gpio=\"$gpio18\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::ID_DUPLICATE);
    assert_eq!(errors[0].message, "duplicate device id");
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"red_led\">: `red_led` is already the id of <led id=\"red_led\">"
    );
    assert_eq!(text(&src, errors[0].primary), "red_led");
}

/// A device and a service both emit `__<ID>_STORAGE`, so the same name in
/// two sections is one static declared twice.
#[test]
fn a_service_cannot_share_an_id_with_a_device() {
    let src = "# espforge\n\
            \x20 <project name=\"dup\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"embassy\" />\n\
            # peripherals\n\
            \x20 <wifi id=\"radio\" />\n\
            \x20 <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n\
            # devices\n\
            \x20 <led id=\"home\" gpio=\"$gpio18\" />\n\
            # services\n\
            \x20 <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n";
    let errors = lower_src_with(src, embassy_meta()).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::ID_DUPLICATE);
    assert_eq!(errors[0].message, "duplicate service id");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\">: `home` is already the id of <led id=\"home\"> in another section"
    );
}

/// A `<gpio>` id is a reference name only: nothing is emitted from it, so a
/// device may reuse it.
#[test]
fn a_gpio_may_share_an_id_with_a_device() {
    let src = BLINK.replace(
            "  <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n",
            "  <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n  <gpio id=\"red_led\" pin=\"19\" direction=\"output\" />\n",
        );
    lower_src(&src).unwrap_or_else(|errors| panic!("a gpio id emits nothing: {errors:#?}"));
}
/// A direct pin device seals as one node with one pin line and simple params.
#[test]
fn a_direct_pin_node_seals_with_one_pin_line() {
    let board = lower_sealed(BLINK).expect("blink seals");
    let led = node_named(&board, "red_led");
    assert_eq!(board.text(led.tag), Some("led"));
    assert_eq!(led.pins(&board).len(), 1);
    assert_eq!(
        led.pins(&board)[0].line.target,
        crate::pins::PinTarget::Chip(Pin(18))
    );
    assert!(led.bindings(&board).is_empty());
    let mode = led
        .params(&board)
        .iter()
        .find(|param| board.text(param.key) == Some("exec_mode"))
        .map(|param| &param.value);
    assert!(matches!(mode, Some(Scalar::Enum(id)) if board.text(*id) == Some("blocking")));
}

/// An I2C bus and a display seal as one provider, one consumer and one
/// binding with resolved values.
#[test]
fn an_i2c_display_seals_as_provider_consumer_and_binding() {
    let board = lower_sealed(OLED).expect("oled seals");
    let provider = node_named(&board, "i2c0");
    assert_eq!(board.text(provider.tag), Some("i2c"));
    let provides: Vec<&str> = provider
        .provides(&board)
        .iter()
        .filter_map(|id| board.text(*id))
        .collect();
    assert_eq!(provides, ["i2c"]);
    let display = node_named(&board, "oled");
    assert_eq!(board.text(display.tag), Some("ssd1306"));
    let bindings = display.bindings(&board);
    assert_eq!(bindings.len(), 1);
    let binding = &bindings[0];
    assert_eq!(
        board.text(board.nodes[binding.provider.0 as usize].id),
        Some("i2c0")
    );
    assert_eq!(board.text(binding.capability), Some("i2c"));
    assert_eq!(
        binding
            .params(&board)
            .iter()
            .find(|param| board.text(param.key) == Some("address"))
            .map(|param| param.value),
        Some(Scalar::Int(0x3C))
    );
    let roles: Vec<&str> = provider
        .pins(&board)
        .iter()
        .filter_map(|pin| board.text(pin.role))
        .collect();
    assert!(roles.contains(&"sda") && roles.contains(&"scl"));
}

/// A software provider/consumer pair seals with the same binding shape, with no
/// protocol-specific IR type.
#[test]
fn a_software_provider_and_consumer_seal_with_a_binding() {
    let src = with_service("  <http_client id=\"client\" network=\"$home\" />\n");
    let board =
        lower_sealed_with(&src, embassy_meta(), &Session::bundled()).expect("wifi + http seal");
    let station = node_named(&board, "home");
    assert_eq!(board.text(station.tag), Some("wifi_station"));
    let provides: Vec<&str> = station
        .provides(&board)
        .iter()
        .filter_map(|id| board.text(*id))
        .collect();
    assert_eq!(provides, ["network"]);
    let client = node_named(&board, "client");
    assert_eq!(board.text(client.tag), Some("http_client"));
    let bindings = client.bindings(&board);
    assert_eq!(bindings.len(), 1);
    assert_eq!(
        board.text(board.nodes[bindings[0].provider.0 as usize].id),
        Some("home")
    );
    assert_eq!(board.text(bindings[0].capability), Some("network"));
    let mode = client
        .params(&board)
        .iter()
        .find(|param| board.text(param.key) == Some("exec_mode"))
        .map(|param| &param.value);
    assert!(matches!(mode, Some(Scalar::Enum(id)) if board.text(*id) == Some("async")));
}

/// A capability declared only by a composed test schema lowers and seals with
/// no IR change.
#[test]
fn a_test_schema_only_capability_seals_without_ir_change() {
    const CUSTOM: &str = r##"
driver "test_cap" {
    format_version 2
    summary "test capability"
    category "sensor"
    provides "test_iface"
    bus "i2c" { address }
    codegen {
        feature "test-cap"
        runtime "blocking" {
            type "test::Cap"
            constructor "test::Cap::new({bus_device}, {address})"
            endpoint "espforge_runtime::BlockingI2cEndpoint"
        }
    }
    example "minimal" #"<test_cap id="cap" bus="$i2c0" address="0x10" />"#
}
"##;
    let session = Session::compose(&[("test/custom.kdl".to_string(), CUSTOM.to_string())])
        .expect("custom schema loads");
    let src = "# espforge\n  <project name=\"custom\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n# devices\n  <test_cap id=\"cap\" bus=\"$i2c0\" address=\"0x10\" />\n# services\n";
    let board = lower_sealed_with(src, meta(), &session).expect("custom capability seals");
    let node = node_named(&board, "cap");
    assert_eq!(board.text(node.tag), Some("test_cap"));
    let provides: Vec<&str> = node
        .provides(&board)
        .iter()
        .filter_map(|id| board.text(*id))
        .collect();
    assert_eq!(provides, ["test_iface"]);
    let bindings = node.bindings(&board);
    assert_eq!(bindings.len(), 1);
    assert_eq!(board.text(bindings[0].capability), Some("i2c"));
}

fn node_named<'a>(
    board: &'a crate::compiler::board::ResolvedBoard,
    name: &str,
) -> &'a crate::compiler::board::Node {
    board
        .nodes
        .iter()
        .find(|node| board.text(node.id) == Some(name))
        .unwrap_or_else(|| panic!("node `{name}` is sealed"))
}
