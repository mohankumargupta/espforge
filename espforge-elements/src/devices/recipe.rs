//! Generic driver lowering: one interpreter for every driver recipe.
//!
//! A display and a sensor differ only in data the schema already carries: the
//! bus they attach to, the pins they claim, and the Rust expression
//! each allowed attribute spelling emits. [`DriverElement`] reads that
//! data and follows the same steps a hand-written device element did. It knows
//! no tag.
//!
//! [`crate::dynamic_attrs::coerce`] owns presence, kind and defaults for every
//! tag, bundled or declared by a project manifest alike: one validator reads
//! the schema and hands lowering a typed map. An unmapped spelling cannot
//! reach emission — `espforge-schema` proves at load time that every value the
//! schema allows has a mapping.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::codes;
use espforge_schema::{
    AddressNeed, BindingStyle, CtorArg, DriverRecipe, PartSource, RecipePart, RmtBusDirection,
    RmtBusIdle, RustType,
};
use std::collections::BTreeMap;

use crate::attrs;
use crate::devices::{invalid_id, span_of, unknown_gpio, wrong_direction};
use crate::dynamic_attrs::ValidatedAttrs;
use crate::element::{Element, LowerCx, Reported, Section, is_rust_ident};
use espforge_ir::model::{
    AttrKind as OwnedKind, AttrValue, BusDevice, BusId, Carrier, ClaimedAuxPin, ClaimedPin,
    CsPolarity, Device, Direction, Driver, Ident, Init, Owner, OwnerKind, Pin, PinUse, PinsDevice,
    ResourceBinding, RmtDirection, RmtLevel, Runtime, RuntimeSupport, SpiConfig as DeviceSpiConfig,
};
use espforge_ir::pool::carrier_ticks;
use espforge_schema::chips::rmt_caps;

use crate::pool::{SlotPool, allocate_rmt_channel, allocate_slot};
use crate::wording::attribute_problem;
use espforge_ir::resource::ResourceParam;

/// The interpreter for one schema element that declares a driver recipe.
///
/// It stores the tag, not the element: the element belongs to the session that
/// composed the schema and is looked up through the lowering context, so two
/// sessions can own two different definitions of the same tag.
pub struct DriverElement {
    tag: String,
}

impl DriverElement {
    /// An interpreter over the element `tag`, which must declare a driver
    /// recipe.
    pub fn new(tag: impl Into<String>) -> Self {
        Self { tag: tag.into() }
    }
}

impl Element for DriverElement {
    fn tag(&self) -> &str {
        &self.tag
    }

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let tag = self.tag.as_str();
        let Some(recipe) = definition.driver.as_ref() else {
            return Err(cx.internal(node_span(node), format!("`<{tag}>` is not a driver recipe")));
        };

        // 1. the schema's own rules: presence, kind, allowed values, defaults.
        //
        // One path for every tag: this map is both the validator and the
        // typed values lowering reads.
        let values = crate::dynamic_attrs::coerce(definition, node).map_err(|issue| {
            attribute_problem(cx, node, tag, definition, |_| codes::DEVICE_INVALID, issue)
        })?;

        // 2. the id must become a Rust identifier.
        let id = cx.checked_ident(node, Section::Devices)?;
        if !is_rust_ident(&id.rust_name()) {
            return Err(invalid_id(cx, node, tag, &id));
        }

        // 3. the composite's own device.
        let device = lower_recipe(
            cx,
            node,
            tag,
            definition,
            recipe,
            &id,
            &Bindings::none(),
            &values,
        )?;
        cx.push_device(device);

        // 4. one device per composed part, on the composite's bus.
        lower_composed_parts(cx, node, tag, recipe, &id, &values)?;
        Ok(())
    }
}

/// Lower one recipe into the device it describes.
///
/// The composite and each of its parts go through this same function: the only
/// difference is [`Bindings`], which says where an attribute the spec does not
/// write comes from. The bus, the transport and the slots are read from the
/// recipe, so composition needs no second lowerer.
///
/// `values` is the coerced attribute map of the element the spec wrote; a
/// part reads the composite's values through its bindings rather than
/// re-parsing the node.
#[allow(clippy::too_many_arguments)]
fn lower_recipe<'s>(
    cx: &mut LowerCx<'s>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &'s espforge_schema::Element,
    element_recipe: &'s DriverRecipe,
    id: &Ident,
    bindings: &Bindings<'s>,
    values: &ValidatedAttrs<'_>,
) -> Result<Device, Reported> {
    // 3. the bus peripheral and the transport the spec selected.
    let Selected {
        bus,
        bus_name,
        kind,
        recipe,
        contract,
        busless,
    } = resolve_transport(cx, node, tag, element, element_recipe, id, values)?;

    // 5. the address an I2C part declares, or the chip select an SPI part
    // owns.
    let address = resolve_i2c_address(cx, node, tag, recipe, busless, id, bindings, values)?;
    let cs = claim_spi_cs(
        cx, node, tag, element, recipe, busless, id, bindings, values, &contract,
    )?;

    // 5b. when the device is brought up, and the transfer configuration it
    // owns.
    let Lifecycle {
        init,
        spi_config,
        cs_polarity,
    } = resolve_lifecycle(
        cx, node, tag, element, recipe, &contract, busless, id, bindings, values,
    )?;

    // 6. the auxiliary control lines, claimed in recipe order.
    let pins = claim_aux_pins(cx, node, tag, element, recipe, id, bindings, values)?;

    // 7. the concrete endpoint type the bus handle takes, if any.
    let endpoint = optional_type(
        cx,
        node,
        tag,
        &id,
        "the endpoint",
        recipe.endpoint.as_deref(),
    )?;
    let async_endpoint = optional_type(
        cx,
        node,
        tag,
        &id,
        "the async endpoint",
        recipe.async_mode.endpoint.as_deref(),
    )?;

    // 9. the driver record: everything that is independent of the bus
    // kind, in one place.
    let dependencies = if recipe.dependencies.is_empty() {
        element.dependencies.clone()
    } else {
        recipe.dependencies.clone()
    };
    // The packages whose blocking and async halves are one Cargo feature each:
    // the same-mode check reads this short list, not the whole dependency set.
    let exclusive_crates = dependencies
        .iter()
        .filter(|dependency| dependency.modes_are_exclusive)
        .map(|dependency| dependency.package.clone())
        .collect();
    let attrs = owned_attrs(node, element, bindings, values);
    let driver = Driver {
        feature: recipe.feature.clone(),
        deps: recipe.deps.clone(),
        pins,
        attrs,
        runtimes: match (recipe.runtimes.blocking, recipe.runtimes.asynchronous) {
            (true, true) => RuntimeSupport::DualMode,
            (false, true) => RuntimeSupport::AsyncOnly,
            // `Runtimes` defaults to blocking, so this is the only pair left.
            _ => RuntimeSupport::DEFAULT,
        },
        init,
        async_feature: recipe.async_mode.feature.clone(),
        external: element.implementation.is_some(),
        exclusive_crates,
        manifest: element.source.clone(),
    };

    // 10. a busless driver is its pins: it leaves here with no bus id at all,
    // so `Board::bus_mode` is never asked about a bus that does not exist.
    if busless {
        if recipe.runtimes.async_only() {
            return Err(cx.report(
                codes::DEVICE_INVALID,
                span_of(node, "id"),
                "async driver without a bus",
                format!(
                    "<{tag} id=\"{}\"> is an async driver with no bus; a GPIO-timed driver \
                     cannot await a bus it does not have",
                    id.raw
                ),
            ));
        }
        return Ok(Device::Pins(PinsDevice {
            id: id.clone(),
            tag: tag.to_string(),
            driver,
        }));
    }
    let Some(bus) = bus else {
        return Err(cx.internal(
            node_span(node),
            format!("`<{tag}>` is not busless but resolved no bus"),
        ));
    };

    // 10b. one concrete bus binding, so emission never has to rediscover the
    // bus from independent optional fields.
    let transport = bind_device(
        cx,
        node,
        tag,
        element,
        recipe,
        id,
        &contract,
        Connection {
            bus,
            bus_name,
            kind,
            address,
            cs,
            init,
            spi_config,
            cs_polarity,
            endpoint,
            async_endpoint,
        },
        values,
    )?;

    Ok(Device::Bus(BusDevice {
        id: id.clone(),
        tag: tag.to_string(),
        driver,
        transport,
    }))
}

/// The coerced attribute values one device reads, owned and located.
///
/// Every name the element declares is recorded as the device sees it: the
/// spec's value, the schema's default, or — for a composed part — the
/// composite's value or the literal its `compose` block fixes. A name the spec
/// never wrote and the schema never defaulted is absent.
fn owned_attrs(
    node: &ParsedNode<'_>,
    element: &espforge_schema::Element,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
) -> BTreeMap<String, AttrValue> {
    let mut attrs = BTreeMap::new();
    let names = element
        .attrs
        .iter()
        .map(|attr| attr.name.as_str())
        .chain(bindings.pins.keys().copied())
        .chain(bindings.values.keys().copied());
    for name in names {
        let Some(value) = effective_attr(node, bindings, values, name) else {
            continue;
        };
        attrs.insert(name.to_string(), value);
    }
    attrs
}

/// One attribute as the device sees it, at the span it was written at.
fn effective_attr(
    node: &ParsedNode<'_>,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
    name: &str,
) -> Option<AttrValue> {
    if let Some(text) = bindings.values.get(name) {
        // A composed part's fixed value comes from the manifest, not the node,
        // so the whole element is as close as it gets to a span.
        return Some(AttrValue {
            value: OwnedKind::Text((*text).to_string()),
            span: node_span(node),
        });
    }
    values.owned(bindings.source(name)?)
}

/// The bus a device attaches to and the transport recipe the spec selected.
struct Selected<'s> {
    /// The bus peripheral, or `None` for a busless driver.
    bus: Option<BusId>,
    /// The name the spec wrote, for diagnostics.
    bus_name: String,
    /// The bus class the resource reports (`i2c`, `spi`, ...).
    kind: String,
    /// The transport recipe in force: the selected one, or the only one.
    recipe: &'s DriverRecipe,
    /// The contract the bus's own lowered resource declares.
    contract: espforge_schema::BindingContract,
    /// Whether the driver owns its pins and has no bus.
    busless: bool,
}

/// The bus the spec selects and the transport the recipe takes on it.
///
/// A busless driver (`bus "none"`) declares no `bus=` attribute: it owns the
/// pins it claims, so there is no peripheral to resolve and no kind to match.
fn resolve_transport<'s>(
    cx: &mut LowerCx<'s>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &'s espforge_schema::Element,
    element_recipe: &'s DriverRecipe,
    id: &Ident,
    values: &ValidatedAttrs<'_>,
) -> Result<Selected<'s>, Reported> {
    // 3. the bus peripheral, of the kind the recipe declares.
    //
    // Whether the bus is blocking or async is a property of the bus, not
    // of the project: a blocking display on an embassy board is legal, so
    // the scheduler is no longer consulted here.
    // A busless driver (`bus "none"`) declares no `bus=` attribute: it owns the
    // pins it claims, so there is no peripheral to resolve and no kind to match.
    let bus_attr = "bus";
    // A multi-transport manifest keeps one recipe per bus kind and the spec's
    // `bus=` picks one; a single-transport manifest has already picked.
    let multi = !element_recipe.transports.is_empty();
    // Kept outside the branch: the UART single-peer diagnostic names it.
    let mut bus_name = String::new();
    let (bus, kind): (Option<BusId>, String) = if multi {
        match values.reference(bus_attr) {
            Some(reference) => {
                bus_name = reference.name.to_string();
                let Some(found) = cx.bus_by_name(&bus_name) else {
                    return Err(cx.report(
                        codes::DEVICE_UNKNOWN_COMPONENT,
                        span_of(node, bus_attr),
                        "unknown bus",
                        format!(
                            "<{tag} id=\"{}\"> refers to `{bus_name}`, which is not a bus in `# \
                         peripherals`",
                            id.raw
                        ),
                    ));
                };
                let kind = match cx.bus(found) {
                    Some(resource) => resource.class().to_string(),
                    None => {
                        return Err(cx.report(
                            codes::DEVICE_INVALID,
                            span_of(node, bus_attr),
                            "unknown bus",
                            format!(
                                "<{tag} id=\"{}\"> binds to `{bus_name}`, which is not a bus",
                                id.raw
                            ),
                        ));
                    }
                };
                (Some(found), kind)
            }
            // No reference: the manifest's own busless variant, if it has one.
            None => (None, "none".to_string()),
        }
    } else if element_recipe.bus == "none" {
        (None, "none".to_string())
    } else {
        let Some(reference) = values.reference(bus_attr) else {
            return Err(attribute_problem(
                cx,
                node,
                tag,
                element,
                |_| codes::DEVICE_INVALID,
                crate::attrs::Issue::Missing { attr: bus_attr },
            ));
        };
        bus_name = reference.name.to_string();
        let Some(found) = cx.bus_by_name(&bus_name) else {
            return Err(cx.report(
            codes::DEVICE_UNKNOWN_COMPONENT,
            span_of(node, bus_attr),
            "unknown bus",
            format!(
                "<{tag} id=\"{}\"> refers to `{bus_name}`, which is not an <{}> in `# peripherals`",
                id.raw, element_recipe.bus
            ),
        ));
        };
        let kind = match cx.bus(found) {
            Some(resource) => resource.class().to_string(),
            None => {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, bus_attr),
                    "unknown bus",
                    format!(
                        "<{tag} id=\"{}\"> binds to `{bus_name}`, which is not a bus",
                        id.raw
                    ),
                ));
            }
        };
        if kind != element_recipe.bus {
            return Err(cx.report(
                codes::DEVICE_INVALID,
                span_of(node, bus_attr),
                format!("{} needs a {} bus", element_recipe.kind, element_recipe.bus),
                format!(
                    "<{tag} id=\"{}\"> binds to `{bus_name}`, which is an <{kind}>, but this \
                     {} drives an <{}>",
                    id.raw, element_recipe.kind, element_recipe.bus
                ),
            ));
        }
        (Some(found), kind)
    };

    // The transport the spec selected. For a single-transport driver the
    // manifest is the selection and the bus above already matched its kind.
    let recipe: &'s DriverRecipe = if multi {
        let Some(selected) = element_recipe
            .transports
            .iter()
            .find(|transport| transport.bus == kind)
        else {
            let supported: Vec<&str> = element_recipe
                .transports
                .iter()
                .map(|transport| transport.bus.as_str())
                .collect();
            let (summary, label) = if kind == "none" {
                (
                    format!("{} needs a bus", element_recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> declares no `bus=`, and this {} has no busless \
                     variant; it supports {}",
                        id.raw,
                        element_recipe.kind,
                        supported.join(", ")
                    ),
                )
            } else {
                (
                    format!("{} does not support this bus", element_recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> binds to `{bus_name}`, which is an <{kind}>, but this \
                     {} supports {}",
                        id.raw,
                        element_recipe.kind,
                        supported.join(", ")
                    ),
                )
            };
            return Err(cx.report(
                codes::DEVICE_INVALID,
                span_of(node, bus_attr),
                summary,
                label,
            ));
        };
        // An attribute belongs to the transport it configures: `address=` on
        // the SPI build of a dual-bus part is a typo, not a default.
        let union: Vec<&str> = element_recipe
            .transports
            .iter()
            .flat_map(transport_attrs)
            .collect();
        let allowed = transport_attrs(selected);
        if let Some(name) = union.into_iter().find(|name| {
            !allowed.contains(name)
                && node
                    .attributes
                    .iter()
                    .any(|attribute| attribute.key == *name)
        }) {
            return Err(cx.report(
                codes::DEVICE_INVALID,
                crate::attrs::key_span_of(node, name),
                format!("`{name}` is not part of the {} transport", selected.bus),
                format!(
                    "<{tag} id=\"{}\"> builds the {} transport, which takes no `{name}`",
                    id.raw, selected.bus
                ),
            ));
        }
        selected
    } else {
        element_recipe
    };
    let busless = recipe.bus == "none";
    // What the bus's own contract says a device on it looks like: its
    // connection shape and the rules that shape implies. Read from the lowered
    // resource, so a new class teaches one block of data instead of one more
    // arm here. A busless driver has no bus, and the default contract.
    let contract = bus
        .and_then(|bus| cx.bus(bus))
        .map(|resource| resource.binding().clone())
        .unwrap_or_default();

    Ok(Selected {
        bus,
        bus_name,
        kind,
        recipe,
        contract,
        busless,
    })
}

/// The address an I2C part declares.
#[allow(clippy::too_many_arguments)]
fn resolve_i2c_address(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    recipe: &DriverRecipe,
    busless: bool,
    id: &Ident,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
) -> Result<Option<u8>, Reported> {
    // 5. the address an I2C part declares, or the chip select an SPI part
    // owns. Both live on the device now, not on a separate handle. A
    // composed part takes the address its `compose` block fixes.
    let literal_address = bindings.hex("address");
    let address = match recipe.address {
        // A busless driver has no address to route or check.
        _ if busless => None,
        AddressNeed::None => None,
        AddressNeed::Any | AddressNeed::Fixed(_) => {
            let read = match literal_address {
                Some(_) => None,
                None => values.byte_at("address"),
            };
            let address_span = match &read {
                Some(value) => value.span.start..value.span.end,
                None => span_of(node, "address"),
            };
            let value = match (literal_address, read.map(|value| value.value)) {
                (Some(literal), _) => Some(literal),
                (None, read) => read,
            };
            let got = match value {
                Some(value) => value,
                None => match recipe.address_default {
                    Some(default) => default,
                    None => {
                        return Err(cx.report(
                            codes::DEVICE_INVALID,
                            span_of(node, "address"),
                            format!("missing {} address", recipe.kind),
                            format!(
                                "<{tag} id=\"{}\"> needs `address=\"0x..\"`; the manifest declares no default",
                                id.raw
                            ),
                        ));
                    }
                },
            };
            if let Some((low, high)) = recipe.address_allowed {
                if !(low..=high).contains(&got) {
                    return Err(cx.report(
                        codes::DEVICE_INVALID,
                        span_of(node, "address"),
                        format!("invalid {} address", recipe.kind),
                        format!(
                            "<{tag} id=\"{}\"> address 0x{got:02X} is outside the driver's allowed range 0x{low:02X}..=0x{high:02X}",
                            id.raw
                        ),
                    ));
                }
            }
            if !espforge_schema::USABLE_I2C_ADDRESSES.contains(&got) {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    address_span.clone(),
                    format!("invalid {} address", recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> address=\"0x{got:02X}\" is reserved by the I2C \
                         specification; usable addresses are 0x08..=0x77",
                        id.raw
                    ),
                ));
            }
            match recipe.address {
                AddressNeed::Fixed(want) if got != want => {
                    return Err(cx.report(
                        codes::DEVICE_INVALID,
                        address_span.clone(),
                        format!("{} address mismatch", recipe.kind),
                        format!(
                            "<{tag} id=\"{}\"> is fixed at address 0x{want:02X}, but the \
                             spec declares 0x{got:02X}",
                            id.raw
                        ),
                    ));
                }
                _ => {}
            }
            Some(got)
        }
    };

    Ok(address)
}

/// The chip select an SPI part owns.
#[allow(clippy::too_many_arguments)]
fn claim_spi_cs(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    recipe: &DriverRecipe,
    busless: bool,
    id: &Ident,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
    contract: &espforge_schema::BindingContract,
) -> Result<Option<ClaimedPin>, Reported> {
    let cs = if !busless
        && contract.style == BindingStyle::SpiConfig
        && element.attrs.iter().any(|attr| attr.name == "cs")
    {
        // A composed part's chip select is one of the composite's pins.
        let pin = if let Some(source) = bindings.pin("cs") {
            let Some(reference) = values.reference(source) else {
                return Err(attribute_problem(
                    cx,
                    node,
                    tag,
                    element,
                    |_| codes::DEVICE_INVALID,
                    crate::attrs::Issue::Missing { attr: source },
                ));
            };
            let Some(gpio) = cx.gpio(reference.name).cloned() else {
                return Err(unknown_gpio(cx, node, tag, id, source, reference.name));
            };
            check_cs_direction(cx, node, tag, id, source, &gpio)?;
            gpio.pin
        } else {
            // The attribute is optional on the element (another transport may
            // take no `cs`), so a missing one is reported here rather than by
            // the schema reader.
            let Some(value) = values.pin_or_ref("cs") else {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, "cs"),
                    format!("{} has no chip select", recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> binds to an SPI bus but declares no `cs`",
                        id.raw
                    ),
                ));
            };
            match value {
                attrs::PinOrRef::Pin(pin) => pin.value,
                attrs::PinOrRef::Ref(reference) => {
                    let Some(gpio) = cx.gpio(reference.name).cloned() else {
                        return Err(unknown_gpio(cx, node, tag, id, "cs", reference.name));
                    };
                    check_cs_direction(cx, node, tag, id, "cs", &gpio)?;
                    gpio.pin
                }
            }
        };
        let claim = cx
            .claim_pin(
                Pin(pin),
                Owner::new(OwnerKind::Device(tag.to_string()), id.clone()),
                span_of(node, "cs"),
                PinUse::Unspecified,
            )
            .map_err(|refusal| refusal.report(cx))?;
        Some(claim)
    } else {
        None
    };

    Ok(cs)
}

/// The schedule and transfer settings a device owns.
struct Lifecycle {
    /// When the device is brought up.
    init: Init,
    /// The SPI transfer configuration, if the driver takes one.
    spi_config: Option<DeviceSpiConfig>,
    /// The level the chip select is active at.
    cs_polarity: CsPolarity,
}

/// When the device is brought up and the transfer configuration it owns.
///
/// `init` and `mode`/`frequency` are consumed here, like `address` and `cs`,
/// so they never become constructor slots.
#[allow(clippy::too_many_arguments)]
fn resolve_lifecycle(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    recipe: &DriverRecipe,
    contract: &espforge_schema::BindingContract,
    busless: bool,
    id: &Ident,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
) -> Result<Lifecycle, Reported> {
    // 5b. when the device is brought up, and the transfer configuration it
    // owns. `init` and `mode`/`frequency` are consumed here, like `address`
    // and `cs`, so they never become constructor slots.
    let init = if bindings.spelling(values, element, "init") == "deferred" {
        Init::Deferred
    } else {
        Init::Boot
    };
    // A bus whose whole block is switched to async at boot (the RMT contract)
    // needs no explicit `init="deferred"`; that spelling is refused later,
    // like every RMT channel. Every other async bus has no synchronous place
    // to initialise before boot.
    if init == Init::Boot && recipe.runtimes.async_only() && contract.style != BindingStyle::Rmt {
        return Err(cx.report(
            codes::DEVICE_INVALID,
            span_of(node, "init"),
            format!("async {} needs deferred init", recipe.kind),
            format!(
                "<{tag} id=\"{}\"> drives an async bus, which has no synchronous place to \
                 initialise before boot; write init=\"deferred\"",
                id.raw
            ),
        ));
    }
    let spi_config = if !busless && recipe.spi_config {
        // `mode` is a `u32` in the schema; the driver's config takes a byte.
        let mode = bindings.number(values, element, "mode").unwrap_or(0) as u8;
        let frequency = bindings.spelling(values, element, "frequency");
        let khz = crate::peripherals::parse_khz(&frequency, tag, &id.raw).map_err(|label| {
            cx.report(
                codes::DEVICE_INVALID,
                span_of(node, "frequency"),
                "invalid device frequency",
                label,
            )
        })?;
        Some(DeviceSpiConfig { khz, mode })
    } else {
        None
    };
    let cs_polarity = match recipe.cs_polarity {
        espforge_schema::CsPolarity::Low => CsPolarity::ActiveLow,
        espforge_schema::CsPolarity::High => CsPolarity::ActiveHigh,
    };

    Ok(Lifecycle {
        init,
        spi_config,
        cs_polarity,
    })
}

/// The auxiliary control lines, claimed in recipe order.
fn claim_aux_pins(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    recipe: &DriverRecipe,
    id: &Ident,
    bindings: &Bindings<'_>,
    values: &ValidatedAttrs<'_>,
) -> Result<Vec<ClaimedAuxPin>, Reported> {
    // 6. the auxiliary control lines, claimed in recipe order.
    let mut pins: Vec<ClaimedAuxPin> = Vec::new();
    for arg in recipe.args.iter().filter_map(CtorArg::slot) {
        if arg.pin.is_none() {
            continue;
        }
        // An absent optional pin is not claimed; a required one was
        // already refused by `validate`. A part's pin is the composite's
        // (`from=`), and a part pin it does not map is absent.
        let Some(source) = bindings.source(&arg.name) else {
            continue;
        };
        // An absent optional pin is not an error; anything else the reader
        // refuses (a malformed value) must be reported rather than swallowed.
        let Some(value) = values.pin_or_ref(source) else {
            continue;
        };
        // `clk="6"` claims that GPIO directly; `clk="$gpio6"` is also checked
        // against the direction the referenced `<gpio>` declared.
        let (pin, declared) = match value {
            attrs::PinOrRef::Pin(pin) => (pin.value, None),
            attrs::PinOrRef::Ref(reference) => {
                let Some(gpio) = cx.gpio(reference.name).cloned() else {
                    return Err(unknown_gpio(cx, node, tag, id, source, reference.name));
                };
                (gpio.pin, Some((gpio.id.raw.clone(), gpio.direction)))
            }
        };
        let wanted = direction(arg.direction);
        if let Some((name, declared)) = declared
            && let Some(found) = declared.filter(|found| *found != wanted)
        {
            return Err(wrong_direction(
                cx, node, tag, id, &arg.name, &name, wanted, found,
            ));
        }
        let need = match wanted {
            Direction::Input => PinUse::Input,
            Direction::Output => PinUse::Output,
            Direction::Bidirectional => PinUse::Bidirectional,
        };
        let _claim = cx
            .claim_pin(
                Pin(pin),
                Owner::new(OwnerKind::Device(tag.to_string()), id.clone()),
                node_span(node),
                need,
            )
            .map_err(|refusal| refusal.report(cx))?;
        pins.push(ClaimedAuxPin {
            name: arg.name.clone(),
            pin,
            direction: wanted,
            level: arg.level,
            pull: arg.pull,
            open_drain: arg.open_drain,
            optional: !required(element, &arg.name),
        });
    }

    Ok(pins)
}

/// The connection a device makes to its bus, before it becomes a binding.
struct Connection {
    /// The bus peripheral.
    bus: BusId,
    /// The name the spec wrote, for diagnostics.
    bus_name: String,
    /// The bus class the resource reports.
    kind: String,
    /// The I2C address, if the bus takes one.
    address: Option<u8>,
    /// The claimed chip select, if the bus takes one.
    cs: Option<ClaimedPin>,
    /// When the device is brought up.
    init: Init,
    /// The SPI transfer configuration, if the driver takes one.
    spi_config: Option<DeviceSpiConfig>,
    /// The level the chip select is active at.
    cs_polarity: CsPolarity,
    /// The concrete endpoint type, if the driver declares one.
    endpoint: Option<String>,
    /// The concrete async endpoint type, if the driver declares one.
    async_endpoint: Option<String>,
}

/// One concrete bus binding, so emission never has to rediscover the bus from
/// independent optional fields.
#[allow(clippy::too_many_arguments)]
fn bind_device(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    recipe: &DriverRecipe,
    id: &Ident,
    contract: &espforge_schema::BindingContract,
    connection: Connection,
    values: &ValidatedAttrs<'_>,
) -> Result<ResourceBinding, Reported> {
    let Connection {
        bus,
        bus_name,
        kind,
        address,
        cs,
        init,
        spi_config,
        cs_polarity,
        endpoint,
        async_endpoint,
    } = connection;
    // 10b. one concrete bus binding, so emission never has to rediscover the
    // bus from independent optional fields. The shape comes from the bus's own
    // contract, not from its class name.
    let transport = match contract.style {
        BindingStyle::Address => {
            let Some(address) = address else {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, "address"),
                    format!("{} has no I2C address", recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> binds to an I2C bus but declares no address",
                        id.raw
                    ),
                ));
            };
            ResourceBinding::i2c(bus, address, endpoint.clone(), async_endpoint.clone())
        }
        BindingStyle::SpiConfig => {
            let Some(cs) = cs else {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, "cs"),
                    format!("{} has no chip select", recipe.kind),
                    format!(
                        "<{tag} id=\"{}\"> binds to an SPI bus but declares no `cs`",
                        id.raw
                    ),
                ));
            };
            // The catalogue's endpoint templates read the clock and mode
            // from the binding. A recipe that declares no `spi_config`
            // inherits the bus's boot values, so every binding carries both.
            let (khz, mode) = match spi_config {
                Some(config) => (config.khz, config.mode),
                None => {
                    let recorded = cx.bus(bus).and_then(|resource| {
                        Some((resource.number("frequency")?, resource.number("mode")?))
                    });
                    let Some((khz, mode)) = recorded else {
                        return Err(cx.internal(
                            node_span(node),
                            format!("`<{tag}>` binds to an SPI bus with no clock or mode"),
                        ));
                    };
                    (khz, mode as u8)
                }
            };
            ResourceBinding::spi(
                bus,
                cs,
                khz,
                mode,
                cs_polarity,
                endpoint.clone(),
                async_endpoint.clone(),
            )
        }
        // A bus with no connection value: the device owns the port.
        BindingStyle::None => {
            // A single-peer port (contract `single_peer`) is driven by its only
            // device; a second one would build the peripheral twice, so it is
            // refused here instead of reaching emission.
            if contract.single_peer
                && let Some(previous) = cx
                    .devices()
                    .iter()
                    .filter_map(Device::as_bus)
                    .find(|device| device.bus() == bus)
            {
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, "bus"),
                    "the uart port is already driven",
                    format!(
                        "<{tag} id=\"{}\"> binds to `{bus_name}`, which <{} id=\"{}\"> already drives",
                        id.raw, previous.tag, previous.id.raw
                    ),
                ));
            }
            // `espforge-runtime` compiles one `UartDevice` flavour per build,
            // so a port whose contract says `match_project_runtime` needs a
            // driver that supports the project's runtime.
            let fits = !contract.match_project_runtime
                || match cx.runtime() {
                    Runtime::Blocking => recipe.runtimes.blocking,
                    Runtime::Embassy => recipe.runtimes.asynchronous,
                };
            if !fits {
                let message = if recipe.runtimes.asynchronous {
                    format!(
                        "<{tag} id=\"{}\"> is an async driver, but this project runs on a \
                         blocking runtime; espforge-runtime compiles one UART flavour per build",
                        id.raw
                    )
                } else {
                    format!(
                        "<{tag} id=\"{}\"> is a blocking driver, but this project runs on an \
                         embassy runtime; espforge-runtime compiles one UART flavour per build",
                        id.raw
                    )
                };
                return Err(cx.report(
                    codes::DEVICE_INVALID,
                    span_of(node, "bus"),
                    "the uart driver does not match the project runtime",
                    message,
                ));
            }
            ResourceBinding::uart(bus, endpoint.clone(), async_endpoint.clone())
        }
        BindingStyle::Rmt => claim_rmt_channel(
            cx,
            node,
            tag,
            element,
            recipe,
            id,
            bus,
            init,
            values,
            endpoint,
            async_endpoint,
        )?,
        BindingStyle::Pool => match recipe.pool.as_ref() {
            Some(pool) => claim_pool_slot(
                cx,
                node,
                tag,
                id,
                bus,
                &kind,
                pool,
                element,
                values,
                endpoint.clone(),
                async_endpoint.clone(),
            )?,
            None => {
                return Err(cx.internal(
                    node_span(node),
                    format!("`<{tag}>` binds to a `{kind}` bus with no pool recipe"),
                ));
            }
        },
    };

    Ok(transport)
}

/// The RMT channel and pin a device claims on its RMT block.
#[allow(clippy::too_many_arguments)]
fn claim_rmt_channel(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    recipe: &DriverRecipe,
    id: &Ident,
    bus: BusId,
    init: Init,
    values: &ValidatedAttrs<'_>,
    endpoint: Option<String>,
    async_endpoint: Option<String>,
) -> Result<ResourceBinding, Reported> {
    if init == Init::Deferred {
        return Err(cx.report(
            codes::DEVICE_INVALID,
            span_of(node, "init"),
            format!("invalid {tag}"),
            format!(
                "<{tag} id=\"{}\"> is built at boot; remove `init=\"deferred\"`",
                id.raw
            ),
        ));
    }
    let Some(config) = recipe.rmt else {
        return Err(cx.report(
        codes::DEVICE_INVALID,
        node_span(node),
        format!("invalid {tag}"),
        format!(
            "<{tag} id=\"{}\"> binds to an RMT bus, but its manifest declares no RMT channel settings",
            id.raw
        ),
    ));
    };
    let rmt_direction = match config.direction {
        RmtBusDirection::Tx => RmtDirection::Tx,
        RmtBusDirection::Rx => RmtDirection::Rx,
    };
    let Some(caps) = rmt_caps(cx.chip()) else {
        let why = if espforge_ir::chips::has_rmt(cx.chip()) {
            format!(
                "espforge has no verified RMT channel table for {} yet",
                cx.chip()
            )
        } else {
            format!("{} has no RMT peripheral", cx.chip())
        };
        return Err(cx.report(
            codes::RMT_NOT_SUPPORTED,
            node_span(node),
            "RMT is not available on this chip",
            format!("<{tag} id=\"{}\">: {why}", id.raw),
        ));
    };
    let Some(khz) = cx.bus(bus).and_then(|resource| resource.khz()) else {
        return Err(cx.internal(
            node_span(node),
            format!("`<{tag}>` binds to an RMT block with no frequency"),
        ));
    };

    let requested = match values.number("channel") {
        Some(channel) if channel <= u32::from(u8::MAX) => Some(channel as u8),
        Some(channel) => {
            return Err(cx.report(
                codes::RMT_CHANNEL_CONFLICT,
                span_of(node, "channel"),
                "RMT channel unavailable",
                format!(
                    "<{tag} id=\"{}\"> channel {channel} does not exist on {}",
                    id.raw,
                    cx.chip()
                ),
            ));
        }
        None => None,
    };

    let wanted = match rmt_direction {
        RmtDirection::Tx => Direction::Output,
        RmtDirection::Rx => Direction::Input,
    };
    let Some(pin_value) = values.pin_or_ref("pin") else {
        return Err(attribute_problem(
            cx,
            node,
            tag,
            element,
            |_| codes::DEVICE_INVALID,
            crate::attrs::Issue::Missing { attr: "pin" },
        ));
    };
    let (pin, declared) = match pin_value {
        attrs::PinOrRef::Pin(pin) => (pin.value, None),
        attrs::PinOrRef::Ref(reference) => {
            let Some(gpio) = cx.gpio(reference.name).cloned() else {
                return Err(unknown_gpio(cx, node, tag, id, "pin", reference.name));
            };
            (gpio.pin, Some((gpio.id.raw.clone(), gpio.direction)))
        }
    };
    if let Some((name, declared)) = declared
        && let Some(found) = declared.filter(|found| *found != wanted)
    {
        return Err(wrong_direction(
            cx, node, tag, id, "pin", &name, wanted, found,
        ));
    }
    let owner = Owner::new(OwnerKind::Device(tag.to_string()), id.clone());
    let pin_use = match wanted {
        Direction::Input => PinUse::Input,
        Direction::Output => PinUse::Output,
        Direction::Bidirectional => PinUse::Bidirectional,
    };
    let pin = cx
        .claim_pin(Pin(pin), owner.clone(), span_of(node, "pin"), pin_use)
        .map_err(|refusal| refusal.report(cx))?;
    let channel =
        allocate_rmt_channel(cx, &caps, rmt_direction, requested, owner, node_span(node))?;

    let idle_level = match config.idle_level {
        RmtBusIdle::Low => RmtLevel::Low,
        RmtBusIdle::High => RmtLevel::High,
    };
    let carrier = match config.carrier_hz {
        Some(hz) => {
            if carrier_ticks(khz, config.clk_divider, hz, config.duty).is_none() {
                return Err(cx.report(
                codes::DEVICE_INVALID,
                node_span(node),
                format!("invalid {tag}"),
                format!(
                    "<{tag} id=\"{}\"> carrier {hz}Hz at duty {} does not fit the channel clock",
                    id.raw, config.duty
                ),
            ));
            }
            Some(Carrier {
                hz,
                duty: config.duty,
            })
        }
        None => None,
    };

    Ok(ResourceBinding::rmt(
        bus,
        channel,
        rmt_direction,
        pin,
        config.clk_divider,
        idle_level,
        carrier,
        endpoint.clone(),
        async_endpoint.clone(),
    ))
}

/// The pin a pooled slot publishes, if it publishes one.
#[allow(clippy::too_many_arguments)]
fn claim_pool_pin(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &espforge_schema::Element,
    id: &Ident,
    pool: &espforge_schema::PoolBus,
    owner: Owner,
    values: &ValidatedAttrs<'_>,
) -> Result<Option<ClaimedPin>, Reported> {
    let mut pin = None;
    if let Some(pin_name) = pool.pin.as_deref() {
        let Some(pin_value) = values.pin_or_ref(pin_name) else {
            return Err(attribute_problem(
                cx,
                node,
                tag,
                element,
                |_| codes::DEVICE_INVALID,
                crate::attrs::Issue::Missing { attr: pin_name },
            ));
        };
        let (number, declared) = match pin_value {
            attrs::PinOrRef::Pin(pin) => (pin.value, None),
            attrs::PinOrRef::Ref(reference) => {
                let Some(gpio) = cx.gpio(reference.name).cloned() else {
                    return Err(unknown_gpio(cx, node, tag, id, pin_name, reference.name));
                };
                (gpio.pin, Some((gpio.id.raw.clone(), gpio.direction)))
            }
        };
        let (wanted, need) = pool_pin_direction(pool.pin_direction);
        if let Some((name, declared)) = declared
            && let Some(found) = declared.filter(|found| *found != wanted)
        {
            return Err(wrong_direction(
                cx, node, tag, id, pin_name, &name, wanted, found,
            ));
        }
        pin = Some(
            cx.claim_pin(Pin(number), owner.clone(), span_of(node, pin_name), need)
                .map_err(|refusal| refusal.report(cx))?,
        );
    }

    Ok(pin)
}

/// One device per composed part, on the composite's bus.
///
/// A part's attributes come from the composite's own (`from=`) or are fixed by
/// the manifest (`value=`), so the spec never writes the part.
fn lower_composed_parts<'s>(
    cx: &mut LowerCx<'s>,
    node: &ParsedNode<'_>,
    tag: &str,
    recipe: &'s DriverRecipe,
    id: &Ident,
    values: &ValidatedAttrs<'_>,
) -> Result<(), Reported> {
    // 4. one device per composed part, on the composite's bus. A part's
    // attributes come from the composite's own (`from=`) or are fixed by
    // the manifest (`value=`), so the spec never writes the part.
    for part in &recipe.parts {
        let Some(part_element) = cx.schema().element(&part.tag) else {
            return Err(cx.internal(
                node_span(node),
                format!(
                    "composed part `<{}>` is not in the session schema",
                    part.tag
                ),
            ));
        };
        let Some(part_recipe) = part_element.driver.as_ref() else {
            return Err(cx.internal(
                node_span(node),
                format!("composed part `<{}>` is not a driver recipe", part.tag),
            ));
        };
        let part_id = Ident::new(
            format!("{}_{}", id.rust_name(), part.tag.replace('-', "_")),
            id.span.clone(),
        );
        if cx
            .devices()
            .iter()
            .any(|known| known.id().raw == part_id.raw)
        {
            return Err(cx.report(
                codes::DEVICE_INVALID,
                id.span.clone(),
                "duplicate device id",
                format!(
                    "<{tag} id=\"{}\"> composes `<{}>`, whose device id `{}` is already taken",
                    id.raw, part.tag, part_id.raw
                ),
            ));
        }
        let device = lower_recipe(
            cx,
            node,
            &part.tag,
            part_element,
            part_recipe,
            &part_id,
            &Bindings::of(part),
            &values,
        )?;
        cx.push_device(device);
    }
    Ok(())
}
/// Bind a device to a pooled bus (`bus "ledc"`): one slot, the pin the pool
/// publishes (if any) and the manifest's own values.
///
/// The pool's numbers and capability come from the resource the peripheral
/// element lowered, so this function knows no tag and no channel count. A pool
/// whose slot is not a wire (`pcnt`'s counter units) publishes no pin: the
/// device still allocates its slot, and the lines it reads are claimed by its
/// ordinary `pin` arguments before this function runs.
#[allow(clippy::too_many_arguments)]
fn claim_pool_slot(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    bus: BusId,
    class: &str,
    pool: &espforge_schema::PoolBus,
    element: &espforge_schema::Element,
    values: &ValidatedAttrs<'_>,
    endpoint: Option<String>,
    async_endpoint: Option<String>,
) -> Result<ResourceBinding, Reported> {
    // Copy what the slot needs out of the resource before `cx` is borrowed
    // mutably to claim the pin and the slot.
    let (provider, slot_name, capability, slots) = {
        let copied = cx.bus(bus).and_then(|resource| {
            let spec = resource.slots.iter().find(|slot| slot.name == pool.slot)?;
            Some((
                resource.peripheral()?.to_string(),
                spec.name.clone(),
                spec.capability.clone(),
                spec.slots.clone(),
            ))
        });
        let Some(copied) = copied else {
            return Err(cx.internal(
                node_span(node),
                format!(
                    "`<{tag}>` binds to a `{class}` bus with no `{}` pool",
                    pool.slot
                ),
            ));
        };
        copied
    };

    let owner = Owner::new(OwnerKind::Device(tag.to_string()), id.clone());
    // A pool that publishes no pin (`pcnt`'s counter units) allocates only its
    // slot; the driver's `pin ".." direction="input"` arguments have already
    // claimed the lines through the ordinary pin path.
    // A pool that publishes no pin (`pcnt`'s counter units) allocates only
    // its slot; the driver's pin arguments have already claimed the lines.
    let pin = claim_pool_pin(cx, node, tag, element, id, pool, owner.clone(), values)?;

    let what = capability.to_ascii_uppercase();
    let slot_pool = SlotPool {
        prefix: format!("{provider}.{slot_name}"),
        noun: slot_name.clone(),
        capability,
        slots,
        chip: cx.chip().to_string(),
        conflict_code: codes::PERIPHERAL_SLOT_CONFLICT,
        conflict: format!("{what} {slot_name} unavailable"),
        exhausted_code: codes::PERIPHERAL_SLOT_UNAVAILABLE,
        exhausted: format!("no {what} {slot_name} left"),
    };
    let requested = values.number(&pool.slot).map(|number| number as u8);
    let number = allocate_slot(cx, &slot_pool, requested, owner, node_span(node))?;

    let mut params = BTreeMap::new();
    for value in &pool.values {
        params.insert(
            value.clone(),
            ResourceParam::Number(values.number(value).unwrap_or(0)),
        );
    }

    Ok(ResourceBinding::pool(
        bus,
        class,
        &pool.slot,
        number,
        pin,
        params,
        endpoint,
        async_endpoint,
    ))
}

/// How a pooled binding claims its pin: the pool declares the direction, and a
/// line the driver only ever pulls low or releases is a bidirectional one.
fn pool_pin_direction(direction: espforge_schema::PinDirection) -> (Direction, PinUse) {
    match direction {
        espforge_schema::PinDirection::Input => (Direction::Input, PinUse::Input),
        espforge_schema::PinDirection::Output => (Direction::Output, PinUse::Output),
        espforge_schema::PinDirection::Bidirectional | espforge_schema::PinDirection::OpenDrain => {
            (Direction::Bidirectional, PinUse::Bidirectional)
        }
    }
}

/// The attributes one transport takes from the spec: the bus-level values the
/// manifest synthesizes for that kind, and nothing else.
///
/// Lowering refuses an attribute that belongs to a transport the spec did not
/// select (`address=` on an SPI build); this is the same list the manifest
/// parser wrote into the element as each transport's bus attributes.
fn transport_attrs(recipe: &DriverRecipe) -> Vec<&str> {
    // A pooled bus is described by its own declaration: the pin it claims, the
    // slot it allocates and the values it records. The bus kind word never
    // appears here.
    if let Some(pool) = &recipe.pool {
        let mut attrs = vec![pool.slot.as_str()];
        attrs.extend(pool.pin.as_deref());
        attrs.extend(pool.values.iter().map(String::as_str));
        return attrs;
    }
    match recipe.bus.as_str() {
        "i2c"
            if !matches!(recipe.address, AddressNeed::None) || recipe.address_allowed.is_some() =>
        {
            vec!["address"]
        }
        "spi" if recipe.spi_config => vec!["cs", "mode", "frequency"],
        "spi" => vec!["cs"],
        "rmt" => vec!["pin", "channel"],
        _ => Vec::new(),
    }
}

/// Where a composed part's attributes come from.
///
/// The composite writes the part's pins and literals on its own element, so the
/// lowerer reads a name here before it reads the node. The composite itself has
/// an empty `Bindings` and reads the node exactly as it always did.
struct Bindings<'a> {
    /// Whether this is a composed part rather than the element the spec writes.
    part: bool,
    /// The composite attribute each part pin reads (`cs` -> `touch_cs`).
    pins: BTreeMap<&'a str, &'a str>,
    /// The literal each part attribute takes (`address` -> `0x48`).
    values: BTreeMap<&'a str, &'a str>,
}

impl<'a> Bindings<'a> {
    /// The element the spec wrote.
    fn none() -> Self {
        Self {
            part: false,
            pins: BTreeMap::new(),
            values: BTreeMap::new(),
        }
    }

    /// One `compose` block.
    fn of(part: &'a RecipePart) -> Self {
        let mut bindings = Bindings::none();
        bindings.part = true;
        for attr in &part.attrs {
            match &attr.source {
                PartSource::From(name) => {
                    bindings.pins.insert(&attr.name, name);
                }
                PartSource::Value(value) => {
                    bindings.values.insert(&attr.name, value);
                }
            }
        }
        bindings
    }

    /// The name on the node this pin reads, or `None` when a part does not map
    /// it.
    fn source<'b>(&'b self, name: &'b str) -> Option<&'b str> {
        if !self.part {
            return Some(name);
        }
        self.pins.get(name).copied()
    }

    /// The composite pin this part attribute reads, if any.
    fn pin(&self, name: &str) -> Option<&'a str> {
        self.pins.get(name).copied()
    }

    /// The value written for `name`: the fixed literal, else the spec's
    /// coerced value, else the element's default.
    ///
    /// A part's spec is the composite, so a name the composite does not
    /// declare falls back to the part's own default.
    fn spelling(
        &self,
        values: &ValidatedAttrs<'_>,
        element: &espforge_schema::Element,
        name: &str,
    ) -> String {
        if let Some(value) = self.values.get(name) {
            return (*value).to_string();
        }
        if values.has(name) {
            return values.spelling(name);
        }
        default_of(element, name)
    }

    /// The number `name` carries: the fixed literal, else the spec's coerced
    /// value, else the element's default.
    fn number(
        &self,
        values: &ValidatedAttrs<'_>,
        element: &espforge_schema::Element,
        name: &str,
    ) -> Option<u32> {
        match self.values.get(name) {
            Some(text) => text.parse().ok(),
            None => values
                .number(name)
                .or_else(|| default_of(element, name).parse().ok()),
        }
    }

    /// A fixed address (`value="0x48"`).
    fn hex(&self, name: &str) -> Option<u8> {
        self.values.get(name).and_then(|text| hex_value(text))
    }
}

/// A hexadecimal byte, as a `compose` block writes an address.
fn hex_value(text: &str) -> Option<u8> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u8::from_str_radix(digits, 16).ok()
}

/// A concrete Rust type from the schema (an endpoint).
/// An optional concrete Rust type from the schema (an endpoint).
///
/// The text is kept as written: the schema validated it as a Rust type at
/// load, and the IR carries type text, not a `syn` node.
fn optional_type(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    what: &str,
    text: Option<&str>,
) -> Result<Option<String>, Reported> {
    match text {
        Some(text) => {
            if let Err(error) = RustType::parse(text) {
                return Err(invalid_recipe(cx, node, tag, id, what, &error.to_string()));
            }
            Ok(Some(text.to_string()))
        }
        None => Ok(None),
    }
}

/// The located diagnostic for a recipe the schema accepted but could not be
/// expressed as Rust. The schema validates these, so this is a safety net, not
/// a user-facing path.
fn invalid_recipe(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    what: &str,
    message: &str,
) -> Reported {
    cx.report(
        codes::DEVICE_INVALID,
        node_span(node),
        format!("invalid {tag} recipe"),
        format!(
            "<{tag} id=\"{}\">: {what} is not Rust syntax: {message}",
            id.raw
        ),
    )
}

/// A chip select is an output line. A `cs="$input_gpio"` would drive a pin
/// declared as an input, so refuse it before the claim.
fn check_cs_direction(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    attr: &str,
    gpio: &espforge_ir::model::GpioDecl,
) -> Result<(), Reported> {
    if let Some(found) = gpio.direction.filter(|found| *found != Direction::Output) {
        return Err(wrong_direction(
            cx,
            node,
            tag,
            id,
            attr,
            &gpio.id.raw,
            Direction::Output,
            found,
        ));
    }
    Ok(())
}

/// The board model's direction for one the schema declared.
fn direction(value: espforge_schema::PinDirection) -> Direction {
    match value {
        espforge_schema::PinDirection::Input => Direction::Input,
        espforge_schema::PinDirection::Output => Direction::Output,
        espforge_schema::PinDirection::Bidirectional => Direction::Bidirectional,
        // An open-drain line is one the driver both drives and reads; the
        // wrapper it is built into is chosen at emission from `open_drain`.
        espforge_schema::PinDirection::OpenDrain => Direction::Bidirectional,
    }
}

/// Whether the schema marks `name` required on `element`.
fn required(element: &espforge_schema::Element, name: &str) -> bool {
    element
        .attrs
        .iter()
        .any(|attr| attr.name == name && attr.required)
}

/// The default the schema gives `name`, or `""`.
fn default_of(element: &espforge_schema::Element, name: &str) -> String {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .and_then(|attr| attr.default.clone())
        .unwrap_or_default()
}
