//! Lowering: walk `# peripherals`, `# devices` and `# services` in rank order,
//! find the registered element for each tag, and build the board.
//!
//! An unknown tag is reported from the schema ∩ registry, so the "known"
//! list in the message cannot drift from what actually exists.

use crate::diag::{Diagnostic, codes};
use crate::options::Options;
use crate::deps::Dependency;
use crate::parse::{ParsedNode, node_span};
use crate::compiler::context::{LowerCx, Lowered, Reported};
use crate::compiler::core::{Console, CoreSettings, ProjectConfig, Runtime};
use crate::compiler::records::GpioDecl;
use crate::compiler::session::Session;

/// Lower the hardware sections onto `meta`, in rank order.
///
/// Diagnostics are collected and returned together; a `Board` exists only when
/// there are none. A bus pin on a declared `<gpio>` stops the walk before the
/// devices, in the legacy order the diagnostics corpus pins. Devices are
/// lowered after the peripherals they bind to, and services last: a pass over
/// a failed one below it would only report the same missing reference twice.
pub fn lower(
    core: CoreSettings,
    options: Options,
    peripherals: &[ParsedNode<'_>],
    devices: &[ParsedNode<'_>],
    services: &[ParsedNode<'_>],
    session: &Session,
) -> Result<Lowered, Vec<Diagnostic>> {
    let config = ProjectConfig::from_core_and_options(core, options);
    lower_with_config(config, peripherals, devices, services, session)
}

/// Lower with the typed project config from option resolution.
pub fn lower_with_config(
    config: ProjectConfig,
    peripherals: &[ParsedNode<'_>],
    devices: &[ParsedNode<'_>],
    services: &[ParsedNode<'_>],
    session: &Session,
) -> Result<Lowered, Vec<Diagnostic>> {
    let cx = lower_cx(config.clone(), peripherals, devices, services, session);
    cx.into_board_with_config(config)
}

fn lower_cx<'s>(
    config: ProjectConfig,
    peripherals: &[ParsedNode<'_>],
    devices: &[ParsedNode<'_>],
    services: &[ParsedNode<'_>],
    session: &'s Session,
) -> LowerCx<'s> {
    let core = config.core();
    let options = config.options();
    let mut cx = LowerCx::with_schema(session.schema());
    cx.set_core(&core);
    cx.set_options(options);
    hold_runtime_resources(&mut cx, &core);
    let peripherals: Vec<&ParsedNode<'_>> = peripherals.iter().collect();
    lower_section("peripherals", &peripherals, session, &mut cx);
    check_bus_gpio_declarations(&mut cx);
    // Legacy stopped at the first bus/gpio conflict before a device could
    // claim the same pin, and the corpus pins that single error. Keep that
    // order: a device is not lowered onto a pin the board already called out.
    // Peripherals are all lowered first, so a `<gpio>` written after the bus
    // that uses its pin still reaches this pass.
    if cx.has_errors() {
        return cx;
    }
    let devices: Vec<&ParsedNode<'_>> = devices.iter().collect();
    lower_section("devices", &devices, session, &mut cx);
    check_unique_binding_params(&mut cx);
    if cx.has_errors() {
        return cx;
    }
    check_bus_modes(&mut cx);
    check_exclusive_driver_modes(&mut cx);
    check_driver_dependencies(&mut cx);
    if cx.has_errors() {
        return cx;
    }
    cx.resolve_bus_modes();
    let services: Vec<&ParsedNode<'_>> = services.iter().collect();
    lower_section("services", &services, session, &mut cx);
    cx
}

/// Test-only view of the internal lowering graph before sealing.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct TestBoard {
    pub meta: CoreSettings,
    pub devices: Vec<crate::compiler::records::Device>,
    pub resources: crate::compiler::records::ResourceGraph,
    pub services: Vec<crate::compiler::records::Service>,
}

#[cfg(test)]
impl TestBoard {
    pub fn bus_mode(&self, bus: crate::compiler::records::BusId) -> crate::compiler::records::BusMode {
        crate::compiler::records::bus_mode_of(&self.devices, self.meta.runtime, bus)
    }

    pub fn service_features(&self) -> Vec<&str> {
        self.services
            .iter()
            .filter_map(|service| match service {
                crate::compiler::records::Service::Protocol(protocol) => Some(protocol.feature.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn max_service_heap(&self) -> Option<u32> {
        self.services
            .iter()
            .filter_map(|service| match service {
                crate::compiler::records::Service::Protocol(protocol) => protocol.heap_bytes,
                _ => None,
            })
            .max()
    }
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct RawLowered {
    pub board: TestBoard,
    pub warnings: Vec<Diagnostic>,
}

/// Test-only lowering entry point that returns the internal graph view.
#[cfg(test)]
pub(crate) fn lower_raw(
    meta: CoreSettings,
    options: Options,
    peripherals: &[ParsedNode<'_>],
    devices: &[ParsedNode<'_>],
    services: &[ParsedNode<'_>],
    session: &Session,
) -> Result<RawLowered, Vec<Diagnostic>> {
    let config = ProjectConfig::from_core_and_options(meta.clone(), options);
    let cx = lower_cx(config, peripherals, devices, services, session);
    if cx.has_errors() {
        return Err(cx.into_board(meta).expect_err("errors were reported"));
    }
    let (devices, resources, services, warnings, options) = cx.snapshot();
    Ok(RawLowered {
        board: TestBoard {
            meta,
            devices,
            resources,
            services,
        },
        warnings: {
            let _ = options;
            warnings
        },
    })
}

/// Record what the generated `main()` takes for itself, before any element is
/// lowered.
///
/// The console binds `UART0` and, under embassy, `esp_rtos::start` takes a
/// timer group timer and an interrupt line of its own. Holding those names in
/// the graph turns a spec that asks for the same silicon into a located error
/// instead of a collision nobody sees until hardware.
fn hold_runtime_resources(cx: &mut LowerCx<'_>, meta: &CoreSettings) {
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
    if meta.runtime == Runtime::Embassy {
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
/// bus resource's [`crate::schema::BindingContract::unique_param`] — an I2C
/// address today — so a bus with a connection value of its own needs data, not
/// a third check. Report the first device and name both: the wiring, not the
/// driver, is what has to change.
fn check_unique_binding_params(cx: &mut LowerCx<'_>) {
    // (bus, parameter, value, tag, id, span) for every device whose bus names a
    // unique parameter and whose binding carries one.
    type Entry = (
        crate::compiler::records::BusId,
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
        .filter_map(crate::compiler::records::Device::as_bus)
    {
        let bus = device.transport.bus();
        let Some(resource) = cx.bus(bus) else {
            continue;
        };
        let Some(contract) = crate::compiler::resource::binding_contract(cx.schema(), resource.class())
        else {
            continue;
        };
        let Some(unique) = contract.unique_param.as_ref() else {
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

    let mut claimed: Vec<(crate::compiler::records::BusId, String, u32)> = Vec::new();
    let mut conflicts: Vec<(
        crate::diag::DiagCode,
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
        let Some(contract) = crate::compiler::resource::binding_contract(cx.schema(), resource.class())
        else {
            continue;
        };
        let Some(unique) = contract.unique_param.as_ref() else {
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
pub(crate) fn check_bus_modes(cx: &mut LowerCx<'_>) {
    // Collect first: reporting needs `&mut cx`, which the device list borrow
    // forbids while it is alive.
    let mut buses: Vec<crate::compiler::records::BusId> = Vec::new();
    for device in cx
        .devices()
        .iter()
        .filter_map(crate::compiler::records::Device::as_bus)
    {
        if !buses.contains(&device.bus()) {
            buses.push(device.bus());
        }
    }
    let mut conflicts: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for bus in buses {
        // The state owns the decision; this check only reports it.
        if cx.bus_mode_state(bus) != crate::compiler::records::BusModeState::Conflicting {
            continue;
        }
        // The bus is mixed, so both kinds exist. Only this error path needs to
        // name them.
        let blocking = cx
            .devices()
            .iter()
            .filter_map(crate::compiler::records::Device::as_bus)
            .find(|other| other.bus() == bus && other.driver.runtimes.blocking_only());
        let asynchronous = cx
            .devices()
            .iter()
            .filter_map(crate::compiler::records::Device::as_bus)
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
        .filter_map(crate::compiler::records::Device::as_bus)
    {
        // The mode the bus resolves to, which is what emission reads for the
        // dependency's feature set: a dual-mode driver follows its bus, so a
        // blocking-only device beside it decides the answer. Asking the
        // project's runtime instead reported a conflict on a pair that both
        // use the blocking API.
        let state = cx.bus_mode_state(device.bus());
        if state == crate::compiler::records::BusModeState::Conflicting {
            // `E0909` already names this bus and the pair on it. The bus has
            // no mode to compare, so this check would only repeat that error.
            continue;
        }
        let mode = match state.resolve(cx.runtime()) {
            crate::compiler::records::BusMode::Async => "async",
            crate::compiler::records::BusMode::Blocking => "blocking",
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

/// Two drivers that name one crate from different sources cannot share a
/// project: Cargo would silently pick one. Report the conflict at the second
/// device so the user sees the `.espf` element that has to change.
fn check_driver_dependencies(cx: &mut LowerCx<'_>) {
    struct Sighting {
        tag: String,
        id: String,
        span: std::ops::Range<usize>,
        manifest: String,
        dependencies: Vec<Dependency>,
    }
    let mut sightings: Vec<Sighting> = Vec::new();
    for device in cx.devices() {
        let Some(driver) = device.driver() else {
            continue;
        };
        // The mode emission will apply to the dependency features. A mixed
        // bus already reported `E0909` and has no mode to resolve.
        let asynchronous = match device {
            crate::compiler::records::Device::Bus(bus) => {
                let state = cx.bus_mode_state(bus.bus());
                if state == crate::compiler::records::BusModeState::Conflicting {
                    continue;
                }
                state.resolve(cx.runtime()) == crate::compiler::records::BusMode::Async
            }
            crate::compiler::records::Device::Pins(_) => cx.runtime() == Runtime::Embassy,
            _ => continue,
        };
        let class = match device {
            crate::compiler::records::Device::Bus(bus) => Some(bus.transport.class()),
            _ => None,
        };
        let mut dependencies = recipe_dependencies(cx.schema(), device.tag(), class).to_vec();
        for dependency in &mut dependencies {
            dependency.use_mode(asynchronous);
        }
        if dependencies.is_empty() {
            continue;
        }
        let manifest = driver
            .manifest
            .clone()
            .unwrap_or_else(|| format!("bundled <{}>", device.tag()));
        sightings.push(Sighting {
            tag: device.tag().to_string(),
            id: device.id().raw.clone(),
            span: device.id().span.clone(),
            manifest,
            dependencies,
        });
    }
    // An external peripheral package names crates too; its dependencies join
    // the same source-conflict check so Cargo cannot pick one silently.
    let asynchronous = cx.runtime() == Runtime::Embassy;
    for resource in cx.buses() {
        let Some(element) = cx.schema().element(resource.class()) else {
            continue;
        };
        if element.peripheral.is_none() || element.dependencies.is_empty() {
            continue;
        }
        let mut dependencies = element.dependencies.clone();
        for dependency in &mut dependencies {
            dependency.use_mode(asynchronous);
        }
        sightings.push(Sighting {
            tag: resource.class().to_string(),
            id: resource.id().raw.clone(),
            span: resource.id().span.clone(),
            manifest: element
                .source
                .clone()
                .unwrap_or_else(|| format!("bundled <{}>", resource.class())),
            dependencies,
        });
    }

    let mut first: Vec<(String, Dependency, String, String, String)> = Vec::new();
    let mut conflicts: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut reported: Vec<String> = Vec::new();
    for sighting in sightings {
        for dependency in sighting.dependencies {
            let known = first
                .iter()
                .position(|(package, ..)| *package == dependency.package);
            let Some(index) = known else {
                first.push((
                    dependency.package.clone(),
                    dependency,
                    sighting.tag.clone(),
                    sighting.id.clone(),
                    sighting.manifest.clone(),
                ));
                continue;
            };
            let (_, kept, first_tag, first_id, first_manifest) = &first[index];
            if kept.same_source(&dependency) || reported.contains(&dependency.package) {
                continue;
            }
            reported.push(dependency.package.clone());
            let mut label = format!(
                "<{} id=\"{}\"> names `{}` with a different source than <{first_tag} id=\"{first_id}\"> (`{}` vs `{first_manifest}`)",
                sighting.tag, sighting.id, dependency.package, sighting.manifest
            );
            if let (Some(kept_version), Some(wanted_version)) = (&kept.version, &dependency.version)
            {
                label.push_str(&format!(
                    "; `{kept_version}` and `{wanted_version}` do not overlap"
                ));
            }
            label.push_str("; use one source, narrow a requirement, or rename one crate");
            conflicts.push((sighting.span.clone(), label));
        }
    }
    for (span, label) in conflicts {
        cx.report(
            codes::DEVICE_DRIVER_DEPENDENCY_CONFLICT,
            span,
            "driver dependency conflict",
            label,
        );
    }
}

/// The effective dependency list of one driver recipe, for its bus transport.
fn recipe_dependencies<'a>(
    schema: &'a crate::schema::Schema,
    tag: &str,
    class: Option<&str>,
) -> &'a [Dependency] {
    let Some(element) = schema.element(tag) else {
        return &[];
    };
    let Some(recipe) = element.driver.as_ref() else {
        return &[];
    };
    let selected = if recipe.transports.is_empty() {
        recipe
    } else {
        let wanted = class.unwrap_or("none");
        let Some(known) = recipe.transports.iter().find(|known| known.bus == wanted) else {
            return &[];
        };
        known
    };
    if selected.dependencies.is_empty() {
        &element.dependencies
    } else {
        &selected.dependencies
    }
}

pub(crate) fn lower_section<'s>(
    section: &str,
    nodes: &[&ParsedNode<'_>],
    session: &'s Session,
    cx: &mut LowerCx<'s>,
) {
    for node in nodes {
        let definition = session
            .schema()
            .element(node.tag_name)
            .filter(|definition| definition.section == section)
            .filter(|definition| session.has_implementation(&definition.tag));
        match definition {
            Some(definition) => {
                // One element is one transaction: a bus whose second pin
                // conflicts must not leave its first pin (or its peripheral)
                // claimed. The checkpoint is taken immediately before the
                // single lower call, and rolled back only when it reports.
                let checkpoint = cx.checkpoint();
                if lower_element(node, definition, cx).is_err() {
                    cx.rollback(checkpoint);
                } else if section == "devices"
                    && let Some(interface) = definition.provides.as_deref()
                {
                    let id = cx.ident(node);
                    cx.add_provider(interface, id.raw);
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

/// One exhaustive dispatch over tags and the four recipe doors.
pub(crate) fn lower_element<'s>(
    node: &ParsedNode<'_>,
    definition: &'s crate::schema::Element,
    cx: &mut LowerCx<'s>,
) -> Result<(), Reported> {
    use crate::compiler::devices::pin::PinRecipeElement;
    use crate::compiler::devices::recipe::DriverElement;
    use crate::compiler::peripherals::adc::Adc;
    use crate::compiler::peripherals::gpio::Gpio;
    use crate::compiler::peripherals::recipe::PeripheralElement;
    use crate::compiler::peripherals::reserve::Reserve;
    use crate::compiler::peripherals::uart::Uart;
    use crate::compiler::peripherals::wifi::Wifi;
    use crate::compiler::services::recipe::ServiceRecipeElement;
    use crate::compiler::services::wifi_station::WifiStationElement;
    let tag = node.tag_name;
    match tag {
        "gpio" => Gpio.lower(node, definition, cx),
        "uart" => Uart.lower(node, definition, cx),
        "adc" => Adc.lower(node, definition, cx),
        "wifi" => Wifi.lower(node, definition, cx),
        "reserve" => Reserve.lower(node, definition, cx),
        "wifi_station" => WifiStationElement.lower(node, definition, cx),
        _ if definition.recipe.is_some() => PinRecipeElement::new(tag).lower(node, definition, cx),
        _ if definition.driver.is_some() => DriverElement::new(tag).lower(node, definition, cx),
        _ if definition.service_recipe.is_some() => {
            ServiceRecipeElement::new(tag).lower(node, definition, cx)
        }
        _ if definition.peripheral.is_some() => {
            PeripheralElement::new(tag.to_string()).lower(node, definition, cx)
        }
        _ => Err(cx.internal(
            node_span(node),
            format!("`<{tag}>` has no lowering implementation"),
        )),
    }
}

/// The tags that can appear in `section`, in schema order.
fn known_tags(section: &str, session: &Session) -> Vec<String> {
    session.known_tags(section)
}
