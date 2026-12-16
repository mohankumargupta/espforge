//! The one attribute coercion path.
//!
//! Every tag is read the same way here: a bundled element and an element a
//! project manifest declared both carry an [`espforge_schema::Element`], and
//! [`coerce`] turns that element plus the spec's node into a
//! [`ValidatedAttrs`] map of typed values — explicit and defaulted. Lowering
//! reads the map instead of re-parsing the same string at each step, so a
//! `"18"` becomes a byte once, not once per lowering branch.
//!
//! Validation and coercion are one pass because they answer one question:
//! `Missing` is a required attribute that is absent (or, for an identifier,
//! empty); `Invalid` is a value that is not of the declared kind, outside the
//! declared `range`, or not one of the declared `choices`; `Unknown` is a key
//! the manifest does not declare — a typo, not a default; `Duplicate` is a
//! scalar key written twice.
//!
//! This is the only validator: every lowering reads the map it returns, and a
//! tag has no other reader to disagree with.

use espf::context::ParsedNode;
use espforge_schema::{AttrDef, AttrKind, Element};
use std::collections::BTreeMap;

/// A byte range in the source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// First byte of the value, as an offset into the `.espf` file.
    pub start: usize,
    /// One past the last byte of the value.
    pub end: usize,
}

impl Span {
    /// A zero-width span at the element's tag: where a defaulted attribute
    /// "comes from".
    pub fn at_node(node: &ParsedNode<'_>) -> Self {
        Self {
            start: node.offset,
            end: node.offset,
        }
    }
}

/// A coerced attribute value together with the span it was written at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Span,
}

/// A `$name` reference to another element, as in `gpio="$gpio18"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ref<'a> {
    /// The value as written, including the `$` when the author used one.
    pub raw: &'a str,
    /// The referenced id, without the `$`.
    pub name: &'a str,
    pub span: Span,
}

impl<'a> Ref<'a> {
    pub(crate) fn at(raw: &'a str, span: Span) -> Self {
        Self {
            raw,
            name: raw.trim_start_matches('$'),
            span,
        }
    }
}

/// A `kind="pin_or_ref"` value: a GPIO number, or anything else as a `<gpio>`
/// reference (`cs="9"`, `cs="gpio5"`, `cs="$gpio5"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinOrRef<'a> {
    /// `cs="9"`: the GPIO number itself.
    Pin(Spanned<u8>),
    /// `cs="gpio5"` or `cs="$gpio5"`: a `<gpio>` id.
    Ref(Ref<'a>),
}

/// A value coerced to the kind the schema declares for it.
///
/// This is what [`coerce`] stores, so lowering reads a typed value once
/// instead of re-parsing the same string at each step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoercedValue<'a> {
    /// `str`, `ident`, `freq`, `ref`, `pin_or_ref` and `choice`: as written.
    Text(&'a str),
    /// `u32`, with its declared `range` already enforced.
    Number(u32),
    /// `pin` and `hex`: a byte.
    Byte(u8),
    /// `bool`.
    Flag(bool),
}

/// Why an attribute could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue<'a> {
    /// Not written, or written empty, where the schema says required.
    Missing { attr: &'a str },
    /// Written, but not a value of the declared kind.
    Invalid {
        attr: &'a str,
        /// The value as written, so the message can quote it.
        value: &'a str,
    },
    /// Not an attribute the element declares at all: a typo like
    /// `backight="$gpio6"` instead of silently taking a schema default.
    Unknown { attr: &'a str },
    /// Written twice on one element. A scalar attribute has one value, so the
    /// second spelling is ambiguous rather than an override.
    Duplicate { attr: &'a str },
}

/// The one wording every element's `Issue::Unknown` arm uses:
/// ``unknown attribute `backight`; expected one of: id, bus, address``.
pub fn unknown_attr(attr: &str, known: &[&str]) -> String {
    if known.is_empty() {
        format!("unknown attribute `{attr}`")
    } else {
        format!(
            "unknown attribute `{attr}`; expected one of: {}",
            known.join(", ")
        )
    }
}

/// The key span of the attribute named `attr`, or the node's tag when it is
/// (impossibly) absent.
///
/// An unknown attribute is underlined at its name, not its value: the name is
/// the typo.
pub fn key_span_of(node: &ParsedNode<'_>, attr: &str) -> std::ops::Range<usize> {
    node.attributes
        .iter()
        .find(|candidate| candidate.key == attr)
        .map(|candidate| candidate.key_offset..candidate.key_offset + candidate.key.len())
        .unwrap_or_else(|| espf::diag::node_span(node))
}

/// The coerced values of one element's attributes on one node.
///
/// Only attributes the schema declares and that the node writes (or that have
/// a declared default) appear. A lookup that returns `None` means "not
/// written and not defaulted", which is why a required value is a `Missing`
/// error in [`coerce`] rather than an absent entry here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedAttrs<'a> {
    values: BTreeMap<&'a str, Spanned<CoercedValue<'a>>>,
}

impl<'a> ValidatedAttrs<'a> {
    /// The text written for `name`, for the string-shaped kinds.
    pub fn text(&self, name: &str) -> Option<&'a str> {
        match self.values.get(name)?.value {
            CoercedValue::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The value written for `name` as the spec spelled it, whether the kind
    /// is text, a number, a byte or a flag; `""` when it is absent.
    pub fn spelling(&self, name: &str) -> String {
        match self.values.get(name).map(|entry| entry.value) {
            Some(CoercedValue::Text(text)) => text.to_string(),
            Some(CoercedValue::Number(number)) => number.to_string(),
            Some(CoercedValue::Byte(byte)) => byte.to_string(),
            Some(CoercedValue::Flag(flag)) => flag.to_string(),
            None => String::new(),
        }
    }

    /// Whether the spec wrote `name` or the schema defaulted it.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// The number written for `name` (`u32`).
    pub fn number(&self, name: &str) -> Option<u32> {
        match self.values.get(name)?.value {
            CoercedValue::Number(number) => Some(number),
            _ => None,
        }
    }

    /// The byte written for `name` (`pin`, `hex`).
    pub fn byte(&self, name: &str) -> Option<u8> {
        match self.values.get(name)?.value {
            CoercedValue::Byte(byte) => Some(byte),
            _ => None,
        }
    }

    /// The byte written for `name`, with the span it was written at (or the
    /// node's, when it came from a default).
    pub fn byte_at(&self, name: &str) -> Option<Spanned<u8>> {
        let entry = self.values.get(name)?;
        match entry.value {
            CoercedValue::Byte(byte) => Some(Spanned {
                value: byte,
                span: entry.span,
            }),
            _ => None,
        }
    }

    /// The flag written for `name` (`bool`).
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.values.get(name)?.value {
            CoercedValue::Flag(flag) => Some(flag),
            _ => None,
        }
    }

    /// The owned, located value of `name`, as the board keeps it.
    ///
    /// `None` when the spec wrote the attribute neither explicitly nor through
    /// a declared default.
    pub fn owned(&self, name: &str) -> Option<crate::graph::AttrValue> {
        let entry = self.values.get(name)?;
        let value = match entry.value {
            CoercedValue::Text(text) => crate::graph::AttrKind::Text(text.to_string()),
            CoercedValue::Number(number) => crate::graph::AttrKind::Number(number),
            CoercedValue::Byte(byte) => crate::graph::AttrKind::Number(u32::from(byte)),
            CoercedValue::Flag(flag) => crate::graph::AttrKind::Flag(flag),
        };
        Some(crate::graph::AttrValue {
            value,
            span: entry.span.start..entry.span.end,
        })
    }

    /// Where the value of `name` was written, or where it was defaulted.
    pub fn span(&self, name: &str) -> Option<Span> {
        Some(self.values.get(name)?.span)
    }

    /// The `$`-reference written for `name`, for `ref` and `pin_or_ref`.
    pub fn reference(&self, name: &str) -> Option<Ref<'a>> {
        let text = self.text(name)?;
        Some(Ref::at(text, self.span(name)?))
    }

    /// The GPIO number or `$`-reference written for `name` (`pin_or_ref`).
    pub fn pin_or_ref(&self, name: &str) -> Option<PinOrRef<'a>> {
        let text = self.text(name)?;
        let span = self.span(name)?;
        Some(match text.parse::<u8>() {
            Ok(pin) => PinOrRef::Pin(Spanned { value: pin, span }),
            Err(_) => PinOrRef::Ref(Ref::at(text, span)),
        })
    }
}

/// Coerce `node` against the attributes `element` declares.
///
/// The map carries every declared value the spec wrote and every default the
/// schema declares; nothing else. A key the element does not declare is
/// refused, so a typo (`activelow="true"`) cannot silently take a default.
pub fn coerce<'a>(
    element: &'a Element,
    node: &'a ParsedNode<'a>,
) -> Result<ValidatedAttrs<'a>, Issue<'a>> {
    if let Some(unknown) = node.attributes.iter().find(|attr| {
        !element
            .attrs
            .iter()
            .any(|declared| declared.name == attr.key)
    }) {
        return Err(Issue::Unknown { attr: unknown.key });
    }

    // A scalar key written twice is ambiguous: the spec said two things and
    // lowering would silently read the first. `options.rs` refuses the same
    // shape on `# espforge`.
    for (index, attr) in node.attributes.iter().enumerate() {
        let scalar = element
            .attrs
            .iter()
            .find(|declared| declared.name == attr.key)
            .is_none_or(|declared| !matches!(declared.kind, AttrKind::List(_)));
        if scalar
            && node.attributes[index + 1..]
                .iter()
                .any(|other| other.key == attr.key)
        {
            return Err(Issue::Duplicate { attr: attr.key });
        }
    }

    let mut values = BTreeMap::new();
    for attr in &element.attrs {
        // The name borrows from the schema this run lowers against, which is
        // why `Issue` carries the schema's lifetime.
        let name = attr.name.as_str();
        let Some(written) = node.get_attr_spanned(&attr.name) else {
            if attr.required {
                return Err(Issue::Missing { attr: name });
            }
            // A defaulted value is anchored at the element's tag.
            if let Some(default) = attr.default.as_deref() {
                values.insert(
                    name,
                    Spanned {
                        value: coerce_value(name, attr, default)?,
                        span: Span::at_node(node),
                    },
                );
            }
            continue;
        };
        if attr.required && matches!(attr.kind, AttrKind::Ident) && written.val.is_empty() {
            return Err(Issue::Missing { attr: name });
        }
        values.insert(
            name,
            Spanned {
                value: coerce_value(name, attr, written.val.as_ref())?,
                span: Span {
                    start: written.val_span.start,
                    end: written.val_span.end,
                },
            },
        );
    }
    Ok(ValidatedAttrs { values })
}

/// One value against one declared attribute.
fn coerce_value<'a>(
    name: &'a str,
    attr: &AttrDef,
    value: &'a str,
) -> Result<CoercedValue<'a>, Issue<'a>> {
    let invalid = || Issue::Invalid { attr: name, value };
    Ok(match &attr.kind {
        // Free text and a frequency are accepted as written; the frequency is
        // parsed where it configures a clock, which knows the chip.
        AttrKind::Str | AttrKind::Freq => CoercedValue::Text(value),
        AttrKind::Ident => {
            if value.is_empty() {
                return Err(invalid());
            }
            CoercedValue::Text(value)
        }
        // A reference, and the either-shape `pin_or_ref`, must name something:
        // `cs=""` is neither a number nor a `<gpio>`.
        AttrKind::Ref { .. } | AttrKind::PinOrRef => {
            if value.is_empty() {
                return Err(invalid());
            }
            CoercedValue::Text(value)
        }
        AttrKind::Pin => CoercedValue::Byte(value.parse::<u8>().map_err(|_| invalid())?),
        AttrKind::Hex => CoercedValue::Byte(espforge_schema::hex_byte(value).ok_or_else(invalid)?),
        AttrKind::U32 => {
            let number: u32 = value.parse().map_err(|_| invalid())?;
            if let Some((low, high)) = attr.range
                && !(low..=high).contains(&number)
            {
                return Err(invalid());
            }
            CoercedValue::Number(number)
        }
        AttrKind::Bool => match value {
            "true" => CoercedValue::Flag(true),
            "false" => CoercedValue::Flag(false),
            _ => return Err(invalid()),
        },
        AttrKind::Choice(choices) => {
            if !choices.iter().any(|choice| choice == value) {
                return Err(invalid());
            }
            CoercedValue::Text(value)
        }
        // A `list` attribute is repeated with `+=`; nothing in the bundled
        // schema lowers one yet.
        AttrKind::List(_) => return Err(invalid()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(tag: &str) -> &'static Element {
        static SCHEMA: std::sync::OnceLock<espforge_schema::Schema> = std::sync::OnceLock::new();
        SCHEMA
            .get_or_init(|| espforge_schema::load_all(&[espforge_schema::SCHEMA_KDL]).unwrap())
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is a core element"))
    }

    fn node<'a>(src: &'a str) -> ParsedNode<'a> {
        espf::parser::parse_espf(src).sections["peripherals"][0].clone()
    }

    #[test]
    fn a_valid_element_passes() {
        let n = node("# peripherals\n  <gpio id=\"g\" pin=\"18\" />\n");
        let values = coerce(element("gpio"), &n).expect("valid");
        assert_eq!(values.text("id"), Some("g"));
        assert_eq!(values.byte("pin"), Some(18));
    }

    #[test]
    fn a_missing_required_attribute_is_missing() {
        let n = node("# peripherals\n  <gpio id=\"g\" />\n");
        assert_eq!(
            coerce(element("gpio"), &n),
            Err(Issue::Missing { attr: "pin" })
        );
    }

    #[test]
    fn a_declared_default_is_filled_and_anchored_at_the_node() {
        let n = node("# peripherals\n  <i2c id=\"i\" sda=\"6\" scl=\"7\" />\n");
        let values = coerce(element("i2c"), &n).expect("valid");
        assert_eq!(values.text("frequency"), Some("100kHz"));
        assert_eq!(
            values.span("frequency").map(|span| span.start),
            Some(n.offset)
        );
    }

    #[test]
    fn an_invalid_choice_reports_the_value() {
        let n = node("# peripherals\n  <gpio id=\"g\" pin=\"18\" direction=\"sideways\" />\n");
        assert_eq!(
            coerce(element("gpio"), &n),
            Err(Issue::Invalid {
                attr: "direction",
                value: "sideways"
            })
        );
    }

    #[test]
    fn an_unknown_attribute_is_refused() {
        let n = node("# peripherals\n  <gpio id=\"g\" pin=\"18\" directon=\"output\" />\n");
        assert_eq!(
            coerce(element("gpio"), &n),
            Err(Issue::Unknown { attr: "directon" })
        );
    }

    #[test]
    fn a_scalar_written_twice_is_refused() {
        let n = node("# peripherals\n  <gpio id=\"g\" pin=\"18\" pin=\"19\" />\n");
        assert_eq!(
            coerce(element("gpio"), &n),
            Err(Issue::Duplicate { attr: "pin" })
        );
    }

    #[test]
    fn a_reference_keeps_the_dollar_and_its_span() {
        let n = espf::parser::parse_espf("# devices\n  <led id=\"l\" gpio=\"$gpio18\" />\n")
            .sections["devices"][0]
            .clone();
        let values = coerce(element("led"), &n).unwrap();
        let reference = values.reference("gpio").expect("a gpio reference");
        assert_eq!(reference.raw, "$gpio18");
        assert_eq!(reference.name, "gpio18");
        assert_eq!(reference.span.end - reference.span.start, "$gpio18".len());
    }

    #[test]
    fn a_pin_outside_the_byte_range_is_invalid() {
        let n = node("# peripherals\n  <gpio id=\"g\" pin=\"999\" />\n");
        assert_eq!(
            coerce(element("gpio"), &n),
            Err(Issue::Invalid {
                attr: "pin",
                value: "999"
            })
        );
    }

    #[test]
    fn an_empty_reference_is_invalid() {
        let n = node("# peripherals\n  <i2c id=\"i\" sda=\"\" scl=\"7\" />\n");
        assert_eq!(
            coerce(element("i2c"), &n),
            Err(Issue::Invalid {
                attr: "sda",
                value: ""
            })
        );
    }
}
