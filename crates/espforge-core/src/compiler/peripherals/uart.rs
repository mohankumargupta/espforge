//! `<uart>`: a UART port, its physical peripheral and its pins.
//!
//! The id names the peripheral (`uart1` -> `UART1`) unless `uart="UARTn"`
//! says it explicitly; then the id is just a reference name. Only `<uart>`
//! claims a physical peripheral name, because `spi2`/`i2cN` are already
//! encoded in their id rules.

use crate::diag::codes;
use crate::parse::ParsedNode;
use crate::parse::node_span;

use crate::pins::Pin;
use crate::compiler::context::{LowerCx, Reported, Section};
use crate::compiler::core::{Framing, Parity, StopBits};
use crate::compiler::dynamic_attrs;
use crate::compiler::records::Resource;
use crate::compiler::records::{Owner, OwnerKind, PinUse};
use crate::compiler::wording::attribute_problem;

/// The `<uart>` element.
pub struct Uart;

impl Uart {
    pub(crate) fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s crate::schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let attrs = dynamic_attrs::coerce(definition, node).map_err(|issue| {
            attribute_problem(
                cx,
                node,
                "uart",
                definition,
                |_| codes::UART_INVALID_PIN,
                issue,
            )
        })?;
        let id = cx.checked_ident(node, Section::Peripherals)?;
        let span = node_span(node);

        let peripheral = match attrs.text("uart") {
            // Explicit physical peripheral; the id is just a reference name.
            Some(raw) => {
                let upper = raw.trim().to_ascii_uppercase();
                if !matches!(upper.as_str(), "UART0" | "UART1" | "UART2" | "UART3") {
                    return Err(cx.report(
                        codes::UART_INVALID_PERIPHERAL,
                        span,
                        "invalid uart peripheral",
                        format!(
                            "<uart id=\"{}\"> uart=\"{}\" must be UART0, UART1, UART2 or UART3",
                            id.raw, raw
                        ),
                    ));
                }
                upper
            }
            // Backwards compatible: the id itself names the peripheral.
            None => match id.raw.as_str() {
                "uart0" | "uart1" | "uart2" | "uart3" => id.raw.to_ascii_uppercase(),
                _ => {
                    return Err(cx.report(
                        codes::UART_INVALID_ID,
                        span,
                        "invalid uart id",
                        format!(
                            "<uart id=\"{}\">: the id must be uart0, uart1, uart2 or uart3 (or give uart=\"UART1\" explicitly)",
                            id.raw
                        ),
                    ));
                }
            },
        };

        // A port the chip does not have cannot be built: `UART2` does not
        // exist on a two-UART part, so refuse it here instead of letting it
        // reach `rustc`.
        let Ok(instance) = peripheral.trim_start_matches("UART").parse::<usize>() else {
            return Err(cx.internal(
                span,
                format!(
                    "`<uart id=\"{}\"> uart=\"{peripheral}\" is not a UART name",
                    id.raw
                ),
            ));
        };
        let available = crate::chips::uart_instances(cx.chip());
        if instance >= available {
            return Err(cx.report(
                codes::UART_INVALID_PERIPHERAL,
                span,
                "invalid uart peripheral",
                format!(
                    "<uart id=\"{}\"> {} does not exist on {}: it has UART0..UART{}",
                    id.raw,
                    peripheral,
                    cx.chip(),
                    available - 1
                ),
            ));
        }

        let Some(baud_rate) = attrs.number("baud_rate") else {
            return Err(cx.internal(span, "`<uart>` baud_rate was not coerced"));
        };
        if baud_rate == 0 {
            return Err(cx.report(
                codes::UART_INVALID_BAUD,
                span,
                "invalid baud_rate",
                format!(
                    "<uart id=\"{}\"> baud_rate=\"0\" must be greater than 0",
                    id.raw
                ),
            ));
        }

        let owner = Owner::new(OwnerKind::Uart, id.clone());
        cx.claim_peripheral(peripheral.clone(), owner.clone(), span.clone())?;

        let Some(tx_pin) = attrs.byte("tx") else {
            return Err(cx.internal(span.clone(), "`<uart>` tx was not coerced"));
        };
        let Some(rx_pin) = attrs.byte("rx") else {
            return Err(cx.internal(span, "`<uart>` rx was not coerced"));
        };
        let tx = claim_bus_pin(cx, tx_pin, owner.clone(), span.clone())?;
        let rx = claim_bus_pin(cx, rx_pin, owner, span.clone())?;

        let parity = match attrs.text("parity") {
            Some("none") => Parity::None,
            Some("even") => Parity::Even,
            Some("odd") => Parity::Odd,
            _ => return Err(cx.internal(span, "`<uart>` parity was not coerced")),
        };
        let stop_bits = match attrs.text("stop_bits") {
            Some("1") => StopBits::One,
            Some("2") => StopBits::Two,
            _ => return Err(cx.internal(span, "`<uart>` stop_bits was not coerced")),
        };

        cx.add_bus(Resource::uart(
            id,
            peripheral,
            tx,
            rx,
            baud_rate,
            Framing { parity, stop_bits },
        ));
        Ok(())
    }
}

fn claim_bus_pin(
    cx: &mut LowerCx<'_>,
    pin: u8,
    owner: Owner,
    span: std::ops::Range<usize>,
) -> Result<crate::compiler::records::ClaimedPin, Reported> {
    cx.claim_pin(Pin(pin), owner, span, PinUse::Unspecified)
        .map_err(|refusal| refusal.report(cx))
}
