//! The `<adc>` element.
//!
//! One hardware ADC unit (`adc1` or `adc2`) and the analog pin it reads.
//! The pin table comes from the chip catalogue, not the generator's guesses:
//! a pin that is not an analog input for that unit is refused here, before it
//! reaches the HAL.

use crate::diag::codes;
use crate::pins::Pin;
use crate::parse::ParsedNode;
use crate::parse::node_span;
use crate::compiler::context::{LowerCx, Reported, Section};
use crate::compiler::dynamic_attrs;
use crate::compiler::records::{Owner, OwnerKind, PinUse, Resource};
use crate::compiler::wording::attribute_problem;

/// The `<adc>` element.
pub struct Adc;

impl Adc {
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
                "adc",
                definition,
                |attr| match attr {
                    "attenuation" => codes::ADC_INVALID_ATTENUATION,
                    "id" => codes::ADC_INVALID_ID,
                    _ => codes::ADC_INVALID_PIN,
                },
                issue,
            )
        })?;
        let id = cx.checked_ident(node, Section::Peripherals)?;
        let span = node_span(node);
        let chip = cx.chip().to_string();

        let Some(caps) = crate::chips::adc_caps(&chip) else {
            return Err(cx.report(
                codes::ADC_NOT_SUPPORTED,
                span,
                "adc not supported",
                format!(
                    "<adc id=\"{}\">: espforge has no verified ADC pin table for {chip} yet",
                    id.raw
                ),
            ));
        };

        let (unit, peripheral) = match id.raw.as_str() {
            "adc1" => (1u8, "ADC1".to_string()),
            "adc2" => (2u8, "ADC2".to_string()),
            _ => {
                return Err(cx.report(
                    codes::ADC_INVALID_ID,
                    id.span.clone(),
                    "invalid adc id",
                    format!("<adc id=\"{}\">: the id must be adc1 or adc2", id.raw),
                ));
            }
        };
        let allowed = if unit == 1 { &caps.adc1 } else { &caps.adc2 };
        if allowed.is_empty() {
            return Err(cx.report(
                codes::ADC_INVALID_ID,
                id.span.clone(),
                "invalid adc id",
                format!(
                    "<adc id=\"{}\">: {chip} has only ADC1, so use id=\"adc1\"",
                    id.raw
                ),
            ));
        }

        let Some(pin) = attrs.byte("pin") else {
            return Err(cx.internal(span, "`<adc>` pin was not coerced"));
        };
        if !allowed.contains(&pin) {
            let list = allowed
                .iter()
                .map(|pin| format!("GPIO{pin}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(cx.report(
                codes::ADC_INVALID_PIN,
                span,
                "invalid adc pin",
                format!(
                    "<adc id=\"{}\">: GPIO{pin} is not an {peripheral} input on {chip}; {peripheral} can read {list}",
                    id.raw
                ),
            ));
        }

        let attenuation = match attrs.text("attenuation") {
            Some("0db") => "0db",
            Some("2.5db") => "2.5db",
            Some("6db") => "6db",
            Some("11db") => "11db",
            _ => return Err(cx.internal(span, "`<adc>` attenuation was not coerced")),
        };

        let owner = Owner::new(OwnerKind::Peripheral("adc".to_string()), id.clone());
        cx.claim_peripheral(peripheral.clone(), owner.clone(), span.clone())?;
        let claimed = cx
            .claim_pin(Pin(pin), owner, span.clone(), PinUse::Unspecified)
            .map_err(|refusal| refusal.report(cx))?;

        cx.add_bus(Resource::adc(id, peripheral, claimed, attenuation));
        Ok(())
    }
}
