//! Lowering: walk `# peripherals`, `# devices` and `# services` in rank order,
//! find the registered element for each tag, and build the board.
//!
//! An unknown tag is reported from the schema ∩ registry, so the "known"
//! list in the message cannot drift from what actually exists.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::{Diagnostic, codes};

use crate::element::{Element, LowerCx};
use crate::schema::Session;
use espforge_ir::model::{Console, GpioDecl, LoweredBoard, Meta};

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
) -> Result<LoweredBoard, Vec<Diagnostic>> {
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
    check_unique_binding_params(&mut cx);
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
    if meta.console == Console::JtagSerial {
        cx.hold(
            "USB_DEVICE",
            "the JTAG-serial console",
            "use the UART console with `<console type=\"uart\" />` if another element needs the USB peripheral",
        );
    }
    if meta.ota.is_some() {
        cx.hold(
            "FLASH",
            "OTA firmware updates (`<ota>`)",
            "remove `<ota />` from `# espforge` if another element needs raw FLASH access",
        );
    }
    if meta.runtime == espforge_ir::model::Runtime::Embassy {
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

/// A pin a `<gpio>` declared cannot also be the bus's own line: the gpio is a
/// second user of the pin, and the diagnostic points at the gpio.
///
/// Every kind of resource pin is checked the same way — an SPI chip select
/// written on the `<spi>` block included. A block whose pins are claimed by
/// its channels (`<rmt>`) owns none here, so it needs no skip.
fn check_bus_gpio_declarations(cx: &mut LowerCx<'_>) {
    let gpios: Vec<GpioDecl> = cx.gpios().to_vec();
    let mut found: Option<(std::ops::Range<usize>, String)> = None;
    for resource in cx.buses() {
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

/// Two devices that answer to the same connection value on one bus cannot be
/// told apart. The value, its diagnostic code and its wording come from the
/// bus resource's [`espforge_schema::BindingContract::unique_param`] — an I2C
/// address today — so a bus with a connection value of its own needs data, not
/// a third check. Report the first device and name both: the wiring, not the
/// driver, is what has to change.
fn check_unique_binding_params(cx: &mut LowerCx<'_>) {
    // (bus, parameter, value, tag, id, span) for every device whose bus names a
    // unique parameter and whose binding carries one.
    type Entry = (
        espforge_ir::model::BusId,
        String,
        u32,
        String,
        String,
        std::ops::Range<usize>,
    );
    let mut devices: Vec<Entry> = Vec::new();
    for device in cx
        .devices()
        .iter()
        .filter_map(espforge_ir::model::Device::as_bus)
    {
        let bus = device.transport.bus();
        let Some(resource) = cx.bus(bus) else {
            continue;
        };
        let Some(unique) = resource.binding().unique_param.as_ref() else {
            continue;
        };
        let Some(value) = device.transport.number(&unique.name) else {
            continue;
        };
        devices.push((
            bus,
            unique.name.clone(),
            value,
            device.tag.clone(),
            device.id.raw.clone(),
            device.id.span.clone(),
        ));
    }

    let mut claimed: Vec<(espforge_ir::model::BusId, String, u32)> = Vec::new();
    let mut conflicts: Vec<(
        espforge_diagnostics::DiagCode,
        std::ops::Range<usize>,
        String,
        String,
    )> = Vec::new();
    for (index, (bus, param, value, tag, id, span)) in devices.iter().enumerate() {
        if claimed.contains(&(*bus, param.clone(), *value)) {
            continue;
        }
        claimed.push((*bus, param.clone(), *value));
        let Some((.., other_tag, other_id, _)) =
            devices[index + 1..]
                .iter()
                .find(|(other_bus, other_param, other_value, ..)| {
                    other_bus == bus && other_param == param && other_value == value
                })
        else {
            continue;
        };
        let Some(resource) = cx.bus(*bus) else {
            continue;
        };
        let Some(unique) = resource.binding().unique_param.as_ref() else {
            continue;
        };
        conflicts.push((
            unique.code,
            span.clone(),
            format!("{} conflict", unique.noun.to_lowercase()),
            format!(
                "<{tag} id=\"{id}\"> and <{other_tag} id=\"{other_id}\"> both use {param} \
                 0x{value:02X} on <{} id=\"{}\">",
                resource.class(),
                resource.id().raw
            ),
        ));
    }
    for (code, span, message, label) in conflicts {
        cx.report(code, span, message, label);
    }
}

/// A blocking-only and an async-only driver on one controller cannot both be
/// right: the controller is in one mode. Report the second device instead of
/// silently picking a mode that breaks the other part at run time.
fn check_bus_modes(cx: &mut LowerCx<'_>) {
    // Collect first: reporting needs `&mut cx`, which the device list borrow
    // forbids while it is alive.
    let mut buses: Vec<espforge_ir::model::BusId> = Vec::new();
    for device in cx
        .devices()
        .iter()
        .filter_map(espforge_ir::model::Device::as_bus)
    {
        if !buses.contains(&device.bus()) {
            buses.push(device.bus());
        }
    }
    let mut conflicts: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for bus in buses {
        // The state owns the decision; this check only reports it.
        if cx.bus_mode_state(bus) != espforge_ir::model::BusModeState::Conflicting {
            continue;
        }
        // The bus is mixed, so both kinds exist. Only this error path needs to
        // name them.
        let blocking = cx
            .devices()
            .iter()
            .filter_map(espforge_ir::model::Device::as_bus)
            .find(|other| other.bus() == bus && other.driver.runtimes.blocking_only());
        let asynchronous = cx
            .devices()
            .iter()
            .filter_map(espforge_ir::model::Device::as_bus)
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
            asynchronous.id.span.clone(),
            format!(
                "<{} id=\"{}\"> needs an async bus, but <{} id=\"{}\"> needs a blocking one; \
                 move one device to another <{bus_kind}> than <{bus_kind} id=\"{bus_id}\">",
                asynchronous.tag, asynchronous.id.raw, blocking.tag, blocking.id.raw
            ),
        ));
    }
    for (span, label) in conflicts {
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
    for device in cx
        .devices()
        .iter()
        .filter_map(espforge_ir::model::Device::as_bus)
    {
        // The mode the bus resolves to, which is what emission reads for the
        // dependency's feature set: a dual-mode driver follows its bus, so a
        // blocking-only device beside it decides the answer. Asking the
        // project's runtime instead reported a conflict on a pair that both
        // use the blocking API.
        let state = cx.bus_mode_state(device.bus());
        if state == espforge_ir::model::BusModeState::Conflicting {
            // `E0909` already names this bus and the pair on it. The bus has
            // no mode to compare, so this check would only repeat that error.
            continue;
        }
        let mode = match state.resolve(cx.runtime()) {
            espforge_ir::model::BusMode::Async => "async",
            espforge_ir::model::BusMode::Blocking => "blocking",
        };
        // The crates whose two halves are one feature each: lowering already
        // kept their names.
        for package in &device.driver.exclusive_crates {
            let known = first.iter().position(|(known, ..)| known == package);
            let Some(index) = known else {
                first.push((
                    package.clone(),
                    mode,
                    device.tag.clone(),
                    device.id.raw.clone(),
                ));
                continue;
            };
            let (_, first_mode, first_tag, first_id) = &first[index];
            if *first_mode == mode || reported.contains(package) {
                continue;
            }
            reported.push(package.clone());
            conflicts.push((
                device.id.span.clone(),
                format!(
                    "<{} id=\"{}\"> needs the {mode} API of `{}`, but <{} id=\"{}\"> needs its \
                     {first_mode} API; the crate enables one or the other",
                    device.tag, device.id.raw, package, first_tag, first_id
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

fn lower_section<'s>(
    section: &str,
    nodes: &[&ParsedNode<'_>],
    session: &'s Session,
    cx: &mut LowerCx<'s>,
) {
    for node in nodes {
        match element_for(section, node.tag_name, session) {
            Some((element, definition)) => {
                // One element is one transaction: a bus whose second pin
                // conflicts must not leave its first pin (or its peripheral)
                // claimed, or the next element reports a conflict on a pin
                // nobody owns. The checkpoint is taken here, immediately
                // before the single `lower` call, and rolled back only when it
                // reports.
                let checkpoint = cx.checkpoint();
                if element.lower(node, definition, cx).is_err() {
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

/// The implementation whose tag matches **and** whose schema section is the
/// one being walked, with the definition it lowers against.
fn element_for<'a>(
    section: &str,
    tag: &str,
    session: &'a Session,
) -> Option<(&'a dyn Element, &'a espforge_schema::Element)> {
    let definition = session.schema().element(tag)?;
    if definition.section != section {
        return None;
    }
    session.element(tag).map(|element| (element, definition))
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
