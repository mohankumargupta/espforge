//! `<spi>`: an SPI controller, its pins and its mode.
//!
//! The id must name a general-purpose controller the chip has: `spi2`, plus
//! `spi3` where `esp-metadata` reports it. `SPI0`/`SPI1` are the flash bus and
//! are never offered. `frequency` has no schema default: an omitted one is the
//! runtime's 1MHz.

use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::codes;
use linkme::distributed_slice;

use crate::attrs::Issue;
use crate::element::{Element, LowerCx, Reported, Section};
use crate::generated::spi::Attrs;
use crate::model::{Owner, OwnerKind, Pin, PinUse};
use crate::peripherals::parse_khz;
use crate::registry::ELEMENTS;
use crate::resource::Resource;

/// The `<spi>` element.
pub struct Spi;

#[distributed_slice(ELEMENTS)]
static SPI: &dyn Element = &Spi;

impl Element for Spi {
    fn tag(&self) -> &str {
        "spi"
    }

    fn lower(&self, node: &ParsedNode<'_>, cx: &mut LowerCx<'_>) -> Result<(), Reported> {
        let id = cx.checked_ident(node, Section::Peripherals)?;
        // `SPI0`/`SPI1` drive the flash; the general-purpose block starts at
        // `SPI2`, and a second one exists exactly where the silicon has it.
        let available = crate::chips::spi_instances(cx.chip()).max(1) as u8;
        let allowed: Vec<String> = (2..2 + available).map(|n| format!("spi{n}")).collect();
        if !allowed.contains(&id.raw) {
            let expected = match allowed.split_last() {
                Some((last, rest)) if !rest.is_empty() => {
                    format!("{} or {last}", rest.join(", "))
                }
                _ => allowed.join(", "),
            };
            return Err(cx.report(
                codes::SPI_INVALID_ID,
                node_span(node),
                "invalid spi id",
                format!("<spi id=\"{}\">: the id must be {expected}", id.raw),
            ));
        }
        let peripheral = id.raw.to_uppercase();

        let attrs = Attrs::from_node(node).map_err(|issue| describe(cx, node, issue))?;

        // The runtime's `SpiConfig` default is 1MHz, so an omitted frequency
        // is not "0kHz".
        let khz = match attrs.frequency {
            None => 1000,
            Some(frequency) => parse_khz(frequency.value, "spi", &id.raw).map_err(|label| {
                cx.report(
                    codes::SPI_INVALID_FREQUENCY,
                    node_span(node),
                    "invalid spi frequency",
                    label,
                )
            })?,
        };

        let span = node_span(node);
        let owner = Owner::new(OwnerKind::Spi, id.clone());
        // The controller is a physical peripheral like a UART: a second `<spi>`
        // must not be able to build a second handle to the same silicon.
        cx.claim_peripheral(&peripheral, owner.clone(), span.clone())?;

        let sclk = claim_bus_pin(cx, attrs.sclk.value, owner.clone(), span.clone())?;
        let mosi = claim_bus_pin(cx, attrs.mosi.value, owner.clone(), span.clone())?;
        let miso = match attrs.miso {
            Some(miso) => Some(claim_bus_pin(cx, miso.value, owner.clone(), span.clone())?),
            None => None,
        };
        let cs = match attrs.cs {
            Some(cs) => Some(
                cx.claim_pin(Pin(cs.value), owner, span, PinUse::Unspecified)
                    .map_err(|refusal| refusal.report(cx))?,
            ),
            None => None,
        };

        cx.add_bus(Resource::spi(
            id,
            peripheral,
            sclk,
            mosi,
            miso,
            khz,
            attrs.mode.value as u8,
            cs,
        ));
        Ok(())
    }
}

fn claim_bus_pin(
    cx: &mut LowerCx<'_>,
    pin: u8,
    owner: Owner,
    span: std::ops::Range<usize>,
) -> Result<crate::model::ClaimedPin, Reported> {
    cx.claim_pin(Pin(pin), owner, span, PinUse::Bidirectional)
        .map_err(|refusal| refusal.report(cx))
}

/// This element's wording for a schema-level problem: `mode` keeps its own
/// title, everything else is a pin problem.
fn describe(cx: &mut LowerCx<'_>, node: &ParsedNode<'_>, issue: Issue<'_>) -> Reported {
    let id = node.id.as_ref();
    match issue {
        Issue::Unknown { attr, known } => cx.report(
            codes::ATTR_UNKNOWN,
            crate::attrs::key_span_of(node, attr),
            "unknown attribute",
            format!(
                "<spi id=\"{id}\"> {}",
                crate::attrs::unknown_attr(attr, known)
            ),
        ),
        Issue::Invalid {
            attr: "mode",
            value,
        } => cx.report(
            codes::SPI_INVALID_MODE,
            node_span(node),
            "invalid spi mode",
            format!("<spi id=\"{id}\"> mode=\"{value}\" must be 0, 1, 2 or 3"),
        ),
        Issue::Missing { attr } | Issue::Invalid { attr, .. } | Issue::Duplicate { attr } => cx
            .report(
                codes::SPI_INVALID_PIN,
                node_span(node),
                "invalid spi pin",
                format!("<spi id=\"{id}\"> needs a numeric {attr}=\"...\""),
            ),
    }
}
