//! Parsing `codegen`, `runtime`, `then` and `map` blocks.

use syn::Expr;

use super::template::{first_placeholder, validate_placeholders, validate_type_in};
use super::*;
use crate::*;

pub(super) fn parse_codegen(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<CodegenDecl> {
    let span = node_range(node);
    let mut codegen = CodegenDecl {
        span: span.clone(),
        fallible: true,
        ..CodegenDecl::default()
    };
    for child in children(node) {
        match child.name().value() {
            "feature" => match positional_strings(child, errors).into_iter().next() {
                Some((feature, _)) => {
                    if codegen.feature.is_some() {
                        errors.push(err(node_range(child), "`feature` given twice", "keep one"));
                    } else if feature.is_empty() {
                        errors.push(err(
                            node_range(child),
                            "`feature` is empty",
                            "name the `espforge-drivers` feature",
                        ));
                    } else {
                        codegen.feature = Some(feature);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`feature` takes a string",
                    "write `feature \"ssd1306\"`",
                )),
            },
            "runtime" => {
                let value = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .and_then(|entry| entry.value().as_string());
                match value {
                    Some("blocking") => {
                        if codegen.blocking.is_some() {
                            errors.push(err(
                                node_range(child),
                                "`runtime \"blocking\"` given twice",
                                "keep one",
                            ));
                        } else {
                            codegen.blocking = parse_runtime(child, false, errors);
                        }
                    }
                    Some("async") => {
                        if codegen.asynchronous.is_some() {
                            errors.push(err(
                                node_range(child),
                                "`runtime \"async\"` given twice",
                                "keep one",
                            ));
                        } else {
                            codegen.asynchronous = parse_runtime(child, true, errors);
                        }
                    }
                    _ => errors.push(err(
                        node_range(child),
                        "`runtime` must be `blocking` or `async`",
                        "write `runtime \"blocking\" { .. }`",
                    )),
                }
            }
            // `fallible #false`: the constructor returns the device, not a
            // `Result`, so the generated call maps no error.
            "fallible" => {
                codegen.fallible = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .map(|entry| entry.value().as_bool() != Some(false))
                    .unwrap_or(true);
            }
            // `passthrough #true`: the endpoint is the device, with no driver
            // crate or wrapper constructor.
            "passthrough" => {
                codegen.passthrough = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .map(|entry| entry.value().as_bool() != Some(false))
                    .unwrap_or(true);
            }
            "map" => {
                if let Some(map) = parse_map(child, errors) {
                    if codegen.maps.iter().any(|known| known.name == map.name) {
                        errors.push(err(
                            map.span,
                            format!("duplicate `map` `{}`", map.name),
                            "each attribute has one map",
                        ));
                    } else {
                        codegen.maps.push(map);
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `codegen`"),
                "expected feature, fallible, runtime or map",
            )),
        }
    }
    Some(codegen)
}

fn parse_runtime(
    node: &KdlNode,
    asynchronous: bool,
    errors: &mut Vec<SchemaError>,
) -> Option<RuntimeDecl> {
    let span = node_range(node);
    let mut runtime = RuntimeDecl {
        span: span.clone(),
        ..RuntimeDecl::default()
    };
    for child in children(node) {
        match child.name().value() {
            "type" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if runtime.ty.is_some() {
                        errors.push(err(at, "`type` given twice", "keep one"));
                    } else {
                        runtime.ty = Some((value, at));
                    }
                }
            }
            "constructor" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if runtime.constructor.is_some() {
                        errors.push(err(at, "`constructor` given twice", "keep one"));
                    } else {
                        runtime.constructor = Some((value, at));
                    }
                }
            }
            "endpoint" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    // The endpoint is the type the generated bus helper already
                    // returns, not a template: a generic type is the normal
                    // shape, and there is nothing for a `{placeholder}` to
                    // fill.
                    match first_placeholder(&value) {
                        Some(placeholder) => errors.push(err(
                            at,
                            "`endpoint` takes no `{placeholder}`",
                            format!(
                                "remove `{{{placeholder}}}`: an endpoint is a type, not a template"
                            ),
                        )),
                        None => {
                            validate_placeholders::<&str>(
                                &value,
                                &[],
                                at.clone(),
                                "endpoint",
                                errors,
                            );
                            validate_type_in(&value, "endpoint", at, errors);
                            runtime.endpoint = Some(value);
                        }
                    }
                }
            }
            "feature" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if value.is_empty() {
                        errors.push(err(at, "`feature` is empty", "name the async feature"));
                    } else {
                        runtime.feature = Some(value);
                    }
                }
            }
            // `awaits #false`: the async constructor is a plain `fn`, not an
            // `async fn`. Absent means awaited, which is every bundled driver.
            "awaits" => {
                if !asynchronous {
                    errors.push(err(
                        node_range(child),
                        "`awaits` belongs to the async runtime",
                        "a blocking constructor is a plain `fn`",
                    ));
                } else {
                    runtime.awaits = Some(
                        child
                            .entries()
                            .iter()
                            .find(|entry| entry.name().is_none())
                            .map(|entry| entry.value().as_bool() != Some(false))
                            .unwrap_or(true),
                    );
                }
            }
            // `then { call "init({delay})" awaits #true }`: a method call the
            // device runs after its constructor returns, in the order written.
            "then" => {
                if let Some(step) = parse_step(child, asynchronous, errors) {
                    runtime.steps.push(step);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `runtime`"),
                "expected type, constructor, endpoint, feature, awaits or then",
            )),
        }
    }
    if runtime.ty.is_none() {
        errors.push(err(
            span.clone(),
            "`runtime` has no `type`",
            "name the generated field's Rust type",
        ));
    }
    if runtime.constructor.is_none() {
        errors.push(err(
            span,
            "`runtime` has no `constructor`",
            "name the constructor call",
        ));
    }
    Some(runtime)
}

/// One `then` step: a single method call on the device the constructor built.
///
/// The receiver is the generated local, never text: a manifest may name the
/// order of calls and their arguments, and nothing else.
fn parse_step(
    node: &KdlNode,
    asynchronous: bool,
    errors: &mut Vec<SchemaError>,
) -> Option<StepDecl> {
    let span = node_range(node);
    let mut call_text = None;
    let mut saw_call = false;
    // A blocking step is a plain call; an async one is awaited unless it says
    // the crate's `init` is a synchronous `fn`.
    let mut awaits = asynchronous;
    // The result is dropped unless the call rebinds the device (a typestate
    // `init(self)`), and it is mapped to `Init` unless the call has no error.
    let mut rebind = false;
    let mut fallible = true;
    for child in children(node) {
        match child.name().value() {
            "call" => {
                saw_call = true;
                // `awaits` is a line of its own, as it is in `runtime`; writing
                // it beside the string would make it a second argument.
                if child
                    .entries()
                    .iter()
                    .filter(|entry| entry.name().is_none())
                    .any(|entry| entry.value().as_string() == Some("awaits"))
                {
                    errors.push(err(
                        node_range(child),
                        "`awaits` is a step line, not part of `call`",
                        "keep `call \"..\"` and write `awaits #false` on the next line",
                    ));
                    continue;
                }
                let Some((text, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`call` takes a string",
                        "write `call \"init({delay})\"`",
                    ));
                    continue;
                };
                if call_text.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`then` has two `call`s",
                        "one method call per `then`",
                    ));
                    continue;
                }
                if text.trim_start().starts_with("self.") {
                    errors.push(err(
                        at,
                        "a `then` step takes no receiver",
                        "write `call \"init({delay})\"`: the device is the receiver",
                    ));
                    continue;
                }
                match crate::syntax::step_call(&text) {
                    Ok(call) => {
                        if !matches!(
                            call.as_syn(),
                            Expr::MethodCall(method) if crate::syntax::is_step_receiver(&method.receiver)
                        ) {
                            errors.push(err(
                                at,
                                "a `then` step must be one method call on the device",
                                "write `call \"init({delay})\"`: the step names no receiver",
                            ));
                            continue;
                        }
                    }
                    Err((message, label)) => {
                        errors.push(err(at, message, label));
                        continue;
                    }
                }
                call_text = Some(text);
            }
            // `awaits #false`: a step's call is a plain `fn`, the same flag
            // the constructor's own `awaits` uses.
            "awaits" => {
                if !asynchronous {
                    errors.push(err(
                        node_range(child),
                        "`awaits` belongs to the async runtime",
                        "a blocking step is a plain method call",
                    ));
                }
                awaits = asynchronous
                    && child
                        .entries()
                        .iter()
                        .find(|entry| entry.name().is_none())
                        .map(|entry| entry.value().as_bool() != Some(false))
                        .unwrap_or(true);
            }
            // `rebind #true`: the call consumes the device and returns the one
            // the generated field stores (`let mut dev = dev.init()?`).
            "rebind" => {
                rebind = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .map(|entry| entry.value().as_bool() != Some(false))
                    .unwrap_or(true);
            }
            // `fallible #false`: the call returns `()` or `&mut Self`, so the
            // generated statement must not map an error that does not exist.
            "fallible" => {
                fallible = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .map(|entry| entry.value().as_bool() != Some(false))
                    .unwrap_or(true);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `then`"),
                "write `then { call \"init({delay})\" }`",
            )),
        }
    }
    if call_text.is_none() && !saw_call {
        errors.push(err(
            span.clone(),
            "`then` has no `call`",
            "write `then { call \"init({delay})\" }`",
        ));
    }
    call_text.map(|text| StepDecl {
        text,
        awaits,
        rebind,
        fallible,
        span,
    })
}

/// The `then` steps of one runtime block, checked against the constructor.
///
/// A step resolves from the constructor's own arguments, so every hole it
/// names must be one of them: a step has no other way to reach a value.
pub(super) fn parse_steps(
    runtime: Option<&RuntimeDecl>,
    args: &[crate::CtorArg],
    errors: &mut Vec<SchemaError>,
) -> Vec<crate::Step> {
    let Some(runtime) = runtime else {
        return Vec::new();
    };
    let known: Vec<&str> = args
        .iter()
        .filter_map(|arg| match arg {
            crate::CtorArg::Bus => None,
            crate::CtorArg::Address => Some("address"),
            crate::CtorArg::Slot(arg) => Some(arg.name.as_str()),
            crate::CtorArg::Fixed { .. } => None,
        })
        .collect();
    let mut steps = Vec::new();
    for decl in &runtime.steps {
        let mut usable = true;
        let names = crate::syntax::substitute(&decl.text)
            .map(|(_, names)| names)
            .unwrap_or_default();
        for name in names {
            // `{dc_pin}` is the spelling the phase-8 format uses; `{dc}` is
            // the pin's own name, and both mean the same claimed line.
            let pin = name.strip_suffix("_pin").unwrap_or(name.as_str());
            if !known.iter().any(|arg| *arg == name.as_str() || *arg == pin) {
                errors.push(err(
                    decl.span.clone(),
                    format!("`{{{name}}}` in a `then` step is not a constructor argument"),
                    "a step reads only the values the constructor already takes",
                ));
                usable = false;
            }
        }
        if usable {
            steps.push(crate::Step {
                text: decl.text.clone(),
                awaits: decl.awaits,
                rebind: decl.rebind,
                fallible: decl.fallible,
                span: decl.span.clone(),
            });
        }
    }
    steps
}

fn parse_map(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<MapDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`map` has no name",
            "write `map \"size\" { .. }`",
        ));
        return None;
    }
    let (name, _) = names.remove(0);
    let mut entries = Vec::new();
    for child in children(node) {
        let spelling = child.name().value().to_string();
        if entries.iter().any(|(known, _)| *known == spelling) {
            errors.push(err(
                node_range(child),
                format!("duplicate map entry `{spelling}`"),
                "map each spelling once",
            ));
            continue;
        }
        let mut value = None;
        for entry in children(child) {
            let kind = entry.name().value();
            if !matches!(kind, "type" | "expr") {
                errors.push(err(
                    node_range(entry),
                    format!("unknown node `{kind}` in map entry"),
                    "write `type \"..\"` or `expr \"..\"`",
                ));
                continue;
            }
            let Some((text, at)) = positional_strings(entry, errors).into_iter().next() else {
                errors.push(err(
                    node_range(entry),
                    format!("`{kind}` takes a string"),
                    "quote it",
                ));
                continue;
            };
            if value.is_some() {
                errors.push(err(at, "map entry has both `type` and `expr`", "keep one"));
            } else {
                value = Some(if kind == "type" {
                    MapValue::Type(text)
                } else {
                    MapValue::Expr(text)
                });
            }
        }
        match value {
            Some(value) => entries.push((spelling, value)),
            None => errors.push(err(
                node_range(child),
                format!("map entry `{spelling}` has no value"),
                "write `type \"..\"` or `expr \"..\"`",
            )),
        }
    }
    Some(MapDecl {
        name,
        entries,
        span,
    })
}

// --------------------------------------------------------------- compiling

