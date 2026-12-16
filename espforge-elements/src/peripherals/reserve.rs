//! `<reserve>`: raw silicon for hardware espforge has no element for.
//!
//! The element claims what it names and validates what the chip can build:
//! the peripherals against `esp-metadata`'s per-chip table, the pins against
//! the same pin rules every other element obeys. It emits no `Devices` field;
//! the handles become one field on the generated `Context`, so the app drives
//! `I2S`, a DMA channel or `TWAI` without `steal()`.
//!
//! Two spellings are accepted, because a list can hold one value:
//! `peripherals+="I2S0"` (the documented form) and `peripherals="I2S0"`.

use std::ops::Range;

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::codes;
use linkme::distributed_slice;

use crate::element::{Element, LowerCx, Reported, Section};
use crate::graph::{Owner, OwnerKind, PinUse, ReserveDecl};
use crate::registry::ELEMENTS;
use espforge_ir::model::Pin;

/// The `<reserve>` element.
pub struct Reserve;

#[distributed_slice(ELEMENTS)]
static RESERVE: &dyn Element = &Reserve;

impl Element for Reserve {
    fn tag(&self) -> &str {
        "reserve"
    }

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        _definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let id = cx.checked_ident(node, Section::Peripherals)?;
        if !crate::element::is_rust_ident(&id.rust_name()) {
            return Err(cx.report(
                codes::PERIPHERAL_INVALID_ID,
                id.span.clone(),
                "invalid reserve id",
                format!(
                    "<reserve id=\"{}\">: `{}` must be a Rust identifier",
                    id.raw,
                    id.rust_name()
                ),
            ));
        }

        let mut peripherals: Vec<(String, Range<usize>)> = Vec::new();
        let mut pins: Vec<(u8, Range<usize>)> = Vec::new();
        for attr in &node.attributes {
            match attr.key {
                "id" => {}
                "peripherals" => {
                    let raw = attr.val.trim();
                    if raw.is_empty() {
                        return Err(invalid_param(
                            cx,
                            node,
                            &attr.val_span,
                            "peripherals+=\"\" is not a peripheral name".to_string(),
                        ));
                    }
                    // Canonical esp-hal spelling, so `i2s0` and `I2S0` are one
                    // handle and one claim rather than two of each.
                    let name = raw.to_ascii_uppercase();
                    if !peripherals.iter().any(|(seen, _)| seen == &name) {
                        peripherals.push((name, attr.val_span.clone()));
                    }
                }
                "pins" => {
                    let raw = attr.val.trim();
                    match raw.parse::<u8>() {
                        Ok(pin) => {
                            if !pins.iter().any(|(seen, _)| *seen == pin) {
                                pins.push((pin, attr.val_span.clone()));
                            }
                        }
                        Err(_) => {
                            return Err(invalid_param(
                                cx,
                                node,
                                &attr.val_span,
                                format!("pins+=\"{raw}\" is not a GPIO number"),
                            ));
                        }
                    }
                }
                other => {
                    return Err(cx.report(
                        codes::ATTR_UNKNOWN,
                        crate::dynamic_attrs::key_span_of(node, other),
                        "unknown attribute",
                        format!(
                            "<reserve id=\"{}\"> {}",
                            id.raw,
                            crate::dynamic_attrs::unknown_attr(other, KNOWN)
                        ),
                    ));
                }
            }
        }

        if peripherals.is_empty() && pins.is_empty() {
            return Err(invalid_param(
                cx,
                node,
                &node_span(node),
                "needs at least one `peripherals+=\"...\"` or `pins+=\"...\"`".to_string(),
            ));
        }

        // Every name is checked before anything is claimed, so a misspelling
        // in a two-entry list cannot leave the first entry claimed behind a
        // second report.
        for (peripheral, span) in &peripherals {
            if !espforge_schema::chips::has_peripheral(cx.chip(), peripheral) {
                return Err(cx.report(
                    codes::PERIPHERAL_NOT_SUPPORTED,
                    span.clone(),
                    "peripheral not supported on this chip",
                    format!(
                        "<reserve id=\"{}\"> {peripheral} does not exist on {}; \
                         drop it, or build for a chip that has it",
                        id.raw,
                        cx.chip()
                    ),
                ));
            }
        }

        let owner = Owner::new(OwnerKind::Reserve, id.clone());
        for (peripheral, span) in &peripherals {
            cx.claim_peripheral(peripheral.clone(), owner.clone(), span.clone())?;
        }
        for (pin, span) in &pins {
            cx.claim_pin(Pin(*pin), owner.clone(), span.clone(), PinUse::Unspecified)
                .map_err(|refusal| refusal.report(cx))?;
        }

        cx.add_reserve(ReserveDecl {
            id,
            peripherals: peripherals.into_iter().map(|(name, _)| name).collect(),
            pins: pins.into_iter().map(|(pin, _)| pin).collect(),
        });
        Ok(())
    }
}

/// The attributes `espf.schema.kdl` declares for `<reserve>`.
const KNOWN: &[&str] = &["id", "peripherals", "pins"];

/// A located `PERIPHERAL_INVALID_PARAM`, in this element's wording.
fn invalid_param(
    cx: &mut LowerCx<'_>,
    node: &ParsedNode<'_>,
    span: &Range<usize>,
    why: String,
) -> Reported {
    cx.report(
        codes::PERIPHERAL_INVALID_PARAM,
        span.clone(),
        "invalid reserve",
        format!("<reserve id=\"{}\"> {why}", node.id),
    )
}
