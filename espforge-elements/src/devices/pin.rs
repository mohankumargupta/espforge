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

use crate::dynamic_attrs::{Issue, Ref, ValidatedAttrs};
use crate::element::{Element, LowerCx, OverlayLowered, Reported, Section, is_rust_ident};
use crate::graph::{
    BusMode, ClaimedPin, Device, Ident, Owner, OwnerKind, PinDevice, PinDeviceKind, PinUse,
};
use crate::schema::schema;
use crate::wording::attribute_problem;
use espforge_ir::model::{Direction, Pin};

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

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let tag = self.tag.as_str();
        let Some(recipe) = definition.recipe.as_ref() else {
            return Err(cx.internal(node_span(node), format!("`<{tag}>` is not a pin recipe")));
        };
        let code = recipe.invalid;
        let pin_attr = recipe.pin.as_str();

        // 0. one coercion pass: a key the schema does not declare is a typo,
        // not a default, and every value is read once with its kind.
        let values = crate::dynamic_attrs::coerce(definition, node)
            .map_err(|issue| attribute_problem(cx, node, tag, definition, |_| code, issue))?;

        // 1. the id, with the span of its own attribute.
        let id = cx.checked_ident(node, Section::Devices)?;

        // 2. the pin: a `pin="18"` number, or the legacy `$<gpio>` reference.
        // A number stands alone; a reference is also checked against the
        // `<gpio>`'s declared direction. Writing both names one pin twice, so
        // it is refused rather than silently preferring `pin=`.
        let wanted = match recipe.direction {
            RecipeDirection::Input => Direction::Input,
            RecipeDirection::Output | RecipeDirection::Bidirectional => Direction::Output,
        };
        let pin_number = match pin_source(&values, pin_attr) {
            PinSource::Both => return Err(ambiguous(cx, node, tag, pin_attr, code)),
            PinSource::Missing => {
                return Err(attribute_problem(
                    cx,
                    node,
                    tag,
                    definition,
                    |_| code,
                    Issue::Missing { attr: pin_attr },
                ));
            }
            PinSource::Pin(pin) => pin,
            // 3. and 4. the referenced `<gpio>`, and its declared direction.
            PinSource::Gpio(reference) => gpio_pin(cx, node, tag, &id, reference, wanted)?,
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
            RecipeDirection::Output | RecipeDirection::Bidirectional => PinUse::Output,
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
            RecipeDirection::Output | RecipeDirection::Bidirectional => PinDeviceKind::Output {
                active_low: values.flag("active_low").unwrap_or(false),
            },
            RecipeDirection::Input => PinDeviceKind::Input {
                pull_up: values.flag("pull_up").unwrap_or(false),
            },
        };

        // 8. the pin device.
        if RustPath::parse(&recipe.runtime).is_err() {
            return Err(cx.internal(
                node_span(node),
                format!("`<{tag}>` runtime `{}` is not a Rust path", recipe.runtime),
            ));
        }
        let mode = if cx.runtime() == espforge_schema::Runtime::Embassy {
            BusMode::Async
        } else {
            BusMode::Blocking
        };
        cx.push_device(Device::Pin(PinDevice {
            id,
            tag: tag.to_string(),
            pin,
            runtime: recipe.runtime.clone(),
            kind,
            provides: definition.provides.clone().into_iter().collect(),
            mode,
        }));
        Ok(())
    }
}

/// Build a pin device for `tag` from the schema's own recipe.
///
/// There is one constructor, so a hand-built fixture and the lowering cannot
/// disagree about the runtime type. The boolean starts at the schema's default
/// (`false`).
///
/// `None` when the bundled schema declares no recipe for `tag`; the schema
/// validated the recipe's runtime path at load, so a `None` here is a broken
/// schema, not a user's typo.
pub fn pin_device(tag: &str, id: Ident, pin: ClaimedPin) -> Option<PinDevice> {
    let recipe = recipe_of(tag)?;
    if RustPath::parse(&recipe.runtime).is_err() {
        return None;
    }
    let kind = match recipe.direction {
        RecipeDirection::Output | RecipeDirection::Bidirectional => {
            PinDeviceKind::Output { active_low: false }
        }
        RecipeDirection::Input => PinDeviceKind::Input { pull_up: false },
    };
    Some(PinDevice {
        id,
        tag: tag.to_string(),
        pin,
        runtime: recipe.runtime.clone(),
        kind,
        provides: Vec::new(),
        mode: BusMode::Blocking,
    })
}

impl OverlayLowered for PinDevice {
    fn id(&self) -> &Ident {
        &self.id
    }
}

/// The recipe `tag` declares in `espf.schema.kdl`, when it declares one.
fn recipe_of(tag: &str) -> Option<&'static Recipe> {
    schema().element(tag)?.recipe.as_ref()
}

/// Where a pin recipe's pin comes from: the number, the `$<gpio>` reference,
/// both (ambiguous), or neither.
enum PinSource<'a> {
    Missing,
    Pin(u8),
    Gpio(Ref<'a>),
    Both,
}

/// Read both accepted spellings once, so `pin=` and `$<gpio>` cannot both win.
fn pin_source<'a>(values: &ValidatedAttrs<'a>, pin_attr: &str) -> PinSource<'a> {
    match (values.byte("pin"), values.reference(pin_attr)) {
        (Some(pin), None) => PinSource::Pin(pin),
        (None, Some(reference)) => PinSource::Gpio(reference),
        (Some(_), Some(_)) => PinSource::Both,
        (None, None) => PinSource::Missing,
    }
}

/// The pin number of the `<gpio>` a reference names, after the direction check.
fn gpio_pin(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    id: &Ident,
    reference: Ref<'_>,
    wanted: Direction,
) -> Result<u8, Reported> {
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

    // A declared direction that is not the recipe's.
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
    Ok(gpio.pin)
}

/// `pin=` and the recipe's pin attribute on one node: two answers, one pin.
fn ambiguous(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    tag: &str,
    pin_attr: &str,
    code: DiagCode,
) -> Reported {
    let id = node.id.as_ref();
    cx.report(
        code,
        node_span(node),
        format!("invalid {tag}"),
        format!("<{tag} id=\"{id}\"> writes both pin= and {pin_attr}=; keep one"),
    )
}

/// `output` / `input` / `bidirectional`, the wording both sides use.
fn word(direction: Direction) -> &'static str {
    match direction {
        Direction::Output => "output",
        Direction::Input => "input",
        Direction::Bidirectional => "bidirectional",
    }
}
