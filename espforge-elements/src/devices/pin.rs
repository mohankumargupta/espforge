//! The pin-device tier: one interpreter for every pin recipe.
//!
//! A `<led>` and a `<button>` differ on exactly four facts: the attribute that
//! names the `<gpio>`, the direction that gpio must declare, the Rust type
//! constructed, and (optionally) the code for "cannot be built". Everything
//! else is shared: the `$` reference, the unknown-gpio and wrong-direction
//! refusals, the identifier rule, the pin claim, and the emitted field.
//!
//! A schema element that carries a `recipe` child gives those four facts, so
//! this crate needs no Rust file for it: [`PinRecipeElement`] reads the recipe
//! and follows the same eight steps a hand-written element did. It knows no
//! tag.
//!
//! The runtime type itself is not generated. `Led` and `Button` have materially
//! different bodies, so the recipe binds an existing type by path; an element
//! that needs new behaviour adds a `pub struct` to `espforge-runtime`, which is
//! a runtime site, not an element site.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::{DiagCode, codes};
use espforge_schema::{Direction as RecipeDirection, Recipe, RustPath};

use crate::attrs::Issue;
use crate::element::{Element, LowerCx, Lowered, Reported, Section, is_rust_ident};
use crate::model::{
    ClaimedPin, Device, Direction, Ident, Owner, OwnerKind, Pin, PinDevice, PinDeviceKind, PinUse,
};
use crate::schema::schema;

/// The interpreter for one schema element that declares a `recipe`.
///
/// It stores the tag, not the element: the element belongs to the session that
/// composed the schema and is looked up through the lowering context, so two
/// sessions can own two different definitions of the same tag.
pub struct PinRecipeElement {
    tag: String,
}

impl PinRecipeElement {
    /// An interpreter over the element `tag`, which must declare a recipe.
    pub fn new(tag: impl Into<String>) -> Self {
        Self { tag: tag.into() }
    }
}

impl Element for PinRecipeElement {
    fn tag(&self) -> &str {
        &self.tag
    }

    fn lower<'s>(&self, node: &ParsedNode<'_>, cx: &mut LowerCx<'s>) -> Result<(), Reported> {
        let tag = self.tag.as_str();
        let Some(element) = cx.schema().element(tag) else {
            return Err(cx.internal(
                node_span(node),
                format!("`<{tag}>` is not in the session schema"),
            ));
        };
        let Some(recipe) = element.recipe.as_ref() else {
            return Err(cx.internal(node_span(node), format!("`<{tag}>` is not a pin recipe")));
        };
        let code = recipe.invalid;
        let pin_attr = recipe.pin.as_str();

        // 0. one coercion pass: a key the schema does not declare is a typo,
        // not a default, and every value is read once with its kind.
        let values = crate::dynamic_attrs::coerce(element, node)
            .map_err(|issue| invalid(cx, node, tag, pin_attr, code, element, issue))?;

        // 1. the id, with the span of its own attribute.
        let id = cx.checked_ident(node, Section::Devices)?;

        // 2. the pin: a `pin="18"` number, or the legacy `$<gpio>` reference.
        // A number stands alone; a reference is also checked against the
        // `<gpio>`'s declared direction.
        let wanted = match recipe.direction {
            RecipeDirection::Input => Direction::Input,
            RecipeDirection::Output => Direction::Output,
        };
        let pin_number = if let Some(pin) = values.byte("pin") {
            pin
        } else {
            // 3. the referenced `<gpio>`.
            let Some(reference) = values.reference(pin_attr) else {
                return Err(invalid(
                    cx,
                    node,
                    tag,
                    pin_attr,
                    code,
                    element,
                    Issue::Missing { attr: pin_attr },
                ));
            };
            let Some(gpio) = cx.gpio(reference.name).cloned() else {
                return Err(cx.report(
                    codes::COMPONENT_UNKNOWN_GPIO,
                    node_span(node),
                    "unknown gpio",
                    format!(
                        "<{tag} id=\"{}\"> refers to `{}`, which is not a <gpio> in `# peripherals`",
                        id.raw, reference.name
                    ),
                ));
            };

            // 4. a declared direction that is not the recipe's.
            if let Some(direction) = gpio.direction.filter(|direction| *direction != wanted) {
                return Err(cx.report(
                    codes::COMPONENT_WRONG_DIRECTION,
                    node_span(node),
                    "wrong gpio direction",
                    format!(
                        "<{tag} id=\"{}\"> needs an {} pin, but `{}` has direction=\"{}\"",
                        id.raw,
                        word(wanted),
                        gpio.id.raw,
                        word(direction),
                    ),
                ));
            }
            gpio.pin
        };

        // 5. the id must become a Rust identifier.
        if !is_rust_ident(&id.rust_name()) {
            return Err(cx.report(
                code,
                node_span(node),
                format!("invalid {tag}"),
                format!(
                    "<{tag} id=\"{}\">: the id must become a Rust identifier \
                     (letters, digits, `_`; not starting with a digit)",
                    id.raw
                ),
            ));
        }

        // 6. claim the pin.
        let pin_use = match recipe.direction {
            RecipeDirection::Input => PinUse::Input,
            RecipeDirection::Output => PinUse::Output,
        };
        let pin = cx
            .claim_pin(
                Pin(pin_number),
                Owner::new(OwnerKind::Pin(tag.to_string()), id.clone()),
                node_span(node),
                pin_use,
            )
            .map_err(|refusal| refusal.report(cx))?;

        // 7. the direction-specific boolean, read by name with its schema
        // default. A new pin recipe extends `PinDeviceKind`; do not go back to
        // an untyped vector of booleans.
        let kind = match recipe.direction {
            RecipeDirection::Output => PinDeviceKind::Output {
                active_low: values.flag("active_low").unwrap_or(false),
            },
            RecipeDirection::Input => PinDeviceKind::Input {
                pull_up: values.flag("pull_up").unwrap_or(false),
            },
        };

        // 8. the pin device.
        let Some(runtime) = RustPath::parse(&recipe.runtime).ok() else {
            return Err(cx.internal(
                node_span(node),
                format!("`<{tag}>` runtime `{}` is not a Rust path", recipe.runtime),
            ));
        };
        cx.push_device(Device::Pin(PinDevice {
            id,
            tag: tag.to_string(),
            pin,
            runtime,
            kind,
        }));
        Ok(())
    }
}

impl PinDevice {
    /// Build a pin device for `tag` from the schema's own recipe.
    ///
    /// There is one constructor, so a hand-built fixture and the lowering
    /// cannot disagree about the runtime type. The boolean starts at the
    /// schema's default (`false`).
    ///
    /// `None` when the bundled schema declares no recipe for `tag`; the schema
    /// validated the recipe's runtime path at load, so a `None` here is a
    /// broken schema, not a user's typo.
    pub fn new(tag: &str, id: Ident, pin: ClaimedPin) -> Option<Self> {
        let recipe = recipe_of(tag)?;
        let runtime = RustPath::parse(&recipe.runtime).ok()?;
        let kind = match recipe.direction {
            RecipeDirection::Output => PinDeviceKind::Output { active_low: false },
            RecipeDirection::Input => PinDeviceKind::Input { pull_up: false },
        };
        Some(Self {
            id,
            tag: tag.to_string(),
            pin,
            runtime,
            kind,
        })
    }
}

impl Lowered for PinDevice {
    fn id(&self) -> &Ident {
        &self.id
    }

    fn overlay_attr(&self, attr: &str) -> Option<String> {
        match attr {
            "pin" => Some(self.pin.pin().0.to_string()),
            _ => None,
        }
    }
}

/// The recipe `tag` declares in `espf.schema.kdl`, when it declares one.
fn recipe_of(tag: &str) -> Option<&'static Recipe> {
    schema().element(tag)?.recipe.as_ref()
}

/// `output` / `input` / `bidirectional`, the wording both sides use.
fn word(direction: Direction) -> &'static str {
    match direction {
        Direction::Output => "output",
        Direction::Input => "input",
        Direction::Bidirectional => "bidirectional",
    }
}

/// The generic wording for a schema-level problem.
///
/// Only the number is shared: the message stays tag-derived, so a new element
/// still reads specifically. `led` and `button` keep their own legacy codes by
/// writing `invalid=`.
fn invalid(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    pin_attr: &str,
    code: DiagCode,
    element: &espforge_schema::Element,
    issue: Issue<'_>,
) -> Reported {
    let id = node.id.as_ref();
    let (code, label, span) = match issue {
        // The schema definition names the accepted keys: the reader that found
        // the typo carries none.
        Issue::Unknown { attr, known } => {
            let declared: Vec<&str> = element.attrs.iter().map(|a| a.name.as_str()).collect();
            let known: &[&str] = if known.is_empty() {
                declared.as_slice()
            } else {
                known
            };
            (
                codes::ATTR_UNKNOWN,
                format!(
                    "<{tag} id=\"{id}\"> {}",
                    crate::attrs::unknown_attr(attr, known)
                ),
                crate::attrs::key_span_of(node, attr),
            )
        }
        Issue::Missing { attr } if attr == pin_attr => (
            code,
            format!("<{tag} id=\"{id}\"> needs pin=\"<number>\" or {pin_attr}=\"$<gpio id>\""),
            node_span(node),
        ),
        Issue::Missing { attr } => (
            code,
            format!("Missing required attribute '{attr}'"),
            node_span(node),
        ),
        Issue::Invalid { attr, value } => (
            code,
            format!("<{tag} id=\"{id}\"> {attr}=\"{value}\" must be \"true\" or \"false\""),
            node_span(node),
        ),
        Issue::Duplicate { attr } => (
            codes::ATTR_UNKNOWN,
            format!("<{tag} id=\"{id}\"> attribute `{attr}` is written twice"),
            crate::attrs::key_span_of(node, attr),
        ),
    };
    cx.report(code, span, format!("invalid {tag}"), label)
}
