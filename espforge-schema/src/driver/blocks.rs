//! Parsing `pin` and `compose` blocks.

use super::*;
use crate::*;

/// One positional integer child (`clk_divider 2`, `carrier_hz 38000`).
pub(super) fn child_integer(node: &KdlNode) -> Option<i128> {
    node.entries()
        .iter()
        .find(|entry| entry.name().is_none())
        .and_then(|entry| entry.value().as_integer())
}

pub(super) fn parse_pin(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<PinDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(span, "`pin` has no name", "write `pin \"dc\" ..`"));
        return None;
    }
    let (name, _) = names.remove(0);
    let direction = match prop(node, "direction", errors) {
        Some((direction, at)) => match direction.as_str() {
            "output" => PinDirection::Output,
            "input" => PinDirection::Input,
            "bidirectional" => PinDirection::Bidirectional,
            "open_drain" | "open-drain" => PinDirection::OpenDrain,
            other => {
                errors.push(err(
                    at,
                    format!("`{other}` is not a pin direction"),
                    "write `direction=\"output\"`, `\"input\"`, `\"bidirectional\"` or \
                     `\"open_drain\"`",
                ));
                PinDirection::Output
            }
        },
        None => PinDirection::Output,
    };
    let level = match prop(node, "default_level", errors) {
        Some((level, at)) => {
            if !matches!(direction, PinDirection::Output | PinDirection::OpenDrain) {
                errors.push(err(
                    at.clone(),
                    "`default_level` is for a driven pin",
                    "an input starts at its pull resistor and a bidirectional line \
                     starts released; drop `default_level`",
                ));
            }
            match level.as_str() {
                "low" => Level::Low,
                "high" => Level::High,
                other => {
                    errors.push(err(
                        at,
                        format!("`{other}` is not a pin level"),
                        "write `default_level=\"low\"` or `\"high\"`",
                    ));
                    Level::Low
                }
            }
        }
        None => Level::Low,
    };
    let mut pull = Pull::None;
    if let Some((spelling, at)) = prop(node, "pull", errors) {
        pull = match spelling.as_str() {
            "up" => Pull::Up,
            "down" => Pull::Down,
            "none" => Pull::None,
            other => {
                errors.push(err(
                    at.clone(),
                    format!("`{other}` is not a pin pull"),
                    "write `pull=\"up\"`, `\"down\"` or `\"none\"`",
                ));
                Pull::None
            }
        };
        if matches!(direction, PinDirection::Output) {
            errors.push(err(
                at,
                format!("`pull` is for an input or bidirectional line, but `{name}` is an output"),
                "write `direction=\"input\"` or `\"bidirectional\"`, or drop `pull`",
            ));
        }
    }
    let optional = node
        .entries()
        .iter()
        .filter(|entry| entry.name().is_some_and(|name| name.value() == "optional"))
        .any(|entry| entry.value().as_bool() != Some(false));

    for child in children(node) {
        errors.push(err(
            node_range(child),
            format!("unknown node `{}` in `pin` `{name}`", child.name().value()),
            "a pin is a name plus `direction=`, `default_level=`, `pull=` and `optional=`",
        ));
    }

    let ref_only = match prop(node, "via", errors) {
        Some((spelling, at)) => match spelling.as_str() {
            "ref" => true,
            "pin_or_ref" => false,
            other => {
                errors.push(err(
                    at,
                    format!("`{other}` is not a pin form"),
                    "write `via=\"ref\"` for a `$<gpio>` reference, or drop it",
                ));
                false
            }
        },
        None => false,
    };

    Some(PinDecl {
        name,
        direction,
        level,
        pull,
        optional,
        ref_only,
        span,
    })
}

/// Whether a `compose` block reads `name` from the composite.
pub(super) fn part_uses_pin(parts: &[RecipePart], name: &str) -> bool {
    parts.iter().any(|part| {
        part.attrs
            .iter()
            .any(|attr| matches!(&attr.source, PartSource::From(from) if from == name))
    })
}

/// Parse one `compose "<tag>" { attr "<name>" from=".." }` block.
///
/// The block names a companion driver and fills its attributes: `from=` reads
/// one of the composite's own attributes (a pin), `value=` is a literal. What
/// the part is and whether the mapping is complete is checked once every
/// source is parsed, so a manifest may compose a driver declared later.
pub(super) fn parse_compose(node: &KdlNode, parts: &mut Vec<RecipePart>, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`compose` has no tag",
            "write `compose \"<driver tag>\" { .. }`",
        ));
        return;
    }
    let (tag, tag_span) = names.remove(0);
    if parts.iter().any(|part| part.tag == tag) {
        errors.push(err(
            tag_span,
            format!("`compose \"{tag}\"` given twice"),
            "each companion driver is composed once",
        ));
        return;
    }

    let mut attrs: Vec<PartAttr> = Vec::new();
    for child in children(node) {
        if child.name().value() != "attr" {
            errors.push(err(
                node_range(child),
                format!(
                    "unknown node `{}` in `compose` `{tag}`",
                    child.name().value()
                ),
                "expected `attr \"<name>\" from=\"..\"` or `attr \"<name>\" value=\"..\"`",
            ));
            continue;
        }
        let attr_span = node_range(child);
        let mut attr_names = positional_strings(child, errors);
        if attr_names.is_empty() {
            errors.push(err(
                attr_span,
                "`attr` has no name",
                "write `attr \"cs\" from=\"touch_cs\"`",
            ));
            continue;
        }
        let (name, _) = attr_names.remove(0);
        if attrs.iter().any(|known| known.name == name) {
            errors.push(err(
                attr_span,
                format!("`{tag}.{name}` mapped twice"),
                "each part attribute is filled once",
            ));
            continue;
        }
        let from = prop(child, "from", errors);
        let value = prop(child, "value", errors);
        let source = match (from, value) {
            (Some((from, _)), None) => PartSource::From(from),
            (None, Some((value, _))) => PartSource::Value(value),
            (Some(_), Some(_)) => {
                errors.push(err(
                    attr_span,
                    format!("`{tag}.{name}` names both `from` and `value`"),
                    "read it from the composite (`from=`) or fix it (`value=`), not both",
                ));
                continue;
            }
            (None, None) => {
                errors.push(err(
                    attr_span,
                    format!("`{tag}.{name}` names no source"),
                    "write `from=\"<composite attr>\"` or `value=\"<literal>\"`",
                ));
                continue;
            }
        };
        attrs.push(PartAttr {
            name,
            source,
            span: attr_span,
        });
    }

    parts.push(RecipePart { tag, attrs, span });
}

