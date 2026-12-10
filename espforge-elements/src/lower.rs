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
mod tests;
