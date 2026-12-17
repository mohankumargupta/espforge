//! Constructor and type templates of a driver manifest.

use syn::{Expr, Type};

use super::*;
use crate::*;

pub(super) type ConstructorArgs = (String, Vec<CtorSpec>);

/// One constructor argument after the bus, before it becomes a
/// [`crate::CtorArg`].
///
/// The split happens here and not downstream because only the manifest knows
/// whether an argument is a hole the element fills or a value it fixed.
pub(super) enum CtorSpec {
    /// A `{name}` hole, with the name it resolved to.
    Placeholder { name: String, span: Range<usize> },
    /// A fixed Rust expression the manifest wrote.
    Fixed { text: String, span: Range<usize> },
}

impl CtorSpec {
    /// Whether this argument fills `name`, as a slot or inside an expression.
    pub(super) fn uses(&self, name: &str) -> bool {
        match self {
            CtorSpec::Placeholder { name: known, .. } => known == name,
            CtorSpec::Fixed { text, .. } => crate::syntax::uses_placeholder(text, name),
        }
    }

    /// What this argument contributes, for comparing the blocking and async
    /// constructors: a slot name or a fixed expression.
    pub(super) fn shape(&self) -> Option<ArgShape<'_>> {
        match self {
            CtorSpec::Placeholder { name, .. }
                if matches!(name.as_str(), "address" | "bus_device" | "spi_device") =>
            {
                None
            }
            CtorSpec::Placeholder { name, .. } => Some((Some(name.as_str()), None)),
            CtorSpec::Fixed { text, .. } => Some((None, Some(text.as_str()))),
        }
    }
}

/// The holes a fixed argument may carry inside an expression.
///
/// Every other slot is a whole argument: a probe line is claimed and deferred on
/// its own, and a mapped value is resolved by the position it sits in. The bus
/// and the address are values the element passes through to a nested
/// constructor, so they may sit where the crate asks for them.
const WRAPPED_HOLES: [&str; 3] = ["bus_device", "spi_device", "address"];

/// Check a fixed argument's holes, returning the names it carries.
///
/// An empty list is today's argument: a value the manifest already knows.
fn wrapped_argument(argument: &Expr) -> Result<Vec<String>, (String, String)> {
    let holes = sentinels(&quote::quote!(#argument).to_string());
    if holes.is_empty() {
        return Ok(holes);
    }
    if let Some(unknown) = holes
        .iter()
        .find(|hole| !WRAPPED_HOLES.contains(&hole.as_str()))
    {
        return Err((
            format!("`{{{unknown}}}` must be an argument of its own"),
            "only `{bus_device}`, `{spi_device}` and `{address}` may sit inside an expression"
                .into(),
        ));
    }
    let buses = holes
        .iter()
        .filter(|hole| matches!(hole.as_str(), "bus_device" | "spi_device"))
        .count();
    if buses > 1 {
        return Err((
            "the constructor takes the bus twice".into(),
            "write `{bus_device}` once: one bus wrapper per argument".into(),
        ));
    }
    Ok(holes)
}

/// The `{name}` holes a substituted expression still carries, in order and
/// without repeats.
fn sentinels(tokens: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = tokens;
    while let Some(at) = rest.find("__espforge_") {
        rest = &rest[at + "__espforge_".len()..];
        let end = rest
            .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if !name.is_empty() && !out.iter().any(|known| known == name) {
            out.push(name.to_string());
        }
        rest = &rest[end..];
    }
    out
}

/// A fixed argument's text with its holes spelled `{name}` again.
///
/// Longer names go first so `{bus_device_extra}` is not rewritten by the
/// `{bus_device}` replacement.
fn template_text(argument: &Expr, mut holes: Vec<String>) -> String {
    let mut text = quote::quote!(#argument).to_string();
    holes.sort_by_key(|hole| std::cmp::Reverse(hole.len()));
    for hole in holes {
        text = text.replace(&format!("__espforge_{hole}"), &format!("{{{hole}}}"));
    }
    text
}

/// A constructor argument reduced to what two constructors must agree on.
pub(super) type ArgShape<'a> = (Option<&'a str>, Option<&'a str>);

pub(super) struct ConstructorCtx<'a> {
    pub(super) tag: &'a str,
    pub(super) bus: &'a BusDecl,
    pub(super) pins: &'a [PinDecl],
    pub(super) attrs: &'a [AttrDef],
    pub(super) maps: &'a BTreeMap<&'a str, &'a MapDecl>,
}

/// Parse a constructor call template and return its path and its placeholder
/// arguments, in order.
pub(super) fn parse_constructor(
    text: &str,
    span: Range<usize>,
    ctx: &ConstructorCtx<'_>,
    errors: &mut Vec<SchemaError>,
) -> Option<ConstructorArgs> {
    // A busless constructor takes no bus and no address: its slots are the
    // declared pins, mapped attributes and fixed expressions.
    let busless = ctx.bus.binding == BusBinding::Busless;
    let mut allowed: Vec<String> = if busless {
        Vec::new()
    } else {
        vec!["bus_device".to_string()]
    };
    match ctx.bus.binding {
        BusBinding::Address => allowed.push("address".to_string()),
        BusBinding::SpiConfig => {
            allowed.extend(["cs_pin".to_string(), "spi_device".to_string()]);
        }
        _ => {}
    }
    allowed.extend(ctx.attrs.iter().map(|attr| attr.name.clone()));
    for pin in ctx.pins {
        allowed.push(pin.name.clone());
        // `{dc_pin}` is the spelling the phase-8 format uses; `{dc}` is the
        // pin's own name. Both mean the same claimed line.
        allowed.push(pin_alias(pin.name.as_str()));
    }
    validate_placeholders(text, &allowed, span.clone(), "constructor", errors);

    let substituted = match crate::syntax::substitute(text) {
        Ok((text, _)) => text,
        Err((message, label)) => {
            errors.push(err(span, message, label));
            return None;
        }
    };
    let expression: Expr = match syn::parse_str(&substituted) {
        Ok(expression) => expression,
        Err(error) => {
            errors.push(err(
                span,
                "the constructor is not a Rust expression",
                error.to_string(),
            ));
            return None;
        }
    };
    let Expr::Call(call) = &expression else {
        errors.push(err(
            span,
            "the constructor must be a call",
            "write `Type::new({bus_device}, ..)`",
        ));
        return None;
    };
    let Expr::Path(path) = &*call.func else {
        errors.push(err(
            span,
            "the constructor must name a path",
            "write `Type::new({bus_device}, ..)`",
        ));
        return None;
    };
    let Some(new) = path_text(&path.path) else {
        errors.push(err(
            span.clone(),
            "the constructor path must be plain identifiers",
            "write `crate::Type::new`",
        ));
        return None;
    };

    let mut args: Vec<CtorSpec> = Vec::new();
    for argument in &call.args {
        // A bare sentinel identifier is a hole the element fills; any other
        // expression is a value the manifest already knows.
        let placeholder = match argument {
            Expr::Path(path) => placeholder_of(&path.path),
            _ => None,
        };
        let Some(placeholder) = placeholder else {
            // A fixed argument may still hole out the bus and the address: a
            // driver that takes a wrapper (`I2CExpander::new({bus_device},
            // {address})`) is manifest-only too.
            match wrapped_argument(argument) {
                Ok(holes) => args.push(CtorSpec::Fixed {
                    text: template_text(argument, holes),
                    span: span.clone(),
                }),
                Err((message, label)) => errors.push(err(span.clone(), message, label)),
            }
            continue;
        };
        let resolved = resolve_pin(ctx.pins, &placeholder)
            .map(str::to_string)
            .unwrap_or_else(|| placeholder.clone());
        if args.iter().any(|known| known.uses(&resolved)) {
            errors.push(err(
                span.clone(),
                format!("`{{{placeholder}}}` appears twice in the constructor"),
                "each constructor argument is filled once",
            ));
        }
        if placeholder == "address"
            && !matches!(ctx.bus.address, AddressNeed::Any | AddressNeed::Fixed(_))
        {
            errors.push(err(
                span.clone(),
                format!(
                    "`{}` has no I2C address but its constructor takes `{{address}}`",
                    ctx.tag
                ),
                "add an `address` to `bus \"i2c\"` or drop the argument",
            ));
        }
        if placeholder == "cs_pin" && ctx.bus.binding != BusBinding::SpiConfig {
            errors.push(err(
                span.clone(),
                "`{cs_pin}` is an SPI chip-select argument",
                "use `{bus_device}` on an I2C bus",
            ));
        }
        if !ctx.maps.contains_key(resolved.as_str())
            && !ctx.pins.iter().any(|pin| pin.name == resolved)
            && !matches!(
                placeholder.as_str(),
                "bus_device" | "spi_device" | "cs_pin" | "address"
            )
            && ctx.attrs.iter().any(|attr| attr.name == resolved)
        {
            errors.push(err(
                span.clone(),
                format!("`{{{placeholder}}}` has no `map` in `codegen`"),
                format!("add `map \"{placeholder}\" {{ .. }}`"),
            ));
        }
        args.push(CtorSpec::Placeholder {
            name: resolved,
            span: span.clone(),
        });
    }
    // A busless constructor has no bus to consume, so every argument stays.
    if busless {
        return Some((new, args));
    }

    // A bus device consumes its endpoint exactly once, either as an argument
    // of its own (wherever the manifest put it) or inside one wrapper. A
    // constructor that never mentions it would leave the bus unused.
    let buses = args
        .iter()
        .filter(|spec| spec.uses("bus_device") || spec.uses("spi_device"))
        .count();
    if buses == 0 {
        errors.push(err(
            span,
            format!("`{}` constructor does not take the bus", ctx.tag),
            "write `{bus_device}` once, on its own or inside a wrapper",
        ));
    } else if buses > 1 {
        errors.push(err(
            span,
            "the constructor takes the bus twice",
            "write `{bus_device}` once: one bus argument or one wrapper",
        ));
    }
    Some((new, args))
}

fn placeholder_of(path: &syn::Path) -> Option<String> {
    if path.segments.len() != 1 {
        return None;
    }
    let ident = path.segments.first()?.ident.to_string();
    ident
        .strip_prefix("__espforge_")
        .map(|name| name.to_string())
}

fn path_text(path: &syn::Path) -> Option<String> {
    let mut out = String::new();
    for (index, segment) in path.segments.iter().enumerate() {
        if !matches!(segment.arguments, syn::PathArguments::None) {
            return None;
        }
        if index > 0 {
            out.push_str("::");
        }
        out.push_str(&segment.ident.to_string());
    }
    Some(out)
}

pub(super) fn validate_type(text: &str, span: Range<usize>, errors: &mut Vec<SchemaError>) {
    validate_type_in(text, "type", span, errors);
}

/// [`validate_type`] for a template that is not `type`: a v2 `endpoint` is the
/// same kind of text, but the diagnostic names the block it came from.
pub(crate) fn validate_type_in(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = crate::syntax::substitute(text) else {
        return;
    };
    if let Err(error) = syn::parse_str::<Type>(&substituted) {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            error.to_string(),
        ));
    }
}

/// The first `{name}` a template contains, if any. A `{`–`}` mismatch is left
/// to [`validate_placeholders`], which reports it.
pub(crate) fn first_placeholder(text: &str) -> Option<String> {
    crate::syntax::first_hole(text, crate::syntax::HoleStyle::DRIVER)
}

pub(super) fn validate_expr(text: &str, span: Range<usize>, errors: &mut Vec<SchemaError>) {
    let Ok((substituted, _)) = crate::syntax::substitute(text) else {
        return;
    };
    if let Err(error) = syn::parse_str::<Expr>(&substituted) {
        errors.push(err(
            span,
            "`expr` is not a Rust expression",
            error.to_string(),
        ));
    }
}

pub(super) fn validate_placeholders<T: AsRef<str>>(
    text: &str,
    allowed: &[T],
    span: Range<usize>,
    block: &str,
    errors: &mut Vec<SchemaError>,
) {
    for piece in crate::syntax::pieces(text, crate::syntax::HoleStyle::DRIVER) {
        match piece {
            crate::syntax::Piece::Literal(_) => {}
            crate::syntax::Piece::Hole(name) => {
                if !allowed
                    .iter()
                    .any(|allowed| allowed.as_ref() == name.as_str())
                {
                    let known: Vec<&str> = allowed.iter().map(AsRef::as_ref).collect();
                    errors.push(err(
                        span.clone(),
                        format!("`{{{name}}}` is not available in `{block}`"),
                        format!("known placeholders: {}", known.join(", ")),
                    ));
                }
            }
            crate::syntax::Piece::Unclosed(_) => {
                errors.push(err(
                    span,
                    "unclosed `{` in a codegen template",
                    "write `{name}`",
                ));
                return;
            }
            crate::syntax::Piece::Unmatched => {
                errors.push(err(
                    span,
                    "unmatched `}` in a codegen template",
                    "write `{name}`",
                ));
                return;
            }
        }
    }
}

/// The `{<name>_pin}` spelling for a pin called `name`.
fn pin_alias(name: &str) -> String {
    format!("{name}_pin")
}

fn resolve_pin<'a>(pins: &'a [PinDecl], placeholder: &str) -> Option<&'a str> {
    pins.iter()
        .map(|pin| pin.name.as_str())
        .find(|name| *name == placeholder || pin_alias(name) == placeholder)
}

/// The Rust expression one pin argument carries.
///
/// A line the app only writes is an `Output`; a line it reads — an interrupt,
/// a data-ready flag, an e-paper BUSY — is an `Input` with its pull; a line it
/// does both on — a one-wire data pin — is a `Bidirectional` (a `Flex` the
/// runtime type switches). The pin is a `GPIO<n>` local `Devices::new` took
/// from `Peripherals` by value: the resource graph has already claimed it, and
/// the move is what keeps a second owner from existing.
pub(super) fn pin_template(direction: PinDirection, level: Level, pull: Pull) -> String {
    match direction {
        PinDirection::Output => format!(
            "espforge_runtime::output_pin(GPIO{{n}}, espforge_runtime::Level::{})",
            level.word()
        ),
        PinDirection::Input => format!(
            "espforge_runtime::input_pin(GPIO{{n}}, espforge_runtime::Pull::{})",
            pull.word()
        ),
        PinDirection::Bidirectional => format!(
            "espforge_runtime::Bidirectional::new(GPIO{{n}}, espforge_runtime::Pull::{})",
            pull.word()
        ),
        PinDirection::OpenDrain => format!(
            "espforge_runtime::OpenDrainPin::new(GPIO{{n}}, espforge_runtime::Level::{}, espforge_runtime::Pull::{})",
            level.word(),
            pull.word()
        ),
    }
}

