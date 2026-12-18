//! Stack-allocated claim state: pins, finite slots and runtime holds.
//!
//! One element is one transaction: a checkpoint is a plain copy of the
//! `Arbiter`, so rollback is one assignment and costs no allocation. Owner
//! names and diagnostic spans stay in the lowering context; this type stores
//! only the bits and the owner slots needed to refuse a claim.

use crate::l0::pins::{Pin, PinUse, SlotMask};

/// How many slots one finite pool can publish.
pub const MAX_SLOTS: usize = 8;

/// Packed owner tag in one pin slot: 0 means free.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Arbiter {
    /// One bit per claimed pin.
    pins: u64,
    /// One owner slot per pin: index + 1 into the context's claim table.
    pin_owner: [u16; 64],
    /// Packed pin use per pin (`PinUse::as_u8`).
    pin_use: [u8; 64],
    /// Claimed slot bits per pool, up to eight pools.
    slots: [SlotMask; 8],
}

impl Arbiter {
    /// An empty arbiter.
    pub const fn new() -> Self {
        Self {
            pins: 0,
            pin_owner: [0; 64],
            pin_use: [0; 64],
            slots: [SlotMask::EMPTY; 8],
        }
    }

    /// The claimed pin bitset.
    pub const fn pin_bits(&self) -> u64 {
        self.pins
    }

    /// Whether `pin` is claimed.
    #[allow(dead_code)]
    pub const fn pin_claimed(&self, pin: Pin) -> bool {
        pin.0 < 64 && self.pins & (1u64 << pin.0) != 0
    }

    /// The owner slot of `pin`, or `None` when free.
    pub const fn pin_owner(&self, pin: Pin) -> Option<u16> {
        if self.pin_claimed(pin) {
            Some(self.pin_owner[pin.0 as usize])
        } else {
            None
        }
    }

    /// What `pin` is asked to do, when claimed.
    pub const fn pin_use(&self, pin: Pin) -> Option<PinUse> {
        if !self.pin_claimed(pin) {
            return None;
        }
        PinUse::from_u8(self.pin_use[pin.0 as usize])
    }

    /// Claim `pin` for `owner`.
    ///
    /// Returns `Ok(true)` when newly claimed, `Ok(false)` when the pin was
    /// already claimed (the caller checks the conflict), and an error when the
    /// pin number cannot be represented.
    pub fn claim_pin(&mut self, pin: Pin, owner: u16, need: PinUse) -> Result<bool, Pin> {
        if pin.0 >= 64 {
            return Err(pin);
        }
        let bit = 1u64 << pin.0;
        let index = pin.0 as usize;
        if self.pins & bit != 0 {
            return Ok(false);
        }
        self.pins |= bit;
        self.pin_owner[index] = owner;
        self.pin_use[index] = need.as_u8();
        Ok(true)
    }

    /// Release `pin`; returns whether it was claimed.
    pub fn release_pin(&mut self, pin: Pin) -> bool {
        if pin.0 >= 64 {
            return false;
        }
        let bit = 1u64 << pin.0;
        let had = self.pins & bit != 0;
        self.pins &= !bit;
        self.pin_owner[pin.0 as usize] = 0;
        self.pin_use[pin.0 as usize] = 0;
        had
    }

    /// The slot bitset of pool `pool`, or empty when out of range.
    pub fn slots(&self, pool: usize) -> SlotMask {
        self.slots.get(pool).copied().unwrap_or(SlotMask::EMPTY)
    }

    /// Claim slot `slot` of pool `pool`.
    pub fn claim_slot(&mut self, pool: usize, slot: u8) -> bool {
        let Some(mask) = self.slots.get_mut(pool) else {
            return false;
        };
        mask.insert(slot)
    }

    /// Release slot `slot` of pool `pool`.
    #[allow(dead_code)]
    pub fn release_slot(&mut self, pool: usize, slot: u8) -> bool {
        let Some(mask) = self.slots.get_mut(pool) else {
            return false;
        };
        mask.remove(slot)
    }
}

impl Default for Arbiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_are_copyable_and_roll_back() {
        let mut arbiter = Arbiter::new();
        assert!(arbiter.claim_pin(Pin(4), 1, PinUse::Output).unwrap());
        assert!(arbiter.pin_claimed(Pin(4)));
        assert_eq!(arbiter.pin_owner(Pin(4)), Some(1));
        assert_eq!(arbiter.pin_use(Pin(4)), Some(PinUse::Output));
        let checkpoint = arbiter;
        assert!(arbiter.claim_pin(Pin(5), 2, PinUse::Input).unwrap());
        assert!(!arbiter.claim_pin(Pin(5), 3, PinUse::Output).unwrap());
        assert!(arbiter.claim_slot(0, 2));
        assert!(!arbiter.claim_slot(0, 2));
        arbiter = checkpoint;
        assert!(arbiter.pin_claimed(Pin(4)));
        assert!(!arbiter.pin_claimed(Pin(5)));
        assert_eq!(arbiter.slots(0), SlotMask::EMPTY);
        assert!(arbiter.release_pin(Pin(4)));
        assert!(!arbiter.pin_claimed(Pin(4)));
        assert!(
            arbiter
                .claim_pin(Pin(63), 1, PinUse::Bidirectional)
                .unwrap()
        );
        assert!(arbiter.claim_pin(Pin(64), 1, PinUse::Input).is_err());
    }
}
