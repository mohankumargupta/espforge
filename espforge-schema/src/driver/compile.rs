//! Compiling a driver manifest into a [`DriverRecipe`].

use super::blocks::part_uses_pin;
use super::codegen::parse_steps;
use super::template::{
    ArgShape, ConstructorCtx, CtorSpec, parse_constructor, pin_template, validate_expr,
    validate_placeholders, validate_type,
};
use super::*;
use crate::*;

/// Fold one `transport`-scoped `dependency` into a recipe's dependency set.
///
/// A source-less block (`dependency "bme280" { features "i2c" }`) amends the
/// crate the driver already declares; one that repeats a source must agree with
/// it.
pub(super) fn absorb_dependency(
    dependencies: &mut Vec<Dependency>,
    dependency: &Dependency,
    tag: &str,
    transport: &TransportDecl,
    errors: &mut Vec<SchemaError>,
) {
    let Some(known) = dependencies
        .iter_mut()
        .find(|known| known.package == dependency.package)
    else {
        if dependency.version.is_none() && dependency.path.is_none() && dependency.git.is_none() {
            errors.push(err(
                transport.span.clone(),
                format!(
                    "`dependency` `{}` in `transport \"{}\"` of `{tag}` names no source",
                    dependency.package, transport.kind
                ),
                "name a `version`, `path` or `git`, or declare the crate at the driver level",
            ));
        } else {
            dependencies.push(dependency.clone());
        }
        return;
    };
    if !known.same_source(dependency) {
        errors.push(err(
            transport.span.clone(),
            format!(
                "`dependency` `{}` in `transport \"{}\"` of `{tag}` names another source",
                dependency.package, transport.kind
            ),
            "a transport adds features to the driver's crate, it does not replace it",
        ));
        return;
    }
    known.absorb(dependency);
}

/// The dependency whose crate the codegen type names.
pub(super) fn implementation_dependency(
    recipe: &DriverRecipe,
    dependencies: &[Dependency],
) -> Option<Dependency> {
    let type_root = recipe.ty.split("::").next().unwrap_or_default().to_string();
    let normalized = |name: &str| name.replace('-', "_");
    let chosen = dependencies
        .iter()
        .find(|dependency| normalized(&dependency.package) == type_root)
        .or_else(|| {
            dependencies
                .iter()
                .find(|dependency| dependency.path.is_some() || dependency.git.is_some())
        })
        .or_else(|| dependencies.first())?;
    Some(chosen.clone())
}

// ------------------------------------------------------------------- blocks

#[allow(clippy::too_many_arguments)]
pub(super) fn build_recipe(
    tag: &str,
    bus: &BusDecl,
    pins: &[PinDecl],
    attrs: &[AttrDef],
    codegen: &CodegenDecl,
    dependencies: &[Dependency],
    parts: &[RecipePart],
    errors: &mut Vec<SchemaError>,
) -> Option<DriverRecipe> {
    if codegen.blocking.is_none() && codegen.asynchronous.is_none() {
        errors.push(err(
            codegen.span.clone(),
            format!("`codegen` in `{tag}` declares no runtime"),
            "add `runtime \"blocking\" { .. }` or `runtime \"async\" { .. }`",
        ));
        return None;
    }
    if codegen.passthrough {
        if bus.binding != BusBinding::Rmt {
            errors.push(err(
                codegen.span.clone(),
                format!("`passthrough` in `{tag}` needs a `bus \"rmt\"`"),
                "use `passthrough #true` only for a raw bus endpoint",
            ));
            return None;
        }
        let primary = codegen
            .blocking
            .as_ref()
            .or(codegen.asynchronous.as_ref())?;
        let (ty, ty_span) = primary.ty.clone()?;
        validate_type(&ty, ty_span.clone(), errors);
        validate_placeholders::<String>(&ty, &[], ty_span, "type", errors);
        let (runtimes, async_mode) = match (&codegen.blocking, &codegen.asynchronous) {
            (Some(_), Some(runtime)) => {
                let (async_ty, async_span) = runtime.ty.clone()?;
                validate_type(&async_ty, async_span.clone(), errors);
                validate_placeholders::<String>(&async_ty, &[], async_span, "type", errors);
                (
                    Runtimes {
                        blocking: true,
                        asynchronous: true,
                    },
                    AsyncMode {
                        ty: Some(async_ty),
                        new: None,
                        feature: runtime.feature.clone(),
                        endpoint: runtime.endpoint.clone(),
                        steps: Vec::new(),
                        awaits: runtime.awaits.unwrap_or(true),
                    },
                )
            }
            (Some(_), None) => (Runtimes::blocking(), AsyncMode::default()),
            (None, Some(runtime)) => {
                let (async_ty, async_span) = runtime.ty.clone()?;
                validate_type(&async_ty, async_span.clone(), errors);
                validate_placeholders::<String>(&async_ty, &[], async_span, "type", errors);
                (
                    Runtimes {
                        blocking: false,
                        asynchronous: true,
                    },
                    AsyncMode {
                        ty: Some(async_ty),
                        new: None,
                        feature: runtime.feature.clone(),
                        endpoint: runtime.endpoint.clone(),
                        steps: Vec::new(),
                        awaits: runtime.awaits.unwrap_or(true),
                    },
                )
            }
            (None, None) => return None,
        };
        return Some(DriverRecipe {
            bus: bus.kind.clone(),
            rmt: bus.rmt,
            pool: bus.pool.clone(),
            feature: codegen.feature.clone().unwrap_or_default(),
            kind: "device".into(),
            ty,
            new: "core::convert::identity".into(),
            fallible: false,
            deps: Vec::new(),
            args: Vec::new(),
            steps: Vec::new(),
            parts: parts.to_vec(),
            runtimes,
            async_mode,
            endpoint: codegen
                .blocking
                .as_ref()
                .and_then(|runtime| runtime.endpoint.clone())
                .or_else(|| {
                    codegen
                        .asynchronous
                        .as_ref()
                        .and_then(|runtime| runtime.endpoint.clone())
                }),
            spi_config: false,
            cs_polarity: bus.cs_polarity,
            address: bus.address,
            address_default: bus.address_default,
            address_allowed: bus.address_allowed,
            address_map: None,
            dependencies: Vec::new(),
            transports: Vec::new(),
            passthrough: true,
            span: codegen.span.clone(),
        });
    }
    if codegen.feature.is_none() && dependencies.is_empty() {
        errors.push(err(
            codegen.span.clone(),
            format!("`{tag}` names no crate"),
            "write `codegen { feature \"..\" }` or a `dependency` block",
        ));
    }
    // A bundled driver returns `DeviceErrorKind` and the `espforge-drivers`
    // API is shaped around that; only a crate the manifest names can return
    // the device directly.
    if !codegen.fallible && codegen.feature.is_some() {
        errors.push(err(
            codegen.span.clone(),
            "`fallible #false` needs a crate that returns the device directly",
            "drop `feature \"..\"` or the flag",
        ));
    }

    // `address` is not an attribute: it belongs to the bus. A map turns each
    // address the driver allows into the crate's own value
    // (`pcf857x::SlaveAddr`), so the constructor can take the crate's type
    // while the element keeps writing a plain 7-bit address.
    let mut address_map: Option<Vec<(u8, String)>> = None;
    if let Some(map) = codegen.maps.iter().find(|map| map.name == "address") {
        match bus.address {
            AddressNeed::None => errors.push(err(
                map.span.clone(),
                format!("`map \"address\"` in `{tag}` names no I2C address"),
                "add an `address` to `bus \"i2c\"`, or drop the map",
            )),
            _ => {
                let required: Vec<u8> = match bus.address {
                    AddressNeed::Fixed(fixed) => vec![fixed],
                    _ => match bus.address_allowed {
                        Some((low, high)) => (low..=high).collect(),
                        None => {
                            errors.push(err(
                                map.span.clone(),
                                format!("`map \"address\"` in `{tag}` has no address range"),
                                "declare `address allowed=\"0x..=0x..\"` so the map can be complete",
                            ));
                            Vec::new()
                        }
                    },
                };
                let mut entries: Vec<(u8, String)> = Vec::new();
                for (spelling, value) in &map.entries {
                    let Some(address) = crate::hex_byte(spelling) else {
                        errors.push(err(
                            map.span.clone(),
                            format!("`{spelling}` is not an I2C address"),
                            "write the address the element declares, for example `\"0x20\"`",
                        ));
                        continue;
                    };
                    if !required.contains(&address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`0x{address:02X}` is not an address of `{tag}`"),
                            match bus.address_allowed {
                                Some((low, high)) => {
                                    format!("addresses: 0x{low:02X}..=0x{high:02X}")
                                }
                                None => format!("the part is fixed at 0x{address:02X}"),
                            },
                        ));
                        continue;
                    }
                    if entries.iter().any(|(known, _)| *known == address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`0x{address:02X}` is mapped twice"),
                            "write each address once, in hex or decimal",
                        ));
                        continue;
                    }
                    let MapValue::Expr(text) = value else {
                        errors.push(err(
                            map.span.clone(),
                            format!("`map \"address\"` entry `{spelling}` is a type"),
                            "an address fills a value: write `expr \"..\"`",
                        ));
                        continue;
                    };
                    validate_expr(text, map.span.clone(), errors);
                    entries.push((address, text.clone()));
                }
                for address in required {
                    if !entries.iter().any(|(known, _)| *known == address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`map \"address\"` has no entry for `0x{address:02X}`"),
                            "every address the driver allows needs an entry",
                        ));
                    }
                }
                address_map = Some(entries);
            }
        }
    }

    let maps: BTreeMap<&str, &MapDecl> = codegen
        .maps
        .iter()
        .filter(|map| map.name != "address")
        .map(|map| (map.name.as_str(), map))
        .collect();

    for map in codegen.maps.iter().filter(|map| map.name != "address") {
        let Some(attr) = attrs.iter().find(|attr| attr.name == map.name) else {
            errors.push(err(
                map.span.clone(),
                format!("`map` names no attribute `{tag}.{}`", map.name),
                "a map fills one of the driver's `attr`s",
            ));
            continue;
        };
        let spellings: Vec<String> = match &attr.kind {
            AttrKind::Choice(choices) => choices.clone(),
            AttrKind::Bool => vec!["true".into(), "false".into()],
            other => {
                errors.push(err(
                    map.span.clone(),
                    format!("`{tag}.{}` is `{}`", map.name, other.display()),
                    "a map fills a `choice` or `bool` attribute",
                ));
                continue;
            }
        };
        for spelling in &spellings {
            if !map.entries.iter().any(|(known, _)| known == spelling) {
                errors.push(err(
                    map.span.clone(),
                    format!("`map \"{}\"` has no entry for `{spelling}`", map.name),
                    "every value the attribute allows needs an entry",
                ));
            }
        }
        for (spelling, value) in &map.entries {
            if !spellings.contains(spelling) {
                errors.push(err(
                    map.span.clone(),
                    format!("`{spelling}` is not a value of `{tag}.{}`", map.name),
                    format!("choices: {}", spellings.join(", ")),
                ));
            }
            match value {
                MapValue::Type(text) => validate_type(text, map.span.clone(), errors),
                MapValue::Expr(text) => validate_expr(text, map.span.clone(), errors),
            }
        }
    }

    // `build_recipe` refused a codegen block with no runtime above.
    let primary = codegen
        .blocking
        .as_ref()
        .or(codegen.asynchronous.as_ref())?;
    let (ty, ty_span) = primary.ty.clone()?;
    let (constructor, ctor_span) = primary.constructor.clone()?;

    let type_names: Vec<&str> = maps.keys().copied().collect();
    validate_type(&ty, ty_span.clone(), errors);
    validate_placeholders(&ty, &type_names, ty_span.clone(), "type", errors);

    let (new, ctor_args) = parse_constructor(
        &constructor,
        ctor_span.clone(),
        &ConstructorCtx {
            tag,
            bus,
            pins,
            attrs,
            maps: &maps,
        },
        errors,
    )?;
    // The address keeps the place the manifest gave it: directly after the
    // bus, either in the wrapper that takes the bus or in the argument after
    // it. `parse_constructor` drops a plain bus argument, so a wrapped bus is
    // only ever one argument long at the front.
    let address_at = ctor_args.iter().position(|spec| spec.uses("address"));
    match (bus.address, address_at.is_some()) {
        // A part the project addresses must hand that address to its
        // constructor.
        (AddressNeed::Any, false) => errors.push(err(
            ctor_span.clone(),
            format!("`{tag}` declares an address but its constructor does not take it"),
            "add `{address}` to the constructor",
        )),
        // A part at one `fixed` address may hard-code it in the crate, so the
        // manifest may leave `{address}` out; the element still declares the
        // address, so lowering routes and checks it.
        (AddressNeed::Fixed(_), _) => {}
        (AddressNeed::None, true) => errors.push(err(
            ctor_span.clone(),
            format!("`{tag}` has no I2C address but its constructor takes `{{address}}`"),
            "add an `address` to `bus \"i2c\"` or drop the argument",
        )),
        _ => {}
    }
    if address_map.is_some() && address_at.is_none() {
        errors.push(err(
            ctor_span.clone(),
            format!("`map \"address\"` in `{tag}` is not used"),
            "the constructor takes no `{address}`, so nothing reads the map",
        ));
    }

    let mut args: Vec<crate::CtorArg> = Vec::new();
    let mut used_pins: Vec<&str> = Vec::new();
    for spec in ctor_args {
        let (name, at) = match spec {
            // The bus keeps its position: emission inserts the endpoint here.
            CtorSpec::Placeholder { name, .. }
                if matches!(name.as_str(), "bus_device" | "spi_device") =>
            {
                args.push(crate::CtorArg::Bus);
                continue;
            }
            // The address is a constructor argument like any other, and level
            // lowering fills it from the element.
            CtorSpec::Placeholder { name, .. } if name == "address" => {
                args.push(crate::CtorArg::Address);
                continue;
            }
            // A fixed expression keeps the text the manifest wrote; no slot
            // resolves it and no attribute can change it.
            CtorSpec::Fixed { text, span } => {
                args.push(crate::CtorArg::Fixed { text, span });
                continue;
            }
            CtorSpec::Placeholder { name, span } => (name, span),
        };
        if let Some(pin) = pins.iter().find(|pin| pin.name == name) {
            used_pins.push(&pin.name);
            args.push(crate::CtorArg::Slot(DeviceArg {
                name: pin.name.clone(),
                map: None,
                pin: Some(pin_template(pin.direction, pin.level, pin.pull)),
                direction: pin.direction,
                open_drain: matches!(pin.direction, PinDirection::OpenDrain),
                level: Some(pin.level.word()),
                pull: Some(pin.pull.word()),
                span: at,
            }));
            continue;
        }
        if name == "cs_pin" {
            continue;
        }
        let Some(map) = maps.get(name.as_str()) else {
            errors.push(err(
                at.clone(),
                format!("`{{{name}}}` is not a mapped attribute or a declared pin"),
                "declare it with `attr`/`map` or `pin`, or drop it from the constructor",
            ));
            continue;
        };
        let entries = map
            .entries
            .iter()
            .map(|(spelling, value)| {
                let text = match value {
                    MapValue::Type(text) | MapValue::Expr(text) => text.clone(),
                };
                (spelling.clone(), text)
            })
            .collect();
        args.push(crate::CtorArg::Slot(DeviceArg {
            name: map.name.clone(),
            map: Some(entries),
            pin: None,
            direction: PinDirection::Output,
            open_drain: false,
            level: None,
            pull: None,
            span: at,
        }));
    }
    for pin in pins {
        if used_pins.contains(&pin.name.as_str()) || part_uses_pin(parts, &pin.name) {
            continue;
        }
        errors.push(err(
            pin.span.clone(),
            format!("`pin \"{}\"` is not a constructor argument", pin.name),
            format!(
                "add `{{{}}}` to the constructor, or map it in a `compose` block",
                pin.name
            ),
        ));
    }
    // A `then` step runs on the device the constructor built, so it may only
    // name values the constructor already takes: emission fills a step from
    // the same arguments, and there is nothing else it could reach.
    let steps = parse_steps(codegen.blocking.as_ref(), &args, errors);
    let async_steps = parse_steps(codegen.asynchronous.as_ref(), &args, errors);
    let (runtimes, mut async_mode) = match (&codegen.blocking, &codegen.asynchronous) {
        (Some(_), Some(runtime)) => {
            let (async_ty, async_span) = runtime.ty.clone()?;
            validate_type(&async_ty, async_span.clone(), errors);
            validate_placeholders(&async_ty, &type_names, async_span.clone(), "type", errors);
            let (async_new, async_args) =
                runtime.constructor.clone().and_then(|(ctor, span)| {
                    parse_constructor(
                        &ctor,
                        span,
                        &ConstructorCtx {
                            tag,
                            bus,
                            pins,
                            attrs,
                            maps: &maps,
                        },
                        errors,
                    )
                })?;
            // Two constructors of one driver must take the same things in the
            // same order, constants included: a dual-mode driver whose halves
            // ask for different values is a manifest bug.
            let async_args: Vec<ArgShape<'_>> =
                async_args.iter().filter_map(CtorSpec::shape).collect();
            let blocking_args: Vec<ArgShape<'_>> =
                args.iter().filter_map(crate::CtorArg::shape).collect();
            if blocking_args != async_args {
                errors.push(err(
                    runtime.span.clone(),
                    format!("the async constructor of `{tag}` takes different arguments"),
                    "both constructors must take the same bus, pins, slots and fixed values",
                ));
            }
            (
                Runtimes {
                    blocking: true,
                    asynchronous: true,
                },
                AsyncMode {
                    ty: Some(async_ty),
                    new: Some(async_new),
                    feature: runtime.feature.clone(),
                    endpoint: runtime.endpoint.clone(),
                    steps: Vec::new(),
                    awaits: runtime.awaits.unwrap_or(true),
                },
            )
        }
        (Some(_), None) => (Runtimes::blocking(), AsyncMode::default()),
        (None, Some(runtime)) => {
            let (async_ty, async_span) = runtime.ty.clone()?;
            validate_type(&async_ty, async_span.clone(), errors);
            validate_placeholders(&async_ty, &type_names, async_span.clone(), "type", errors);
            let endpoint = runtime.endpoint.clone();
            (
                Runtimes {
                    blocking: false,
                    asynchronous: true,
                },
                AsyncMode {
                    ty: Some(async_ty),
                    new: Some(new.clone()),
                    feature: runtime.feature.clone(),
                    endpoint: endpoint.clone(),
                    steps: Vec::new(),
                    awaits: runtime.awaits.unwrap_or(true),
                },
            )
        }
        // Refused at the top of `build_recipe`, with a diagnostic.
        (None, None) => return None,
    };
    async_mode.steps = async_steps;

    Some(DriverRecipe {
        bus: bus.kind.clone(),
        rmt: bus.rmt,
        pool: bus.pool.clone(),
        feature: codegen.feature.clone().unwrap_or_default(),
        kind: "device".into(),
        ty,
        new,
        fallible: codegen.fallible,
        deps: dependencies
            .iter()
            .map(|dependency| dependency.package.clone())
            .collect(),
        args,
        steps,
        parts: parts.to_vec(),
        runtimes,
        async_mode,
        endpoint: codegen
            .blocking
            .as_ref()
            .and_then(|runtime| runtime.endpoint.clone())
            .or_else(|| {
                codegen
                    .asynchronous
                    .as_ref()
                    .and_then(|runtime| runtime.endpoint.clone())
            }),
        spi_config: bus.spi_config,
        cs_polarity: bus.cs_polarity,
        address: bus.address,
        address_default: bus.address_default,
        address_allowed: bus.address_allowed,
        address_map,
        dependencies: Vec::new(),
        transports: Vec::new(),
        passthrough: false,
        span: codegen.span.clone(),
    })
}

