//! `<i2c>`-style peripherals, lowered from the data catalogue.
//!
//! One engine lowers every element whose schema block carries a `peripheral`
//! catalogue entry: the id rule, the chip instance bound, the esp-hal
//! peripheral name, the claimed pins and the recorded values all come from
//! `espforge-schema/src/peripherals.kdl`. There is no Rust file per tag, so a
//! new singleton class is a catalogue entry rather than an element.
//!
//! Diagnostic numbering is the catalogue's: a bundled class names the three
//! codes it reports and the noun its instance limit uses, so `<i2c>` keeps
//! `E0504`–`E0506` and a `param` block keeps its own code (`mode` is `E0509`).
//! The words are not: an attribute problem is [`crate::wording`], so a
//! catalogue class and a hand-written one read the same.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::{DiagCode, codes};
use espforge_schema::{
    Element as SchemaElement, IdLimit, ParamKind, PeripheralDecl, PeripheralName, PeripheralParam,
    PeripheralSlot, PinUsage,
};

use crate::dynamic_attrs::ValidatedAttrs;
use crate::element::{Element, LowerCx, Reported, Section};
use crate::graph::{Owner, OwnerKind, PinUse};
use crate::graph::{Resource, ResourceParam, SlotSpec};
use crate::peripherals::{parse_hz, parse_khz};
use crate::pool::{SlotPool, allocate_slot};
use espforge_ir::model::Pin;

use crate::resource::declared;
use crate::wording::attribute_problem;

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

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s SchemaElement,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let Some(decl) = definition.peripheral.clone() else {
            return Err(cx.internal(
                node_span(node),
                format!("`<{}>` has no `peripheral` catalogue block", definition.tag),
            ));
        };
        let attrs = crate::dynamic_attrs::coerce(definition, node).map_err(|issue| {
            attribute_problem(
                cx,
                node,
                &decl.tag,
                definition,
                |attr| code_of(&decl, attr),
                issue,
            )
        })?;

        let Instance {
            id,
            peripheral,
            span,
        } = resolve_peripheral_instance(cx, node, &decl)?;

        let owner = Owner::new(owner_kind(&decl), id.clone());
        // An `exclusive` block is a physical peripheral: a second element must
        // not build a second handle to the same silicon. A shared block is the
        // opposite — several `<ledc>` timers share one `LEDC` — so it claims
        // only the unit slot it is handed below.
        if decl.exclusive {
            cx.claim_peripheral(peripheral.clone(), owner.clone(), span.clone())?;
        }

        let mut resource = declared(&decl, id, peripheral);
        claim_declared_pins(cx, &decl, &mut resource, &owner, &attrs, span.clone())?;

        coerce_params(cx, &decl, &mut resource, &attrs, span.clone())?;

        allocate_unit_slots(cx, &decl, &mut resource, &attrs, &owner, span)?;

        cx.add_bus(resource);
        Ok(())
    }
}

/// The element's id, its esp-hal peripheral name and its source span.
struct Instance {
    /// The checked element id.
    id: crate::graph::Ident,
    /// The esp-hal peripheral the id names.
    peripheral: String,
    /// The span of the element node.
    span: std::ops::Range<usize>,
}

/// The id rule, the chip's instance limit and the esp-hal peripheral name.
fn resolve_peripheral_instance(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    decl: &PeripheralDecl,
) -> Result<Instance, Reported> {
    let id = cx.checked_ident(node, Section::Peripherals)?;
    let span = node_span(node);
    let peripheral = resolve_peripheral(cx, node, decl, &id, span.clone())?;

    Ok(Instance {
        id,
        peripheral,
        span,
    })
}

/// The pins the catalogue declares, claimed in catalogue order.
#[allow(clippy::too_many_arguments)]
fn claim_declared_pins(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    resource: &mut Resource,
    owner: &Owner,
    attrs: &ValidatedAttrs<'_>,
    span: std::ops::Range<usize>,
) -> Result<(), Reported> {
    for pin in &decl.pins {
        let Some(gpio) = attrs.byte(&pin.attr) else {
            if pin.optional {
                continue;
            }
            let label = pin_problem(decl, resource.id().raw.as_str(), &pin.attr);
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

    Ok(())
}

/// The typed values the catalogue's params record.
fn coerce_params(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    resource: &mut Resource,
    attrs: &ValidatedAttrs<'_>,
    span: std::ops::Range<usize>,
) -> Result<(), Reported> {
    for param in &decl.params {
        let value = param_value(
            cx,
            decl,
            param,
            attrs,
            resource.id().raw.as_str(),
            span.clone(),
        )?;
        resource
            .params
            .insert(param.name.clone(), ResourceParam::Number(value));
    }

    Ok(())
}

/// The value one declared param carries.
#[allow(clippy::too_many_arguments)]
fn param_value(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    param: &PeripheralParam,
    attrs: &ValidatedAttrs<'_>,
    id: &str,
    span: std::ops::Range<usize>,
) -> Result<u32, Reported> {
    let value = match param.kind {
        // An omitted frequency falls back to the class's own default
        // (`<spi>` takes the runtime's 1MHz) before it is an error.
        ParamKind::Khz => match attrs.text(&param.attr) {
            Some(text) => parse_khz(text, &decl.tag, id).map_err(|label| {
                cx.report(
                    decl.invalid_frequency,
                    span.clone(),
                    format!("invalid {} frequency", decl.tag),
                    label,
                )
            })?,
            None => match param_default(cx, decl, param, id, span.clone())? {
                Some(default) => default,
                None => {
                    let label = frequency_problem(decl, id, &param.attr);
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
                    format!("<{} id=\"{}\"> needs {}=\"...\"", decl.tag, id, param.attr),
                ));
            }
        },
        // PWM keeps the period in Hz: 50Hz is a legal servo frame and
        // not a whole number of kHz.
        ParamKind::Hz => match attrs.text(&param.attr) {
            Some(text) => {
                let hz = parse_hz(text, &decl.tag, id).map_err(|label| {
                    cx.report(
                        decl.invalid_frequency,
                        span.clone(),
                        format!("invalid {} frequency", decl.tag),
                        label,
                    )
                })?;
                if hz == 0 {
                    return Err(cx.report(
                        decl.invalid_frequency,
                        span.clone(),
                        format!("invalid {} frequency", decl.tag),
                        format!(
                            "<{} id=\"{}\">: frequency must be greater than zero",
                            decl.tag, id
                        ),
                    ));
                }
                hz
            }
            None => match param.default {
                Some(default) => default,
                None => {
                    let label = frequency_problem(decl, id, &param.attr);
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
        ParamKind::Bits => match attrs.text(&param.attr) {
            Some(text) => parse_bits(text).ok_or_else(|| {
                cx.report(
                    codes::PERIPHERAL_INVALID_PARAM,
                    span.clone(),
                    format!("invalid {} {}", decl.tag, param.name),
                    format!(
                        "<{} id=\"{}\"> {}=\"{text}\" is not a bit count: use e.g. `8bit`",
                        decl.tag, id, param.attr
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
                        format!("<{} id=\"{}\"> needs {}=\"...\"", decl.tag, id, param.attr),
                    ));
                }
            },
        },
    };
    if param.kind == ParamKind::Khz && value == 0 {
        return Err(cx.report(
            decl.invalid_frequency,
            span,
            format!("invalid {} frequency", decl.tag),
            format!(
                "<{} id=\"{id}\">: frequency must be greater than zero",
                decl.tag
            ),
        ));
    }
    Ok(value)
}

/// The finite slot tables a pooled class publishes, and its own unit slot.
#[allow(clippy::too_many_arguments)]
fn allocate_unit_slots(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    resource: &mut Resource,
    attrs: &ValidatedAttrs<'_>,
    owner: &Owner,
    span: std::ops::Range<usize>,
) -> Result<(), Reported> {
    // A `pool` class publishes its finite slot tables and claims one slot
    // for itself (`<ledc>` owns a timer). The chip's table is the gate: a
    // chip with no verified numbers is refused before anything is claimed,
    // exactly like `<rmt>`.
    if !decl.slots.is_empty() {
        let mut tables: Vec<(&PeripheralSlot, Vec<u8>)> = Vec::new();
        for slot in &decl.slots {
            let Some(numbers) = espforge_schema::chips::slot_table(cx.chip(), &slot.table) else {
                return Err(gate_failure(
                    cx,
                    decl,
                    resource.id().raw.as_str(),
                    span,
                    Some(slot.capability.as_str()),
                ));
            };
            tables.push((slot, numbers));
        }
        for (slot, numbers) in &tables {
            resource
                .slots
                .push(SlotSpec::new(&slot.name, &slot.capability, numbers));
        }
        if let Some(unit) = decl.slots.iter().find(|slot| slot.unit) {
            let Some(numbers) = tables
                .iter()
                .find(|(slot, _)| slot.unit && slot.name == unit.name)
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
            let allocated = allocate_slot(cx, &pool, requested, owner.clone(), span)?;
            resource.params.insert(
                unit.name.clone(),
                ResourceParam::Number(u32::from(allocated)),
            );
        }
    }

    Ok(())
}
/// The default a declared param takes when the attribute is absent.
///
/// A literal `default` is the schema's own value; `default_from` names a chip
/// fact lowering resolves, and a missing chip table is the same gate the
/// peripheral's slots report.
fn param_default(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    param: &PeripheralParam,
    id: &str,
    span: std::ops::Range<usize>,
) -> Result<Option<u32>, Reported> {
    let Some(from) = param.default_from.as_deref() else {
        return Ok(param.default);
    };
    match from {
        "rmt_base_khz" => match espforge_schema::chips::rmt_caps(cx.chip()) {
            Some(caps) => Ok(Some(caps.base_mhz.saturating_mul(1_000))),
            None => Err(gate_failure(cx, decl, id, span, None)),
        },
        other => Err(cx.internal(
            span,
            format!("`<{}>` names unknown `default_from` `{other}`", decl.tag),
        )),
    }
}

/// The chip gate refusal for a class whose slot table is absent.
///
/// Two cases share one code: the chip has no block at all, or it has the block
/// but espforge has no verified slot table yet. The second is the one that must
/// not guess a channel count.
fn gate_failure(
    cx: &mut LowerCx<'_>,
    decl: &PeripheralDecl,
    id: &str,
    span: std::ops::Range<usize>,
    capability: Option<&str>,
) -> Reported {
    let chip = cx.chip();
    let gated = decl
        .chip_gate
        .as_deref()
        .is_some_and(|gate| espforge_schema::chips::has_peripheral(chip, gate));
    let why = if gated {
        let noun = decl.table_noun.clone().unwrap_or_else(|| {
            capability
                .map(str::to_ascii_uppercase)
                .unwrap_or_else(|| decl.tag.to_ascii_uppercase())
        });
        format!("espforge has no verified {noun} table for {chip} yet")
    } else {
        format!("{chip} has no {} peripheral", decl.tag.to_ascii_uppercase())
    };
    let code = decl.unsupported.unwrap_or(codes::PERIPHERAL_NOT_SUPPORTED);
    let title = if decl.unsupported.is_some() {
        format!(
            "{} is not available on this chip",
            decl.tag.to_ascii_uppercase()
        )
    } else {
        "peripheral not supported on this chip".to_string()
    };
    cx.report(
        code,
        span,
        title,
        format!("<{} id=\"{id}\">: {why}", decl.tag),
    )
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
        // A catalogue class names itself in a conflict: `<ledc id="..">`,
        // and `<rmt id="..">` keeps its long-standing `rmt` wording.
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
    id: &crate::graph::Ident,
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

    if let Some(available) = available
        && usize::from(instance - first) >= available
    {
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
        "i2c" => Some(espforge_schema::chips::i2c_instances(chip)),
        "spi" => Some(espforge_schema::chips::spi_instances(chip)),
        "uart" => Some(espforge_schema::chips::uart_instances(chip)),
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

/// The code a bad value for `attr` carries.
///
/// The catalogue names a code on the `param` blocks that are not pins (`mode`,
/// `resolution`), so a class keeps its own numbers; every other attribute is a
/// pin or an id and reports the class's invalid-pin code.
fn code_of(decl: &PeripheralDecl, attr: &str) -> DiagCode {
    decl.params
        .iter()
        .find(|param| param.attr == attr)
        .and_then(|param| param.code)
        .unwrap_or(decl.invalid_pin)
}
