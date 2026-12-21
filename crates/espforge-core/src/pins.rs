//! Pins, slots, bitmasks and resolved pin lines.

use super::consts::{PinLevel, PinPull};
use super::ids::{NodeId, StrId};

/// A GPIO number.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pin(pub u8);

impl Pin {
    /// A pin from its GPIO number.
    pub const fn new(number: u8) -> Self {
        Self(number)
    }

    /// The GPIO number.
    pub const fn number(self) -> u8 {
        self.0
    }
}

/// A set of pins, one bit per GPIO. Pins 0..64 are valid; higher pins are
/// never members and inserts are ignored.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PinMask(pub u64);

impl PinMask {
    /// No pins.
    pub const EMPTY: Self = Self(0);

    /// A mask from raw bits.
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// The raw bits.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// A mask with only `pin` set, or no pins when `pin` is 64 or more.
    pub const fn single(pin: Pin) -> Self {
        if pin.0 < 64 {
            Self(1u64 << pin.0)
        } else {
            Self(0)
        }
    }

    /// Whether `pin` is in the mask.
    pub const fn contains(self, pin: Pin) -> bool {
        pin.0 < 64 && (self.0 & (1u64 << pin.0)) != 0
    }

    /// Add `pin`; returns whether it was newly inserted.
    pub fn insert(&mut self, pin: Pin) -> bool {
        if pin.0 >= 64 {
            return false;
        }
        let bit = 1u64 << pin.0;
        let added = self.0 & bit == 0;
        self.0 |= bit;
        added
    }

    /// Remove `pin`; returns whether it was present.
    pub fn remove(&mut self, pin: Pin) -> bool {
        if pin.0 >= 64 {
            return false;
        }
        let bit = 1u64 << pin.0;
        let removed = self.0 & bit != 0;
        self.0 &= !bit;
        removed
    }

    /// How many pins are set.
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Whether no pins are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// A mask with the pins of both masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// A mask with the pins in both masks.
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Iterate the set pins in ascending order.
    pub fn iter(self) -> PinMaskIter {
        PinMaskIter { bits: self.0 }
    }
}

/// Ascending iterator over the pins in a [`PinMask`].
#[derive(Debug, Clone, Copy)]
pub struct PinMaskIter {
    bits: u64,
}

impl Iterator for PinMaskIter {
    type Item = Pin;

    fn next(&mut self) -> Option<Pin> {
        if self.bits == 0 {
            return None;
        }
        let bit = self.bits.trailing_zeros() as u8;
        self.bits &= self.bits - 1;
        Some(Pin(bit))
    }
}

/// A set of slots in one finite pool. Slots 0..8 are valid; higher slots are
/// never members and inserts are ignored.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SlotMask(pub u8);

impl SlotMask {
    /// No slots.
    pub const EMPTY: Self = Self(0);

    /// A mask from raw bits.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// The raw bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// A mask with only `slot` set, or no slots when `slot` is 8 or more.
    pub const fn single(slot: u8) -> Self {
        if slot < 8 { Self(1u8 << slot) } else { Self(0) }
    }

    /// Whether `slot` is in the mask.
    pub const fn contains(self, slot: u8) -> bool {
        slot < 8 && (self.0 & (1u8 << slot)) != 0
    }

    /// Add `slot`; returns whether it was newly inserted.
    pub fn insert(&mut self, slot: u8) -> bool {
        if slot >= 8 {
            return false;
        }
        let bit = 1u8 << slot;
        let added = self.0 & bit == 0;
        self.0 |= bit;
        added
    }

    /// Remove `slot`; returns whether it was present.
    pub fn remove(&mut self, slot: u8) -> bool {
        if slot >= 8 {
            return false;
        }
        let bit = 1u8 << slot;
        let removed = self.0 & bit != 0;
        self.0 &= !bit;
        removed
    }

    /// How many slots are set.
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Whether no slots are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Iterate the set slots in ascending order.
    pub fn iter(self) -> SlotMaskIter {
        SlotMaskIter { bits: self.0 }
    }
}

/// Ascending iterator over the slots in a [`SlotMask`].
#[derive(Debug, Clone, Copy)]
pub struct SlotMaskIter {
    bits: u8,
}

impl Iterator for SlotMaskIter {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        if self.bits == 0 {
            return None;
        }
        let bit = self.bits.trailing_zeros() as u8;
        self.bits &= self.bits - 1;
        Some(bit)
    }
}

/// Which way a resolved pin line is driven.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Input = 0,
    Output = 1,
    Bidirectional = 2,
}

impl Direction {
    /// The ESPF spelling used by recipe pin directions.
    pub const fn as_str(self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
            Direction::Bidirectional => "bidirectional",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Direction::Input),
            1 => Some(Direction::Output),
            2 => Some(Direction::Bidirectional),
            _ => None,
        }
    }
}

/// What a pin is asked to do.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinUse {
    Input = 0,
    Output = 1,
    Bidirectional = 2,
    Unspecified = 3,
}

impl PinUse {
    /// The packed byte.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// The use for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(PinUse::Input),
            1 => Some(PinUse::Output),
            2 => Some(PinUse::Bidirectional),
            3 => Some(PinUse::Unspecified),
            _ => None,
        }
    }

    /// Whether two claims cannot share a pin because one needs an input and
    /// the other an output.
    pub const fn opposes(self, other: Self) -> bool {
        matches!(
            (self, other),
            (PinUse::Input, PinUse::Output) | (PinUse::Output, PinUse::Input)
        )
    }
}

/// The resolved drive mode of a pin line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PinMode {
    pub direction: Direction,
    pub open_drain: bool,
}

impl PinMode {
    /// A pin mode from its parts.
    pub const fn new(direction: Direction, open_drain: bool) -> Self {
        Self {
            direction,
            open_drain,
        }
    }
}

/// Where a pin line points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinTarget {
    Chip(Pin),
    Provider { node: NodeId, pin: StrId },
    Deferred,
}

impl PinTarget {
    /// The chip pin when the target is a GPIO, otherwise `None`.
    pub const fn chip(self) -> Option<Pin> {
        match self {
            PinTarget::Chip(pin) => Some(pin),
            PinTarget::Provider { .. } | PinTarget::Deferred => None,
        }
    }
}

/// One resolved pin line: target plus resolved mode and configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PinLine {
    pub target: PinTarget,
    pub mode: PinMode,
    pub optional: bool,
    /// Packed `PinLevel` byte; 0 is `none`.
    pub level: u8,
    /// Packed `PinPull` byte; 0 is `none`.
    pub pull: u8,
}

impl PinLine {
    /// A pin line with no optional flag, level or pull.
    pub const fn new(target: PinTarget, mode: PinMode) -> Self {
        Self {
            target,
            mode,
            optional: false,
            level: PinLevel::None as u8,
            pull: PinPull::None as u8,
        }
    }

    /// Set whether the line is optional.
    pub const fn with_optional(mut self, optional: bool) -> Self {
        self.optional = optional;
        self
    }

    /// Set the line's level.
    pub const fn with_level(mut self, level: PinLevel) -> Self {
        self.level = level as u8;
        self
    }

    /// Set the line's pull resistor.
    pub const fn with_pull(mut self, pull: PinPull) -> Self {
        self.pull = pull as u8;
        self
    }

    /// The chip pin when the target is a GPIO.
    pub const fn pin(self) -> Option<Pin> {
        self.target.chip()
    }

    /// The drive direction.
    pub const fn direction(self) -> Direction {
        self.mode.direction
    }

    /// Whether the line is open-drain.
    pub const fn open_drain(self) -> bool {
        self.mode.open_drain
    }

    /// The level, or `None` when the byte is invalid.
    pub const fn level_kind(self) -> Option<PinLevel> {
        PinLevel::from_u8(self.level)
    }

    /// The pull resistor, or `None` when the byte is invalid.
    pub const fn pull_kind(self) -> Option<PinPull> {
        PinPull::from_u8(self.pull)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_mask_covers_pins_zero_to_sixty_two() {
        let mut mask = PinMask::EMPTY;
        assert!(mask.is_empty());
        assert_eq!(mask.count(), 0);
        assert!(!mask.contains(Pin(0)));
        for number in 0..=62u8 {
            let pin = Pin(number);
            assert!(!mask.contains(pin), "GPIO{number}");
            assert!(mask.insert(pin), "GPIO{number}");
            assert!(mask.contains(pin), "GPIO{number}");
            assert!(!mask.insert(pin), "GPIO{number}");
        }
        assert_eq!(mask.count(), 63);
        assert_eq!(mask.bits(), (1u64 << 63) - 1);
        let collected: Vec<u8> = mask.iter().map(Pin::number).collect();
        assert_eq!(collected, (0..=62u8).collect::<Vec<_>>());
        for number in 0..=62u8 {
            assert!(mask.remove(Pin(number)));
            assert!(!mask.contains(Pin(number)));
        }
        assert!(mask.is_empty());
    }

    #[test]
    fn pin_mask_handles_the_last_bit_and_out_of_range() {
        let mut mask = PinMask::single(Pin(63));
        assert!(mask.contains(Pin(63)));
        assert_eq!(mask.count(), 1);
        assert_eq!(mask.iter().map(Pin::number).collect::<Vec<_>>(), vec![63]);
        assert!(!mask.insert(Pin(64)));
        assert!(!mask.contains(Pin(64)));
        assert!(!mask.remove(Pin(64)));
        assert_eq!(PinMask::single(Pin(64)), PinMask::EMPTY);
        assert_eq!(mask.union(PinMask::single(Pin(0))).count(), 2);
        assert_eq!(mask.intersection(PinMask::single(Pin(0))), PinMask::EMPTY);
        assert_eq!(PinMask::from_bits(0b101).bits(), 0b101);
        assert_eq!(
            PinMask::from_bits(0b101)
                .iter()
                .map(Pin::number)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
    }

    #[test]
    fn slot_mask_covers_slots_zero_to_seven() {
        let mut mask = SlotMask::EMPTY;
        for slot in 0..8u8 {
            assert!(!mask.contains(slot));
            assert!(mask.insert(slot));
            assert!(mask.contains(slot));
            assert!(!mask.insert(slot));
        }
        assert_eq!(mask.count(), 8);
        assert_eq!(
            mask.iter().collect::<Vec<_>>(),
            (0..8u8).collect::<Vec<_>>()
        );
        assert!(!mask.insert(8));
        assert!(!mask.contains(8));
        assert!(!mask.remove(8));
        assert_eq!(SlotMask::single(8), SlotMask::EMPTY);
        assert!(mask.remove(3));
        assert!(!mask.contains(3));
        assert_eq!(mask.count(), 7);
    }

    #[test]
    fn pin_use_conflicts_only_between_opposite_directions() {
        assert!(PinUse::Input.opposes(PinUse::Output));
        assert!(PinUse::Output.opposes(PinUse::Input));
        assert!(!PinUse::Input.opposes(PinUse::Input));
        assert!(!PinUse::Output.opposes(PinUse::Output));
        assert!(!PinUse::Bidirectional.opposes(PinUse::Input));
        assert!(!PinUse::Unspecified.opposes(PinUse::Output));
        for use_kind in [
            PinUse::Input,
            PinUse::Output,
            PinUse::Bidirectional,
            PinUse::Unspecified,
        ] {
            assert_eq!(PinUse::from_u8(use_kind.as_u8()), Some(use_kind));
        }
        assert_eq!(PinUse::from_u8(4), None);
    }

    #[test]
    fn pin_lines_keep_target_mode_and_configuration() {
        let mode = PinMode::new(Direction::Input, true);
        let line = PinLine::new(PinTarget::Chip(Pin(4)), mode)
            .with_optional(true)
            .with_level(PinLevel::High)
            .with_pull(PinPull::Up);
        assert_eq!(line.pin(), Some(Pin(4)));
        assert_eq!(line.direction(), Direction::Input);
        assert!(line.open_drain());
        assert!(line.optional);
        assert_eq!(line.level_kind(), Some(PinLevel::High));
        assert_eq!(line.pull_kind(), Some(PinPull::Up));
        assert_eq!(Direction::Input.as_str(), "input");
        assert_eq!(Direction::Output.as_str(), "output");
        assert_eq!(Direction::Bidirectional.as_str(), "bidirectional");
        assert_eq!(Direction::from_u8(2), Some(Direction::Bidirectional));
        assert_eq!(Direction::from_u8(9), None);

        let provider = PinLine::new(
            PinTarget::Provider {
                node: NodeId(7),
                pin: StrId(3),
            },
            PinMode::new(Direction::Output, false),
        );
        assert_eq!(provider.pin(), None);
        assert_eq!(provider.direction(), Direction::Output);
        let deferred = PinLine::new(PinTarget::Deferred, mode);
        assert_eq!(deferred.pin(), None);
        assert_eq!(deferred.level_kind(), Some(PinLevel::None));
        assert_eq!(deferred.pull_kind(), Some(PinPull::None));
    }
}
