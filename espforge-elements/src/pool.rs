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

use espforge_diagnostics::{DiagCode, codes};

use crate::chips::RmtCaps;
use crate::element::{LowerCx, Reported};
use crate::model::{Owner, RmtDirection};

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

/// Allocate one RMT channel in `direction`, or report `E0912`/`E0913`.
///
/// The RMT block is one slot pool with a capability per direction; this adapter
/// names it, so every RMT caller shares one wording.
pub(crate) fn allocate_rmt_channel(
    cx: &mut LowerCx<'_>,
    caps: &RmtCaps,
    direction: RmtDirection,
    requested: Option<u8>,
    owner: Owner,
    span: Range<usize>,
) -> Result<u8, Reported> {
    let pool = SlotPool {
        prefix: "RMT.channel".to_string(),
        noun: "channel".to_string(),
        capability: match direction {
            RmtDirection::Tx => "tx",
            RmtDirection::Rx => "rx",
        }
        .to_string(),
        slots: direction.channels(caps).to_vec(),
        chip: cx.chip().to_string(),
        conflict_code: codes::RMT_CHANNEL_CONFLICT,
        conflict: "RMT channel unavailable".to_string(),
        exhausted_code: codes::RMT_CHANNEL_UNAVAILABLE,
        exhausted: "no RMT channel left".to_string(),
    };
    allocate_slot(cx, &pool, requested, owner, span)
}

/// The carrier high/low ticks `esp-hal` wants, or `None` when the request
/// cannot be represented.
///
/// `source_khz` is the block's source clock and `clk_divider` the channel
/// divider; the carrier period is counted in divided-clock ticks. Both phases
/// must be at least one tick and fit the 15-bit `u16` field.
pub(crate) fn carrier_ticks(
    source_khz: u32,
    clk_divider: u8,
    carrier_hz: u32,
    duty: u8,
) -> Option<(u16, u16)> {
    if carrier_hz == 0 || !(1..=100).contains(&duty) || clk_divider == 0 {
        return None;
    }
    let source_hz = source_khz.checked_mul(1_000)? / u32::from(clk_divider);
    let period = source_hz / carrier_hz;
    if period == 0 {
        return None;
    }
    let high = period * u32::from(duty) / 100;
    let low = period - high;
    if high == 0 || low == 0 || high > u32::from(u16::MAX) || low > u32::from(u16::MAX) {
        return None;
    }
    Some((high as u16, low as u16))
}
