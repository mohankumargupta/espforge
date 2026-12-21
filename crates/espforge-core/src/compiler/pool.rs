//! Shared slot allocation for peripherals that own a finite pool.
//!
//! `<rmt_tx>`, `<rmt_rx>` and a `bus "rmt"` driver all take a channel from the
//! one RMT block, and a `pool` peripheral in a catalog hands out its channels
//! or units the same way. The allocator lives here so the numbering, the
//! capability rule and the claim name are written once.
//!
//! A slot is claimed by its number, never by `(number, capability)`: on
//! `esp32`/`esp32s2` an RMT channel can do either direction, so a second claim
//! for the other direction must see the first.

use std::ops::Range;

use crate::diag::DiagCode;

use crate::compiler::context::{LowerCx, Reported};
use crate::compiler::records::Owner;

/// One finite pool inside a claimed resource.
///
/// The wording is part of the pool, not of the allocator: a bundled peripheral
/// keeps the diagnostics users already know (`RMT channel unavailable`), and a
/// new pool names itself.
pub(crate) struct SlotPool {
    /// The claim-name prefix; slot `2` is claimed as `<prefix>2`.
    pub prefix: String,
    /// The slot's noun in diagnostics (`channel`).
    pub noun: String,
    /// The capability being allocated (`tx`), upper-cased in the message.
    pub capability: String,
    /// The slots this capability can use, in allocation order.
    pub slots: Vec<u8>,
    /// The chip, for the diagnostic.
    pub chip: String,
    /// The code a taken or nonexistent slot reports.
    pub conflict_code: DiagCode,
    /// The title of a slot that does not exist or is already taken.
    pub conflict: String,
    /// The code an exhausted pool reports.
    pub exhausted_code: DiagCode,
    /// The title of a pool with nothing left.
    pub exhausted: String,
}

/// The claim name one slot uses (`RMT.channel0`).
fn slot_name(pool: &SlotPool, slot: u8) -> String {
    format!("{}{slot}", pool.prefix)
}

/// Allocate one slot of `pool`, or report the refusal.
///
/// `requested` is honoured only when the capability can use it. Without one,
/// the lowest unclaimed slot wins. The claim is made through
/// [`LowerCx::claim_peripheral`], so the element's checkpoint rolls it back if
/// a later step fails.
pub(crate) fn allocate_slot(
    cx: &mut LowerCx<'_>,
    pool: &SlotPool,
    requested: Option<u8>,
    owner: Owner,
    span: Range<usize>,
) -> Result<u8, Reported> {
    let slots = &pool.slots;
    let chip = pool.chip.as_str();
    let noun = pool.noun.as_str();
    let what = pool.capability.to_ascii_uppercase();
    let list = || {
        slots
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let owner_name = format!("<{} id=\"{}\">", owner.kind.tag(), owner.id.raw);

    if let Some(slot) = requested {
        if !slots.contains(&slot) {
            return Err(cx.report(
                pool.conflict_code,
                span,
                pool.conflict.clone(),
                format!(
                    "{owner_name}: {noun} {slot} is not a {what} {noun} on {chip}; \
                     {what} {noun}s are {}",
                    list()
                ),
            ));
        }
        if cx.peripheral_claimed(&slot_name(pool, slot)) {
            return Err(cx.report(
                pool.conflict_code,
                span,
                pool.conflict.clone(),
                format!("{owner_name}: {noun} {slot} is already in use"),
            ));
        }
        cx.claim_peripheral(slot_name(pool, slot), owner, span)?;
        return Ok(slot);
    }

    for &slot in slots {
        if !cx.peripheral_claimed(&slot_name(pool, slot)) {
            cx.claim_peripheral(slot_name(pool, slot), owner, span)?;
            return Ok(slot);
        }
    }

    Err(cx.report(
        pool.exhausted_code,
        span,
        pool.exhausted.clone(),
        format!(
            "{owner_name}: all {what} {noun}s are in use on {chip} ({})",
            list()
        ),
    ))
}
