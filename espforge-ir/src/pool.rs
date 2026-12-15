//! Slot math that is pure data: the carrier tick counts `esp-hal` wants.
//!
//! The slot allocator itself lives in `espforge-elements`: it claims
//! peripherals through the lowering transaction, which is not IR.

/// The carrier high/low ticks `esp-hal` wants, or `None` when the request
/// cannot be represented.
///
/// `source_khz` is the block's source clock and `clk_divider` the channel
/// divider; the carrier period is counted in divided-clock ticks. Both phases
/// must be at least one tick and fit the 15-bit `u16` field.
pub fn carrier_ticks(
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
