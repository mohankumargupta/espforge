//! `<gpio>`: a single GPIO pin.
//!
//! It records the declaration and claims nothing; the first device that
//! uses the pin claims it, as in the legacy lowering.

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;

use crate::pins::Direction;
use crate::compiler::context::{LowerCx, Reported, Section};
use crate::compiler::dynamic_attrs;
use crate::compiler::records::GpioDecl;
use crate::compiler::wording::attribute_problem;

/// The `<gpio>` element.
pub struct Gpio;

impl Gpio {
    pub(crate) fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s crate::schema::Element,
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
