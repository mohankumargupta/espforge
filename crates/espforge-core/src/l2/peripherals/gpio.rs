//! `<gpio>`: a single GPIO pin.
//!
//! It records the declaration and claims nothing; the first device that
//! uses the pin claims it, as in the legacy lowering.

use crate::l0::diag::codes;
use crate::l1::espf::ParsedNode;
use crate::l1::espf::node_span;

use crate::l0::pins::Direction;
use crate::l2::context::{LowerCx, Reported, Section};
use crate::l2::dynamic_attrs;
use crate::l2::records::GpioDecl;
use crate::l2::wording::attribute_problem;

/// The `<gpio>` element.
pub struct Gpio;

impl Gpio {
    pub(crate) fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s crate::l1::schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let attrs = dynamic_attrs::coerce(definition, node).map_err(|issue| {
            // A bad `pin` reads as a pin problem, a bad `direction` as a
            // direction problem: the code says which, the words are shared.
            attribute_problem(
                cx,
                node,
                "gpio",
                definition,
                |attr| {
                    if attr == "direction" {
                        codes::GPIO_INVALID_DIRECTION
                    } else {
                        codes::GPIO_INVALID_PIN
                    }
                },
                issue,
            )
        })?;
        let id = cx.checked_ident(node, Section::Peripherals)?;
        let Some(pin) = attrs.byte("pin") else {
            return Err(cx.internal(node_span(node), "`<gpio>` pin was not coerced"));
        };
        let direction = match attrs.text("direction") {
            Some("output") => Some(Direction::Output),
            Some("input") => Some(Direction::Input),
            Some("bidirectional") => Some(Direction::Bidirectional),
            Some(_) => {
                return Err(cx.internal(node_span(node), "`<gpio>` direction was not coerced"));
            }
            None => None,
        };
        cx.add_gpio(GpioDecl {
            id,
            pin,
            direction,
            span: node_span(node),
        });
        Ok(())
    }
}
