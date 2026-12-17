//! Parsing one `driver` manifest node.

use super::blocks::{parse_compose, parse_pin};
use super::bus::{add_bus_attrs, add_union_bus_attrs, parse_bus, parse_transport};
use super::codegen::parse_codegen;
use super::compile::{absorb_dependency, build_recipe, implementation_dependency};
use super::*;
use crate::*;

/// The bus kinds still declared as hand-written elements rather than in
/// `peripherals.kdl`, with the shape each one has.
///
/// The table holds only `uart` and `rmt`; the deferred S4 removes `rmt`. It is
/// what keeps a driver manifest able to name them without every consumer
/// matching the class string.
const HAND_WRITTEN_BINDINGS: &[(&str, BusBinding)] =
    &[("uart", BusBinding::Handle), ("rmt", BusBinding::Rmt)];

/// How a driver's `bus "<kind>"` is bound, looked up once.
///
/// The key is the peripheral *tag* a `bus="$<id>"` reference names, which is
/// what lowering compares against a resource's class: `ledc` provides `pwm`
/// but its devices still write `bus "ledc"`. `none` is a keyword rather than a
/// peripheral. A new shape is taught by adding one [`BusBinding`] arm, not by
/// teaching every consumer a new string.
pub(super) fn binding_for(schema: &Schema, kind: &str) -> Option<BusBinding> {
    if kind == "none" {
        return Some(BusBinding::Busless);
    }
    if let Some(decl) = schema.peripherals.iter().find(|decl| decl.tag == kind) {
        return Some(match decl.binding.style {
            BindingStyle::None => BusBinding::Handle,
            BindingStyle::Address => BusBinding::Address,
            BindingStyle::SpiConfig => BusBinding::SpiConfig,
            BindingStyle::Pool => BusBinding::Pool,
            BindingStyle::Rmt => BusBinding::Rmt,
        });
    }
    HAND_WRITTEN_BINDINGS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, binding)| *binding)
}

/// The pooled binding a catalogue class publishes, built from the device
/// values its `codegen` block declares.
///
/// `ledc` declares `slot "channel"`, `pin "pin"` and `param "duty"`, so its
/// [`PoolBus`] is exactly the shape a device on `bus "ledc"` allocates from;
/// the class never has to be named here.
pub(super) fn pool_of(schema: &Schema, kind: &str) -> Option<PoolBus> {
    let decl = schema.peripherals.iter().find(|decl| decl.tag == kind)?;
    if decl.binding.style != BindingStyle::Pool {
        return None;
    }
    let device = decl
        .codegen
        .as_ref()
        .map(|codegen| codegen.device.as_slice())
        .unwrap_or(&[]);
    let slot = device
        .iter()
        .find(|value| value.kind == DeviceValueKind::Slot)
        .map(|value| value.name.clone())
        .or_else(|| {
            decl.slots
                .iter()
                .find(|slot| !slot.unit)
                .map(|slot| slot.name.clone())
        })?;
    let pin = device
        .iter()
        .find(|value| value.kind == DeviceValueKind::Pin);
    Some(PoolBus {
        slot,
        pin: pin.map(|value| value.name.clone()),
        pin_direction: pin
            .and_then(|value| value.direction)
            .unwrap_or(PinDirection::Output),
        values: device
            .iter()
            .filter(|value| {
                matches!(
                    value.kind,
                    DeviceValueKind::Param | DeviceValueKind::Text | DeviceValueKind::Flag
                )
            })
            .map(|value| value.name.clone())
            .collect(),
    })
}

/// Parse one top-level `driver` node into `schema`.
pub(crate) fn parse_driver(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "driver has no tag",
            "write `driver \"tag\" { .. }`",
        ));
        return;
    }
    let (tag, tag_span) = names.remove(0);
    if RESERVED_NAMES.contains(&tag.as_str()) {
        errors.push(err(
            tag_span,
            format!("`{tag}` is a reserved name"),
            "a driver cannot be called help, examples or overview",
        ));
        return;
    }
    if schema.element(&tag).is_some() {
        errors.push(err(
            tag_span,
            format!("duplicate tag `{tag}`"),
            "tags are unique across sections",
        ));
        return;
    }

    let mut format_version = None;
    let mut requires_runtime = false;
    let mut summary = None;
    let mut description = None;
    let mut category = None;
    let mut dependencies: Vec<Dependency> = Vec::new();
    let mut bus: Option<BusDecl> = None;
    let mut pins: Vec<PinDecl> = Vec::new();
    let mut declared_attrs: Vec<AttrDef> = Vec::new();
    let mut parts: Vec<RecipePart> = Vec::new();
    let mut codegen: Option<CodegenDecl> = None;
    let mut transports: Vec<TransportDecl> = Vec::new();
    let mut examples: Vec<Example> = Vec::new();
    let mut see_also: Vec<String> = Vec::new();
    let mut provides: Option<String> = None;

    for child in children(node) {
        match child.name().value() {
            "summary" | "description" | "category" => {
                let slot = match child.name().value() {
                    "summary" => &mut summary,
                    "description" => &mut description,
                    _ => &mut category,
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
            // A device can register as a provider for later nodes (an
            // expander). Provider-pin targeting is deferred until `PinLine`
            // learns to bind another device's pin; only registration lands
            // here so a manifest can declare the interface honestly.
            "provides" => {
                if provides.is_some() {
                    errors.push(err(node_range(child), "`provides` given twice", "keep one"));
                } else {
                    match positional_strings(child, errors).into_iter().next() {
                        Some((value, at)) => {
                            if is_interface_name(&value) {
                                provides = Some(value);
                            } else {
                                errors.push(err(
                                    at,
                                    format!("`{value}` is not an interface name"),
                                    "write `provides \"gpio\"`: lowercase letters, digits and `_`",
                                ));
                            }
                        }
                        None => errors.push(err(
                            node_range(child),
                            "`provides` takes a string",
                            "write `provides \"gpio\"`",
                        )),
                    }
                }
            }
            "format_version" => {
                if format_version.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`format_version` given twice",
                        "keep one",
                    ));
                    continue;
                }
                let value = child
                    .entries()
                    .iter()
                    .find(|entry| entry.name().is_none())
                    .and_then(|entry| {
                        entry
                            .value()
                            .as_integer()
                            .or_else(|| entry.value().as_string().and_then(|s| s.parse().ok()))
                    });
                match value {
                    Some(2) => format_version = Some(2),
                    _ => errors.push(err(
                        node_range(child),
                        "`format_version` must be 2",
                        "a v2 driver declares `format_version 2`",
                    )),
                }
            }
            "dependency" => {
                if let Some(dependency) = parse_dependency(child, &tag, false, errors) {
                    dependencies.push(dependency);
                }
            }
            "bus" => {
                if bus.is_some() {
                    errors.push(err(node_range(child), "`bus` given twice", "keep one"));
                } else {
                    bus = parse_bus(child, None, schema, errors);
                }
            }
            "pin" => {
                if let Some(pin) = parse_pin(child, errors) {
                    if pins.iter().any(|known| known.name == pin.name) {
                        errors.push(err(
                            pin.span,
                            format!("duplicate `pin` `{}`", pin.name),
                            "each pin is declared once",
                        ));
                    } else {
                        pins.push(pin);
                    }
                }
            }
            "attr" => parse_attr(child, &mut declared_attrs, errors),
            "compose" => parse_compose(child, &mut parts, errors),
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "transport" => {
                if let Some(transport) = parse_transport(child, schema, errors) {
                    if transports.iter().any(|known| known.kind == transport.kind) {
                        errors.push(err(
                            transport.span,
                            format!("duplicate `transport` `{}`", transport.kind),
                            "each transport kind is declared once",
                        ));
                    } else {
                        transports.push(transport);
                    }
                }
            }
            "example" => parse_example(child, &mut examples, errors),
            "see_also" => {
                for (target, target_span) in positional_strings(child, errors) {
                    if target.split_once('/').is_none() {
                        errors.push(err(
                            target_span,
                            format!("`{target}` is not a `section/leaf` target"),
                            "write for example `peripherals/i2c`",
                        ));
                    } else {
                        see_also.push(target);
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in driver `{tag}`"),
                "expected format_version, requires_runtime, summary, description, category, \
                 dependency, bus, pin, attr, compose, codegen, transport, example or see_also",
            )),
        }
    }

    if format_version.is_none() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no `format_version`"),
            "write `format_version 2`",
        ));
    }
    if summary.is_none() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no summary"),
            "write `summary \"...\"`",
        ));
    }
    if examples.is_empty() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no example"),
            "every driver carries at least one `example \"title\" \"fragment\"`",
        ));
    }
    // A driver describes one transport at the top level (`bus` + `codegen`)
    // or one per bus kind with `transport "<kind>" { .. }` blocks.
    let multi = !transports.is_empty();
    if multi && (bus.is_some() || codegen.is_some()) {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` declares both `transport` and a top-level `bus`/`codegen`"),
            "a multi-transport driver keeps its bus and codegen inside each `transport` block",
        ));
        return;
    }
    if multi && transports.len() < 2 {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` declares only one `transport`"),
            "two transports make a multi-transport driver; one is `bus \"..\"` + `codegen`",
        ));
        return;
    }
    let single: Option<(&BusDecl, &CodegenDecl)> = if multi {
        None
    } else {
        let Some(bus) = bus.as_ref() else {
            errors.push(err(
                span.clone(),
                format!("driver `{tag}` has no `bus`"),
                "write `bus \"i2c\" { .. }`, `bus \"spi\" { .. }` or `bus \"uart\"`",
            ));
            return;
        };
        let Some(codegen) = codegen.as_ref() else {
            errors.push(err(
                span.clone(),
                format!("driver `{tag}` has no `codegen`"),
                "name at least one `runtime \"blocking\"` or `runtime \"async\"` block",
            ));
            return;
        };
        Some((bus, codegen))
    };

    let mut attrs: Vec<AttrDef> = Vec::new();
    attrs.push(AttrDef {
        name: "id".into(),
        kind: AttrKind::Ident,
        required: true,
        default: None,
        range: None,
        help: None,
        span: tag_span.clone(),
    });
    match &single {
        // A busless driver consumes no peripheral, so it declares no `bus`
        // attribute at all: writing `bus="$i2c0"` on it is an unknown
        // attribute, which is the diagnostic a reader needs.
        Some((bus, _)) => {
            if bus.binding == BusBinding::Busless {
                if pins.is_empty() {
                    errors.push(err(
                        span.clone(),
                        format!("driver `{tag}` declares no pin"),
                        "a `bus \"none\"` driver owns the lines it claims: declare at least one \
                         `pin`",
                    ));
                    return;
                }
            } else {
                attrs.push(AttrDef {
                    name: "bus".into(),
                    kind: AttrKind::Ref {
                        to: vec![bus.kind.clone()],
                    },
                    required: true,
                    default: None,
                    range: None,
                    help: None,
                    span: bus.span.clone(),
                });
            }
            add_bus_attrs(bus, &mut attrs);
        }
        // A multi-transport element accepts the union of its transports' bus
        // attributes. Which are required is decided by the bus the spec binds
        // to, so each is optional here and lowering enforces the one it chose.
        None => {
            let kinds: Vec<String> = transports
                .iter()
                .map(|transport| transport.kind.clone())
                .filter(|kind| kind != "none")
                .collect();
            if !kinds.is_empty() {
                attrs.push(AttrDef {
                    name: "bus".into(),
                    kind: AttrKind::Ref { to: kinds },
                    // Omitting the bus selects the manifest's own busless
                    // variant, when it has one.
                    required: !transports.iter().any(|transport| transport.kind == "none"),
                    default: None,
                    range: None,
                    help: None,
                    span: span.clone(),
                });
            }
            for transport in &transports {
                add_union_bus_attrs(&transport.bus, &mut attrs);
            }
        }
    }
    for pin in &pins {
        // `pin_or_ref` by default: a busless driver names its lines as bare
        // numbers (`clk="6"`), and a bus device keeps `$<gpio>` working too.
        // `via="ref"` restores the strict reference and its direction check.
        let kind = if pin.ref_only {
            AttrKind::Ref {
                to: vec!["gpio".into()],
            }
        } else {
            AttrKind::PinOrRef
        };
        attrs.push(AttrDef {
            name: pin.name.clone(),
            kind,
            required: !pin.optional,
            default: None,
            range: None,
            help: None,
            span: pin.span.clone(),
        });
    }
    for attr in declared_attrs {
        if attrs.iter().any(|known| known.name == attr.name) {
            errors.push(err(
                attr.span.clone(),
                format!("duplicate attribute `{}`", attr.name),
                "the bus, a pin and an `attr` cannot share a name",
            ));
        } else {
            attrs.push(attr);
        }
    }

    // Build one recipe per transport. Every transport shares the driver's
    // pins, attributes and `compose` blocks; only its bus and codegen differ.
    let (recipe, transport_recipes) = if let Some((bus, codegen)) = single {
        let Some(recipe) = build_recipe(
            &tag,
            bus,
            &pins,
            &attrs,
            codegen,
            &dependencies,
            &parts,
            errors,
        ) else {
            return;
        };
        (recipe, Vec::new())
    } else {
        let mut built: Vec<DriverRecipe> = Vec::new();
        for transport in &transports {
            // A transport may amend the driver's dependency set: a dual-bus
            // crate enables only the selected transport's Cargo feature.
            let mut merged = dependencies.clone();
            for dependency in &transport.dependencies {
                absorb_dependency(&mut merged, dependency, &tag, transport, errors);
            }
            let Some(mut recipe) = build_recipe(
                &tag,
                &transport.bus,
                &pins,
                &attrs,
                &transport.codegen,
                &merged,
                &parts,
                errors,
            ) else {
                return;
            };
            recipe.dependencies = merged;
            built.push(recipe);
        }
        // The element's own list is the union: it answers "what does this
        // driver name at all" for readers that do not pick a transport.
        // Emission reads each recipe's own list, so a project never enables
        // the features of a transport it did not use.
        for dependency in built.iter().flat_map(|recipe| recipe.dependencies.iter()) {
            match dependencies
                .iter_mut()
                .find(|known| known.package == dependency.package)
            {
                Some(known) if known.same_source(dependency) => known.absorb(dependency),
                Some(_) => {}
                None => dependencies.push(dependency.clone()),
            }
        }
        // Every transport above either pushed a recipe or returned with a
        // diagnostic already recorded, so `built` is never empty here.
        let Some(first) = built.first().cloned() else {
            return;
        };
        (first, built)
    };

    let kind = category.clone().unwrap_or_else(|| "device".to_string());
    let mut recipe = recipe;
    recipe.kind = kind.clone();
    recipe.transports = transport_recipes;
    for transport in &mut recipe.transports {
        transport.kind = kind.clone();
    }

    // The crate whose type the codegen names, when no bundled feature
    // implements the driver.
    let implementation = if recipe.feature.is_empty() {
        implementation_dependency(&recipe, &dependencies)
    } else {
        None
    };

    schema.elements.push(Element {
        tag,
        section: "devices".into(),
        summary: summary.unwrap_or_default(),
        description,
        attrs,
        examples,
        see_also,
        provides,
        recipe: None,
        driver: Some(recipe),
        peripheral: None,
        service_recipe: None,
        implementation,
        dependencies,
        source: None,
        span,
    });
}

