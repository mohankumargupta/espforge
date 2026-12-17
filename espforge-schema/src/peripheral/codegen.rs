//! Parsing and validating peripheral `codegen` templates.

use crate::catalogue::EndpointTemplate;
use super::*;
use crate::*;

/// One `codegen` block: a `runtime` per driver mode and the values a device
/// may name.
pub(super) fn parse_codegen(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<Codegen> {
    let mut runtimes: Vec<CodegenRuntime> = Vec::new();
    let mut device: Vec<DeviceValue> = Vec::new();

    for child in children(node) {
        match child.name().value() {
            "runtime" => {
                if let Some(runtime) = parse_codegen_runtime(child, errors) {
                    if runtimes.iter().any(|known| known.mode == runtime.mode) {
                        errors.push(err(
                            node_range(child),
                            format!("duplicate `{}` runtime", runtime.mode.word()),
                            "each driver mode has one codegen block",
                        ));
                    } else {
                        runtimes.push(runtime);
                    }
                }
            }
            "device" => {
                for value in children(child) {
                    let kind = value.name().value();
                    if !matches!(kind, "pin" | "param" | "slot" | "text" | "flag") {
                        errors.push(err(
                            node_range(value),
                            format!("unknown node `{kind}` in `device`"),
                            "expected pin, param, slot, text or flag",
                        ));
                        continue;
                    }
                    let Some((name, name_span)) =
                        positional_strings(value, errors).into_iter().next()
                    else {
                        errors.push(err(
                            node_range(value),
                            "`device` value has no name",
                            "write `pin \"cs\"`",
                        ));
                        continue;
                    };
                    let from = prop(value, "from", errors).map(|(from, _)| from);
                    let choices: Vec<String> = props(value, "choices", errors)
                        .into_iter()
                        .flat_map(|(text, _)| {
                            text.split(['|', ','])
                                .map(|part| part.trim().to_string())
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    let direction = match prop(value, "direction", errors) {
                        None => None,
                        Some((text, text_span)) => match kind {
                            "pin" => match text.as_str() {
                                "input" => Some(PinDirection::Input),
                                "output" => Some(PinDirection::Output),
                                "bidirectional" => Some(PinDirection::Bidirectional),
                                "open_drain" | "open-drain" => Some(PinDirection::OpenDrain),
                                other => {
                                    errors.push(err(
                                        text_span,
                                        format!("`{other}` is not a pin direction"),
                                        "write `direction=\"input\"` or `direction=\"output\"`",
                                    ));
                                    None
                                }
                            },
                            _ => {
                                errors.push(err(
                                    text_span,
                                    format!("`{name}` is a `{kind}`, so it takes no `direction`"),
                                    "only a `pin` has a direction",
                                ));
                                None
                            }
                        },
                    };
                    if !choices.is_empty() && kind != "text" {
                        errors.push(err(
                            name_span.clone(),
                            format!("`{name}` is a `{kind}`, so it takes no `choices`"),
                            "only a `text` value lists choices",
                        ));
                    }
                    if from.is_some() && kind != "param" {
                        errors.push(err(
                            name_span.clone(),
                            format!("`{name}` is a `{kind}`, so it takes no `from`"),
                            "only a `param` falls back to a resource value",
                        ));
                    }
                    if device.iter().any(|known| known.name == name) {
                        errors.push(err(
                            name_span,
                            format!("duplicate `device` value `{name}`"),
                            "each binding value is declared once",
                        ));
                    } else {
                        device.push(DeviceValue {
                            name,
                            kind: match kind {
                                "slot" => DeviceValueKind::Slot,
                                "param" => DeviceValueKind::Param,
                                "pin" => DeviceValueKind::Pin,
                                "text" => DeviceValueKind::Text,
                                _ => DeviceValueKind::Flag,
                            },
                            from,
                            direction,
                            choices,
                        });
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `codegen`"),
                "expected `runtime` or `device`",
            )),
        }
    }

    if runtimes.is_empty() {
        errors.push(err(
            node_range(node),
            "`codegen` has no `runtime` block",
            "write `runtime \"blocking\" { .. }`",
        ));
        return None;
    }
    Some(Codegen { runtimes, device })
}

/// One `runtime "blocking" { .. }` block.
fn parse_codegen_runtime(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<CodegenRuntime> {
    let span = node_range(node);
    let mode = match positional_strings(node, errors).into_iter().next() {
        Some((value, value_span)) => match value.as_str() {
            "blocking" => CodegenMode::Blocking,
            "async" => CodegenMode::Async,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a driver mode"),
                    "write `runtime \"blocking\"` or `runtime \"async\"`",
                ));
                return None;
            }
        },
        None => {
            errors.push(err(
                span,
                "`runtime` takes its mode",
                "write `runtime \"blocking\" { .. }`",
            ));
            return None;
        }
    };

    let mut constructors: Vec<String> = Vec::new();
    let mut storage = None;
    let mut shared_storage = None;
    let mut shared_prelude = None;
    let mut endpoints: Vec<EndpointTemplate> = Vec::new();
    let mut raw_type = None;
    let mut raw = None;
    for child in children(node) {
        let key = child.name().value();
        let Some((text, text_span)) = positional_strings(child, errors).into_iter().next() else {
            errors.push(err(
                node_range(child),
                format!("`{key}` takes its template as a string"),
                "write it as a raw string: `constructor #\"..\"#`",
            ));
            continue;
        };
        match key {
            // Repeated, most specific first: the first spelling whose holes
            // all resolve is the one emitted.
            "constructor" => constructors.push(text),
            "storage" => set_once(&mut storage, text, key, text_span, errors),
            "shared_storage" => set_once(&mut shared_storage, text, key, text_span, errors),
            "shared_prelude" => set_once(&mut shared_prelude, text, key, text_span, errors),
            "endpoint" => {
                let when = prop(child, "when", errors);
                let value = prop(child, "value", errors);
                let selector = match (when, value) {
                    (None, None) => None,
                    (Some((name, _)), Some((value, _))) => Some((name, value)),
                    _ => {
                        errors.push(err(
                            text_span,
                            "`endpoint` names only one of `when` and `value`",
                            "write both `when=\"direction\" value=\"tx\"`, or neither",
                        ));
                        None
                    }
                };
                endpoints.push(EndpointTemplate {
                    when: selector,
                    template: text,
                });
            }
            "raw_type" => set_once(&mut raw_type, text, key, text_span, errors),
            "raw" => set_once(&mut raw, text, key, text_span, errors),
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `runtime`"),
                "expected constructor, storage, shared_storage, shared_prelude, endpoint, \
                 raw_type or raw",
            )),
        }
    }

    if constructors.is_empty() {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `constructor` template", mode.word()),
            "name how the bus is built",
        ));
        return None;
    }
    if endpoints.is_empty() {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `endpoint` template", mode.word()),
            "name the expression a bound device receives",
        ));
        return None;
    }
    if raw_type.is_some() != raw.is_some() {
        errors.push(err(
            span.clone(),
            format!("`{}` declares `raw_type` and `raw` separately", mode.word()),
            "a raw handle needs both its type and its value, or neither",
        ));
        return None;
    }
    validate_templates(
        &constructors,
        storage.as_ref(),
        shared_storage.as_ref(),
        shared_prelude.as_ref(),
        &endpoints,
        raw_type.as_ref(),
        raw.as_ref(),
        &span,
        errors,
    );
    Some(CodegenRuntime {
        mode,
        constructors,
        storage,
        shared_storage,
        shared_prelude,
        endpoints,
        raw_type,
        raw,
    })
}

/// Check that each template is syntactically Rust once its holes become
/// sentinel identifiers. A typo fails at manifest load, not in a generated
/// project's `cargo check`.
#[allow(clippy::too_many_arguments)]
fn validate_templates(
    constructors: &[String],
    storage: Option<&String>,
    shared_storage: Option<&String>,
    shared_prelude: Option<&String>,
    endpoints: &[EndpointTemplate],
    raw_type: Option<&String>,
    raw: Option<&String>,
    span: &Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    for template in constructors {
        validate_block_template(template, "constructor", span.clone(), errors);
    }
    if let Some(template) = storage {
        validate_block_template(template, "storage", span.clone(), errors);
    }
    if let Some(template) = shared_storage {
        validate_block_template(template, "shared_storage", span.clone(), errors);
    }
    if let Some(template) = shared_prelude {
        validate_block_template(template, "shared_prelude", span.clone(), errors);
    }
    for endpoint in endpoints {
        validate_expr_template(&endpoint.template, "endpoint", span.clone(), errors);
    }
    if let Some(template) = raw_type {
        validate_type_template(template, "raw_type", span.clone(), errors);
    }
    if let Some(template) = raw {
        validate_expr_template(template, "raw", span.clone(), errors);
    }
}

fn validate_block_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok(substituted) = substitute_template(text) else {
        return;
    };
    if let Err(error) = syn::parse_str::<syn::Block>(&format!("{{ {substituted} }}")) {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust statement"),
            error.to_string(),
        ));
    }
}

fn validate_expr_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok(substituted) = substitute_template(text) else {
        return;
    };
    if let Err(error) = syn::parse_str::<syn::Expr>(&substituted) {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust expression"),
            error.to_string(),
        ));
    }
}

fn validate_type_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok(substituted) = substitute_template(text) else {
        return;
    };
    if let Err(error) = syn::parse_str::<syn::Type>(&substituted) {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            error.to_string(),
        ));
    }
}

/// Replace every `{name}` hole with a sentinel identifier; `{{`/`}}` are
/// literal braces, and braces inside a string literal are not holes.
fn substitute_template(text: &str) -> Result<String, (String, String)> {
    crate::syntax::substitute_with(text, crate::syntax::HoleStyle::PERIPHERAL)
        .map(|(substituted, _)| substituted)
}

/// Store one template, refusing a second spelling of the same key.
fn set_once(
    slot: &mut Option<String>,
    text: String,
    key: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    if slot.is_some() {
        errors.push(err(span, format!("`{key}` given twice"), "keep one"));
    } else {
        *slot = Some(text);
    }
}

/// Check every hole a class's templates name against what the class declares.
pub(super) fn validate_codegen(
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    for runtime in &codegen.runtimes {
        for template in runtime.templates() {
            for hole in crate::syntax::hole_names(template, crate::syntax::HoleStyle::PERIPHERAL) {
                check_hole(&hole, codegen, pins, params, &span, errors);
            }
        }
        for endpoint in &runtime.endpoints {
            if let Some((name, _)) = &endpoint.when
                && !codegen.device.iter().any(|declared| declared.name == *name)
            {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`endpoint` selects on `{name}`, which this peripheral does not declare"
                    ),
                    "name a `codegen { device { .. } }` value",
                ));
            }
        }
    }
    for value in &codegen.device {
        if let Some(from) = &value.from
            && !params.iter().any(|param| param.name == *from)
        {
            errors.push(err(
                span.clone(),
                format!(
                    "`{}` reads `from=\"{from}\"`, which this peripheral does not declare",
                    value.name
                ),
                "name a declared `param`",
            ));
        }
    }
}

/// One hole: a synthetic name, a pin, a parameter or a binding value.
fn check_hole(
    hole: &str,
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: &Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let known = match hole.split_once(':') {
        None => matches!(hole, "handle" | "storage" | "name" | "peripheral"),
        Some(("pin", name)) => pins.iter().any(|pin| pin.name == name),
        Some(("param", name)) => params.iter().any(|param| param.name == name),
        Some(("bind", name)) => codegen.device.iter().any(|value| value.name == name),
        Some(_) => false,
    };
    if !known {
        errors.push(err(
            span.clone(),
            format!("`{{{hole}}}` is not a codegen hole this peripheral can fill"),
            "use {handle}, {storage}, {name}, {peripheral}, {pin:<pin>}, {param:<param>} or {bind:<value>}",
        ));
    }
}

