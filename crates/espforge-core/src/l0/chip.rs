//! Fixed-size chip facts.
//!
//! `ChipDef` is `Copy`. Pin caps and slot lists are bitmasks, never heap
//! vectors. Zero means "no block or no verified table":
//! `ledc_channels == 0`, `pcnt_units == 0`, `rmt_tx == 0 && rmt_rx == 0`,
//! `adc1 == 0 && adc2 == 0`, and `rmt_base_mhz == 0`.

use super::ids::StrId;
use super::pins::PinMask;

/// Everything espforge decides itself about one chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChipDef {
    /// Pins with no output driver: usable as inputs only.
    pub input_only: u64,
    /// Pins wired to the SPI flash or PSRAM bus.
    pub flash: u64,
    /// Pins whose level at reset selects a boot mode.
    pub strapping: u64,
    /// RMT channel numbers that can transmit.
    pub rmt_tx: u64,
    /// RMT channel numbers that can receive.
    pub rmt_rx: u64,
    /// Analog pins ADC1 can read.
    pub adc1: u64,
    /// Analog pins ADC2 can read; 0 when the chip has no ADC2 table.
    pub adc2: u64,
    /// One line for prompts and `doctor`.
    pub description: StrId,
    /// The Wokwi board id whose pinout matches this chip.
    pub wokwi_board: StrId,
    /// The Rust target triple.
    pub target: StrId,
    /// The RMT source clock in MHz; 0 when there is no verified RMT table.
    pub rmt_base_mhz: u16,
    /// Whether the chip uses the Tensilica Xtensa ISA.
    pub is_xtensa: bool,
    /// How many pins the chip has: valid pin numbers are `0 .. pin_count`.
    pub pin_count: u8,
    /// How many I2C controllers the chip has.
    pub i2c_count: u8,
    /// How many general-purpose SPI controllers the chip has.
    pub spi_count: u8,
    /// How many UART ports the chip has.
    pub uart_count: u8,
    /// LEDC low-speed timers; 0 when there is no LEDC table.
    pub ledc_timers: u8,
    /// LEDC channels; 0 when there is no LEDC table.
    pub ledc_channels: u8,
    /// Widest LEDC duty resolution in bits.
    pub ledc_max_duty_bits: u8,
    /// PCNT units; 0 when there is no PCNT block or no verified count.
    pub pcnt_units: u8,
}

impl ChipDef {
    /// The input-only pins as a mask.
    pub const fn input_only_mask(&self) -> PinMask {
        PinMask::from_bits(self.input_only)
    }

    /// The flash/PSRAM reserved pins as a mask.
    pub const fn flash_mask(&self) -> PinMask {
        PinMask::from_bits(self.flash)
    }

    /// The strapping pins as a mask.
    pub const fn strapping_mask(&self) -> PinMask {
        PinMask::from_bits(self.strapping)
    }

    /// The RMT TX channels as a mask.
    pub const fn rmt_tx_mask(&self) -> PinMask {
        PinMask::from_bits(self.rmt_tx)
    }

    /// The RMT RX channels as a mask.
    pub const fn rmt_rx_mask(&self) -> PinMask {
        PinMask::from_bits(self.rmt_rx)
    }

    /// The ADC1 analog pins as a mask.
    pub const fn adc1_mask(&self) -> PinMask {
        PinMask::from_bits(self.adc1)
    }

    /// The ADC2 analog pins as a mask.
    pub const fn adc2_mask(&self) -> PinMask {
        PinMask::from_bits(self.adc2)
    }

    /// Whether the chip has a verified ADC pin table.
    pub const fn has_adc(&self) -> bool {
        self.adc1 != 0 || self.adc2 != 0
    }

    /// Whether the chip has a verified LEDC table.
    pub const fn has_ledc(&self) -> bool {
        self.ledc_channels > 0
    }

    /// Whether the chip has a verified PCNT unit count.
    pub const fn has_pcnt(&self) -> bool {
        self.pcnt_units > 0
    }

    /// Whether the chip has a verified RMT table.
    pub const fn has_rmt(&self) -> bool {
        self.rmt_tx != 0 || self.rmt_rx != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn sample() -> ChipDef {
        ChipDef {
            input_only: 1 << 4,
            flash: (1 << 11) | (1 << 12),
            strapping: 1 << 2,
            rmt_tx: 0b11,
            rmt_rx: 0b1100,
            adc1: 1 << 4,
            adc2: 0,
            description: StrId(0),
            wokwi_board: StrId(1),
            target: StrId(2),
            rmt_base_mhz: 80,
            is_xtensa: false,
            pin_count: 22,
            i2c_count: 1,
            spi_count: 1,
            uart_count: 2,
            ledc_timers: 4,
            ledc_channels: 6,
            ledc_max_duty_bits: 14,
            pcnt_units: 0,
        }
    }

    #[test]
    fn chip_def_is_copy() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<ChipDef>();
        let _ = size_of::<ChipDef>();
    }

    #[test]
    fn chip_masks_and_gates_follow_the_fields() {
        let chip = sample();
        assert!(chip.input_only_mask().contains(super::super::pins::Pin(4)));
        assert!(chip.flash_mask().contains(super::super::pins::Pin(12)));
        assert!(chip.strapping_mask().contains(super::super::pins::Pin(2)));
        assert_eq!(chip.rmt_tx_mask().bits(), 0b11);
        assert_eq!(chip.rmt_rx_mask().bits(), 0b1100);
        assert_eq!(chip.adc1_mask().bits(), 1 << 4);
        assert_eq!(chip.adc2_mask().bits(), 0);
        assert!(chip.has_adc());
        assert!(chip.has_ledc());
        assert!(!chip.has_pcnt());
        assert!(chip.has_rmt());

        let bare = ChipDef {
            rmt_tx: 0,
            rmt_rx: 0,
            adc1: 0,
            adc2: 0,
            ledc_channels: 0,
            pcnt_units: 0,
            ..chip
        };
        assert!(!bare.has_adc());
        assert!(!bare.has_ledc());
        assert!(!bare.has_pcnt());
        assert!(!bare.has_rmt());
        let copied = chip;
        assert_eq!(copied, sample());
    }
}
