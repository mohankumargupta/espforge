//! `<wifi>`: the on-chip Wi-Fi radio.
//!
//! It claims the `WIFI` peripheral name, so a second `<wifi>` is the ordinary
//! peripheral clash (E0704) and a chip without a radio is a located error from
//! this element (E0514) rather than a `compatible` list in the schema.

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;

use crate::chips;
use crate::compiler::records::{Owner, OwnerKind};

use crate::compiler::context::{LowerCx, Reported, Section};
use crate::compiler::dynamic_attrs;
use crate::compiler::wording::attribute_problem;

/// The `<wifi>` element.
pub struct Wifi;

impl Wifi {
    pub(crate) fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s crate::schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let _ = dynamic_attrs::coerce(definition, node).map_err(|issue| {
            // Only an id can be wrong; the radio itself is checked below.
            attribute_problem(
                cx,
                node,
                "wifi",
                definition,
                |_| codes::WIFI_INVALID_ID,
                issue,
            )
        })?;
        let id = cx.checked_ident(node, Section::Peripherals)?;
        let span = node_span(node);

        if !chips::has_wifi(cx.chip()) {
            return Err(cx.report(
                codes::WIFI_NO_RADIO,
                span,
                "no wifi radio",
                format!("<wifi id=\"{}\">: {} has no Wi-Fi radio", id.raw, cx.chip()),
            ));
        }

        let owner = Owner::new(OwnerKind::Wifi, id.clone());
        cx.claim_peripheral("WIFI", owner, span.clone())?;

        cx.add_radio(id.raw);
        Ok(())
    }
}
