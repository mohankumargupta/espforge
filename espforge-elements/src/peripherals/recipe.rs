//! `<i2c>`-style peripherals, lowered from the data catalogue.
//!
//! One engine lowers every element whose schema block carries a `peripheral`
//! catalogue entry: the id rule, the chip instance bound, the esp-hal
//! peripheral name, the claimed pins and the recorded values all come from
//! `espforge-schema/src/peripherals.kdl`. There is no Rust file per tag, so a
//! new singleton class is a catalogue entry rather than an element.
//!
//! Diagnostic wording is the catalogue's too: a bundled class names the three
//! codes it reports and the noun its instance limit uses, so `<i2c>` keeps
//! `E0504`–`E0506` and its exact wording while a future class picks its own.
//! The shared parts (an unknown attribute, a missing or unparseable pin) use
//! the same sentences every element uses.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::codes;
use espforge_schema::{
    AttrKind, Element as SchemaElement, IdLimit, ParamKind, PeripheralDecl, PeripheralName,
    PinUsage,
};

use crate::attrs::{Issue, key_span_of, unknown_attr};
use crate::element::{Element, LowerCx, Reported, Section};
use crate::model::{Owner, OwnerKind, Pin, PinUse};
use crate::peripherals::{parse_hz, parse_khz};
use crate::pool::{SlotPool, allocate_slot};
use crate::resource::{Resource, ResourceParam, SlotSpec};

/// An element lowered from its `peripheral` catalogue block.
pub struct PeripheralElement {
    tag: String,
}

impl PeripheralElement {
    /// The element that carries `tag`'s catalogue block.
    pub fn new(tag: String) -> Self {
        Self { tag }
    }
}

impl Element for PeripheralElement {
    fn tag(&self) -> &str {
        &self.tag
    }

    fn lower(&self, node: &ParsedNode<'_>, cx: &mut LowerCx<'_>) -> Result<(), Reported> {
        let Some(element) = schema_element(cx, &self.tag) else {
            return Err(cx.internal(
                node_span(node),
                format!(
                    "`<{}>` is registered from the periphery catalogue but is not a schema element",
                    self.tag
                ),
            ));
        };
        let Some(decl) = element.peripheral.clone() else {
            return Err(cx.internal(
                node_span(node),
                format!("`<{}>` has no `peripheral` catalogue block", element.tag),
            ));
        };
        let attrs = crate::dynamic_attrs::coerce(&element, node)
            .map_err(|issue| describe(cx, node, &decl, &element, issue))?;

        let id = cx.checked_ident(node, Section::Peripherals)?;
        let span = node_span(node);
        let peripheral = resolve_peripheral(cx, node, &decl, &id, span.clone())?;

        let owner = Owner::new(owner_kind(&decl), id.clone());
        // An `exclusive` block is a physical peripheral: a second element must
        // not build a second handle to the same silicon. A shared block is the
        // opposite — several `<ledc>` timers share one `LEDC` — so it claims
        // only the unit slot it is handed below.
        if decl.exclusive {
            cx.claim_peripheral(peripheral.clone(), owner.clone(), span.clone())?;
        }

        let mut resource = Resource::declared(&decl, id, peripheral);
        for pin in &decl.pins {
            let Some(gpio) = attrs.byte(&pin.attr) else {
                if pin.optional {
                    continue;
                }
                let label = pin_problem(&decl, resource.id().raw.as_str(), &pin.attr);
                return Err(cx.report(
                    decl.invalid_pin,
                    span,
                    format!("invalid {} pin", decl.tag),
                    label,
                ));
            };
            let claimed = cx
                .claim_pin(Pin(gpio), owner.clone(), span.clone(), pin_use(pin.usage))
                .map_err(|refusal| refusal.report(cx))?;
            resource.pins.insert(pin.name.clone(), claimed);
        }

        for param in &decl.params {
            let value = match param.kind {
                // An omitted frequency falls back to the class's own default
                // (`<spi>` takes the runtime's 1MHz) before it is an error.
                ParamKind::Khz => match attrs.text(&param.attr) {
                    Some(text) => {
                        parse_khz(text, &decl.tag, resource.id().raw.as_str()).map_err(|label| {
                            cx.report(
                                decl.invalid_frequency,
                                span.clone(),
                                format!("invalid {} frequency", decl.tag),
                                label,
                            )
                        })?
                    }
                    None => match param.default {
                        Some(default) => default,
                        None => {
                            let label =
                                frequency_problem(&decl, resource.id().raw.as_str(), &param.attr);
                            return Err(cx.report(
                                decl.invalid_frequency,
                                span,
                                format!("invalid {} frequency", decl.tag),
                                label,
                            ));
                        }
                    },
                },
                ParamKind::Number => match attrs.number(&param.attr).or(param.default) {
                    Some(value) => value,
                    None => {
                        return Err(cx.report(
                            codes::PERIPHERAL_INVALID_PARAM,
                            span,
                            format!("invalid {} {}", decl.tag, param.name),
                            format!(
                                "<{} id=\"{}\"> needs {}=\"...\"",
                                decl.tag,
                                resource.id().raw,
                                param.attr
                            ),
                        ));
                    }
                },
                // PWM keeps the period in Hz: 50Hz is a legal servo frame and
                // not a whole number of kHz.
                ParamKind::Hz => match attrs.text(&param.attr) {
                    Some(text) => {
                        let hz = parse_hz(text, &decl.tag, resource.id().raw.as_str()).map_err(
                            |label| {
                                cx.report(
                                    decl.invalid_frequency,
                                    span.clone(),
                                    format!("invalid {} frequency", decl.tag),
                                    label,
                                )
                            },
                        )?;
                        if hz == 0 {
                            return Err(cx.report(
                                decl.invalid_frequency,
                                span.clone(),
                                format!("invalid {} frequency", decl.tag),
                                format!(
                                    "<{} id=\"{}\">: frequency must be greater than zero",
                                    decl.tag,
                                    resource.id().raw
                                ),
                            ));
                        }
                        hz
                    }
                    None => match param.default {
                        Some(default) => default,
                        None => {
                            let label =
                                frequency_problem(&decl, resource.id().raw.as_str(), &param.attr);
                            return Err(cx.report(
                                decl.invalid_frequency,
                                span,
                                format!("invalid {} frequency", decl.tag),
                                label,
                            ));
                        }
                    },
                },
                // A duty resolution is written `8bit` and recorded as the bit
                // count the runtime maps to a `Duty` variant.
                ParamKind::Bits => {
                    let bits = match attrs.text(&param.attr) {
                        Some(text) => parse_bits(text).ok_or_else(|| {
                            cx.report(
                                codes::PERIPHERAL_INVALID_PARAM,
                                span.clone(),
                                format!("invalid {} {}", decl.tag, param.name),
                                format!(
                                    "<{} id=\"{}\"> {}=\"{text}\" is not a bit count: use e.g. `8bit`",
                                    decl.tag,
                                    resource.id().raw,
                                    param.attr
                                ),
                            )
                        })?,
                        None => match param.default {
                            Some(default) => default,
                            None => {
                                return Err(cx.report(
                                    codes::PERIPHERAL_INVALID_PARAM,
                                    span,
                                    format!("invalid {} {}", decl.tag, param.name),
                                    format!(
                                        "<{} id=\"{}\"> needs {}=\"...\"",
                                        decl.tag,
                                        resource.id().raw,
                                        param.attr
                                    ),
                                ));
                            }
                        },
                    };
                    bits
                }
            };
            resource
                .params
                .insert(param.name.clone(), ResourceParam::Number(value));
        }

        // A `pool` class publishes its finite slot tables and claims one slot
        // for itself (`<ledc>` owns a timer). The chip's table is the gate: a
        // chip with no verified numbers is refused before anything is claimed,
        // exactly like `<rmt>`.
        if !decl.slots.is_empty() {
            let mut tables: Vec<(&str, Vec<u8>)> = Vec::new();
            for slot in &decl.slots {
                let Some(numbers) = crate::chips::slot_table(cx.chip(), &slot.table) else {
                    let gated = decl
                        .chip_gate
                        .as_deref()
                        .is_some_and(|gate| crate::chips::has_peripheral(cx.chip(), gate));
                    let why = if gated {
                        format!(
                            "espforge has no verified {} table for {} yet",
                            slot.capability.to_ascii_uppercase(),
                            cx.chip()
                        )
                    } else {
                        format!(
                            "{} has no {} peripheral",
                            cx.chip(),
                            peripheral_name(&decl, "LEDC")
                        )
                    };
                    return Err(cx.report(
                        codes::PERIPHERAL_NOT_SUPPORTED,
                        span,
                        "peripheral not supported on this chip",
                        format!("<{} id=\"{}\">: {why}", decl.tag, resource.id().raw),
                    ));
                };
                tables.push((&slot.name, numbers));
            }
            for (slot, numbers) in &tables {
                let Some(declared) = decl.slots.iter().find(|declared| declared.name == *slot)
                else {
                    cx.internal(
                        span.clone(),
                        format!(
                            "`<{}>` collected a `{slot}` table it never declared",
                            decl.tag
                        ),
                    );
                    continue;
                };
                resource
                    .slots
                    .push(SlotSpec::new(slot, &declared.capability, numbers));
            }
            if let Some(unit) = decl.slots.iter().find(|slot| slot.unit) {
                let Some(numbers) = tables
                    .iter()
                    .find(|(name, _)| *name == unit.name)
                    .map(|(_, numbers)| numbers.clone())
                else {
                    return Err(cx.internal(
                        span.clone(),
                        format!("`<{}>` has no table for its `{}` unit", decl.tag, unit.name),
                    ));
                };
                let Some(provider) = resource.peripheral().map(str::to_string) else {
                    return Err(cx.internal(
                        span.clone(),
                        format!("`<{}>` records no peripheral", decl.tag),
                    ));
                };
                let pool = SlotPool {
                    prefix: format!("{provider}.{}", unit.name),
                    noun: unit.name.clone(),
                    capability: decl.tag.clone(),
                    slots: numbers,
                    chip: cx.chip().to_string(),
                    conflict_code: codes::PERIPHERAL_SLOT_CONFLICT,
                    conflict: format!("{} {} unavailable", provider, unit.name),
                    exhausted_code: codes::PERIPHERAL_SLOT_UNAVAILABLE,
                    exhausted: format!("no {} {} left", provider, unit.name),
                };
                let requested = attrs.number(&unit.name).map(|number| number as u8);
                let allocated = allocate_slot(cx, &pool, requested, owner, span)?;
                resource.params.insert(
                    unit.name.clone(),
                    ResourceParam::Number(u32::from(allocated)),
                );
            }
        }

        cx.add_bus(resource);
        Ok(())
    }
}

/// A duty resolution written `8bit` -> `8`.
fn parse_bits(raw: &str) -> Option<u32> {
    raw.trim()
        .to_ascii_lowercase()
        .strip_suffix("bit")?
        .trim()
        .parse()
        .ok()
}

/// The schema element `tag` names, cloned out of the session.
///
/// Cloned because [`LowerCx::schema`] borrows the session while `cx.report`
/// borrows it mutably; the element is small and lowering runs once per node.
fn schema_element(cx: &LowerCx<'_>, tag: &str) -> Option<SchemaElement> {
    cx.schema().element(tag).cloned()
}

/// The owner kind a class claims with.
///
/// The four bundled bus classes keep their long-standing variants, which the
/// conflict wording is pinned to (`i2c wiring`); anything a catalogue adds
/// claims as a [`OwnerKind::Peripheral`].
fn owner_kind(decl: &PeripheralDecl) -> OwnerKind {
    match decl.provides.as_str() {
        "i2c" => OwnerKind::I2c,
        "spi" => OwnerKind::Spi,
        "uart" => OwnerKind::Uart,
        "rmt" => OwnerKind::Rmt,
        // A catalogue class names itself in a conflict: `<ledc id="..">`.
        _ => OwnerKind::Peripheral(decl.tag.clone()),
    }
}

/// The pin use a catalogue `usage` claims with.
fn pin_use(usage: PinUsage) -> PinUse {
    match usage {
        PinUsage::Bidirectional => PinUse::Bidirectional,
        PinUsage::Unspecified => PinUse::Unspecified,
    }
}

/// The id rule, the chip's instance limit and the esp-hal peripheral name.
///
/// Every refusal is the catalogue's `invalid_id` code and wording; the two
/// messages are the ones `<i2c>` has always used.
fn resolve_peripheral(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    decl: &PeripheralDecl,
    id: &crate::model::Ident,
    span: std::ops::Range<usize>,
) -> Result<String, Reported> {
    let raw = id.raw.as_str();

    if let PeripheralName::Attr(attr) = &decl.peripheral
        && let Some(text) = node.get_attr(attr)
    {
        return Ok(text.trim().to_ascii_uppercase());
    }

    // A pooled class names its elements itself (`<ledc id="pwm_leds">`): the
    // label is arbitrary because the hardware unit is allocated from the slot
    // pool, not chosen by the id.
    if decl.ids.any {
        return Ok(peripheral_name(decl, raw));
    }

    if let Some(fixed) = &decl.ids.fixed {
        if raw != fixed {
            let label = format!("<{} id=\"{raw}\">: the id must be {fixed}", decl.tag);
            return Err(invalid_id(cx, decl, span, label));
        }
        return Ok(peripheral_name(decl, raw));
    }

    let Some((first, last)) = decl.ids.family else {
        return Ok(peripheral_name(decl, raw));
    };
    let instance = raw
        .strip_prefix(&decl.ids.prefix)
        .and_then(|rest| rest.parse::<u8>().ok())
        .filter(|instance| (first..=last).contains(instance));
    let available = match decl.ids.instances.as_deref() {
        Some(table) => {
            let Some(count) = chip_instances(cx.chip(), table) else {
                return Err(cx.internal(
                    span.clone(),
                    format!("`<{}>` names the unknown chip table `{table}`", decl.tag),
                ));
            };
            Some(count.max(1))
        }
        None => None,
    };

    if decl.ids.limit == IdLimit::Offered {
        // The chip's own table is the whole answer: an id it does not offer is
        // reported by listing the ids it does (`the id must be spi2`).
        let fits = instance.is_some_and(|instance| match available {
            Some(available) => usize::from(instance - first) < available,
            None => true,
        });
        if !fits {
            let offered: Vec<String> = match available {
                Some(available) => (0..available)
                    .map(|offset| format!("{}{}", decl.ids.prefix, first + offset as u8))
                    .collect(),
                None => decl.ids.family_ids(),
            };
            let label = format!(
                "<{} id=\"{raw}\">: the id must be {}",
                decl.tag,
                or_list(&offered)
            );
            return Err(invalid_id(cx, decl, span, label));
        }
        return Ok(peripheral_name(decl, raw));
    }

    let Some(instance) = instance else {
        let expected = or_list(&decl.ids.family_ids());
        let label = format!("<{} id=\"{raw}\">: the id must be {expected}", decl.tag);
        return Err(invalid_id(cx, decl, span, label));
    };

    if let Some(available) = available {
        if usize::from(instance - first) >= available {
            let first_id = format!("{}{first}", decl.ids.prefix);
            let more = if available > 1 {
                format!(" or {}{}", decl.ids.prefix, first + 1)
            } else {
                String::new()
            };
            let plural = if available == 1 { "" } else { "s" };
            let label = format!(
                "<{} id=\"{raw}\">: {} has {available} {}{plural}, so use {first_id}{more}",
                decl.tag,
                cx.chip(),
                decl.noun
            );
            return Err(invalid_id(cx, decl, span, label));
        }
    }

    Ok(peripheral_name(decl, raw))
}

/// The esp-hal peripheral the id names.
fn peripheral_name(decl: &PeripheralDecl, raw: &str) -> String {
    match &decl.peripheral {
        PeripheralName::Id | PeripheralName::Attr(_) => raw.to_ascii_uppercase(),
        PeripheralName::Fixed(name) => name.clone(),
    }
}

/// The chip table a catalogue `instances` name refers to.
fn chip_instances(chip: &str, table: &str) -> Option<usize> {
    match table {
        "i2c" => Some(crate::chips::i2c_instances(chip)),
        "spi" => Some(crate::chips::spi_instances(chip)),
        "uart" => Some(crate::chips::uart_instances(chip)),
        _ => None,
    }
}

fn invalid_id(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    span: std::ops::Range<usize>,
    label: String,
) -> Reported {
    cx.report(
        decl.invalid_id,
        span,
        format!("invalid {} id", decl.tag),
        label,
    )
}

/// `["i2c0", "i2c1", "i2c2"]` -> `i2c0, i2c1 or i2c2`.
fn or_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// The label for a pin the element could not read.
fn pin_problem(decl: &PeripheralDecl, id: &str, attr: &str) -> String {
    format!("<{} id=\"{id}\"> needs a numeric {attr}=\"...\"", decl.tag)
}

/// The label for a frequency the element could not read.
fn frequency_problem(decl: &PeripheralDecl, id: &str, attr: &str) -> String {
    format!(
        "<{} id=\"{id}\"> needs a frequency like {attr}=\"...\"",
        decl.tag
    )
}

/// This element's wording for a schema-level problem.
fn describe(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    decl: &PeripheralDecl,
    element: &SchemaElement,
    issue: Issue<'_>,
) -> Reported {
    let id = node.id.as_ref();
    match issue {
        Issue::Unknown { attr, .. } => {
            // `coerce` reports an empty known list; the element itself is the
            // list, and the generated readers list it too.
            let known: Vec<&str> = element
                .attrs
                .iter()
                .map(|attr| attr.name.as_str())
                .collect();
            cx.report(
                codes::ATTR_UNKNOWN,
                key_span_of(node, attr),
                "unknown attribute",
                format!("<{} id=\"{id}\"> {}", decl.tag, unknown_attr(attr, &known)),
            )
        }
        // A parameter with its own code (`mode`) keeps its own title and its
        // own list of accepted values; everything else is a pin problem.
        Issue::Invalid { attr, value } => {
            let Some(param) = decl.params.iter().find(|param| param.attr == attr) else {
                return cx.report(
                    decl.invalid_pin,
                    node_span(node),
                    format!("invalid {} pin", decl.tag),
                    pin_problem(decl, id, attr),
                );
            };
            let Some(code) = param.code else {
                return cx.report(
                    decl.invalid_pin,
                    node_span(node),
                    format!("invalid {} pin", decl.tag),
                    pin_problem(decl, id, attr),
                );
            };
            cx.report(
                code,
                node_span(node),
                format!("invalid {} {}", decl.tag, param.name),
                format!(
                    "<{} id=\"{id}\"> {attr}=\"{value}\" must be {}",
                    decl.tag,
                    accepted_values(element, attr).unwrap_or_else(|| "a valid value".to_string())
                ),
            )
        }
        Issue::Missing { attr } | Issue::Duplicate { attr } => cx.report(
            decl.invalid_pin,
            node_span(node),
            format!("invalid {} pin", decl.tag),
            pin_problem(decl, id, attr),
        ),
    }
}

/// The values a parameter accepts, as the element's own `range`/`choices`
/// spell them (`0, 1, 2 or 3`).
fn accepted_values(element: &SchemaElement, attr: &str) -> Option<String> {
    let declared = element
        .attrs
        .iter()
        .find(|declared| declared.name == attr)?;
    if let Some((low, high)) = declared.range {
        let values: Vec<String> = (low..=high).map(|value| value.to_string()).collect();
        return Some(or_list(&values));
    }
    if let AttrKind::Choice(choices) = &declared.kind {
        return Some(or_list(choices));
    }
    None
}
