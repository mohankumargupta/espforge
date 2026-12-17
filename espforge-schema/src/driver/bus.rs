//! Parsing `bus` declarations and the attributes they add.

use super::blocks::child_integer;
use super::codegen::parse_codegen;
use super::parse::{binding_for, pool_of};
use super::*;
use crate::*;

/// Parse one `transport` block of a multi-transport `driver`.
pub(super) fn parse_transport(
    node: &KdlNode,
    schema: &Schema,
    errors: &mut Vec<SchemaError>,
) -> Option<TransportDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`transport` has no kind",
            "write `transport \"i2c\" { .. }`",
        ));
        return None;
    }
    let (kind, kind_span) = names.remove(0);
    if binding_for(schema, &kind).is_none() {
        errors.push(err(
            kind_span,
            format!("`{kind}` is not a bus capability"),
            "name a peripheral tag, `uart`, `rmt` or `none`",
        ));
        return None;
    }

    let mut bus = None;
    let mut codegen = None;
    let mut dependencies = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "bus" => {
                if bus.is_some() {
                    errors.push(err(node_range(child), "`bus` given twice", "keep one"));
                } else {
                    bus = parse_bus(child, Some(&kind), schema, errors);
                }
            }
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "dependency" => {
                if let Some(dependency) = parse_dependency(child, &kind, true, errors) {
                    dependencies.push(dependency);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `transport \"{kind}\"`"),
                "expected `bus`, `codegen` or `dependency`",
            )),
        }
    }

    let Some(bus) = bus else {
        errors.push(err(
            span.clone(),
            format!("`transport \"{kind}\"` has no `bus`"),
            "write `bus \"<kind>\" { .. }` inside the transport",
        ));
        return None;
    };
    if bus.kind != kind {
        errors.push(err(
            bus.span.clone(),
            format!("`transport \"{kind}\"` declares a `{}` bus", bus.kind),
            "the transport's kind and its bus agree",
        ));
        return None;
    }
    let Some(codegen) = codegen else {
        errors.push(err(
            span.clone(),
            format!("`transport \"{kind}\"` has no `codegen`"),
            "name at least one `runtime \"blocking\"` or `runtime \"async\"` block",
        ));
        return None;
    };
    Some(TransportDecl {
        kind,
        bus,
        codegen,
        dependencies,
        span,
    })
}

/// [`add_bus_attrs`] for one transport of a multi-transport driver.
///
/// The element accepts the union of every transport's bus attributes, so each
/// is optional here: which one is required is decided by the bus the spec binds
/// to, and lowering refuses a missing `address` or `cs` then.
pub(super) fn add_union_bus_attrs(bus: &BusDecl, attrs: &mut Vec<AttrDef>) {
    match bus.binding {
        BusBinding::Rmt => {
            attrs.push(AttrDef {
                name: "pin".into(),
                kind: AttrKind::PinOrRef,
                required: false,
                default: None,
                range: None,
                help: Some("RMT channel GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            attrs.push(AttrDef {
                name: "channel".into(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Channel number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::Pool => {
            let Some(pool) = &bus.pool else { return };
            if let Some(pin) = pool.pin.as_deref() {
                attrs.push(AttrDef {
                    name: pin.into(),
                    kind: AttrKind::PinOrRef,
                    required: false,
                    default: None,
                    range: None,
                    help: Some("The GPIO the pool's slot drives, or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            attrs.push(AttrDef {
                name: pool.slot.clone(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Slot number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
            for value in &pool.values {
                attrs.push(AttrDef {
                    name: value.clone(),
                    kind: AttrKind::U32,
                    required: false,
                    default: Some("0".into()),
                    range: Some((0, 100)),
                    help: Some("Value the pool binding records, 0..=100.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        BusBinding::Address => {
            if matches!(bus.address, AddressNeed::None) && bus.address_allowed.is_none() {
                return;
            }
            attrs.push(AttrDef {
                name: "address".into(),
                kind: AttrKind::Hex,
                required: false,
                default: bus
                    .address_default
                    .map(|address| format!("0x{address:02X}")),
                range: None,
                help: Some("7-bit I2C slave address.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::SpiConfig => {
            attrs.push(AttrDef {
                name: "cs".into(),
                kind: AttrKind::PinOrRef,
                required: false,
                default: None,
                range: None,
                help: Some("Chip-select GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            if bus.spi_config {
                attrs.push(AttrDef {
                    name: "mode".into(),
                    kind: AttrKind::Choice(vec!["0".into(), "1".into(), "2".into(), "3".into()]),
                    required: false,
                    default: Some(bus.mode.clone().unwrap_or_else(|| "0".into())),
                    range: None,
                    help: Some("SPI mode applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
                attrs.push(AttrDef {
                    name: "frequency".into(),
                    kind: AttrKind::Freq,
                    required: false,
                    default: Some(bus.frequency.clone().unwrap_or_else(|| "40000kHz".into())),
                    range: None,
                    help: Some("SPI clock applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        _ => {}
    }
}

pub(super) fn add_bus_attrs(bus: &BusDecl, attrs: &mut Vec<AttrDef>) {
    match bus.binding {
        BusBinding::Rmt => {
            attrs.push(AttrDef {
                name: "pin".into(),
                kind: AttrKind::PinOrRef,
                required: true,
                default: None,
                range: None,
                help: Some("RMT channel GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            attrs.push(AttrDef {
                name: "channel".into(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Channel number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::Pool => {
            let Some(pool) = &bus.pool else { return };
            if let Some(pin) = pool.pin.as_deref() {
                attrs.push(AttrDef {
                    name: pin.into(),
                    kind: AttrKind::PinOrRef,
                    required: true,
                    default: None,
                    range: None,
                    help: Some("The GPIO the pool's slot drives, or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            attrs.push(AttrDef {
                name: pool.slot.clone(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Slot number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
            for value in &pool.values {
                attrs.push(AttrDef {
                    name: value.clone(),
                    kind: AttrKind::U32,
                    required: false,
                    default: Some("0".into()),
                    range: Some((0, 100)),
                    help: Some("Value the pool binding records, 0..=100.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        BusBinding::Address => {
            if matches!(bus.address, AddressNeed::None) && bus.address_allowed.is_none() {
                return;
            }
            let (required, default) = match (bus.address, bus.address_default) {
                (AddressNeed::Fixed(_), _) => (true, None),
                (_, Some(address)) => (false, Some(format!("0x{address:02X}"))),
                (AddressNeed::Any, None) => (true, None),
                _ => (true, None),
            };
            attrs.push(AttrDef {
                name: "address".into(),
                kind: AttrKind::Hex,
                required,
                default,
                range: None,
                help: Some("7-bit I2C slave address.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::SpiConfig => {
            attrs.push(AttrDef {
                name: "cs".into(),
                kind: AttrKind::PinOrRef,
                required: true,
                default: None,
                range: None,
                help: Some("Chip-select GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            if bus.spi_config {
                attrs.push(AttrDef {
                    name: "mode".into(),
                    kind: AttrKind::Choice(vec!["0".into(), "1".into(), "2".into(), "3".into()]),
                    required: false,
                    default: Some(bus.mode.clone().unwrap_or_else(|| "0".into())),
                    range: None,
                    help: Some("SPI mode applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
                attrs.push(AttrDef {
                    name: "frequency".into(),
                    kind: AttrKind::Freq,
                    required: false,
                    default: Some(bus.frequency.clone().unwrap_or_else(|| "40000kHz".into())),
                    range: None,
                    help: Some("SPI clock applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        _ => {}
    }
}

pub(super) fn parse_bus(
    node: &KdlNode,
    transport_kind: Option<&str>,
    schema: &Schema,
    errors: &mut Vec<SchemaError>,
) -> Option<BusDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    // Inside a `transport` block the kind is the transport's own, so `bus
    // { .. }` names no kind and `bus "i2c" { .. }` must agree with it.
    let (kind, kind_span) = if !names.is_empty() {
        names.remove(0)
    } else {
        match transport_kind {
            Some(kind) => (kind.to_string(), span.clone()),
            None => {
                errors.push(err(
                    span,
                    "`bus` has no kind",
                    "write `bus \"i2c\"`, `bus \"spi\"` or `bus \"uart\"`",
                ));
                return None;
            }
        }
    };
    // `none` is a busless driver: its transport is the pins it claims, so it
    // declares no peripheral and no `bus=` attribute.
    let Some(binding) = binding_for(schema, &kind) else {
        errors.push(err(
            kind_span,
            format!("`{kind}` is not a bus capability"),
            "name a peripheral tag, `uart`, `rmt` or `none`",
        ));
        return None;
    };

    let mut bus = BusDecl {
        kind: kind.clone(),
        binding,
        address: AddressNeed::None,
        address_default: None,
        address_allowed: None,
        spi_config: false,
        mode: None,
        frequency: None,
        cs_polarity: CsPolarity::ActiveLow,
        rmt: None,
        pool: pool_of(schema, &kind),
        rmt_direction_span: None,
        rmt_idle_span: None,
        rmt_carrier_span: None,
        rmt_duty_span: None,
        span: span.clone(),
    };

    for child in children(node) {
        match (bus.binding, child.name().value()) {
            (BusBinding::Address, "address") => {
                let fixed = prop(child, "fixed", errors);
                let default = prop(child, "default", errors);
                let allowed = prop(child, "allowed", errors);
                if fixed.is_some() && default.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`address` names both `fixed` and `default`",
                        "a fixed address is not also a default",
                    ));
                }
                if let Some((value, at)) = &fixed {
                    match hex_byte(value) {
                        Some(address) if USABLE_I2C_ADDRESSES.contains(&address) => {
                            bus.address = AddressNeed::Fixed(address)
                        }
                        _ => errors.push(err(
                            at.clone(),
                            format!("`{value}` is not a usable I2C address"),
                            "write a 7-bit address in 0x08..=0x77",
                        )),
                    }
                } else if let Some((value, at)) = &default {
                    match hex_byte(value) {
                        Some(address) if USABLE_I2C_ADDRESSES.contains(&address) => {
                            bus.address = AddressNeed::Any;
                            bus.address_default = Some(address);
                        }
                        _ => errors.push(err(
                            at.clone(),
                            format!("`{value}` is not a usable I2C address"),
                            "write a 7-bit address in 0x08..=0x77",
                        )),
                    }
                } else {
                    bus.address = AddressNeed::Any;
                }
                if let Some((text, at)) = &allowed {
                    bus.address_allowed = match text.split_once("..=") {
                        Some((low, high)) => match (hex_byte(low.trim()), hex_byte(high.trim())) {
                            (Some(low), Some(high))
                                if low <= high
                                    && USABLE_I2C_ADDRESSES.contains(&low)
                                    && USABLE_I2C_ADDRESSES.contains(&high) =>
                            {
                                Some((low, high))
                            }
                            _ => {
                                errors.push(err(
                                    at.clone(),
                                    format!("`{text}` is not a usable address range"),
                                    "write an inclusive range in 0x08..=0x77, e.g. 0x08..=0x77",
                                ));
                                None
                            }
                        },
                        None => {
                            errors.push(err(
                                at.clone(),
                                format!("`{text}` is not `low..=high`"),
                                "write `allowed \"0x08..=0x77\"`",
                            ));
                            None
                        }
                    };
                }
                if let (AddressNeed::Fixed(fixed), Some((low, high))) =
                    (bus.address, bus.address_allowed)
                    && !(low..=high).contains(&fixed)
                {
                    errors.push(err(
                        node_range(child),
                        format!(
                            "fixed address 0x{fixed:02X} is outside 0x{low:02X}..=0x{high:02X}"
                        ),
                        "widen `allowed`, or fix an address inside it",
                    ));
                }
            }
            (BusBinding::SpiConfig, "mode") => {
                let value = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .and_then(|entry| {
                        entry
                            .value()
                            .as_integer()
                            .map(|number| number.to_string())
                            .or_else(|| entry.value().as_string().map(str::to_string))
                    });
                match value {
                    Some(value) if matches!(value.as_str(), "0" | "1" | "2" | "3") => {
                        bus.mode = Some(value)
                    }
                    _ => errors.push(err(
                        node_range(child),
                        "`mode` must be 0, 1, 2 or 3",
                        "write `mode 0`",
                    )),
                }
            }
            (BusBinding::SpiConfig, "frequency") => {
                if let Some((value, _)) = positional_strings(child, errors).into_iter().next() {
                    bus.frequency = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        "`frequency` takes a string",
                        "write `frequency \"40MHz\"`",
                    ));
                }
            }
            (BusBinding::SpiConfig, "cs_polarity") => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    match value.as_str() {
                        "low" | "active-low" => bus.cs_polarity = CsPolarity::ActiveLow,
                        "high" | "active-high" => bus.cs_polarity = CsPolarity::ActiveHigh,
                        other => errors.push(err(
                            at,
                            format!("`{other}` is not a chip-select polarity"),
                            "write `cs_polarity \"active-low\"` or `\"active-high\"`",
                        )),
                    }
                }
            }
            (BusBinding::SpiConfig, "cs_via") => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next()
                    && value != "pin_or_ref"
                {
                    errors.push(err(
                        at,
                        format!("`{value}` is not a chip-select form"),
                        "write `cs_via \"pin_or_ref\"`",
                    ));
                }
            }
            (BusBinding::SpiConfig, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"spi\"`"),
                "expected mode, frequency, cs_polarity or cs_via",
            )),
            (BusBinding::Address, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"i2c\"`"),
                "expected `address`",
            )),
            (BusBinding::Handle, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"uart\"`"),
                "a uart bus has no bus-level configuration",
            )),
            (BusBinding::Busless, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"none\"`"),
                "a busless driver has no bus-level configuration",
            )),
            (BusBinding::Rmt, "direction") => {
                let Some((value, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`direction` takes a string",
                        "write `direction \"tx\"` or `direction \"rx\"`",
                    ));
                    continue;
                };
                let direction = match value.as_str() {
                    "tx" => RmtBusDirection::Tx,
                    "rx" => RmtBusDirection::Rx,
                    other => {
                        errors.push(err(
                            at.clone(),
                            format!("`{other}` is not an RMT direction"),
                            "write `direction \"tx\"` or `direction \"rx\"`",
                        ));
                        continue;
                    }
                };
                if bus.rmt_direction_span.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`direction` given twice",
                        "a channel moves one way",
                    ));
                } else {
                    bus.rmt_direction_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).direction = direction;
                }
            }
            (BusBinding::Rmt, "clk_divider") => match child_integer(child) {
                Some(value) if (1..=255).contains(&value) => {
                    bus.rmt
                        .get_or_insert_with(RmtBusConfig::default)
                        .clk_divider = value as u8;
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a channel divider"),
                    "write an integer in 1..=255",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`clk_divider` takes an integer",
                    "write `clk_divider 1`",
                )),
            },
            (BusBinding::Rmt, "idle_level") => {
                let Some((value, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`idle_level` takes a string",
                        "write `idle_level \"low\"` or `\"high\"`",
                    ));
                    continue;
                };
                let level = match value.as_str() {
                    "low" => RmtBusIdle::Low,
                    "high" => RmtBusIdle::High,
                    other => {
                        errors.push(err(
                            at.clone(),
                            format!("`{other}` is not an idle level"),
                            "write `idle_level \"low\"` or `\"high\"`",
                        ));
                        continue;
                    }
                };
                bus.rmt_idle_span = Some(node_range(child));
                bus.rmt.get_or_insert_with(RmtBusConfig::default).idle_level = level;
            }
            (BusBinding::Rmt, "carrier_hz") => match child_integer(child) {
                Some(value) if (1..=u32::MAX as i128).contains(&value) => {
                    bus.rmt_carrier_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).carrier_hz =
                        Some(value as u32);
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a carrier frequency"),
                    "write a positive integer in Hz",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`carrier_hz` takes an integer",
                    "write `carrier_hz 38000`",
                )),
            },
            (BusBinding::Rmt, "duty") => match child_integer(child) {
                Some(value) if (1..=100).contains(&value) => {
                    bus.rmt_duty_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).duty = value as u8;
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a duty cycle"),
                    "write an integer in 1..=100",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`duty` takes an integer",
                    "write `duty 50`",
                )),
            },
            (BusBinding::Rmt, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"rmt\"`"),
                "expected direction, clk_divider, idle_level, carrier_hz or duty",
            )),
            _ => {}
        }
    }

    bus.spi_config = bus.mode.is_some() || bus.frequency.is_some();

    if bus.binding == BusBinding::Rmt {
        if bus.rmt_direction_span.is_none() {
            errors.push(err(
                span.clone(),
                "`bus \"rmt\"` has no `direction`",
                "write `direction \"tx\"` or `direction \"rx\"`; a channel cannot be allocated without one",
            ));
            bus.rmt = None;
        } else if let Some(config) = bus.rmt {
            if config.direction == RmtBusDirection::Rx {
                for (name, at) in [
                    ("idle_level", bus.rmt_idle_span.clone()),
                    ("carrier_hz", bus.rmt_carrier_span.clone()),
                    ("duty", bus.rmt_duty_span.clone()),
                ] {
                    if let Some(at) = at {
                        errors.push(err(
                            at,
                            format!("`{name}` is for an RMT TX bus"),
                            "an RX channel only captures pulses; drop this setting",
                        ));
                    }
                }
            } else if config.carrier_hz.is_none() && bus.rmt_duty_span.is_some() {
                errors.push(err(
                    bus.rmt_duty_span.clone().unwrap_or_else(|| span.clone()),
                    "`duty` needs `carrier_hz`",
                    "name a carrier frequency, or drop the duty cycle",
                ));
            }
        }
    }

    Some(bus)
}

