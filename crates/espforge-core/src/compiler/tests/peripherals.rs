//! The `peripherals` half of the lowering suite.

use super::super::*;
use super::support::*;

fn text(src: &str, span: crate::ids::Span) -> &str {
    &src[span.start as usize..span.end as usize]
}
use crate::diag::codes;
use crate::pins::Pin;
use crate::parse::parse_espf;
use crate::compiler::core::{Console, Runtime};
use crate::compiler::records::{Device, OwnerKind, PinDeviceKind, PinUse};
use crate::compiler::resource::{ResourceBindingRequire, ResourceRequire};

use crate::compiler::dispatch::lower_raw;

/// Two `<ledc>` timers and their `pwm_led` channels lower from the
/// catalogue: the timers are allocated in declaration order, the channel
/// pool is the chip's six slots, and the period is kept in Hz (`50Hz` is a
/// servo frame, not a whole kHz).
#[test]
fn a_pooled_pwm_bus_lowers_from_the_catalogue() {
    let src = "# espforge\n\
            \x20 <project name=\"pwm\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <ledc id=\"pwm_leds\" frequency=\"24kHz\" resolution=\"8bit\" />\n\
            \x20 <ledc id=\"pwm_servos\" frequency=\"50Hz\" resolution=\"14bit\" />\n\
            # devices\n\
            \x20 <pwm_led id=\"status\" bus=\"$pwm_leds\" pin=\"4\" duty=\"25\" />\n\
            \x20 <pwm_led id=\"servo\" bus=\"$pwm_servos\" pin=\"5\" duty=\"7\" />\n\
            # services\n";
    let board = lower_src(src).expect("the PWM buses lower");
    let buses = board.resources.buses();
    assert_eq!(buses.len(), 2);
    assert_eq!(buses[0].require_number("timer"), 0);
    assert_eq!(buses[1].require_number("timer"), 1);
    assert_eq!(buses[0].number("frequency"), Some(24_000));
    assert_eq!(buses[1].number("frequency"), Some(50));
    assert_eq!(buses[0].number("resolution"), Some(8));
    assert_eq!(buses[1].number("resolution"), Some(14));
    assert_eq!(
        buses[0].slot_spec("pwm").expect("the channel pool").slots,
        [0, 1, 2, 3, 4, 5]
    );
    let status = board.devices[0].as_bus().expect("a bus device");
    assert_eq!(status.transport.require_slot("channel"), 0);
    assert_eq!(status.transport.number("duty"), Some(25));
    let servo = board.devices[1].as_bus().expect("a bus device");
    assert_eq!(servo.transport.require_slot("channel"), 1);
}

#[test]
fn a_fifth_ledc_timer_is_refused() {
    let mut peripherals = String::new();
    for timer in 0..5 {
        peripherals.push_str(&format!("  <ledc id=\"pwm{timer}\" />\n"));
    }
    let src = format!(
        "# espforge\n            \x20 <project name=\"pwm\" />\n            \x20 <chip type=\"esp32c3\" />\n            \x20 <runtime type=\"blocking\" />\n            # peripherals\n{peripherals}            # devices\n            # services\n"
    );
    let errors = lower_src(&src).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.code == codes::PERIPHERAL_SLOT_UNAVAILABLE),
        "{errors:?}"
    );
}

#[test]
fn two_ledc_timers_cannot_take_one_hardware_timer() {
    let src = "# espforge\n\
            \x20 <project name=\"pwm\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <ledc id=\"pwm_a\" timer=\"0\" />\n\
            \x20 <ledc id=\"pwm_b\" timer=\"0\" />\n\
            # devices\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.code == codes::PERIPHERAL_SLOT_CONFLICT),
        "{errors:?}"
    );
}

#[test]
fn a_seventh_pwm_channel_is_refused() {
    let mut devices = String::new();
    for led in 0..7 {
        devices.push_str(&format!(
            "  <pwm_led id=\"led{led}\" bus=\"$pwm_leds\" pin=\"{}\" />\n",
            4 + led
        ));
    }
    let src = format!(
        "# espforge\n            \x20 <project name=\"pwm\" />\n            \x20 <chip type=\"esp32c3\" />\n            \x20 <runtime type=\"blocking\" />\n            # peripherals\n            \x20 <ledc id=\"pwm_leds\" />\n            # devices\n{devices}            # services\n"
    );
    let errors = lower_src(&src).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.code == codes::PERIPHERAL_SLOT_UNAVAILABLE),
        "{errors:?}"
    );
}

#[test]
fn a_resolution_outside_the_catalogue_choices_is_refused() {
    let src = "# espforge\n\
            \x20 <project name=\"pwm\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <ledc id=\"pwm_leds\" resolution=\"16bit\" />\n\
            # devices\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_INVALID_PARAM);
}

/// `<pcnt>` is a pool whose slot is not a wire: the block claims `PCNT`, the
/// chip's four units are published, and each device allocates one and claims
/// its own input pins through the ordinary pin path.
#[test]
fn a_pcnt_block_hands_its_units_to_devices() {
    let src = "# espforge\n\
            \x20 <project name=\"pcnt\" />\n\
            \x20 <chip type=\"esp32c6\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <pcnt id=\"pcnt0\" />\n\
            # devices\n\
            \x20 <pulse_counter id=\"flow\" bus=\"$pcnt0\" pin=\"4\" />\n\
            \x20 <rotary_encoder id=\"knob\" bus=\"$pcnt0\" pin_a=\"5\" pin_b=\"6\" />\n\
            # services\n";
    let board = lower_on("esp32c6", src).expect("the PCNT bus lowers");
    let buses = board.resources.buses();
    assert_eq!(buses.len(), 1);
    assert_eq!(buses[0].require_peripheral(), "PCNT");
    assert_eq!(
        buses[0].slot_spec("pcnt").expect("the unit pool").slots,
        [0, 1, 2, 3]
    );
    assert_eq!(
        crate::catalogue::schema()
            .element("pcnt")
            .and_then(|element| element.peripheral.as_ref())
            .and_then(|peripheral| peripheral.runtime_feature.as_deref()),
        Some("pcnt")
    );
    let flow = board.devices[0].as_bus().expect("a bus device");
    assert_eq!(flow.transport.require_slot("unit"), 0);
    let knob = board.devices[1].as_bus().expect("a bus device");
    assert_eq!(knob.transport.require_slot("unit"), 1);
}

/// The chip gate is `soc_has_pcnt`: a chip without the block is refused with
/// the catalogue's wording, before any unit is allocated.
#[test]
fn a_chip_without_pcnt_is_refused() {
    let src = "# espforge\n\
            \x20 <project name=\"pcnt\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <pcnt id=\"pcnt0\" />\n\
            # devices\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_NOT_SUPPORTED);
    assert!(
        errors[0].labels[0]
            .text
            .contains("esp32c3 has no PCNT peripheral"),
        "{:?}",
        errors[0].labels[0].text
    );
}

/// A fifth device on a four-unit block is refused by the slot pool, exactly
/// like a seventh LEDC channel.
#[test]
fn a_fifth_pcnt_device_is_refused() {
    let mut devices = String::new();
    for unit in 0..5 {
        devices.push_str(&format!(
            "  <pulse_counter id=\"count{unit}\" bus=\"$pcnt0\" pin=\"{}\" />\n",
            4 + unit
        ));
    }
    let src = format!(
        "# espforge\n            \x20 <project name=\"pcnt\" />\n            \x20 <chip type=\"esp32c6\" />\n            \x20 <runtime type=\"blocking\" />\n            # peripherals\n            \x20 <pcnt id=\"pcnt0\" />\n            # devices\n{devices}            # services\n"
    );
    let errors = lower_on("esp32c6", &src).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.code == codes::PERIPHERAL_SLOT_UNAVAILABLE),
        "{errors:?}"
    );
}

#[test]
fn a_chip_without_a_verified_ledc_table_is_refused() {
    let src = "# espforge\n\
            \x20 <project name=\"pwm\" />\n\
            # peripherals\n\
            \x20 <ledc id=\"pwm_leds\" />\n\
            # devices\n\
            # services\n";
    let errors = lower_on("esp32c5", src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_NOT_SUPPORTED);
}

/// A `bus "none"` driver binds to pins, not to a peripheral: it lowers to
/// `Device::Pins` and claims each line it declared. The bundled `hx711`
/// manifest supplies the recipe.
#[test]
fn a_busless_driver_lowers_to_pins() {
    let session = Session::bundled();
    let src = "# espforge\n\
            \x20 <project name=\"scale\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            # devices\n\
            \x20 <hx711 id=\"scale\" sck=\"4\" dout=\"5\" />\n\
            # services\n";
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let board = lower_raw(
        meta(),
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .expect("the busless driver lowers")
    .board;
    let Device::Pins(device) = &board.devices[0] else {
        panic!("a busless driver is a pins device");
    };
    assert_eq!(device.tag, "hx711");
    assert_eq!(device.id.raw, "scale");
    assert_eq!(
        device.driver.pins.len(),
        2,
        "both declared lines are claimed"
    );
    assert_eq!(
        board.resources.claim_of(Pin(4)).unwrap().owner.kind,
        OwnerKind::Device("hx711".into())
    );
    assert_eq!(
        board.resources.claim_of(Pin(5)).unwrap().owner.kind,
        OwnerKind::Device("hx711".into())
    );
}

#[test]
fn blink_lowers_to_one_led_on_pin_18() {
    let board = lower_src(BLINK).expect("blink lowers");
    assert_eq!(board.devices.len(), 1);
    let Device::Pin(led) = &board.devices[0] else {
        panic!("blink lowers to a led");
    };
    assert_eq!(led.tag, "led");
    assert_eq!(led.id.raw, "red_led");
    assert_eq!(led.id.rust_name(), "red_led");
    assert_eq!(led.pin.pin(), Pin(18));
    assert_eq!(led.kind, PinDeviceKind::Output { active_low: false });
    assert_eq!(led.overlay_attr("pin").as_deref(), Some("18"));
    assert_eq!(led.overlay_attr("color"), None);
    assert_eq!(
        board.resources.claim_of(Pin(18)).unwrap().owner.kind,
        OwnerKind::Pin("led".into())
    );
}

/// `<reserve>` claims exactly what it names, and the board carries the
/// declaration so the emitter can put the handles on the `Context`.
#[test]
fn a_reserve_claims_the_silicon_it_names() {
    let src = "# espforge\n\
            \x20 <project name=\"audio\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <reserve id=\"audio\" peripherals+=\"i2s0\" peripherals+=\"DMA_CH0\" pins+=\"4\" pins+=\"5\" />\n\
            # devices\n\
            # services\n";
    let board = lower_src(src).expect("the reserve lowers");
    let reserve = &board.resources.reserves()[0];
    assert_eq!(reserve.id.raw, "audio");
    assert_eq!(reserve.peripherals, ["I2S0", "DMA_CH0"]);
    assert_eq!(reserve.pins, [4, 5]);
    assert!(board.resources.claimed_peripheral("I2S0"));
    for pin in [4, 5] {
        assert_eq!(
            board.resources.claim_of(Pin(pin)).unwrap().owner.kind,
            OwnerKind::Reserve
        );
    }
}

/// A reserved pin another element already drives is a located conflict.
#[test]
fn a_reserved_pin_clashes_with_its_other_user() {
    let src = BLINK.replace(
        "# devices",
        "  <reserve id=\"audio\" pins+=\"18\" />\n# devices",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert!(
        errors[0].labels[0].text.contains("GPIO18"),
        "{:?}",
        errors[0].labels[0].text
    );
}

/// The UART console owns `UART0`: reserving it says who has it, and how
/// to get it back.
#[test]
fn a_reserved_uart0_names_the_console() {
    let src = BLINK.replace(
        "# devices",
        "  <reserve id=\"serial\" peripherals+=\"UART0\" />\n# devices",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_RUNTIME_HELD);
    assert_eq!(errors[0].message, "UART0 is held by the log console");
    assert!(errors[0].labels[0].text.contains("jtag-serial"));
}

/// A name the chip does not have is refused at `check`, not inside the
/// generated Rust.
#[test]
fn a_reserve_of_missing_silicon_is_reported() {
    let src = BLINK.replace(
        "# devices",
        "  <reserve id=\"audio\" peripherals+=\"I2S1\" />\n# devices",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_NOT_SUPPORTED);
    assert_eq!(errors[0].message, "peripheral not supported on this chip");
    assert!(
        errors[0].labels[0]
            .text
            .contains("I2S1 does not exist on esp32c3"),
        "{:?}",
        errors[0].labels[0].text
    );
}

#[test]
fn a_gpio_without_a_direction_can_still_drive_an_led() {
    let src = BLINK.replace(" direction=\"output\"", "");
    let board = lower_src(&src).expect("no direction is allowed");
    assert_eq!(board.devices.len(), 1);
}

#[test]
fn an_input_gpio_cannot_drive_an_led() {
    let src = BLINK.replace("direction=\"output\"", "direction=\"input\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::COMPONENT_WRONG_DIRECTION);
    assert_eq!(errors[0].message, "wrong gpio direction");
    assert!(errors[0].labels[0].text.contains("needs an output pin"));
}

#[test]
fn a_led_pointing_at_a_missing_gpio_is_reported() {
    let src = BLINK.replace("$gpio18", "$gpio99");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_UNKNOWN_GPIO);
    assert_eq!(errors[0].message, "unknown gpio");
    assert!(errors[0].labels[0].text.contains("`gpio99`"));
}

#[test]
fn a_bad_gpio_pin_is_e0502_and_a_bad_direction_is_e0503() {
    let errors = lower_src(&BLINK.replace("pin=\"18\"", "pin=\"eighteen\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_INVALID_PIN);
    assert_eq!(errors[0].message, "invalid gpio");

    let errors =
        lower_src(&BLINK.replace("direction=\"output\"", "direction=\"sideways\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_INVALID_DIRECTION);
    assert_eq!(errors[0].message, "invalid gpio");
}

#[test]
fn a_led_id_must_become_a_rust_identifier() {
    let errors = lower_src(&BLINK.replace("id=\"red_led\"", "id=\"9red\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_LED);
    assert_eq!(errors[0].message, "invalid led");
    assert!(errors[0].labels[0].text.contains("Rust identifier"));
}

#[test]
fn two_leds_on_one_pin_are_a_conflict() {
    let src = BLINK.replace(
        "  <led id=\"red_led\" gpio=\"$gpio18\" />\n",
        "  <led id=\"red_led\" gpio=\"$gpio18\" />\n  <led id=\"other\" gpio=\"$gpio18\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::CONFLICT_PIN_USED);
    assert_eq!(errors[0].message, "pin already used");
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"red_led\"> and <led id=\"other\"> both use GPIO18"
    );
}

#[test]
fn an_unknown_element_names_what_is_known() {
    let src = BLINK.replace("# peripherals\n", "# peripherals\n  <pwm id=\"pwm0\" />\n");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_UNSUPPORTED);
    assert_known_list(&errors[0].message, "pwm", "peripherals");
}

#[test]
fn an_element_in_the_wrong_section_is_not_known_there() {
    let src = BLINK.replace(
        "# devices\n",
        "# devices\n  <gpio id=\"extra\" pin=\"7\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_UNSUPPORTED);
    assert!(
        errors[0]
            .message
            .contains("`<gpio>` is not a known element in `# devices`")
    );
}

/// The unknown-tag list for `# devices` walks `registry::element`, so the
/// recipe door must show up in it: a device the schema does not know is
/// told which devices exist.
#[test]
fn an_unknown_device_names_the_recipe_elements() {
    let src = BLINK.replace("# devices\n", "# devices\n  <pwm id=\"pwm0\" />\n");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_UNSUPPORTED);
    assert_known_list(&errors[0].message, "pwm", "devices");
}

#[test]
fn button_lowers_beside_an_led_and_claims_its_input_gpio() {
    let board = lower_src(BUTTON).expect("button lowers");
    assert_eq!(board.devices.len(), 2);

    let Device::Pin(led) = &board.devices[0] else {
        panic!("the first device is the led");
    };
    assert_eq!(led.tag, "led");
    assert_eq!(led.id.raw, "red_led");
    assert_eq!(led.pin.pin(), Pin(7));

    let Device::Pin(button) = &board.devices[1] else {
        panic!("the second device is the button");
    };
    assert_eq!(button.tag, "button");
    assert_eq!(button.id.raw, "button");
    assert_eq!(button.pin.pin(), Pin(9));
    assert_eq!(button.kind, PinDeviceKind::Input { pull_up: true });
    assert_eq!(button.overlay_attr("pin").as_deref(), Some("9"));
    assert_eq!(button.overlay_attr("color"), None);

    let led_claim = board.resources.claim_of(Pin(7)).unwrap();
    assert_eq!(led_claim.owner.kind, OwnerKind::Pin("led".into()));
    assert_eq!(led_claim.need, PinUse::Output);
    let button_claim = board.resources.claim_of(Pin(9)).unwrap();
    assert_eq!(button_claim.owner.kind, OwnerKind::Pin("button".into()));
    assert_eq!(button_claim.need, PinUse::Input);
}

/// `pin="18"` and `gpio="$gpio18"` are one pin: the same claim, the same
/// runtime type and the same emitted field.
#[test]
fn a_led_pin_number_and_a_gpio_reference_lower_to_the_same_pin() {
    let numeric = lower_src(&BLINK.replace(
        "<led id=\"red_led\" gpio=\"$gpio18\" />",
        "<led id=\"red_led\" pin=\"18\" />",
    ))
    .expect("pin= lowers");
    let by_reference = lower_src(BLINK).expect("a gpio reference lowers");

    let Device::Pin(numeric) = &numeric.devices[0] else {
        panic!("the numeric pin lowers to a pin device");
    };
    let Device::Pin(by_reference) = &by_reference.devices[0] else {
        panic!("the referenced pin lowers to a pin device");
    };
    assert_eq!(numeric.pin.pin(), Pin(18));
    assert_eq!(numeric.pin.pin(), by_reference.pin.pin());
    assert_eq!(numeric.runtime, by_reference.runtime);
    assert_eq!(numeric.kind, by_reference.kind);
}

#[test]
fn a_button_pin_may_leave_its_direction_undeclared() {
    let src = BUTTON.replace(
        "<gpio id=\"gpio9\" pin=\"9\" direction=\"input\" />",
        "<gpio id=\"gpio9\" pin=\"9\" />",
    );
    let board = lower_src(&src).expect("no direction is allowed");
    assert_eq!(board.devices.len(), 2);
}

#[test]
fn an_output_gpio_cannot_carry_a_button() {
    let src = BUTTON.replace(
        "<gpio id=\"gpio9\" pin=\"9\" direction=\"input\" />",
        "<gpio id=\"gpio9\" pin=\"9\" direction=\"output\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::COMPONENT_WRONG_DIRECTION);
    assert_eq!(errors[0].message, "wrong gpio direction");
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"button\"> needs an input pin, but `gpio9` has direction=\"output\""
    );
}

#[test]
fn pull_up_defaults_to_false_and_must_be_a_flag() {
    let src = BUTTON.replace(" pull_up=\"true\"", "");
    let board = lower_src(&src).expect("pull_up defaults");
    let Device::Pin(button) = &board.devices[1] else {
        panic!("the second device is the button");
    };
    assert_eq!(button.tag, "button");
    assert_eq!(button.kind, PinDeviceKind::Input { pull_up: false });

    let src = BUTTON.replace("pull_up=\"true\"", "pull_up=\"sideways\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_BUTTON);
    assert_eq!(errors[0].message, "invalid button");
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"button\"> pull_up=\"sideways\" must be true or false"
    );
}

#[test]
fn a_button_needs_a_gpio_that_exists_and_an_id_that_becomes_an_identifier() {
    let errors = lower_src(&BUTTON.replace("$gpio9", "$gpio99")).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_UNKNOWN_GPIO);
    assert_eq!(errors[0].message, "unknown gpio");
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"button\"> refers to `gpio99`, which is not a <gpio> in `# peripherals`"
    );

    let errors = lower_src(&BUTTON.replace("id=\"button\"", "id=\"9btn\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_BUTTON);
    assert_eq!(errors[0].message, "invalid button");
    assert!(errors[0].labels[0].text.contains("Rust identifier"));
}

#[test]
fn two_buttons_on_one_pin_are_e0702() {
    let src = BUTTON.replace(
            "  <button id=\"button\" gpio=\"$gpio9\" pull_up=\"true\" />\n",
            "  <button id=\"button\" gpio=\"$gpio9\" pull_up=\"true\" />\n  <button id=\"other\" gpio=\"$gpio9\" />\n",
        );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::CONFLICT_PIN_USED);
    assert_eq!(errors[0].message, "pin already used");
    assert_eq!(
        errors[0].labels[0].text,
        "<button id=\"button\"> and <button id=\"other\"> both use GPIO9"
    );
}

/// The legacy `conflict-led-vs-button` snapshot: a led (output) and a
/// button (input) on one pin are a direction clash, not a plain conflict.
#[test]
fn a_led_and_a_button_on_one_pin_are_a_direction_clash() {
    let src = BUTTON
            .replace(
                "  <led id=\"red_led\" gpio=\"$gpio7\" active_low=\"false\" />\n  <button id=\"button\" gpio=\"$gpio9\" pull_up=\"true\" />\n",
                "  <led id=\"red_led\" gpio=\"$gpio9\" active_low=\"false\" />\n  <button id=\"btn\" gpio=\"$gpio9\" pull_up=\"true\" />\n",
            )
            // The legacy snapshot leaves the direction undeclared, so the
            // clash is the pin claim's, not a wrong-direction error.
            .replace(
                "<gpio id=\"gpio9\" pin=\"9\" direction=\"input\" />",
                "<gpio id=\"gpio9\" pin=\"9\" />",
            );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::CONFLICT_DIRECTION);
    assert_eq!(errors[0].message, "pin direction clash");
    assert_eq!(
        errors[0].labels[0].text,
        "<led id=\"red_led\"> and <button id=\"btn\">: one pin cannot be both input and output"
    );
}

#[test]
fn button_is_not_a_peripheral() {
    let src = BUTTON.replace(
        "# peripherals\n",
        "# peripherals\n  <button id=\"extra\" gpio=\"$gpio7\" />\n",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::PERIPHERAL_UNSUPPORTED);
    assert_known_list(&errors[0].message, "button", "peripherals");
}

#[test]
fn i2c_lowers_to_a_bus() {
    let board = lower_src(I2C).expect("i2c lowers");
    assert!(board.devices.is_empty());
    let bus = &board.resources.buses()[0];
    assert_eq!(bus.class(), "i2c");
    assert_eq!(bus.id().raw, "i2c0");
    assert_eq!(bus.peripheral(), Some("I2C0"));
    assert_eq!(bus.require_pin("sda").pin().0, 6);
    assert_eq!(bus.require_pin("scl").pin().0, 7);
    assert_eq!(bus.khz().unwrap(), 100);
    assert_eq!(
        board.resources.claim_of(Pin(6)).unwrap().need,
        PinUse::Bidirectional
    );
    assert_eq!(
        board.resources.claim_of(Pin(7)).unwrap().need,
        PinUse::Bidirectional
    );
}

#[test]
fn i2c_ids_are_the_three_hardware_peripherals() {
    let errors = lower_src(&I2C.replace("id=\"i2c0\"", "id=\"bus\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::I2C_INVALID_ID);
    assert_eq!(errors[0].message, "invalid i2c id");
    assert_eq!(
        errors[0].labels[0].text,
        "<i2c id=\"bus\">: the id must be i2c0, i2c1 or i2c2"
    );
}

#[test]
fn i2c_sda_and_scl_on_one_pin_are_i2c_wiring() {
    let errors = lower_src(&I2C.replace("scl=\"7\"", "scl=\"6\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_I2C_WIRING);
    assert_eq!(errors[0].message, "i2c wiring");
}

#[test]
fn two_devices_at_one_address_are_e0708() {
    let src = OLED.replace(
        "# services",
        "  <ssd1306 id=\"oled2\" bus=\"$i2c0\" address=\"0x3C\" />\n# services",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_I2C_ADDRESS);
    assert_eq!(errors[0].message, "i2c address conflict");
    assert_eq!(
        errors[0].labels[0].text,
        "<ssd1306 id=\"oled\"> and <ssd1306 id=\"oled2\"> both use address 0x3C on <i2c id=\"i2c0\">"
    );
}

/// The chip's own controller count: a single-I2C part cannot be asked for
/// `i2c1`, because no such peripheral exists on it.
#[test]
fn an_i2c_instance_the_chip_lacks_is_refused() {
    let errors = lower_src(&I2C.replace("id=\"i2c0\"", "id=\"i2c1\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::I2C_INVALID_ID);
    assert_eq!(errors[0].message, "invalid i2c id");
    assert_eq!(
        errors[0].labels[0].text,
        "<i2c id=\"i2c1\">: esp32c3 has 1 I2C controller, so use i2c0"
    );
}

/// A misspelled device attribute is a typo, not a default: `rot=` must not
/// silently fall back to `rotation`'s default.
#[test]
fn a_misspelled_device_attribute_is_refused() {
    let src = OLED.replace("rotation=\"180\"", "rot=\"90\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::ATTR_UNKNOWN);
    assert_eq!(errors[0].message, "unknown attribute");
    assert!(errors[0].labels[0].text.contains("`rot`"));
    assert_eq!(text(&src, errors[0].primary), "rot");
}

/// A misspelled attribute on a pin device is a typo, not a default:
/// without the schema check, `activelow="true"` silently took
/// `active_low`'s default and the LED lit inverted.
#[test]
fn a_misspelled_pin_device_attribute_is_refused() {
    let src = BLINK.replace(
        "<led id=\"red_led\" gpio=\"$gpio18\" />",
        "<led id=\"red_led\" gpio=\"$gpio18\" activelow=\"true\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::ATTR_UNKNOWN);
    assert_eq!(errors[0].message, "unknown attribute");
    assert!(errors[0].labels[0].text.contains("`activelow`"));
    assert!(
        errors[0].labels[0].text.contains("active_low"),
        "the message names the keys the element does declare: {:?}",
        errors[0].labels[0].text
    );
    assert_eq!(text(&src, errors[0].primary), "activelow");
}

#[test]
fn a_bus_pin_on_a_declared_gpio_points_at_the_gpio() {
    let src = I2C.replace(
        "  <i2c id=\"i2c0\"",
        "  <gpio id=\"g\" pin=\"6\" />\n  <i2c id=\"i2c0\"",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert_eq!(
        errors[0].labels[0].text,
        "<gpio id=\"g\"> and <i2c id=\"i2c0\"> both use GPIO6"
    );
}

/// `frequency="40MHz"` is the same clock as `40000kHz`, as `driver.rs`
/// documents: the units describe one bus configuration, not three.
#[test]
fn an_spi_frequency_in_mhz_is_the_same_clock() {
    let board =
        lower_src(&SPI.replace("frequency=\"100kHz\"", "frequency=\"40MHz\"")).expect("spi lowers");
    assert_eq!(board.resources.buses()[0].khz().unwrap(), 40_000);
}

#[test]
fn spi_lowers_to_a_full_duplex_bus_and_a_cs() {
    let board = lower_src(SPI).expect("spi lowers");
    let bus = &board.resources.buses()[0];
    assert_eq!(bus.class(), "spi");
    assert_eq!(bus.peripheral(), Some("SPI2"));
    assert_eq!(bus.require_pin("sclk").pin().0, 8);
    assert_eq!(bus.require_pin("mosi").pin().0, 7);
    assert_eq!(bus.require_pin("miso").pin().0, 6);
    assert_eq!(bus.require_number("frequency"), 100);
    assert_eq!(bus.require_number("mode"), 0);
    assert_eq!(bus.require_pin("cs").pin().0, 9);
}

/// `esp32s3` has a second general-purpose controller; `esp32c3` does not.
/// The id names the esp-hal peripheral the generated bus is built from.
#[test]
fn a_second_spi_controller_is_allowed_where_the_chip_has_one() {
    let src = SPI.replace("id=\"spi2\"", "id=\"spi3\"");
    let board = lower_on("esp32s3", &src).expect("esp32s3 has SPI3");
    assert_eq!(board.resources.buses()[0].peripheral(), Some("SPI3"));

    let errors = lower_on("esp32c3", &src).unwrap_err();
    assert_eq!(errors[0].code, codes::SPI_INVALID_ID);
    assert!(
        errors[0].labels[0].text.contains("the id must be spi2"),
        "{:?}",
        errors[0]
    );
}

/// Chip select is an output line: a `<gpio>` declared as an input cannot
/// carry it, even through a `$` reference.
#[test]
fn a_chip_select_on_an_input_gpio_is_refused() {
    let src = "# espforge\n\
            \x20 <project name=\"accel\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" />\n\
            \x20 <gpio id=\"input_gpio\" pin=\"9\" direction=\"input\" />\n\
            # devices\n\
            \x20 <adxl345 id=\"accel\" bus=\"$spi2\" cs=\"$input_gpio\" />\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_WRONG_DIRECTION);
    assert_eq!(
        errors[0].labels[0].text,
        "<adxl345 id=\"accel\"> needs an output pin, but `input_gpio` has direction=\"input\""
    );
}

#[test]
fn a_chip_select_pin_on_a_declared_gpio_points_at_the_gpio() {
    let src = SPI.replace(
        "  <spi id=\"spi2\"",
        "  <gpio id=\"g\" pin=\"9\" />\n  <spi id=\"spi2\"",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert_eq!(
        errors[0].labels[0].text,
        "<gpio id=\"g\"> and <spi id=\"spi2\"> both use GPIO9"
    );
}

#[test]
fn uart_lowers_to_a_port_and_its_framing() {
    let board = lower_src(UART).expect("uart lowers");
    let bus = &board.resources.buses()[0];
    assert_eq!(bus.class(), "uart");
    assert_eq!(bus.peripheral(), Some("UART1"));
    assert_eq!(bus.require_pin("tx").pin().0, 6);
    assert_eq!(bus.require_pin("rx").pin().0, 5);
    assert_eq!(bus.require_number("baud"), 9600);
    let framing = bus
        .framing()
        .copied()
        .expect("a uart resource records its framing");
    assert_eq!(framing.parity, crate::compiler::core::Parity::None);
    assert_eq!(framing.stop_bits, crate::compiler::core::StopBits::One);
    assert_eq!(
        board.resources.claim_of(Pin(6)).unwrap().need,
        PinUse::Unspecified
    );
}

/// `<rmt>` is a block, not a usable handle: it publishes the bus, claims
/// the peripheral, and emits no `Devices` field of its own.
#[test]
fn rmt_lowers_to_a_bus_and_no_device() {
    let board = lower_src(RMT).expect("rmt lowers");
    assert!(board.devices.is_empty(), "`<rmt>` builds no device");
    let bus = &board.resources.buses()[0];
    assert_eq!(bus.class(), "rmt");
    assert_eq!(bus.peripheral(), Some("RMT"));
    assert_eq!(bus.khz().unwrap(), 80_000);
}

/// The source clock is a chip fact: `esp32h2` counts pulse lengths against
/// its 32MHz crystal, not the 80MHz APB clock.
#[test]
fn the_default_rmt_clock_follows_the_chip() {
    let board = lower_on("esp32h2", RMT).expect("rmt lowers on h2");
    assert_eq!(board.resources.buses()[0].khz().unwrap(), 32_000);
}

#[test]
fn rmt_is_refused_on_a_chip_without_one() {
    let errors = lower_on("esp32c2", RMT).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_NOT_SUPPORTED);
    assert_eq!(
        errors[0].labels[0].text,
        "<rmt id=\"rmt0\">: esp32c2 has no RMT peripheral"
    );
}

#[test]
fn rmt_is_refused_on_a_chip_with_no_verified_channel_table() {
    let errors = lower_on("esp32c5", RMT).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_NOT_SUPPORTED);
    assert_eq!(
        errors[0].labels[0].text,
        "<rmt id=\"rmt0\">: espforge has no verified RMT channel table for esp32c5 yet"
    );
}

/// Every chip in the catalogue takes exactly one of the two gate paths, with
/// the text that names that chip.
#[test]
fn every_chip_reports_the_right_rmt_gate() {
    let mut absent = 0;
    let mut unverified = 0;
    let mut supported = 0;
    for (index, _chip) in crate::chips::defs().iter().enumerate() {
        let chip_name = crate::chips::names()[index];
        let result = lower_on(chip_name, RMT);
        if !crate::chips::has_rmt(chip_name) {
            let errors = result.unwrap_err();
            assert_eq!(errors[0].code, codes::RMT_NOT_SUPPORTED);
            assert_eq!(
                errors[0].labels[0].text,
                format!("<rmt id=\"rmt0\">: {} has no RMT peripheral", chip_name)
            );
            absent += 1;
        } else if crate::chips::rmt_caps(chip_name).is_none() {
            let errors = result.unwrap_err();
            assert_eq!(errors[0].code, codes::RMT_NOT_SUPPORTED);
            assert_eq!(
                errors[0].labels[0].text,
                format!(
                    "<rmt id=\"rmt0\">: espforge has no verified RMT channel table for {} yet",
                    chip_name
                )
            );
            unverified += 1;
        } else {
            result.unwrap_or_else(|errors| panic!("{} should lower RMT: {errors:?}", chip_name));
            supported += 1;
        }
    }
    assert!(absent > 0, "at least one chip has no RMT");
    assert!(unverified > 0, "at least one chip has unverified channels");
    assert!(supported > 0, "at least one chip supports RMT");
}

#[test]
fn a_tx_and_an_rx_channel_collide_on_a_shared_number() {
    let src = rmt_source(
        "  <rmt_tx id=\"tx\" bus=\"$rmt0\" pin=\"4\" channel=\"0\" />\n  \
             <rmt_rx id=\"rx\" bus=\"$rmt0\" pin=\"5\" channel=\"0\" />",
    );
    let errors = lower_on("esp32", &src).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_CHANNEL_CONFLICT);
    assert!(
        errors[0].labels[0].text.contains("already in use"),
        "{errors:?}"
    );
}

#[test]
fn disjoint_direction_pools_do_not_collide() {
    let src = rmt_source(
        "  <rmt_tx id=\"tx\" bus=\"$rmt0\" pin=\"4\" channel=\"0\" />\n  \
             <rmt_rx id=\"rx\" bus=\"$rmt0\" pin=\"5\" channel=\"2\" />",
    );
    let board = lower_on("esp32c3", &src).expect("disjoint pools lower");
    assert_eq!(board.devices.len(), 2);
}

#[test]
fn the_rmt_id_is_rmt0_and_its_frequency_is_a_positive_clock() {
    let errors = lower_src(&RMT.replace("rmt0", "rmt1")).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_INVALID_ID);

    let errors =
        lower_src(&RMT.replace("id=\"rmt0\"", "id=\"rmt0\" frequency=\"0kHz\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_INVALID_FREQUENCY);
}

#[test]
fn two_rmt_tx_channels_share_one_block() {
    let src = rmt_source(
        "  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" />\n  \
             <rmt_tx id=\"led_tx\" bus=\"$rmt0\" pin=\"5\" />",
    );
    let board = lower_src(&src).expect("both channels lower");
    assert_eq!(board.devices.len(), 2);
    assert_eq!(board.resources.buses().len(), 1, "one Rmt block");
    let mut channels = Vec::new();
    for device in &board.devices {
        let device = device.as_bus().expect("a raw channel is a bus device");
        assert_eq!(
            device.transport.direction(),
            crate::compiler::records::RmtDirection::Tx
        );
        channels.push(device.transport.channel().unwrap());
        assert_eq!(
            board
                .resources
                .claim_of(device.transport.require_pin("pin").pin())
                .unwrap()
                .need,
            PinUse::Output
        );
    }
    channels.sort_unstable();
    assert_eq!(
        channels,
        [0, 1],
        "auto-allocation takes the next free channel"
    );
}

#[test]
fn rmt_auto_allocation_skips_a_manually_claimed_channel() {
    let src = rmt_source(
        "  <rmt_tx id=\"manual\" bus=\"$rmt0\" pin=\"4\" channel=\"0\" />\n  \
             <rmt_tx id=\"auto\" bus=\"$rmt0\" pin=\"5\" />",
    );
    let board = lower_src(&src).expect("both channels lower");
    let auto = board.devices[1]
        .as_bus()
        .expect("a raw channel is a bus device");
    assert_eq!(auto.transport.channel().unwrap(), 1);
}

#[test]
fn a_tx_channel_must_be_a_tx_channel_on_the_chip() {
    // On esp32c3 channel 2 exists, but only as an RX channel.
    let src = rmt_source("  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" channel=\"2\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_CHANNEL_CONFLICT);
    assert!(
        errors[0].labels[0].text.contains("not a TX channel"),
        "{errors:?}"
    );
}

#[test]
fn a_duplicate_rmt_channel_is_refused() {
    let src = rmt_source(
        "  <rmt_tx id=\"one\" bus=\"$rmt0\" pin=\"4\" channel=\"0\" />\n  \
             <rmt_tx id=\"two\" bus=\"$rmt0\" pin=\"5\" channel=\"0\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_CHANNEL_CONFLICT);
}

#[test]
fn the_rmt_tx_pool_can_be_exhausted() {
    let devices = (4..9)
        .map(|pin| format!("  <rmt_tx id=\"tx{pin}\" bus=\"$rmt0\" pin=\"{pin}\" />"))
        .collect::<Vec<_>>()
        .join("\n");
    // esp32s3 exposes TX channels 0..=3, so the fifth channel has nowhere
    // to go even though the pins are free.
    let errors = lower_on("esp32s3", &rmt_source(&devices)).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_CHANNEL_UNAVAILABLE);
}

#[test]
fn an_rmt_pin_cannot_be_shared_with_an_led() {
    let src = rmt_source(
        "  <led id=\"red\" pin=\"4\" />\n  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
}

#[test]
fn an_rmt_tx_pin_must_be_output_capable() {
    let src = rmt_source("  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"34\" />");
    let errors = lower_on("esp32", &src).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_NOT_OUTPUT_CAPABLE);
}

#[test]
fn an_rmt_rx_rejects_the_transmit_only_attributes() {
    let src = rmt_source("  <rmt_rx id=\"ir_rx\" bus=\"$rmt0\" pin=\"5\" carrier_hz=\"38000\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::ATTR_UNKNOWN);
    assert!(
        errors[0].labels[0].text.contains("carrier_hz"),
        "{errors:?}"
    );
}

#[test]
fn an_rmt_channel_cannot_be_deferred() {
    let src = rmt_source("  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" init=\"deferred\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
    assert!(
        errors[0].labels[0]
            .text
            .contains("remove `init=\"deferred\"`"),
        "{errors:?}"
    );
}

/// A channel is claimed before its values are checked, so a rejected
/// element must roll the claim back: otherwise the next element asking for
/// channel 0 would get `E0913` too.
#[test]
fn a_rejected_rmt_channel_releases_its_claim() {
    let src = rmt_source(
        "  <rmt_tx id=\"bad\" bus=\"$rmt0\" pin=\"4\" channel=\"0\" clk_divider=\"0\" />\n  \
             <rmt_tx id=\"good\" bus=\"$rmt0\" pin=\"5\" channel=\"0\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(
        errors.len(),
        1,
        "only the bad divider is an error: {errors:?}"
    );
    assert_eq!(errors[0].code, codes::DEVICE_INVALID);
}

#[test]
fn the_carrier_is_kept_for_emission() {
    let src = rmt_source(
        "  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" carrier_hz=\"38000\" duty=\"33\" />",
    );
    let board = lower_src(&src).expect("the carrier lowers");
    let device = board.devices[0]
        .as_bus()
        .expect("a raw channel is a bus device");
    assert_eq!(
        device.transport.carrier(),
        Some(crate::compiler::records::Carrier {
            high: 694,
            low: 1411
        })
    );
}

/// The bundled WS2812 driver lowers through the same `ResourceBinding` as a
/// raw channel, but keeps its manifest feature and channel settings.
#[test]
fn the_ws2812_manifest_lowers_to_an_rmt_transport() {
    let src = rmt_source("  <ws2812_rmt id=\"strip\" bus=\"$rmt0\" pin=\"8\" />");
    let board = lower_src(&src).expect("the strip lowers");
    let device = board.devices[0]
        .as_bus()
        .expect("the strip is a bus device");
    let transport = &device.transport;
    assert_eq!(transport.class(), "rmt");
    assert_eq!(transport.direction(), crate::compiler::records::RmtDirection::Tx);
    assert_eq!(
        transport.channel().unwrap(),
        0,
        "the lowest free TX channel"
    );
    assert_eq!(transport.clk_divider().unwrap(), 1);
    assert_eq!(transport.idle_level(), crate::compiler::records::RmtLevel::Low);
    assert_eq!(transport.carrier(), None);
    assert_eq!(
        crate::catalogue::schema()
            .element("ws2812_rmt")
            .and_then(|element| element.driver.as_ref())
            .map(|recipe| recipe.feature.as_str()),
        Some("ws2812-rmt")
    );
}

#[test]
fn an_rmt_bus_device_channel_must_exist_in_its_direction() {
    let src = rmt_source("  <ws2812_rmt id=\"strip\" bus=\"$rmt0\" pin=\"8\" channel=\"2\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::RMT_CHANNEL_CONFLICT);
    assert!(
        errors[0].labels[0].text.contains("not a TX channel"),
        "{errors:?}"
    );
}

#[test]
fn an_rmt_bus_device_rejects_an_address_attribute() {
    let src = rmt_source("  <ws2812_rmt id=\"strip\" bus=\"$rmt0\" pin=\"8\" address=\"0x3C\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::ATTR_UNKNOWN);
    assert!(errors[0].labels[0].text.contains("address"), "{errors:?}");
}

#[test]
fn a_strip_pin_cannot_be_shared_with_an_led() {
    let src = rmt_source(
        "  <led id=\"red\" pin=\"8\" />\n  <ws2812_rmt id=\"strip\" bus=\"$rmt0\" pin=\"8\" />",
    );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
}

#[test]
fn a_blocking_and_an_async_driver_cannot_share_one_rmt_block() {
    let session = Session::compose(&[(
        "rmt-mode.schema.kdl".to_string(),
        RMT_MODE_PROBE.to_string(),
    )])
    .expect("the probe schema loads");
    let src = "# espforge\n  <project name=\"rmt_mode\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"embassy\" />\n# peripherals\n  <rmt id=\"rmt0\" />\n\
                   # devices\n  <rmt_blocking id=\"b\" bus=\"$rmt0\" pin=\"4\" />\n  \
                   <rmt_async id=\"a\" bus=\"$rmt0\" pin=\"5\" />\n# services\n";
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let mut meta = meta();
    meta.runtime = Runtime::Embassy;
    let errors = lower_raw(
        meta,
        Default::default(),
        section("peripherals"),
        section("devices"),
        section("services"),
        &session,
    )
    .unwrap_err();
    assert_eq!(errors[0].code, codes::DEVICE_BUS_MODE_CONFLICT);
    assert!(
        errors[0].labels[0].text.contains("<rmt_async id=\"a\">"),
        "{errors:?}"
    );
}

/// A port the chip does not have cannot be built: `esp32c3` exposes
/// UART0 and UART1, so `UART2` would only surface as a missing type in
/// `rustc` unless lowering refuses it here.
#[test]
fn a_uart_instance_the_chip_lacks_is_refused() {
    let src = UART.replace("uart=\"UART1\"", "uart=\"UART2\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::UART_INVALID_PERIPHERAL);
    assert_eq!(errors[0].message, "invalid uart peripheral");
    assert_eq!(
        errors[0].labels[0].text,
        "<uart id=\"uart1\"> UART2 does not exist on esp32c3: it has UART0..UART1"
    );
}

#[test]
fn uart_tx_and_rx_on_one_pin_are_uart_wiring() {
    let errors = lower_src(&UART.replace("rx=\"5\"", "rx=\"6\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_UART_WIRING);
    assert_eq!(errors[0].message, "uart wiring");
}

#[test]
fn two_uarts_on_one_peripheral_are_a_peripheral_clash() {
    let src = UART.replace(
            "  <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n",
            "  <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n  <uart id=\"other\" uart=\"UART1\" tx=\"7\" rx=\"8\" />\n",
        );
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PERIPHERAL);
}

#[test]
fn a_uart_on_the_console_port_is_refused() {
    let src = UART.replace("uart=\"UART1\"", "uart=\"UART0\"");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_RUNTIME_HELD);
    assert_eq!(errors[0].message, "UART0 is held by the log console");
    assert!(
        errors[0].labels[0].text.contains("jtag-serial"),
        "{}",
        errors[0].labels[0].text
    );
}

#[test]
fn moving_the_console_off_uart_frees_uart0() {
    let src = UART.replace("uart=\"UART1\"", "uart=\"UART0\"");
    let mut meta = meta();
    meta.console = Console::JtagSerial;
    let board = lower_src_with(&src, meta).expect("uart0 is free off the console");
    assert_eq!(board.resources.buses().len(), 1);
}

#[test]
fn the_jtag_console_holds_the_usb_peripheral() {
    let mut meta = meta();
    meta.console = Console::JtagSerial;
    let board = lower_src_with(BLINK, meta).expect("blink lowers on a jtag console");
    assert_eq!(
        board
            .resources
            .held_resources()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["USB_DEVICE"]
    );
}

#[test]
fn the_runtime_holds_what_the_generated_main_binds() {
    let blocking = lower_src(BLINK).expect("blink lowers");
    assert_eq!(
        blocking
            .resources
            .held_resources()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["UART0"]
    );

    let src = BLINK.replace(
        "<runtime type=\"blocking\" />",
        "<runtime type=\"embassy\" />",
    );
    let mut meta = meta();
    meta.runtime = Runtime::Embassy;
    let embassy = lower_src_with(&src, meta).expect("an embassy blink lowers");
    assert_eq!(
        embassy
            .resources
            .held_resources()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["FROM_CPU_INTR0", "TIMG0.timer0", "UART0"]
    );
}

/// `<ota />` takes `FLASH` before any element lowers, so the generated
/// `main()` can build the updater from the one peripheral it needs.
#[test]
fn ota_holds_flash() {
    let mut meta = meta();
    meta.ota = Some(crate::compiler::core::OtaMeta {
        flash_size: crate::compiler::core::FlashSize::Mb4,
        rollback: true,
    });
    let board = lower_src_with(BLINK, meta).expect("an ota blink lowers");
    let held: Vec<(&str, &str)> = board
        .resources
        .held_resources()
        .map(|(name, held)| (name, held.holder.as_str()))
        .collect();
    assert!(
        held.contains(&("FLASH", "OTA firmware updates (`<ota>`)")),
        "{held:?}"
    );
}

#[test]
fn a_zero_baud_rate_is_refused() {
    let errors = lower_src(&UART.replace("baud_rate=\"9600\"", "baud_rate=\"0\"")).unwrap_err();
    assert_eq!(errors[0].code, codes::UART_INVALID_BAUD);
}

#[test]
fn an_output_on_an_input_only_pin_is_refused() {
    let errors = lower_on("esp32", LED_ON_PIN).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_NOT_OUTPUT_CAPABLE);
    assert_eq!(errors[0].message, "GPIO34 is input-only on esp32");
    assert_eq!(
        errors[0].labels[0].text,
        "drive this pin as an input, or pick an output-capable GPIO"
    );
}

/// The refusal happens before the graph records the claim, so a second
/// element on the same pin sees a free pin, not a conflict.
#[test]
fn a_refused_pin_leaves_no_claim_behind() {
    let src = LED_ON_PIN.replace(
        "  <led id=\"red_led\" gpio=\"$gpio34\" />\n",
        "  <led id=\"red_led\" gpio=\"$gpio34\" />\n  <button id=\"press\" gpio=\"$gpio34\" />\n",
    );
    let errors = lower_on("esp32", &src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::GPIO_NOT_OUTPUT_CAPABLE);
}

#[test]
fn an_input_on_an_input_only_pin_lowers() {
    let src = LED_ON_PIN.replace(
        "<led id=\"red_led\" gpio=\"$gpio34\" />",
        "<button id=\"press\" gpio=\"$gpio34\" />",
    );
    assert!(lower_on("esp32", &src).is_ok());
}

/// The S3's flash is GPIO26..GPIO37. The plan's illustration ("GPIO6 on
/// an S3") is the classic ESP32's flash range, and the examples put a
/// display on GPIO6/7 on an S3, so this pins the real boundary.
#[test]
fn a_flash_pin_is_refused_on_an_s3() {
    let src = LED_ON_PIN
        .replace("<chip type=\"esp32\" />", "<chip type=\"esp32s3\" />")
        .replace("pin=\"34\"", "pin=\"26\"")
        .replace("gpio34", "gpio26");
    let errors = lower_on("esp32s3", &src).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_RESERVED_FLASH);
    assert_eq!(
        errors[0].message,
        "GPIO26 is reserved for SPI flash on esp32s3"
    );
}

#[test]
fn an_s3_led_on_gpio6_is_fine() {
    let src = LED_ON_PIN
        .replace("<chip type=\"esp32\" />", "<chip type=\"esp32s3\" />")
        .replace("pin=\"34\"", "pin=\"6\"")
        .replace("gpio34", "gpio6");
    assert!(lower_on("esp32s3", &src).is_ok());
}

#[test]
fn a_pin_the_chip_does_not_have_is_refused() {
    let src = LED_ON_PIN
        .replace("pin=\"34\"", "pin=\"99\"")
        .replace("gpio34", "gpio99");
    let errors = lower_on("esp32", &src).unwrap_err();
    assert_eq!(errors[0].code, codes::GPIO_NOT_ON_CHIP);
    assert_eq!(errors[0].message, "GPIO99 does not exist on esp32");
    assert_eq!(errors[0].labels[0].text, "this chip has GPIO0..GPIO39");
}

/// The button example's input sits on GPIO9, the c3's boot pin: a warning,
/// never a failure.
#[test]
fn a_strapping_pin_warns_and_still_lowers() {
    let lowered = lower_src_lowered(BUTTON, meta()).expect("a warning does not stop lowering");
    let strapping: Vec<_> = lowered
        .warnings
        .iter()
        .filter(|warning| warning.code == codes::GPIO_STRAPPING)
        .collect();
    assert_eq!(strapping.len(), 1, "{:#?}", lowered.warnings);
    assert_eq!(strapping[0].message, "GPIO9 is a strapping pin on esp32c3");
}

/// A chip espforge has no table for is a hard error, never a silent skip.
/// `lower_src_with` bypasses the core reader, which is what lets a name
/// outside the catalog reach the pin check.
#[test]
fn a_chip_without_a_table_is_a_hard_error() {
    let mut meta = meta();
    meta.chip = "nonesuch".into();
    let errors = lower_src_with(BLINK, meta).unwrap_err();
    assert_eq!(errors[0].code, codes::PIN_CAPS_MISSING);
}

/// `<adc>` names one hardware unit and reads one analog pin: the unit is the
/// peripheral, the pin is claimed like any bus wire, and the attenuation is
/// kept as the schema token the emitter maps to a HAL variant.
#[test]
fn adc_lowers_unit_pin_and_attenuation() {
    let src = "# espforge\n  <project name=\"adc\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <adc id=\"adc1\" pin=\"4\" />\n# devices\n# services\n";
    let board = lower_on("esp32c3", src).expect("adc1 on GPIO4 lowers");
    let buses = board.resources.buses();
    assert_eq!(buses.len(), 1);
    assert_eq!(buses[0].require_peripheral(), "ADC1");
    assert_eq!(buses[0].require_pin("pin").pin().0, 4);
    assert_eq!(buses[0].text("attenuation"), Some("11db"));
    assert_eq!(
        crate::catalogue::schema()
            .element("adc")
            .and_then(|element| element.runtime_feature.as_deref()),
        Some("adc")
    );
}

#[test]
fn adc_pin_must_be_an_analog_input_for_that_unit() {
    let src = "# espforge\n  <project name=\"adc\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <adc id=\"adc1\" pin=\"6\" />\n# devices\n# services\n";
    let errors = lower_on("esp32c3", src).unwrap_err();
    assert_eq!(errors[0].code, codes::ADC_INVALID_PIN);
    assert_eq!(errors[0].message, "invalid adc pin");
    assert_eq!(
        errors[0].labels[0].text,
        "<adc id=\"adc1\">: GPIO6 is not an ADC1 input on esp32c3; ADC1 can read GPIO0, GPIO1, GPIO2, GPIO3, GPIO4"
    );
}

#[test]
fn adc2_on_a_chip_with_only_adc1_is_refused() {
    let src = "# espforge\n  <project name=\"adc\" />\n  <chip type=\"esp32c6\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <adc id=\"adc2\" pin=\"4\" />\n# devices\n# services\n";
    let errors = lower_on("esp32c6", src).unwrap_err();
    assert_eq!(errors[0].code, codes::ADC_INVALID_ID);
    assert_eq!(errors[0].message, "invalid adc id");
    assert_eq!(
        errors[0].labels[0].text,
        "<adc id=\"adc2\">: esp32c6 has only ADC1, so use id=\"adc1\""
    );
}

#[test]
fn two_adc_elements_cannot_take_one_unit_or_one_pin() {
    let same_unit = "# espforge\n  <project name=\"adc\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <adc id=\"adc1\" pin=\"4\" />\n  <reserve id=\"raw\" peripherals=\"ADC1\" />\n# devices\n# services\n";
    let errors = lower_on("esp32c3", same_unit).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PERIPHERAL);

    let same_pin = "# espforge\n  <project name=\"adc\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n  <adc id=\"adc1\" pin=\"4\" />\n  <gpio id=\"led\" pin=\"4\" direction=\"output\" />\n# devices\n# services\n";
    let errors = lower_on("esp32c3", same_pin).unwrap_err();
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
}
