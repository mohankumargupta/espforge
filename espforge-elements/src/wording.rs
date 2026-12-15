//! One wording for a schema-level attribute problem.
//!
//! Every element reads its attributes through the schema definition the
//! dispatcher hands it, so every element can report a missing, invalid, unknown
//! or duplicate attribute the same way. The element supplies only the facts: the
//! tag as written, the definition (which lists the accepted values and keys) and
//! the code a bad value carries.
//!
//! Before this module each element family kept its own four-arm `match` over
//! [`Issue`], and the sentences drifted apart: `<uart>` said "needs a numeric
//! tx", `<led>` said "Missing required attribute 'pin'". There is now one
//! sentence shape, so a project's diagnostics read the same whatever tag
//! produced them.

use std::ops::Range;

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::{DiagCode, codes};
use espforge_schema::{AttrKind, Element};

use crate::attrs::Issue;
use crate::element::{LowerCx, Reported};

/// Report one schema-level attribute problem on `node`.
///
/// `invalid` answers the code a bad value carries, by attribute name. Most
/// elements give one code for every attribute; the catalogue gives the code its
/// `param` block names (`mode`), so a class keeps its own numbers.
pub(crate) fn attribute_problem(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    element: &Element,
    invalid: impl Fn(&str) -> DiagCode,
    issue: Issue<'_>,
) -> Reported {
    let id = node.id.as_ref();
    let (code, title, message, span): (DiagCode, String, String, Range<usize>) = match issue {
        Issue::Missing { attr } => (
            invalid(attr),
            format!("invalid {tag}"),
            format!("<{tag} id=\"{id}\"> is missing `{attr}`"),
            node_span(node),
        ),
        Issue::Invalid { attr, value } => (
            invalid(attr),
            format!("invalid {tag}"),
            format!(
                "<{tag} id=\"{id}\"> {attr}=\"{value}\" must be {}",
                accepted(element, attr)
            ),
            node_span(node),
        ),
        // A generated reader carries no key list; the definition is the list.
        Issue::Unknown { attr, known } => {
            let declared: Vec<&str> = element.attrs.iter().map(|a| a.name.as_str()).collect();
            let known: &[&str] = if known.is_empty() { &declared } else { known };
            (
                codes::ATTR_UNKNOWN,
                "unknown attribute".to_string(),
                format!(
                    "<{tag} id=\"{id}\"> {}",
                    crate::attrs::unknown_attr(attr, known)
                ),
                crate::attrs::key_span_of(node, attr),
            )
        }
        Issue::Duplicate { attr } => (
            codes::ATTR_UNKNOWN,
            "duplicate attribute".to_string(),
            format!("<{tag} id=\"{id}\"> attribute `{attr}` is written twice"),
            crate::attrs::key_span_of(node, attr),
        ),
    };
    cx.report(code, span, title, message)
}

/// The values `attr` accepts, in the definition's own words:
/// `true or false`, `128x64 or 128x32`, `one of 0, 90, 180, 270`.
fn accepted(element: &Element, attr: &str) -> String {
    let Some(declared) = element.attrs.iter().find(|declared| declared.name == attr) else {
        return "a valid value".to_string();
    };
    if let Some((low, high)) = declared.range {
        return format!("a number from {low} to {high}");
    }
    match &declared.kind {
        AttrKind::Bool => "true or false".to_string(),
        AttrKind::Choice(choices) if choices.len() == 2 => {
            format!("{} or {}", choices[0], choices[1])
        }
        AttrKind::Choice(choices) => format!("one of {}", choices.join(", ")),
        AttrKind::Pin | AttrKind::PinOrRef => "a GPIO number".to_string(),
        AttrKind::Freq => "a frequency like \"100kHz\"".to_string(),
        AttrKind::Hex => "a hex number".to_string(),
        AttrKind::U32 => "a whole number".to_string(),
        AttrKind::Ident => "an identifier".to_string(),
        AttrKind::Str => "text".to_string(),
        AttrKind::Ref { to } => format!("a ${} reference", to.join(" or ")),
        AttrKind::List(_) => "one or more values".to_string(),
    }
}
