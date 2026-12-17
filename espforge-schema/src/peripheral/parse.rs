//! Parsing one `peripheral` catalogue block.

use espforge_diagnostics::{DiagCode, codes};

use super::codegen::{parse_codegen, validate_codegen};
use super::*;
use crate::catalogue::{BindingContract, BindingStyle};
use crate::chips::SLOT_TABLES;
use crate::*;

/// Parse one top-level `peripheral` node into `schema`.
///
/// The declaration is checked against its `element` block once every source is
/// read ([`attach`]), because a composed schema may declare the element in an
/// earlier file than the catalogue.
pub(crate) fn parse_peripheral(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "peripheral has no tag",
            "write `peripheral \"i2c\" { .. }`",
        ));
        return;
    }
    let (tag, _) = names.remove(0);

    let mut format_version = None;
    let mut requires_runtime = false;
    let mut summary = None;
    let mut description = None;
    let mut attrs: Vec<AttrDef> = Vec::new();
    let mut examples: Vec<Example> = Vec::new();
    let mut see_also: Vec<String> = Vec::new();
    let mut dependencies: Vec<Dependency> = Vec::new();
    let mut provides = None;
    let mut kind = None;
    let mut exclusive = None;
    let mut chip_gate = None;
    let mut runtime_feature = None;
    let mut binding = None;
    let mut ids = None;
    let mut peripheral = None;
    let mut pins: Vec<PeripheralPin> = Vec::new();
    let mut params: Vec<PeripheralParam> = Vec::new();
    let mut slots: Vec<PeripheralSlot> = Vec::new();
    let mut codegen = None;
    let mut invalid_id = None;
    let mut invalid_pin = None;
    let mut invalid_frequency = None;
    let mut unsupported = None;
    let mut table_noun = None;
    let mut noun = None;

    for child in children(node) {
        match child.name().value() {
            "format_version" => match child
                .entries()
                .iter()
                .find(|entry| entry.name().is_none())
                .and_then(|entry| {
                    entry
                        .value()
                        .as_integer()
                        .or_else(|| entry.value().as_string().and_then(|s| s.parse().ok()))
                }) {
                Some(2) => format_version = Some(2),
                _ => errors.push(err(
                    node_range(child),
                    "`format_version` must be 2",
                    "a peripheral declares `format_version 2`",
                )),
            },
            "requires_runtime" => {
                if requires_runtime {
                    errors.push(err(
                        node_range(child),
                        "`requires_runtime` given twice",
                        "keep one",
                    ));
                } else {
                    requires_runtime = true;
                    parse_requires_runtime(child, errors);
                }
            }
            "summary" | "description" => {
                let is_summary = child.name().value() == "summary";
                let slot = if is_summary {
                    &mut summary
                } else {
                    &mut description
                };
                let value = positional_strings(child, errors).into_iter().next();
                if slot.is_some() {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` given twice", child.name().value()),
                        "keep one",
                    ));
                } else if let Some((value, _)) = value {
                    *slot = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` takes a string", child.name().value()),
                        "quote it",
                    ));
                }
            }
            "attr" => parse_attr(child, &mut attrs, errors),
            "example" => parse_example(child, &mut examples, errors),
            "see_also" => {
                for (target, target_span) in positional_strings(child, errors) {
                    if target.split_once('/').is_none() {
                        errors.push(err(
                            target_span,
                            format!("`{target}` is not a `section/leaf` target"),
                            "write for example `devices/ssd1306`",
                        ));
                        continue;
                    }
                    see_also.push(target);
                }
            }
            "dependency" => {
                if let Some(dependency) = parse_dependency(child, &tag, false, errors) {
                    if dependencies
                        .iter()
                        .any(|known: &Dependency| known.package == dependency.package)
                    {
                        errors.push(err(
                            node_range(child),
                            format!("duplicate dependency `{}`", dependency.package),
                            "each crate is declared once",
                        ));
                    } else {
                        dependencies.push(dependency);
                    }
                }
            }
            "provides" => {
                let value = positional_strings(child, errors).into_iter().next();
                match value {
                    Some((value, _)) if is_interface_name(&value) => provides = Some(value),
                    Some((value, value_span)) => errors.push(err(
                        value_span,
                        format!("`{value}` is not an interface name"),
                        "lowercase letters, digits and `_`",
                    )),
                    None => errors.push(err(
                        node_range(child),
                        "`provides` takes a string",
                        "write `provides \"i2c\"`",
                    )),
                }
            }
            "kind" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "singleton" => kind = Some(PeripheralKind::Singleton),
                    "pool" => kind = Some(PeripheralKind::Pool),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a peripheral kind"),
                        "write `kind \"singleton\"` or `kind \"pool\"`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`kind` takes a string",
                    "write `kind \"singleton\"`",
                )),
            },
            "exclusive" => {
                if exclusive.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`exclusive` given twice",
                        "keep one",
                    ));
                } else {
                    exclusive = flag_node(child, errors);
                }
            }
            "chip_gate" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if value.starts_with("soc_has_") || !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a chip gate"),
                            "write the symbol without its `soc_has_` prefix (`ledc`)",
                        ));
                    } else {
                        chip_gate = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`chip_gate` takes the symbol",
                    "write `chip_gate \"ledc\"`",
                )),
            },
            "runtime_feature" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a runtime feature"),
                            "lowercase letters, digits and `_`",
                        ));
                    } else {
                        runtime_feature = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`runtime_feature` takes the feature name",
                    "write `runtime_feature \"rmt\"`",
                )),
            },
            "binding" => {
                if binding.is_some() {
                    errors.push(err(node_range(child), "`binding` given twice", "keep one"));
                } else {
                    binding = parse_binding(child, errors);
                }
            }
            "ids" => {
                if ids.is_some() {
                    errors.push(err(node_range(child), "`ids` given twice", "keep one"));
                } else {
                    ids = parse_ids(child, errors);
                }
            }
            "peripheral" => {
                if peripheral.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`peripheral` given twice",
                        "keep one",
                    ));
                } else {
                    peripheral = parse_peripheral_name(child, errors);
                }
            }
            "pin" => {
                if let Some((pin, pin_span)) = parse_pin(child, errors) {
                    if pins.iter().any(|known| known.name == pin.name) {
                        errors.push(err(
                            pin_span,
                            format!("duplicate `pin` `{}`", pin.name),
                            "each pin is declared once",
                        ));
                    } else {
                        pins.push(pin);
                    }
                }
            }
            "param" => {
                if let Some((param, param_span)) = parse_param(child, errors) {
                    if params.iter().any(|known| known.name == param.name) {
                        errors.push(err(
                            param_span,
                            format!("duplicate `param` `{}`", param.name),
                            "each parameter is declared once",
                        ));
                    } else {
                        params.push(param);
                    }
                }
            }
            "slot" => {
                if let Some((slot, slot_span)) = parse_slot(child, errors) {
                    if slots
                        .iter()
                        .any(|known| known.name == slot.name && known.capability == slot.capability)
                    {
                        errors.push(err(
                            slot_span,
                            format!(
                                "duplicate `slot` `{}` for capability `{}`",
                                slot.name, slot.capability
                            ),
                            "each pool is declared once per capability",
                        ));
                    } else {
                        slots.push(slot);
                    }
                }
            }
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "diagnostics" => {
                invalid_id = code_prop(child, "invalid_id", errors);
                invalid_pin = code_prop(child, "invalid_pin", errors);
                invalid_frequency = code_prop(child, "invalid_frequency", errors);
                unsupported = code_prop(child, "unsupported", errors);
                table_noun = prop(child, "table_noun", errors).map(|(value, _)| value);
                noun = prop(child, "noun", errors).map(|(value, _)| value);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in peripheral `{tag}`"),
                "expected format_version, requires_runtime, summary, description, attr, example, \
                 see_also, dependency, provides, kind, exclusive, chip_gate, runtime_feature, ids, \
                 peripheral, pin, param, slot, codegen, binding or diagnostics",
            )),
        }
    }

    if format_version.is_none() {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `format_version`"),
            "write `format_version 2`",
        ));
    }
    let Some(exclusive) = exclusive else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `exclusive`"),
            "write `exclusive #true` or `exclusive #false`",
        ));
        return;
    };
    let Some(ids) = ids else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `ids`"),
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return;
    };
    let Some(peripheral) = peripheral else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `peripheral`"),
            "write `peripheral from=\"id\"`",
        ));
        return;
    };
    let Some(invalid_id) = invalid_id else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_id` code"),
            "name the diagnostic an invalid id reports",
        ));
        return;
    };
    let Some(invalid_pin) = invalid_pin else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_pin` code"),
            "name the diagnostic an invalid pin reports",
        ));
        return;
    };
    let Some(invalid_frequency) = invalid_frequency else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_frequency` code"),
            "name the diagnostic an invalid frequency reports",
        ));
        return;
    };

    for param in &params {
        if let Some(from) = &param.default_from {
            if !matches!(from.as_str(), "rmt_base_khz") {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`param \"{}\"` names unknown `default_from=\"{from}\"`",
                        param.name
                    ),
                    "use `rmt_base_khz`",
                ));
            }
            if param.default.is_some() {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`param \"{}\"` declares both `default` and `default_from`",
                        param.name
                    ),
                    "keep one default source",
                ));
            }
        }
    }

    if let Some(codegen) = &codegen {
        validate_codegen(codegen, &pins, &params, span.clone(), errors);
    }

    schema.peripherals.push(PeripheralDecl {
        tag,
        provides: provides.unwrap_or_default(),
        summary,
        description,
        attrs,
        examples,
        see_also,
        dependencies,
        kind: kind.unwrap_or(PeripheralKind::Singleton),
        ids,
        peripheral,
        pins,
        params,
        slots,
        codegen,
        chip_gate,
        runtime_feature,
        binding: binding.unwrap_or_default(),
        exclusive,
        invalid_id,
        invalid_pin,
        invalid_frequency,
        unsupported,
        table_noun,
        noun: noun.unwrap_or_default(),
        source: None,
        span,
    });
}

/// One `ids` line.
pub(super) fn parse_ids(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<IdRule> {
    let span = node_range(node);
    let prefix = positional_strings(node, errors)
        .into_iter()
        .next()
        .map(|(value, _)| value);
    let family =
        prop(node, "family", errors).and_then(|(text, text_span)| match parse_range::<u8>(&text) {
            Some((low, high)) if low <= high => Some((low, high)),
            _ => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not an id range"),
                    "write `family=\"0..=2\"`",
                ));
                None
            }
        });
    let fixed = prop(node, "fixed", errors).map(|(value, _)| value);
    let instances = prop(node, "instances", errors).map(|(value, _)| value);
    let limit = match prop(node, "limit", errors) {
        None => IdLimit::Chip,
        Some((value, value_span)) => match value.as_str() {
            "chip" => IdLimit::Chip,
            "offered" => IdLimit::Offered,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not an id limit"),
                    "write `limit=\"chip\"` or `limit=\"offered\"`",
                ));
                return None;
            }
        },
    };
    let Some(prefix) = prefix else {
        errors.push(err(
            span,
            "`ids` takes its prefix as a string",
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return None;
    };
    let any = flag_prop(node, "any", errors).unwrap_or(false);
    let chosen = usize::from(family.is_some()) + usize::from(fixed.is_some()) + usize::from(any);
    if chosen != 1 {
        errors.push(err(
            span,
            "`ids` needs exactly one of `family`, `fixed` and `any`",
            "a family numbers its ids; a fixed rule names the one id; `any=#true` accepts a label",
        ));
        return None;
    }
    if let Some(instances) = &instances
        && !matches!(instances.as_str(), "i2c" | "spi" | "uart")
    {
        errors.push(err(
            node_range(node),
            format!("`{instances}` is not a chip instance table"),
            "use `i2c`, `spi` or `uart`",
        ));
        return None;
    }
    Some(IdRule {
        prefix,
        family,
        fixed,
        instances,
        any,
        limit,
    })
}

/// One `peripheral from=...` line.
pub(super) fn parse_peripheral_name(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<PeripheralName> {
    let span = node_range(node);
    if let Some((name, _)) = prop(node, "fixed", errors) {
        return Some(PeripheralName::Fixed(name));
    }
    match prop(node, "from", errors) {
        Some((value, _)) if value == "id" => Some(PeripheralName::Id),
        Some((value, _)) if value == "attr" => match prop(node, "attr", errors) {
            Some((attr, _)) => Some(PeripheralName::Attr(attr)),
            None => {
                errors.push(err(
                    span,
                    "`from=\"attr\"` needs `attr=\"..\"`",
                    "name the attribute that carries the peripheral name",
                ));
                None
            }
        },
        Some((value, value_span)) => {
            errors.push(err(
                value_span,
                format!("`{value}` is not a peripheral source"),
                "write `from=\"id\"`, `from=\"attr\"` or `fixed=\"RMT\"`",
            ));
            None
        }
        None => {
            errors.push(err(
                span,
                "`peripheral` needs a source",
                "write `peripheral from=\"id\"`",
            ));
            None
        }
    }
}

/// One `pin "<name>"` line.
pub(super) fn parse_pin(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralPin, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`pin` takes its name",
            "write `pin \"sda\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`pin \"{name}\"` has no `attr`"),
            "name the element attribute that carries its GPIO number",
        ));
        return None;
    };
    let usage = match prop(node, "usage", errors) {
        None => PinUsage::Bidirectional,
        Some((value, value_span)) => match value.as_str() {
            "bidirectional" => PinUsage::Bidirectional,
            "unspecified" => PinUsage::Unspecified,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a pin usage"),
                    "write `usage=\"bidirectional\"` or `usage=\"unspecified\"`",
                ));
                return None;
            }
        },
    };
    let optional = flag_prop(node, "optional", errors).unwrap_or(false);
    Some((
        PeripheralPin {
            name,
            attr,
            usage,
            optional,
        },
        span,
    ))
}

/// One `param "<name>"` line.
pub(super) fn parse_param(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralParam, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`param` takes its name",
            "write `param \"frequency\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `attr`"),
            "name the element attribute that carries its value",
        ));
        return None;
    };
    let Some((kind, kind_span)) = prop(node, "kind", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `kind`"),
            "write `kind=\"khz\"` or `kind=\"number\"`",
        ));
        return None;
    };
    let kind = match kind.as_str() {
        "khz" => ParamKind::Khz,
        "hz" => ParamKind::Hz,
        "number" => ParamKind::Number,
        "bits" => ParamKind::Bits,
        other => {
            errors.push(err(
                kind_span,
                format!("`{other}` is not a parameter kind"),
                "write `kind=\"khz\"`, `\"hz\"`, `\"number\"` or `\"bits\"`",
            ));
            return None;
        }
    };
    let code = code_prop(node, "code", errors);
    let default = match prop(node, "default", errors) {
        None => None,
        Some((text, text_span)) => match text.parse::<u32>() {
            Ok(value) => Some(value),
            Err(_) => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not a number"),
                    "write the default as a bare integer",
                ));
                None
            }
        },
    };
    let default_from = prop(node, "default_from", errors).map(|(value, _)| value);
    Some((
        PeripheralParam {
            name,
            attr,
            kind,
            default,
            default_from,
            code,
        },
        span,
    ))
}

/// One `slot "<name>" capability=".." table=".."` line.
pub(super) fn parse_slot(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralSlot, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`slot` takes its name",
            "write `slot \"channel\"`",
        ));
        return None;
    };
    let Some((capability, _)) = prop(node, "capability", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `capability`"),
            "name the capability it serves (`pwm`)",
        ));
        return None;
    };
    let Some((table, _)) = prop(node, "table", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `table`"),
            "name the chip table its slot numbers come from",
        ));
        return None;
    };
    if !SLOT_TABLES.contains(&table.as_str()) {
        errors.push(err(
            node_range(node),
            format!("`{table}` is not a chip slot table"),
            format!("use one of: {}", SLOT_TABLES.join(", ")),
        ));
        return None;
    }
    let unit = flag_prop(node, "unit", errors).unwrap_or(false);
    Some((
        PeripheralSlot {
            name,
            capability,
            table,
            unit,
        },
        span,
    ))
}

/// One `binding` block: how a device attaches to this class.
pub(super) fn parse_binding(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<BindingContract> {
    let span = node_range(node);
    let mut contract = BindingContract::default();
    let mut style = None;

    for child in children(node) {
        match child.name().value() {
            "style" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "none" => style = Some(BindingStyle::None),
                    "address" => style = Some(BindingStyle::Address),
                    "spi_config" => style = Some(BindingStyle::SpiConfig),
                    "pool" => style = Some(BindingStyle::Pool),
                    "rmt" => style = Some(BindingStyle::Rmt),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a binding style"),
                        "write `address`, `spi_config`, `pool`, `rmt` or `none`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`style` takes a name",
                    "write `style \"address\"`",
                )),
            },
            "unique_param" => {
                let Some((name, _)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`unique_param` takes the value it names",
                        "write `unique_param \"address\" code=\"E0708\"`",
                    ));
                    continue;
                };
                let Some(code) = code_prop(child, "code", errors) else {
                    errors.push(err(
                        node_range(child),
                        format!("`unique_param \"{name}\"` has no `code`"),
                        "name the diagnostic a duplicate reports",
                    ));
                    continue;
                };
                let noun = prop(child, "noun", errors)
                    .map(|(value, _)| value)
                    .unwrap_or_else(|| name.clone());
                contract.unique_param = Some(UniqueParam { name, code, noun });
            }
            "single_peer" => {
                contract.single_peer = flag_node(child, errors).unwrap_or(false);
            }
            "match_project_runtime" => {
                contract.match_project_runtime = flag_node(child, errors).unwrap_or(false);
            }
            "whole_block_mode" => {
                contract.whole_block_mode = flag_node(child, errors).unwrap_or(false);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `binding`"),
                "expected style, unique_param, single_peer, match_project_runtime or whole_block_mode",
            )),
        }
    }

    let Some(style) = style else {
        errors.push(err(
            span,
            "`binding` has no `style`",
            "write `style \"address\"`",
        ));
        return None;
    };
    contract.style = style;
    Some(contract)
}

/// One `invalid_..="E0504"` property, resolved against the workspace codes.
fn code_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<DiagCode> {
    let (code, code_span) = prop(node, key, errors)?;
    match codes::ALL.iter().find(|known| known.as_str() == code) {
        Some(known) => Some(*known),
        None => {
            errors.push(err(
                code_span,
                format!("`{code}` is not a diagnostic code this workspace defines"),
                "see espforge-diagnostics/src/codes.rs",
            ));
            None
        }
    }
}

/// The `#true`/`#false` argument of a flag node (`exclusive #true`).
fn flag_node(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node.entries().iter().find(|entry| entry.name().is_none())?;
    let value = entry.value().as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{}` takes `#true` or `#false`", node.name().value()),
            "write it as a KDL boolean",
        ));
    }
    value
}

/// A `#true`/`#false` property.
fn flag_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node
        .entries()
        .iter()
        .find(|entry| entry.name().is_some_and(|name| name.value() == key))?;
    let value = entry.value().as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{key}` must be `#true` or `#false`"),
            "write it as a KDL boolean",
        ));
    }
    value
}

