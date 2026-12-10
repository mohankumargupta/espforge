//! Lowering: walk `# peripherals`, `# devices` and `# services` in rank order,
//! find the registered element for each tag, and build the board.
//!
//! An unknown tag is reported from the schema ∩ registry, so the "known"
//! list in the message cannot drift from what actually exists.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::{Diagnostic, codes};

use crate::element::{Element, LowerCx};
use crate::model::{Board, Console, GpioDecl, Meta};
use crate::schema::Session;

/// Lower the hardware sections onto `meta`, in rank order.
///
/// Diagnostics are collected and returned together; a `Board` exists only when
/// there are none. A bus pin on a declared `<gpio>` stops the walk before the
/// devices, in the legacy order the diagnostics corpus pins. Devices are
/// lowered after the peripherals they bind to, and services last: a pass over
/// a failed one below it would only report the same missing reference twice.
pub fn lower(
    meta: Meta,
    peripherals: &[ParsedNode<'_>],
    devices: &[ParsedNode<'_>],
    services: &[ParsedNode<'_>],
    session: &Session,
) -> Result<Board, Vec<Diagnostic>> {
    let mut cx = LowerCx::with_schema(session.schema());
    cx.set_meta(&meta);
    hold_runtime_resources(&mut cx, &meta);
    let peripherals: Vec<&ParsedNode<'_>> = peripherals.iter().collect();
    lower_section("peripherals", &peripherals, session, &mut cx);
    check_bus_gpio_declarations(&mut cx);
    // Legacy stopped at the first bus/gpio conflict before a device could
    // claim the same pin, and the corpus pins that single error. Keep that
    // order: a device is not lowered onto a pin the board already called out.
    // Peripherals are all lowered first, so a `<gpio>` written after the bus
    // that uses its pin still reaches this pass.
    if cx.has_errors() {
        return cx.into_board(meta);
    }
    let devices: Vec<&ParsedNode<'_>> = devices.iter().collect();
    lower_section("devices", &devices, session, &mut cx);
    check_spi_cs_gpio_declarations(&mut cx);
    check_i2c_addresses(&mut cx);
    if cx.has_errors() {
        return cx.into_board(meta);
    }
    check_bus_modes(&mut cx);
    check_exclusive_driver_modes(&mut cx);
    if cx.has_errors() {
        return cx.into_board(meta);
    }
    let services: Vec<&ParsedNode<'_>> = services.iter().collect();
    lower_section("services", &services, session, &mut cx);
    cx.into_board(meta)
}

/// Record what the generated `main()` takes for itself, before any element is
/// lowered.
///
/// The console binds `UART0` and, under embassy, `esp_rtos::start` takes a
/// timer group timer and an interrupt line of its own. Holding those names in
/// the graph turns a spec that asks for the same silicon into a located error
/// instead of a collision nobody sees until hardware.
fn hold_runtime_resources(cx: &mut LowerCx<'_>, meta: &Meta) {
    if meta.console == Console::Uart {
        cx.hold(
            "UART0",
            "the log console",
            "use another UART, or move the console with `<console type=\"jtag-serial\" />`",
        );
    }
    if meta.ota.is_some() {
        cx.hold(
            "FLASH",
            "OTA firmware updates (`<ota>`)",
            "remove `<ota />` from `# espforge` if another element needs raw FLASH access",
        );
    }
    if meta.runtime == crate::model::Runtime::Embassy {
        cx.hold(
            "TIMG0.timer0",
            "the embassy tick (`esp_rtos::start`)",
            "the scheduler owns TIMG0's first timer on every embassy project",
        );
        cx.hold(
            "FROM_CPU_INTR0",
            "the embassy tick (`esp_rtos::start`)",
            "the scheduler owns this interrupt line on every embassy project",
        );
    }
}

/// A direct SPI chip select that collides with a declared `<gpio>` cannot be
/// both a GPIO declaration and the bus's raw CS line.
fn check_spi_cs_gpio_declarations(cx: &mut LowerCx<'_>) {
    let gpios: Vec<GpioDecl> = cx.gpios().to_vec();
    let mut found: Option<(std::ops::Range<usize>, String)> = None;
    for resource in cx.buses() {
        if resource.class() != "spi" {
            continue;
        }
        let Some(cs) = resource.pin("cs") else {
            continue;
        };
        for gpio in &gpios {
            if gpio.pin == cs.pin().0 {
                found = Some((
                    gpio.span.clone(),
                    format!(
                        "<gpio id=\"{}\"> and <spi id=\"{}\"> both use GPIO{}",
                        gpio.id.raw,
                        resource.id().raw,
                        gpio.pin
                    ),
                ));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    if let Some((span, label)) = found {
        cx.report(codes::CONFLICT_PIN, span, "pin conflict", label);
    }
}

/// A bus pin that a `<gpio>` declared is a wiring error: the gpio is a second
/// user of the pin, and the diagnostic points at the gpio (as the legacy
/// `check_bus_gpio_declarations` did).
fn check_bus_gpio_declarations(cx: &mut LowerCx<'_>) {
    let gpios: Vec<GpioDecl> = cx.gpios().to_vec();
    let mut found: Option<(std::ops::Range<usize>, String)> = None;
    for resource in cx.buses() {
        // A block-level bus owns no pins; its channels claim their own.
        if resource.class() == "rmt" {
            continue;
        }
        for (_, pin) in resource.pins() {
            for gpio in &gpios {
                if gpio.pin == pin.pin().0 {
                    found = Some((
                        gpio.span.clone(),
                        format!(
                            "<gpio id=\"{}\"> and <{} id=\"{}\"> both use GPIO{}",
                            gpio.id.raw,
                            resource.class(),
                            resource.id().raw,
                            gpio.pin
                        ),
                    ));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    if let Some((span, label)) = found {
        cx.report(codes::CONFLICT_PIN, span, "pin conflict", label);
    }
}

/// Two I2C devices on one controller at the same address answer together, so
/// neither can be talked to. Report the second device, naming both and the
/// address: the wiring, not the driver, is what has to change.
fn check_i2c_addresses(cx: &mut LowerCx<'_>) {
    let bus_names: Vec<String> = cx.buses().iter().map(|bus| bus.id().raw.clone()).collect();
    let devices: Vec<(
        String,
        String,
        crate::model::BusId,
        u8,
        std::ops::Range<usize>,
    )> = cx
        .devices()
        .iter()
        .filter_map(crate::model::Device::as_bus)
        .filter(|device| device.transport.class() == "i2c")
        .map(|device| {
            (
                device.tag.clone(),
                device.id.raw.clone(),
                device.transport.bus(),
                device
                    .transport
                    .address()
                    .expect("an i2c binding carries its address"),
                device.id.span.clone(),
            )
        })
        .collect();

    let mut claimed: Vec<(crate::model::BusId, u8)> = Vec::new();
    let mut conflicts: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (index, (tag, id, bus, address, span)) in devices.iter().enumerate() {
        if claimed.contains(&(*bus, *address)) {
            continue;
        }
        claimed.push((*bus, *address));
        let Some((other_tag, other_id, ..)) =
            devices[index + 1..]
                .iter()
                .find(|(_, _, other_bus, other_address, _)| {
                    other_bus == bus && other_address == address
                })
        else {
            continue;
        };
        let bus_name = bus_names.get(bus.0).map(String::as_str).unwrap_or_default();
        conflicts.push((
            span.clone(),
            format!(
                "<{tag} id=\"{id}\"> and <{other_tag} id=\"{other_id}\"> both use address \
                 0x{address:02X} on <i2c id=\"{bus_name}\">"
            ),
        ));
    }
    for (span, label) in conflicts {
        cx.report(
            codes::CONFLICT_I2C_ADDRESS,
            span,
            "i2c address conflict",
            label,
        );
    }
}

/// A blocking-only and an async-only driver on one controller cannot both be
/// right: the controller is in one mode. Report the second device instead of
/// silently picking a mode that breaks the other part at run time.
fn check_bus_modes(cx: &mut LowerCx<'_>) {
    // Collect first: reporting needs `&mut cx`, which the device list borrow
    // forbids while it is alive.
    let mut conflicts: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
    let mut reported: Vec<usize> = Vec::new();
    for device in cx.devices().iter().filter_map(crate::model::Device::as_bus) {
        let bus = device.bus();
        if reported.contains(&bus.0) {
            continue;
        }
        let blocking = cx
            .devices()
            .iter()
            .filter_map(crate::model::Device::as_bus)
            .find(|other| other.bus() == bus && other.driver.runtimes.blocking_only());
        let asynchronous = cx
            .devices()
            .iter()
            .filter_map(crate::model::Device::as_bus)
            .find(|other| other.bus() == bus && other.driver.runtimes.async_only());
        let (Some(blocking), Some(asynchronous)) = (blocking, asynchronous) else {
            continue;
        };
        let bus_kind = cx.bus(bus).map_or("bus", |resource| resource.class());
        let bus_id = cx
            .bus(bus)
            .map(|bus| bus.id().raw.clone())
            .unwrap_or_default();
        conflicts.push((
            bus.0,
            asynchronous.id.span.clone(),
            format!(
                "<{} id=\"{}\"> needs an async bus, but <{} id=\"{}\"> needs a blocking one; \
                 move one device to another <{bus_kind}> than <{bus_kind} id=\"{bus_id}\">",
                asynchronous.tag, asynchronous.id.raw, blocking.tag, blocking.id.raw
            ),
        ));
        reported.push(bus.0);
    }
    for (_, span, label) in conflicts {
        cx.report(
            codes::DEVICE_BUS_MODE_CONFLICT,
            span,
            "bus mode conflict",
            label,
        );
    }
}

/// Two devices of one crate whose blocking and async APIs are one `Cargo`
/// feature each cannot share a project: features are additive, so both halves
/// would be compiled. Report the second device and name the crate.
fn check_exclusive_driver_modes(cx: &mut LowerCx<'_>) {
    // (package, mode, tag, id) of the first device that uses each crate.
    let mut first: Vec<(String, &'static str, String, String)> = Vec::new();
    let mut conflicts: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut reported: Vec<String> = Vec::new();
    for device in cx.devices().iter().filter_map(crate::model::Device::as_bus) {
        let mode = if device.driver.runtimes.async_only() {
            "async"
        } else if device.driver.runtimes.blocking_only() {
            "blocking"
        } else if cx.runtime() == crate::model::Runtime::Embassy {
            "async"
        } else {
            "blocking"
        };
        for dependency in &device.driver.dependencies {
            if !dependency.modes_are_exclusive {
                continue;
            }
            let known = first
                .iter()
                .position(|(package, ..)| *package == dependency.package);
            let Some(index) = known else {
                first.push((
                    dependency.package.clone(),
                    mode,
                    device.tag.clone(),
                    device.id.raw.clone(),
                ));
                continue;
            };
            let (_, first_mode, first_tag, first_id) = &first[index];
            if *first_mode == mode || reported.contains(&dependency.package) {
                continue;
            }
            reported.push(dependency.package.clone());
            conflicts.push((
                device.id.span.clone(),
                format!(
                    "<{} id=\"{}\"> needs the {mode} API of `{}`, but <{} id=\"{}\"> needs its \
                     {first_mode} API; the crate enables one or the other",
                    device.tag, device.id.raw, dependency.package, first_tag, first_id
                ),
            ));
        }
    }
    for (span, label) in conflicts {
        cx.report(
            codes::DEVICE_DRIVER_MODE_CONFLICT,
            span,
            "driver mode conflict",
            label,
        );
    }
}

fn lower_section(
    section: &str,
    nodes: &[&ParsedNode<'_>],
    session: &Session,
    cx: &mut LowerCx<'_>,
) {
    for node in nodes {
        match element_for(section, node.tag_name, session) {
            Some(element) => {
                // One element is one transaction: a bus whose second pin
                // conflicts must not leave its first pin (or its peripheral)
                // claimed, or the next element reports a conflict on a pin
                // nobody owns. The checkpoint is taken here, immediately
                // before the single `lower` call, and rolled back only when it
                // reports.
                let checkpoint = cx.checkpoint();
                if element.lower(node, cx).is_err() {
                    cx.rollback(checkpoint);
                }
            }
            None => {
                let known = known_tags(section, session);
                let known_list = if known.is_empty() {
                    "(none)".to_string()
                } else {
                    known
                        .iter()
                        .map(|tag| format!("`<{tag}>`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let code = match section {
                    "peripherals" => codes::PERIPHERAL_UNSUPPORTED,
                    "devices" => codes::DEVICE_UNSUPPORTED,
                    "services" => codes::SERVICE_UNSUPPORTED,
                    _ => codes::DEVICE_UNSUPPORTED,
                };
                cx.report(
                    code,
                    node_span(node),
                    format!(
                        "`<{}>` is not a known element in `# {section}`; known: {known_list}",
                        node.tag_name
                    ),
                    "remove the element, or fix its tag",
                );
            }
        }
    }
}

/// The registered element whose tag matches **and** whose schema section is
/// the one being walked.
fn element_for<'a>(section: &str, tag: &str, session: &'a Session) -> Option<&'a dyn Element> {
    let definition = session.schema().element(tag)?;
    if definition.section != section {
        return None;
    }
    session.element(tag)
}

/// The tags that can appear in `section`: schema elements with an
/// implementation, in schema order.
fn known_tags(section: &str, session: &Session) -> Vec<String> {
    session
        .schema()
        .elements_in(section)
        .filter(|element| session.element(&element.tag).is_some())
        .map(|element| element.tag.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::{EmitCx, Lowered};
    use crate::model::{
        BusDevice, Console, Device, Direction, Driver, OwnerKind, Pin, PinDeviceKind, PinUse,
        ProtocolService, ResourceBinding, Runtime, Service,
    };
    use espf::parser::parse_espf;
    use espforge_diagnostics::Severity;

    const BLINK: &str = "# espforge\n\
        \x20 <project name=\"blink\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio18\" />\n\
        # services\n";

    const BUTTON: &str = "# espforge\n\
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

    fn meta() -> Meta {
        Meta {
            name: "blink".into(),
            description: None,
            chip: "esp32c3".into(),
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
        }
    }

    fn lower_src(src: &str) -> Result<Board, Vec<Diagnostic>> {
        lower_src_with(src, meta())
    }

    fn lower_src_with(src: &str, meta: Meta) -> Result<Board, Vec<Diagnostic>> {
        let parsed = parse_espf(src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &Session::bundled(),
        )
    }

    /// The same, against a named chip: the caller's `Meta` chooses the pin
    /// table, not the `<chip>` text inside the spec.
    fn lower_on(chip: &str, src: &str) -> Result<Board, Vec<Diagnostic>> {
        let mut meta = meta();
        meta.chip = chip.into();
        lower_src_with(src, meta)
    }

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
        let board = lower(
            meta(),
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
        .expect("the busless driver lowers");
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
        assert_eq!(errors[0].message, "invalid gpio pin");

        let errors = lower_src(&BLINK.replace("direction=\"output\"", "direction=\"sideways\""))
            .unwrap_err();
        assert_eq!(errors[0].code, codes::GPIO_INVALID_DIRECTION);
        assert_eq!(errors[0].message, "invalid gpio direction");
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
        assert_eq!(
            errors[0].message,
            "`<pwm>` is not a known element in `# peripherals`; known: `<gpio>`, `<i2c>`, `<spi>`, `<uart>`, `<ledc>`, `<rmt>`, `<reserve>`, `<wifi>`"
        );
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
        assert_eq!(
            errors[0].message,
            "`<pwm>` is not a known element in `# devices`; known: `<led>`, `<button>`, `<rmt_tx>`, `<rmt_rx>`, `<ssd1306>`, `<pwm_led>`, `<ili9341>`, `<scd4x>`, `<adxl345>`, `<sht31>`, `<sht4x>`, `<ads111x>`, `<bme680>`, `<mhz19b>`, `<hx711>`, `<dht22>`, `<tm1637>`, `<ws2812_rmt>`"
        );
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
            "<button id=\"button\"> pull_up=\"sideways\" must be \"true\" or \"false\""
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
        assert_eq!(
            errors[0].message,
            "`<button>` is not a known element in `# peripherals`; known: `<gpio>`, `<i2c>`, `<spi>`, `<uart>`, `<ledc>`, `<rmt>`, `<reserve>`, `<wifi>`"
        );
    }

    const I2C: &str = "# espforge\n\
        \x20 <project name=\"i2c\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n\
        # devices\n\
        # services\n";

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
        assert_eq!(bus.khz(), 100);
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
    fn i2c_ids_are_the_three_esp_hal_peripherals() {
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
        assert_eq!(&src[errors[0].primary.clone()], "rot");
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
        assert_eq!(errors[0].message, "invalid led");
        assert!(errors[0].labels[0].text.contains("`activelow`"));
        assert!(
            errors[0].labels[0].text.contains("active_low"),
            "the message names the keys the element does declare: {:?}",
            errors[0].labels[0].text
        );
        assert_eq!(&src[errors[0].primary.clone()], "activelow");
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

    const SPI: &str = "# espforge\n\
        \x20 <project name=\"spi\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"6\" mode=\"0\" frequency=\"100kHz\" cs=\"9\" />\n\
        # devices\n\
        # services\n";

    /// `frequency="40MHz"` is the same clock as `40000kHz`, as `driver.rs`
    /// documents: the units describe one bus configuration, not three.
    #[test]
    fn an_spi_frequency_in_mhz_is_the_same_clock() {
        let board = lower_src(&SPI.replace("frequency=\"100kHz\"", "frequency=\"40MHz\""))
            .expect("spi lowers");
        assert_eq!(board.resources.buses()[0].khz(), 40_000);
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

    const UART: &str = "# espforge\n\
        \x20 <project name=\"uart\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n\
        # devices\n\
        # services\n";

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
        assert_eq!(framing.parity, crate::model::Parity::None);
        assert_eq!(framing.stop_bits, crate::model::StopBits::One);
        assert_eq!(
            board.resources.claim_of(Pin(6)).unwrap().need,
            PinUse::Unspecified
        );
    }

    const RMT: &str = "# espforge\n\
        \x20 <project name=\"rmt\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <rmt id=\"rmt0\" />\n\
        # devices\n\
        # services\n";

    /// `<rmt>` is a block, not a usable handle: it publishes the bus, claims
    /// the peripheral, and emits no `Devices` field of its own.
    #[test]
    fn rmt_lowers_to_a_bus_and_no_device() {
        let board = lower_src(RMT).expect("rmt lowers");
        assert!(board.devices.is_empty(), "`<rmt>` builds no device");
        let bus = &board.resources.buses()[0];
        assert_eq!(bus.class(), "rmt");
        assert_eq!(bus.peripheral(), Some("RMT"));
        assert_eq!(bus.khz(), 80_000);
    }

    /// The source clock is a chip fact: `esp32h2` counts pulse lengths against
    /// its 32MHz crystal, not the 80MHz APB clock.
    #[test]
    fn the_default_rmt_clock_follows_the_chip() {
        let board = lower_on("esp32h2", RMT).expect("rmt lowers on h2");
        assert_eq!(board.resources.buses()[0].khz(), 32_000);
    }

    #[test]
    fn rmt_is_refused_on_a_chip_without_one() {
        let errors = lower_on("esp32c2", RMT).unwrap_err();
        assert_eq!(errors[0].code, codes::RMT_NOT_SUPPORTED);
        assert!(errors[0].labels[0].text.contains("esp32c2"), "{errors:?}");
    }

    #[test]
    fn the_rmt_id_is_rmt0_and_its_frequency_is_a_positive_clock() {
        let errors = lower_src(&RMT.replace("rmt0", "rmt1")).unwrap_err();
        assert_eq!(errors[0].code, codes::RMT_INVALID_ID);

        let errors =
            lower_src(&RMT.replace("id=\"rmt0\"", "id=\"rmt0\" frequency=\"0kHz\"")).unwrap_err();
        assert_eq!(errors[0].code, codes::RMT_INVALID_FREQUENCY);
    }

    /// A minimal project with one `<rmt>` and the given `# devices` body.
    fn rmt_source(devices: &str) -> String {
        format!(
            "# espforge\n  <project name=\"rmt\" />\n  <chip type=\"esp32c3\" />\n  \
             <runtime type=\"blocking\" />\n# peripherals\n  <rmt id=\"rmt0\" />\n\
             # devices\n{devices}\n# services\n"
        )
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
            let Device::Rmt(device) = device else {
                panic!("a raw channel is Device::Rmt");
            };
            assert_eq!(device.transport.direction(), crate::model::RmtDirection::Tx);
            channels.push(device.transport.channel());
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
        let Device::Rmt(auto) = &board.devices[1] else {
            panic!("a raw channel is Device::Rmt");
        };
        assert_eq!(auto.transport.channel(), 1);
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
        let src =
            rmt_source("  <rmt_rx id=\"ir_rx\" bus=\"$rmt0\" pin=\"5\" carrier_hz=\"38000\" />");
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
        let Device::Rmt(device) = &board.devices[0] else {
            panic!("a raw channel is Device::Rmt");
        };
        assert_eq!(
            device.transport.carrier(),
            Some(crate::model::Carrier {
                hz: 38_000,
                duty: 33
            })
        );
    }

    /// Two channels emit one `Rmt::new`, before the first channel is moved
    /// out of the block (plan R4).
    #[test]
    fn two_channels_emit_one_rmt_new_before_any_channel_move() {
        let src = rmt_source(
            "  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" />\n  \
             <rmt_tx id=\"led_tx\" bus=\"$rmt0\" pin=\"5\" />",
        );
        let board = lower_src(&src).expect("both channels lower");
        let mut cx = EmitCx::new();
        for device in &board.devices {
            device.emit(&board, &mut cx);
        }
        let parts = cx.into_parts();
        let prelude = parts
            .device_prelude
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(prelude.matches("Rmt :: new").count(), 1, "{prelude}");

        // Each channel is moved out of the block by its own field initialiser,
        // after the prelude that creates the block. Nothing later touches the
        // whole `Rmt`, which is what makes the two partial moves legal.
        let inits = parts
            .device_inits
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        assert_eq!(inits.len(), 2, "one initialiser per channel");
        assert!(inits[0].contains("channel0"), "{inits:?}");
        assert!(inits[1].contains("channel1"), "{inits:?}");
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
        assert_eq!(transport.direction(), crate::model::RmtDirection::Tx);
        assert_eq!(transport.channel(), 0, "the lowest free TX channel");
        assert_eq!(transport.clk_divider(), 1);
        assert_eq!(transport.idle_level(), crate::model::RmtLevel::Low);
        assert_eq!(transport.carrier(), None);
        assert_eq!(board.driver_features(), ["ws2812-rmt"]);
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
        let src =
            rmt_source("  <ws2812_rmt id=\"strip\" bus=\"$rmt0\" pin=\"8\" address=\"0x3C\" />");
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

    /// Two drivers on one RMT block cannot disagree about the block's mode:
    /// `Rmt::new` is blocking or async for the whole block.
    const RMT_MODE_PROBE: &str = r##"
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
        let errors = lower(
            meta,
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
        meta.ota = Some(crate::model::OtaMeta {
            flash_size: crate::model::FlashSize::Mb4,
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
    fn the_gpio_direction_is_carried_as_a_domain_value() {
        let src = BLINK.replace("direction=\"output\"", "direction=\"sideways\"");
        let parsed = parse_espf(&src);
        let mut cx = LowerCx::new();
        let peripherals: Vec<_> = parsed.sections["peripherals"].iter().collect();
        lower_section("peripherals", &peripherals, &Session::bundled(), &mut cx);
        assert!(cx.gpio("gpio18").is_none(), "nothing is recorded on error");

        let parsed = parse_espf(BLINK);
        let mut cx = LowerCx::new();
        let peripherals: Vec<_> = parsed.sections["peripherals"].iter().collect();
        lower_section("peripherals", &peripherals, &Session::bundled(), &mut cx);
        assert_eq!(
            cx.gpio("gpio18").unwrap().direction,
            Some(Direction::Output)
        );
    }

    /// A station on an esp32c3 radio: the base every service test replaces a
    /// line of.
    const WIFI_STATION: &str = "# espforge\n\
        \x20 <project name=\"wifi\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"embassy\" />\n\
        # peripherals\n\
        \x20 <wifi id=\"radio\" />\n\
        # devices\n\
        # services\n\
        \x20 <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n";

    fn embassy_meta() -> Meta {
        Meta {
            runtime: Runtime::Embassy,
            ..meta()
        }
    }

    /// Put one client after the station in [`WIFI_STATION`]'s `# services`:
    /// a client names the provider, so the provider must lower first.
    fn with_service(service: &str) -> String {
        WIFI_STATION.replace(
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
            &format!(
                "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  {service}\n"
            ),
        )
    }

    #[test]
    fn a_station_lowers_under_its_radio() {
        let board = lower_src_with(WIFI_STATION, embassy_meta()).expect("the station lowers");
        let Service::WifiStation(station) = &board.services[0] else {
            panic!("the service is a wifi station");
        };
        assert_eq!(station.id.raw, "home");
        assert_eq!(station.radio.raw, "radio");
        assert_eq!(station.ssid, "Wokwi-GUEST");
        assert_eq!(
            station.password,
            crate::services::wifi_station::Password::Open
        );
    }

    #[test]
    fn a_station_must_name_a_radio_that_exists() {
        let src = WIFI_STATION.replace("$radio", "$nope");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_UNKNOWN_WIFI);
        assert_eq!(errors[0].message, "unknown wifi radio");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> refers to `nope`, which is not a <wifi> in `# peripherals`"
        );
    }

    #[test]
    fn one_radio_takes_exactly_one_station() {
        let src = WIFI_STATION.replace(
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n\
             \x20 <wifi_station id=\"other\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
        );
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_WIFI_RADIO_USED);
        assert_eq!(errors[0].message, "wifi radio already used");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> and <wifi_station id=\"other\"> both use <wifi id=\"radio\">"
        );
    }

    #[test]
    fn a_station_without_a_wifi_attribute_names_the_missing_one() {
        let src = WIFI_STATION.replace(" wifi=\"$radio\"", "");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_INVALID_WIFI);
        assert_eq!(errors[0].message, "invalid wifi_station");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> is missing `wifi`"
        );
    }

    #[test]
    fn an_ssid_must_be_one_to_32_bytes() {
        let src = WIFI_STATION.replace("ssid=\"Wokwi-GUEST\"", "ssid=\"\"");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_INVALID_SSID);
        assert_eq!(errors[0].message, "invalid ssid");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> ssid must be 1 to 32 bytes, but \"\" is 0"
        );
    }

    #[test]
    fn a_wpa2_station_needs_a_password_of_8_to_63_characters() {
        let src = WIFI_STATION.replace(" auth=\"open\"", "");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_INVALID_PASSWORD);
        assert_eq!(errors[0].message, "missing password");

        let src = WIFI_STATION.replace("auth=\"open\"", "password=\"short\"");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_INVALID_PASSWORD);
        assert_eq!(errors[0].message, "invalid password");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> password must be 8 to 63 characters, but this one is 5"
        );
    }

    #[test]
    fn an_open_network_carries_no_password() {
        let src = WIFI_STATION.replace("auth=\"open\"", "auth=\"open\" password=\"secret12\"");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::COMPONENT_OPEN_WITH_PASSWORD);
        assert_eq!(errors[0].message, "password given for an open network");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi_station id=\"home\"> auth=\"open\" cannot carry a password"
        );
    }

    #[test]
    fn a_wifi_radio_only_lowers_on_a_chip_that_has_one() {
        let h2 = Meta {
            chip: "esp32h2".into(),
            ..embassy_meta()
        };
        let errors = lower_src_with(WIFI_STATION, h2).unwrap_err();
        assert_eq!(errors[0].code, codes::WIFI_NO_RADIO);
        assert_eq!(errors[0].message, "no wifi radio");
        assert_eq!(
            errors[0].labels[0].text,
            "<wifi id=\"radio\">: esp32h2 has no Wi-Fi radio"
        );
    }

    /// The config expression one field of `service` holds.
    fn field_of(service: &ProtocolService, name: &str) -> String {
        service
            .config_fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, expr)| expr.text())
            .unwrap_or_else(|| panic!("`{name}` is not a config field of <{}>", service.tag))
    }

    /// The const value is baked into the types, not written into the config.
    #[test]
    fn http_client_connections_parameterize_the_client_types() {
        let src = with_service("<http_client id=\"client\" network=\"$home\" connections=\"2\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        let ty = client.ty.text().replace(' ', "");
        let new = client.new.text().replace(' ', "");
        let storage = client.storage.as_ref().unwrap().text().replace(' ', "");
        assert_eq!(ty, "espforge_runtime::HttpClient::<2>");
        assert_eq!(new, "espforge_runtime::HttpClient::<2>::new_in");
        assert_eq!(storage, "espforge_runtime::HttpClientStorage::<2>");
        assert!(
            !client
                .config_fields
                .iter()
                .any(|(field, _)| field == "connections"),
            "the slot count is not a config member"
        );
        assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
    }

    /// The default slot count keeps the bare types, so an unchanged project
    /// generates exactly what it generated before.
    #[test]
    fn one_connection_generates_the_bare_types() {
        for spec in [
            "<http_client id=\"client\" network=\"$home\" />",
            "<http_client id=\"client\" network=\"$home\" connections=\"1\" />",
        ] {
            let src = with_service(spec);
            let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
            let Service::Protocol(client) = &board.services[1] else {
                panic!("the service is a protocol client");
            };
            assert_eq!(client.ty.text(), "espforge_runtime::HttpClient", "{spec}");
            assert_eq!(
                client.new.text(),
                "espforge_runtime::HttpClient::new_in",
                "{spec}"
            );
            assert_eq!(
                client.storage.as_ref().map(|ty| ty.text()).as_deref(),
                Some("espforge_runtime::HttpClientStorage"),
                "{spec}"
            );
        }
    }

    #[test]
    fn a_connection_count_outside_the_window_is_refused() {
        for count in ["0", "5"] {
            let src = with_service(&format!(
                "<http_client id=\"client\" network=\"$home\" connections=\"{count}\" />"
            ));
            let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
            assert_eq!(errors[0].code, codes::SERVICE_INVALID, "{count}");
            assert!(
                errors[0].labels[0].text.contains("1..=4"),
                "{count}: {}",
                errors[0].labels[0].text
            );
        }
    }

    #[test]
    fn an_http_client_lowers_over_the_stations_stack() {
        let src = with_service("<http_client id=\"client\" network=\"$home\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.id.raw, "client");
        assert_eq!(client.network.raw, "home");
        assert_eq!(client.tag, "http_client");
        assert_eq!(client.feature, "http-client");
        assert_eq!(client.ty.text(), "espforge_runtime::HttpClient");
        assert_eq!(client.new.text(), "espforge_runtime::HttpClient::new_in");
        assert_eq!(
            client.storage.as_ref().map(|ty| ty.text()).as_deref(),
            Some("espforge_runtime::HttpClientStorage")
        );
        assert_eq!(
            client.config.as_ref().map(|ty| ty.text()).as_deref(),
            Some("espforge_runtime::HttpClientConfig")
        );
        assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
        assert_eq!(field_of(client, "tx_buffer_size"), "1024u32 as usize");
        assert_eq!(field_of(client, "timeout_ms"), "10000u32 as u64");
        assert!(client.extra_args.is_empty());
        assert!(board.warnings.is_empty(), "no warning without insecure");
    }

    #[test]
    fn a_service_network_must_be_a_service_that_has_a_stack() {
        let src = with_service("<http_client id=\"client\" network=\"$nope\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
        assert_eq!(errors[0].message, "unknown network interface");
        assert_eq!(
            errors[0].labels[0].text,
            "<http_client id=\"client\"> refers to `nope`, which provides no network interface in `# services`"
        );
    }

    #[test]
    fn a_service_requires_the_embassy_runtime() {
        let src = with_service("<http_client id=\"client\" network=\"$home\" />");
        let errors = lower_src(&src).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
        assert_eq!(errors[0].message, "http_client requires embassy");
        assert_eq!(
            errors[0].labels[0].text,
            "<http_client id=\"client\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
        );
    }

    #[test]
    fn a_buffer_below_the_protocol_floor_is_refused() {
        let src =
            with_service("<http_client id=\"client\" network=\"$home\" rx_buffer_size=\"256\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
        assert_eq!(errors[0].message, "buffer too small");
        assert_eq!(
            errors[0].labels[0].text,
            "<http_client id=\"client\"> rx_buffer_size=\"256\" is below the minimum of 512 bytes"
        );

        // TLS records need more room than plain HTTP headers do.
        let src = with_service(
            "<https_client id=\"secure\" network=\"$home\" rx_buffer_size=\"1024\" />",
        );
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
        assert_eq!(
            errors[0].labels[0].text,
            "<https_client id=\"secure\"> rx_buffer_size=\"1024\" is below the minimum of 4096 bytes"
        );
    }

    #[test]
    fn an_insecure_https_client_warns_and_still_lowers() {
        let src =
            with_service("<https_client id=\"secure\" network=\"$home\" insecure=\"true\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("a warning is not an error");
        assert_eq!(board.warnings.len(), 1);
        assert_eq!(board.warnings[0].severity, Severity::Warning);
        assert_eq!(board.warnings[0].code, codes::SERVICE_INSECURE_WARNING);
        assert_eq!(
            board.warnings[0].message,
            "insecure TLS verification enabled"
        );
        assert_eq!(
            board.warnings[0].labels[0].text,
            "server certificates will not be validated"
        );
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.extra_args[0].text(), "true");
        assert_eq!(client.heap_bytes, Some(98304));
        assert_eq!(field_of(client, "rx_buffer_size"), "4096u32 as usize");
        assert_eq!(field_of(client, "timeout_ms"), "15000u32 as u64");
    }

    #[test]
    fn a_tls_client_that_asks_for_verification_is_refused() {
        // The default is `insecure="false"`, which the runtime cannot honour:
        // it runs every handshake through `UnsecureProvider`. Fail closed.
        let src = with_service("<https_client id=\"secure\" network=\"$home\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_TLS_UNVERIFIED);
        assert_eq!(
            errors[0].message,
            "TLS certificate verification is not implemented"
        );
        assert_eq!(
            errors[0].labels[0].text,
            "<https_client id=\"secure\"> cannot verify the server certificate; set \
             insecure=\"true\" to accept an unverified connection (development only)"
        );
    }

    #[test]
    fn an_unknown_service_tag_names_the_services() {
        let src = with_service("<ntp_client id=\"clock\" network=\"$home\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_UNSUPPORTED);
        assert_eq!(
            errors[0].message,
            "`<ntp_client>` is not a known element in `# services`; known: `<wifi_station>`, `<http_client>`, `<https_client>`, `<ws_client>`, `<wss_client>`, `<ntp>`"
        );
    }

    #[test]
    fn a_service_id_must_become_a_rust_identifier() {
        let src = with_service("<http_client id=\"2fast\" network=\"$home\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_INVALID);
        assert_eq!(errors[0].message, "invalid http_client");
    }

    #[test]
    fn a_ws_client_lowers_over_the_stations_stack() {
        let src = with_service("<ws_client id=\"ws\" network=\"$home\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("the ws client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.id.raw, "ws");
        assert_eq!(client.network.raw, "home");
        assert_eq!(client.feature, "ws-client");
        assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
        assert_eq!(field_of(client, "tx_buffer_size"), "1024u32 as usize");
        assert_eq!(field_of(client, "timeout_ms"), "10000u32 as u64");
        assert_eq!(board.service_features(), ["ws-client"]);
        assert_eq!(board.max_service_heap(), None);
    }

    #[test]
    fn a_ws_client_requires_the_embassy_runtime() {
        let src = with_service("<ws_client id=\"ws\" network=\"$home\" />");
        let errors = lower_src(&src).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
        assert_eq!(errors[0].message, "ws_client requires embassy");
        assert_eq!(
            errors[0].labels[0].text,
            "<ws_client id=\"ws\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
        );
    }

    #[test]
    fn a_ws_client_network_must_be_a_service_that_has_a_stack() {
        let src = with_service("<ws_client id=\"ws\" network=\"$nope\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
        assert_eq!(
            errors[0].labels[0].text,
            "<ws_client id=\"ws\"> refers to `nope`, which provides no network interface in `# services`"
        );
    }

    #[test]
    fn an_insecure_wss_client_warns_and_still_lowers() {
        let src =
            with_service("<wss_client id=\"secure_ws\" network=\"$home\" insecure=\"true\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("a warning is not an error");
        assert_eq!(board.warnings.len(), 1);
        assert_eq!(board.warnings[0].severity, Severity::Warning);
        assert_eq!(board.warnings[0].code, codes::SERVICE_INSECURE_WARNING);
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.extra_args[0].text(), "true");
        assert_eq!(client.heap_bytes, Some(98304));
        assert_eq!(field_of(client, "rx_buffer_size"), "4096u32 as usize");
        assert_eq!(board.max_service_heap(), Some(98304));
    }

    #[test]
    fn an_ntp_client_lowers_over_the_stations_stack() {
        let src = with_service("<ntp id=\"clock\" network=\"$home\" />");
        let board = lower_src_with(&src, embassy_meta()).expect("the ntp client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.id.raw, "clock");
        assert_eq!(client.network.raw, "home");
        assert_eq!(client.tag, "ntp");
        assert_eq!(client.feature, "ntp");
        assert_eq!(client.ty.text(), "espforge_runtime::NtpClient");
        assert_eq!(field_of(client, "server"), "\"pool.ntp.org\"");
        assert_eq!(field_of(client, "port"), "123u32 as u16");
        assert_eq!(field_of(client, "timeout_ms"), "5000u32 as u64");
        assert_eq!(board.service_features(), ["ntp"]);
    }

    #[test]
    fn an_ntp_client_takes_a_custom_server_and_timeout() {
        let src = with_service(
            "<ntp id=\"clock\" network=\"$home\" server=\"time.google.com\" port=\"1123\" timeout_ms=\"3000\" />",
        );
        let board = lower_src_with(&src, embassy_meta()).expect("the ntp client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(field_of(client, "server"), "\"time.google.com\"");
        assert_eq!(field_of(client, "port"), "1123u32 as u16");
        assert_eq!(field_of(client, "timeout_ms"), "3000u32 as u64");
    }

    #[test]
    fn an_ntp_client_requires_the_embassy_runtime() {
        let src = with_service("<ntp id=\"clock\" network=\"$home\" />");
        let errors = lower_src(&src).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
        assert_eq!(errors[0].message, "ntp requires embassy");
        assert_eq!(
            errors[0].labels[0].text,
            "<ntp id=\"clock\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
        );
    }

    #[test]
    fn an_ntp_client_network_must_be_a_service_that_has_a_stack() {
        let src = with_service("<ntp id=\"clock\" network=\"$nope\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
        assert_eq!(
            errors[0].labels[0].text,
            "<ntp id=\"clock\"> refers to `nope`, which provides no network interface in `# services`"
        );
    }

    #[test]
    fn an_ntp_port_outside_the_udp_range_is_refused() {
        let src = with_service("<ntp id=\"clock\" network=\"$home\" port=\"0\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_INVALID);
        assert_eq!(errors[0].message, "invalid ntp port");
        assert_eq!(
            errors[0].labels[0].text,
            "<ntp id=\"clock\"> port=\"0\" must be in 1..=65535"
        );

        let src = with_service("<ntp id=\"clock\" network=\"$home\" port=\"65536\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_INVALID);
        assert_eq!(errors[0].message, "invalid ntp port");
    }

    #[test]
    fn an_ntp_server_cannot_be_empty() {
        let src = with_service("<ntp id=\"clock\" network=\"$home\" server=\"\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_INVALID);
        assert_eq!(errors[0].message, "invalid ntp server");
        assert_eq!(
            errors[0].labels[0].text,
            "<ntp id=\"clock\"> server=\"\" must not be empty"
        );
    }

    #[test]
    fn a_websocket_buffer_below_its_floor_is_refused() {
        let src = with_service("<ws_client id=\"ws\" network=\"$home\" rx_buffer_size=\"256\" />");
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
        assert_eq!(
            errors[0].labels[0].text,
            "<ws_client id=\"ws\"> rx_buffer_size=\"256\" is below the minimum of 512 bytes"
        );

        // TLS records need more room than plain WebSocket frames do.
        let src = with_service(
            "<wss_client id=\"secure_ws\" network=\"$home\" rx_buffer_size=\"1024\" />",
        );
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
        assert_eq!(
            errors[0].labels[0].text,
            "<wss_client id=\"secure_ws\"> rx_buffer_size=\"1024\" is below the minimum of 4096 bytes"
        );
    }

    const OLED: &str = "# espforge\n\
        \x20 <project name=\"oled\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
        # devices\n\
        \x20 <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />\n\
        # services\n";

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
        // The recipe's slots are filled from the values as written.
        assert_eq!(
            oled.driver.ty,
            crate::model::RustType::parse(
                "espforge_drivers::Ssd1306Display<espforge_drivers::Oled128x32>"
            )
            .unwrap()
        );
        assert_eq!(
            oled.driver.args,
            [
                crate::model::RustExpr::number(0x3C),
                crate::model::RustExpr::parse("espforge_drivers::Oled128x32").unwrap(),
                crate::model::RustExpr::parse("espforge_drivers::DisplayRotation::Rotate180")
                    .unwrap()
            ]
        );
        assert_eq!(oled.driver.feature, "ssd1306");
        assert!(!oled.driver.external, "a bundled feature implements it");
        assert_eq!(board.driver_features(), ["ssd1306"]);
        assert_eq!(board.driver_deps(), ["embedded-graphics"]);
    }

    /// A crate that takes its own address type: the map turns the element's
    /// 7-bit address into the expression its constructor wants.
    const MAPPED_ADDRESS: &str = r##"
driver "address_probe" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "address-crate" { version "1.0.0" }
    bus "i2c" { address allowed="0x20..=0x21" }
    codegen {
        map "address" {
            "0x20" { expr "address_crate::Addr::First" }
            "0x21" { expr "address_crate::Addr::Second" }
        }
        runtime "blocking" {
            type "address_crate::Probe"
            constructor "address_crate::Probe::new({bus_device}, address_crate::Addr::from({address}))"
        }
    }
    example "minimal" #"<address_probe id="probe" bus="$i2c0" address="0x21" />"#
}
"##;

    #[test]
    fn a_mapped_address_reaches_the_constructor_as_an_expression() {
        let session = Session::compose(&[(
            "address-probe.schema.kdl".to_string(),
            MAPPED_ADDRESS.to_string(),
        )])
        .expect("the address probe loads");
        let src = "# espforge\n\
             \x20 <project name=\"mapped\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <address_probe id=\"probe\" bus=\"$i2c0\" address=\"0x21\" />\n\
             # services\n";
        let parsed = parse_espf(&src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let mut meta = meta();
        meta.runtime = Runtime::Blocking;
        let board = lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
        .expect("the mapped address lowers");
        let probe = board.devices[0].as_bus().expect("a bus device");
        assert_eq!(
            probe.driver.args,
            [crate::model::RustExpr::parse(
                "address_crate::Addr::from(address_crate::Addr::Second)"
            )
            .unwrap()]
        );
    }

    /// A crate that takes the bus after another argument (`sen6x` shape).
    const LATE_BUS: &str = r##"
driver "late_bus" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "late-crate" { version "1.0.0" }
    bus "i2c" { address fixed="0x44" }
    codegen {
        runtime "blocking" {
            type "late_crate::Probe"
            constructor "late_crate::Probe::new(&mut espforge_runtime::Delay::new(), {bus_device})"
        }
    }
    example "minimal" #"<late_bus id="probe" bus="$i2c0" address="0x44" />"#
}
"##;

    #[test]
    fn a_bus_may_sit_after_another_argument() {
        let session =
            Session::compose(&[("late-bus.schema.kdl".to_string(), LATE_BUS.to_string())])
                .expect("the late bus schema loads");
        let src = "# espforge\n\
             \x20 <project name=\"late\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <late_bus id=\"probe\" bus=\"$i2c0\" address=\"0x44\" />\n\
             # services\n";
        let parsed = parse_espf(&src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let mut meta = meta();
        meta.runtime = Runtime::Blocking;
        let board = lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
        .expect("the late bus lowers");
        let probe = board.devices[0].as_bus().expect("a bus device");
        assert_eq!(probe.driver.bus_index, Some(1));
        assert_eq!(probe.driver.args.len(), 1);
        assert_eq!(
            probe.driver.args[0],
            crate::model::RustExpr::parse("&mut espforge_runtime::Delay::new()").unwrap()
        );
    }

    /// A composite and its companion: one spec element, two devices.
    const COMPOSED_DRIVERS: &str = r##"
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

    const COMPOSED: &str = "# espforge\n\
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

    fn lower_composed() -> Result<Board, Vec<Diagnostic>> {
        let session = Session::compose(&[(
            "test/composed.kdl".to_string(),
            COMPOSED_DRIVERS.to_string(),
        )])
        .expect("the fixture drivers load");
        let parsed = parse_espf(COMPOSED);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        lower(
            meta(),
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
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
        assert_eq!(touch.driver.init, crate::model::Init::Deferred);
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
        assert_eq!(
            air.driver.ty,
            crate::model::RustType::parse("espforge_drivers::Scd4x").unwrap()
        );
        assert_eq!(
            air.driver.new,
            crate::model::RustPath::parse("espforge_drivers::Scd4x::new").unwrap()
        );
        // The address is the constructor's first argument after the bus, at
        // the position the manifest wrote `{address}`.
        assert_eq!(air.driver.args, [crate::model::RustExpr::number(0x62)]);
        assert!(air.driver.pins.is_empty());
        assert_eq!(board.driver_features(), ["scd4x"]);
        assert!(board.driver_deps().is_empty());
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
        assert!(air.driver.feature.is_empty(), "no bundled feature");
        assert!(air.driver.external, "an external crate implements it");
        assert!(
            board.driver_features().is_empty(),
            "a project using it names no espforge-drivers feature"
        );
        let dependencies = board.driver_dependencies().expect("one dependency");
        assert_eq!(dependencies.len(), 1);
        assert_eq!(dependencies[0].package, "embedded-sht3x");
        assert_eq!(dependencies[0].version.as_deref(), Some("0.2.0"));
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
        assert_eq!(board.driver_features(), ["ssd1306", "scd4x"]);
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
        let src = OLED
            .replace(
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
        assert_eq!(blocking.bus_mode(bus), crate::model::BusMode::Blocking);

        let embassy = lower_src_with(OLED, embassy_meta()).expect("an embassy board lowers");
        let bus = embassy.devices[0]
            .as_bus()
            .expect("the display is a bus device")
            .bus();
        assert_eq!(embassy.bus_mode(bus), crate::model::BusMode::Async);
    }

    /// One controller cannot be in both modes, so a blocking-only and an
    /// async-only driver on one bus is a diagnostic, not a silent guess.
    #[test]
    fn a_blocking_and_an_async_device_on_one_bus_are_refused() {
        use crate::model::{Ident, Owner, OwnerKind, Pin, PinUse, Resource, RuntimeSet};

        let mut cx = LowerCx::new();
        // Pin claims run the chip's pin table, so the context needs a chip.
        cx.set_meta(&meta());
        let owner = Owner::new(OwnerKind::I2c, Ident::new("i2c0", 0..0));
        let sda = cx
            .claim_pin(Pin(6), owner.clone(), 0..0, PinUse::Bidirectional)
            .expect("sda is free");
        let scl = cx
            .claim_pin(Pin(7), owner, 0..0, PinUse::Bidirectional)
            .expect("scl is free");
        let bus = cx.add_bus(Resource::i2c(
            Ident::new("i2c0", 0..0),
            "I2C0".into(),
            sda,
            scl,
            400,
        ));
        for (id, runtimes) in [
            ("oled", RuntimeSet::BLOCKING),
            (
                "future",
                RuntimeSet {
                    blocking: false,
                    asynchronous: true,
                },
            ),
        ] {
            cx.push_device(Device::Bus(BusDevice {
                id: Ident::new(id, 0..0),
                tag: "ssd1306".into(),
                driver: Driver {
                    feature: "ssd1306".into(),
                    deps: Vec::new(),
                    ty: crate::model::RustType::parse(
                        "espforge_drivers::Ssd1306Display<espforge_drivers::Oled128x64>",
                    )
                    .unwrap(),
                    new: crate::model::RustPath::parse("espforge_drivers::Ssd1306Display::new")
                        .unwrap(),
                    fallible: true,
                    pins: Vec::new(),
                    args: vec![crate::model::RustExpr::number(0x3C)],
                    bus_index: Some(0),
                    factory_args: Vec::new(),
                    steps: Vec::new(),
                    async_steps: Vec::new(),
                    runtimes,
                    init: crate::model::Init::Boot,
                    async_ty: None,
                    async_new: None,
                    async_awaits: true,
                    async_feature: None,
                    external: false,
                    dependencies: Vec::new(),
                    manifest: None,
                },
                transport: ResourceBinding::i2c(bus, 0x3C, None, None),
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

    const MODE_PROBE: &str = r##"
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
            type "mode_crate::Probe<espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice<'static, esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>>, espforge_runtime::Delay>"
            constructor "mode_crate::Probe::new({bus_device}, {address}, {delay})"
            endpoint "espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice<'static, esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>>"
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

    /// Lower one probe project, on the runtime it names, against the per-mode
    /// fixture.
    fn lower_mode_probe(runtime: &str) -> Result<Board, Vec<Diagnostic>> {
        let session =
            Session::compose(&[("mode-probe.schema.kdl".to_string(), MODE_PROBE.to_string())])
                .expect("the probe schema loads");
        let src = format!(
            "# espforge\n\
             \x20 <project name=\"mode\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"{runtime}\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <mode_probe id=\"probe\" bus=\"$i2c0\" address=\"0x40\" />\n\
             # services\n"
        );
        let parsed = parse_espf(&src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let mut meta = meta();
        meta.runtime = if runtime == "embassy" {
            Runtime::Embassy
        } else {
            Runtime::Blocking
        };
        lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
    }

    /// Which half of a per-mode crate a project needs is the board's decision:
    /// the same manifest selects `blocking` on a blocking board and `async` on
    /// an embassy one, and an exclusive crate swaps the sets instead of
    /// unioning them.
    #[test]
    fn async_features_reach_the_dependency_only_for_async_buses() {
        let blocking = lower_mode_probe("blocking").expect("the blocking board lowers");
        let dependency = &blocking.driver_dependencies().expect("one dependency")[0];
        assert_eq!(dependency.features, ["blocking"]);
        assert!(!dependency.default_features);

        let asynchronous = lower_mode_probe("embassy").expect("the embassy board lowers");
        let dependency = &asynchronous.driver_dependencies().expect("one dependency")[0];
        assert_eq!(dependency.features, ["async"]);
        assert!(dependency.default_features, "the crate defaults to async");
        assert!(dependency.modes_are_exclusive);
    }

    const SHARED_BLOCKING: &str = r##"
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

    const SHARED_ASYNC: &str = r##"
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

    /// Two devices of one exclusive crate in different modes cannot share a
    /// project: Cargo would compile both halves of the crate.
    #[test]
    fn two_modes_of_one_exclusive_crate_are_refused() {
        let session = Session::compose(&[
            ("a.schema.kdl".to_string(), SHARED_BLOCKING.to_string()),
            ("b.schema.kdl".to_string(), SHARED_ASYNC.to_string()),
        ])
        .expect("both fixtures load");
        let src = "# espforge\n\
             \x20 <project name=\"shared\" />\n\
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
        let errors = lower(
            meta(),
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

    #[test]
    fn an_unknown_device_tag_names_the_displays() {
        let src = OLED.replace("<ssd1306 id=\"oled\"", "<st7789 id=\"lcd\"");
        let errors = lower_src(&src).unwrap_err();
        assert_eq!(errors[0].code, codes::DEVICE_UNSUPPORTED);
        assert_eq!(
            errors[0].message,
            "`<st7789>` is not a known element in `# devices`; known: `<led>`, `<button>`, `<rmt_tx>`, `<rmt_rx>`, `<ssd1306>`, `<pwm_led>`, `<ili9341>`, `<scd4x>`, `<adxl345>`, `<sht31>`, `<sht4x>`, `<ads111x>`, `<bme680>`, `<mhz19b>`, `<hx711>`, `<dht22>`, `<tm1637>`, `<ws2812_rmt>`"
        );
    }

    const TFT: &str = "# espforge\n\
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
            .map(|(arg, pin)| (arg.as_str(), pin.pin().0))
            .collect();
        assert_eq!(pins, [("dc", 4), ("reset", 5), ("backlight", 6)]);
        for pin in [4, 5, 6] {
            let claim = board.resources.claim_of(Pin(pin)).unwrap();
            assert_eq!(claim.owner.kind, OwnerKind::Device("ili9341".into()));
            assert_eq!(claim.need, PinUse::Output);
        }
        // The control lines are the recipe's pin templates, filled in.
        assert_eq!(
            tft.driver.args[0],
            crate::model::RustExpr::parse(
                "esp_hal::gpio::Output::new(unsafe { registry.peripherals.GPIO4.clone_unchecked() }, esp_hal::gpio::Level::Low, esp_hal::gpio::OutputConfig::default())"
            )
            .unwrap()
        );
        // An optional pin is an `Option` the driver takes.
        let optional = tft.driver.args[2].text();
        assert!(optional.starts_with("Some"), "{optional}");
        assert_eq!(
            tft.driver.args[3],
            crate::model::RustExpr::parse("espforge_drivers::Orientation::Landscape").unwrap()
        );
        assert_eq!(
            tft.driver.args[4],
            crate::model::RustExpr::parse("espforge_drivers::ColorOrder::Bgr").unwrap()
        );
        assert_eq!(board.driver_features(), ["ili9341"]);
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
        assert_eq!(tft.driver.args[2].text(), "None");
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

    // ---- transactional lowering (WS-B) ---------------------------------
    //
    // Each case below is one mistake followed by a correct element that reuses
    // the resources the failed element had already claimed. Exactly one
    // diagnostic means the failed element's claims were rolled back; without
    // the journal the second element reports phantom conflicts of its own.

    #[test]
    fn a_failed_i2c_bus_leaves_its_pins_free() {
        let src = I2C.replace(
            "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
            "  <i2c id=\"i2c0\" sda=\"6\" scl=\"6\" frequency=\"100kHz\" />\n\
             \x20 <i2c id=\"i2c1\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
        );
        // A second controller needs a chip that has one: esp32c3 has only
        // `I2C0`, so this rollback case runs on an esp32s3.
        let errors = lower_on("esp32s3", &src).unwrap_err();
        assert_eq!(
            errors.len(),
            1,
            "one wiring mistake, one diagnostic: {errors:#?}"
        );
        assert_eq!(errors[0].code, codes::CONFLICT_I2C_WIRING);
    }

    /// esp32c3 has one general-purpose controller, so a second `<spi>` cannot
    /// pick another id: it is a duplicate id, refused before it claims a pin.
    /// The pin rollback this case used to exercise is covered by the i2c and
    /// uart cases around it.
    #[test]
    fn a_second_spi_controller_is_refused_before_any_pin_is_claimed() {
        let src = "# espforge\n\
            \x20 <project name=\"spi\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"9\" mode=\"0\" />\n\
            \x20 <spi id=\"spi2\" sclk=\"10\" mosi=\"7\" miso=\"18\" mode=\"0\" />\n\
            # devices\n\
            # services\n";
        let errors = lower_src(src).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].code, codes::ID_DUPLICATE);
        assert_eq!(
            errors[0].labels[0].text,
            "<spi id=\"spi2\">: `spi2` is already the id of <spi id=\"spi2\">"
        );
    }

    #[test]
    fn failed_uart_lowering_rolls_back_its_peripheral_and_pins() {
        let src = "# espforge\n\
            \x20 <project name=\"uart\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" />\n\
            \x20 <uart id=\"other\" uart=\"UART2\" tx=\"7\" rx=\"5\" />\n\
            \x20 <uart id=\"third\" uart=\"UART2\" tx=\"7\" rx=\"8\" />\n\
            # devices\n\
            # services\n";
        // A third port needs a chip that has one: esp32c3 has `UART0..UART1`.
        let errors = lower_on("esp32s3", src).unwrap_err();
        // `other` claimed UART2 and TX 7 before RX 5 clashed: `third` gets both
        // back, so the only problem left is the RX conflict itself.
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].code, codes::CONFLICT_PIN);
        assert_eq!(
            errors[0].labels[0].text,
            "<uart id=\"uart1\"> and <uart id=\"other\"> both use GPIO5"
        );
    }

    #[test]
    fn failed_device_lowering_rolls_back_its_aux_pins() {
        let src = "# espforge\n\
            \x20 <project name=\"tft\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" mode=\"0\" />\n\
            \x20 <gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio5\" pin=\"5\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio20\" pin=\"20\" direction=\"output\" />\n\
            # devices\n\
            \x20 <ili9341 id=\"tft\" bus=\"$spi2\" cs=\"9\" dc=\"$gpio4\" reset=\"$gpio5\" />\n\
            \x20 <ili9341 id=\"lcd\" bus=\"$spi2\" cs=\"10\" dc=\"$gpio6\" reset=\"$gpio5\" />\n\
            \x20 <ili9341 id=\"third\" bus=\"$spi2\" cs=\"18\" dc=\"$gpio6\" reset=\"$gpio20\" />\n\
            # services\n";
        let errors = lower_src(src).unwrap_err();
        // `lcd` claimed DC 6 before its RESET clashed with `tft`; `third` can
        // use DC 6, so the display after the broken one is not blamed too.
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].code, codes::CONFLICT_PIN);
        assert_eq!(
            errors[0].labels[0].text,
            "<ili9341 id=\"tft\"> and <ili9341 id=\"lcd\"> both use GPIO5"
        );
    }

    const UART_PROBE_BLOCKING: &str = r##"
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

    const UART_PROBE_ASYNC: &str = r##"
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
    fn lower_uart_probe(manifest: &str, devices: &str) -> Result<Board, Vec<Diagnostic>> {
        let session =
            Session::compose(&[("uart-probe.schema.kdl".to_string(), manifest.to_string())])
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
        lower(
            meta(),
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
    }

    /// A dual-bus driver picks the recipe its `bus=` reference names: the
    /// other transport's attributes and Cargo features are not part of that
    /// build.
    const DUAL_PROBE: &str = r##"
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

    fn lower_dual_probe(peripherals: &str, device: &str) -> Result<Board, Vec<Diagnostic>> {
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
        lower(
            meta(),
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
    }

    #[test]
    fn a_dual_transport_driver_binds_the_bus_the_spec_names() {
        let i2c = lower_dual_probe(
            "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
            "  <dual_probe id=\"env\" bus=\"$i2c0\" address=\"0x76\" />\n",
        )
        .expect("the i2c transport lowers");
        let device = i2c.devices[0].as_bus().expect("a bus device");
        assert_eq!(device.driver.ty.text(), "dual::i2c::Dual");
        assert_eq!(device.transport.class(), "i2c");
        assert_eq!(device.transport.address(), Some(0x76));
        assert_eq!(device.driver.dependencies[0].features, ["i2c"]);

        let spi = lower_dual_probe(
            "  <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"9\" mode=\"0\" />\n",
            "  <dual_probe id=\"env\" bus=\"$spi2\" cs=\"10\" />\n",
        )
        .expect("the spi transport lowers");
        let device = spi.devices[0].as_bus().expect("a bus device");
        assert_eq!(device.driver.ty.text(), "dual::spi::Dual");
        assert_eq!(device.transport.class(), "spi");
        assert_eq!(device.transport.require_pin("cs").pin().0, 10);
        assert_eq!(device.driver.dependencies[0].features, ["spi"]);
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
        use crate::devices::recipe::DriverElement;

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
        let session =
            Session::compose(&[("pin-probe.schema.kdl".to_string(), PIN_PROBE.to_string())])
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
        cx.set_meta(&meta());
        for (node, tag) in peripherals.iter().zip(["i2c", "gpio", "gpio"]) {
            session
                .element(tag)
                .unwrap_or_else(|| panic!("`<{tag}>` is implemented"))
                .lower(node, &mut cx)
                .unwrap_or_else(|error| panic!("`<{tag}>` lowers: {error:?}"));
        }
        DriverElement::new("pin_probe")
            .lower(&devices[0], &mut cx)
            .expect("the probe lowers");

        let board = cx.into_board(meta()).expect("the board is consistent");
        let device = board.devices[0].as_bus().expect("a bus device");
        let ready = device
            .driver
            .args
            .iter()
            .map(|arg| arg.text())
            .find(|text| text.contains("Input::new"))
            .expect("the input line is a constructor argument");
        assert!(ready.contains("esp_hal::gpio::Pull::Up"), "{ready}");
        assert!(
            device.driver.pins.iter().any(|(name, _)| name == "ready"),
            "the input line is claimed"
        );
    }

    /// A manifest-level bidirectional line: it becomes the flex wrapper as a
    /// constructor argument and the pin is claimed for a line that both drives
    /// and reads.
    #[test]
    fn a_bidirectional_pin_reaches_the_constructor_as_a_flex() {
        use crate::devices::recipe::DriverElement;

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
        cx.set_meta(&meta());
        for (node, tag) in peripherals.iter().zip(["i2c", "gpio"]) {
            session
                .element(tag)
                .unwrap_or_else(|| panic!("`<{tag}>` is implemented"))
                .lower(node, &mut cx)
                .unwrap_or_else(|error| panic!("`<{tag}>` lowers: {error:?}"));
        }
        DriverElement::new("flex_probe")
            .lower(&devices[0], &mut cx)
            .expect("the probe lowers");

        let board = cx.into_board(meta()).expect("the board is consistent");
        let device = board.devices[0].as_bus().expect("a bus device");
        let line = device
            .driver
            .args
            .iter()
            .map(|arg| arg.text())
            .find(|text| text.contains("Bidirectional::new"))
            .expect("the switching line is a constructor argument");
        assert!(line.contains("esp_hal::gpio::Pull::Up"), "{line}");
        let (_, claim) = device
            .driver
            .pins
            .iter()
            .find(|(name, _)| name == "line")
            .expect("the switching line is claimed");
        assert_eq!(claim.claim().need, PinUse::Bidirectional);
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
        assert_eq!(&src[errors[0].primary.clone()], "devices");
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
        assert_eq!(&src[errors[0].primary.clone()], "red_led");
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

    // ---- WS-D: the chip's pin table ----

    /// One `<gpio>` and one `<led>` that claims it, so the pin rules are the
    /// only thing a test has to change.
    const LED_ON_PIN: &str = "# espforge\n\
        \x20 <project name=\"pins\" />\n\
        \x20 <chip type=\"esp32\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio34\" pin=\"34\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio34\" />\n\
        # services\n";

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
        let board = lower_src(BUTTON).expect("a warning does not stop lowering");
        let strapping: Vec<_> = board
            .warnings
            .iter()
            .filter(|warning| warning.code == codes::GPIO_STRAPPING)
            .collect();
        assert_eq!(strapping.len(), 1, "{:#?}", board.warnings);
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
}
