//! Shared KDL readers and scalar parsers, with no domain logic.

use std::ops::Range;

use kdl::{KdlEntry, KdlNode};

use crate::error::{err, SchemaError};

pub(crate) fn node_range(n: &KdlNode) -> Range<usize> {
    let s = n.span();
    s.offset()..s.offset() + s.len()
}

pub(crate) fn entry_range(e: &KdlEntry) -> Range<usize> {
    let s = e.span();
    s.offset()..s.offset() + s.len()
}

/// Positional (unnamed) string arguments of a node, with their spans.
pub(crate) fn positional_strings(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    for e in node.entries().iter().filter(|e| e.name().is_none()) {
        match e.value().as_string() {
            Some(s) => out.push((s.to_string(), entry_range(e))),
            None => errors.push(err(
                entry_range(e),
                format!("`{}` takes strings", node.name().value()),
                "write this argument as a quoted string",
            )),
        }
    }
    out
}

/// Values of a named property like `section=` or `kind=`, with spans.
pub(crate) fn props(
    node: &KdlNode,
    key: &str,
    errors: &mut Vec<SchemaError>,
) -> Vec<(String, Range<usize>)> {
    node.entries()
        .iter()
        .filter(|e| e.name().is_some_and(|n| n.value() == key))
        .map(|e| match e.value().as_string() {
            Some(s) => (s.to_string(), entry_range(e)),
            None => {
                errors.push(err(
                    entry_range(e),
                    format!("`{key}` must be a string"),
                    "quote it",
                ));
                (String::new(), entry_range(e))
            }
        })
        .collect()
}

/// The first value of a named property.
pub(crate) fn prop(
    node: &KdlNode,
    key: &str,
    errors: &mut Vec<SchemaError>,
) -> Option<(String, Range<usize>)> {
    props(node, key, errors).into_iter().next()
}

pub(crate) fn children(node: &KdlNode) -> &[KdlNode] {
    node.children().map(|c| c.nodes()).unwrap_or(&[])
}

/// `[a-z][a-z0-9_]*`: an interface name an element can provide.
pub(crate) fn is_interface_name(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `text` is `ident(::ident)*`: the shape of the runtime path a recipe
/// splices into generated Rust.
pub(crate) fn is_rust_path(text: &str) -> bool {
    !text.is_empty()
        && text.split("::").all(|segment| {
            !segment.is_empty()
                && !segment.starts_with(|c: char| c.is_ascii_digit())
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A `0x..` or decimal byte.
pub fn hex_byte(text: &str) -> Option<u8> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u8::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The first positional string of the child node `name`, with its span.
///
/// A missing child is `None`; a child with no string is a schema error.
pub(crate) fn child_string(
    node: &KdlNode,
    name: &str,
    errors: &mut Vec<SchemaError>,
) -> Option<(String, Range<usize>)> {
    let child = children(node)
        .iter()
        .find(|child| child.name().value() == name)?;
    match positional_strings(child, errors).into_iter().next() {
        Some(value) => Some(value),
        None => {
            errors.push(err(
                node_range(child),
                format!("`{name}` takes a string"),
                "quote it",
            ));
            None
        }
    }
}

/// Parse `requires_runtime "<semver>"` and check it against this crate's
/// version at load.
///
/// The schema crate's version is the workspace version, so a manifest written
/// for another espforge fails before any project lowers against it.
pub(crate) fn parse_requires_runtime(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<String> {
    let value = positional_strings(node, errors).into_iter().next();
    let Some((requirement, span)) = value else {
        errors.push(err(
            node_range(node),
            "`requires_runtime` takes a version requirement",
            "quote it, e.g. `requires_runtime \">=0.9.5\"`",
        ));
        return None;
    };
    let current = env!("CARGO_PKG_VERSION");
    match semver::VersionReq::parse(&requirement) {
        Ok(parsed) => {
            let satisfied = semver::Version::parse(current)
                .map(|version| parsed.matches(&version))
                .unwrap_or(false);
            if satisfied {
                Some(requirement)
            } else {
                errors.push(err(
                    span,
                    format!(
                        "this espforge is {current}, which does not satisfy `requires_runtime \"{requirement}\"`"
                    ),
                    "use an espforge version that satisfies the requirement, or widen it",
                ));
                None
            }
        }
        Err(error) => {
            errors.push(err(
                span,
                format!("`{requirement}` is not a SemVer requirement: {error}"),
                "write a Cargo version range such as `>=0.9.5, <0.10`",
            ));
            None
        }
    }
}

/// A numeric property like `min=4096`, with its span.
pub(crate) fn prop_u32(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<u32> {
    let entry = node
        .entries()
        .iter()
        .find(|entry| entry.name().is_some_and(|name| name.value() == key))?;
    match entry.value().as_integer() {
        Some(value) if (0..=u32::MAX as i128).contains(&value) => Some(value as u32),
        Some(value) => {
            errors.push(err(
                entry_range(entry),
                format!("`{key}` must be an unsigned 32-bit number"),
                format!("`{value}` is out of range"),
            ));
            None
        }
        None => match entry
            .value()
            .as_string()
            .and_then(|text| text.parse::<u32>().ok())
        {
            Some(value) => Some(value),
            None => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{key}` must be an unsigned 32-bit number"),
                    "write it as an integer, as in `min=4096`",
                ));
                None
            }
        },
    }
}

/// The first positional argument of `node` as an unsigned 32-bit number.
pub(crate) fn positional_u32(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<u32> {
    let Some(entry) = node.entries().iter().find(|entry| entry.name().is_none()) else {
        errors.push(err(
            node_range(node),
            format!("`{}` takes a number", node.name().value()),
            "write it as an unsigned integer, as in `heap_bytes 98304`",
        ));
        return None;
    };
    match entry.value().as_integer() {
        Some(value) if (0..=u32::MAX as i128).contains(&value) => Some(value as u32),
        Some(value) => {
            errors.push(err(
                entry_range(entry),
                format!(
                    "`{}` must be an unsigned 32-bit number",
                    node.name().value()
                ),
                format!("`{value}` is out of range"),
            ));
            None
        }
        None => match entry
            .value()
            .as_string()
            .and_then(|text| text.parse::<u32>().ok())
        {
            Some(value) => Some(value),
            None => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{}` takes a number", node.name().value()),
                    "write it as an unsigned integer, as in `heap_bytes 98304`",
                ));
                None
            }
        },
    }
}

/// A bare or `#true`/`#false` child flag, defaulting to `default` when absent.
pub(crate) fn child_flag(
    node: &KdlNode,
    name: &str,
    default: bool,
    errors: &mut Vec<SchemaError>,
) -> bool {
    let Some(child) = children(node)
        .iter()
        .find(|child| child.name().value() == name)
    else {
        return default;
    };
    let Some(entry) = child.entries().iter().find(|entry| entry.name().is_none()) else {
        return true;
    };
    match entry.value().as_bool() {
        Some(value) => value,
        None => match entry.value().as_string() {
            Some("true") => true,
            Some("false") => false,
            _ => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{name}` takes #true or #false"),
                    "KDL v2 booleans are #true / #false",
                ));
                default
            }
        },
    }
}

/// Parse a `range="0..=3"` property into its inclusive bounds.
pub(crate) fn parse_range<T: std::str::FromStr>(text: &str) -> Option<(T, T)> {
    let (low, high) = text.split_once("..=")?;
    Some((low.trim().parse().ok()?, high.trim().parse().ok()?))
}
