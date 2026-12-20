//! Physical chip definitions compiled into `.rodata`.
//!
//! Every `Chip` is `Copy`
//! and validated at build time against `esp-metadata-generated`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    pub name: &'static str,
    pub description: &'static str,
    pub target: &'static str,
    pub wokwi_board: &'static str,
    pub is_xtensa: bool,
    pub has_usb_jtag: bool,
    pub has_wifi: bool,
    pub pins: u8,
    pub input_only: u64,
    pub flash: u64,
    pub strapping: u64,
    pub i2c_count: u8,
    pub spi_count: u8,
    pub uart_count: u8,
    pub ledc_timers: u8,
    pub ledc_channels: u8,
    pub ledc_max_duty_bits: u8,
    pub pcnt_units: u8,
    pub rmt_tx: u64,
    pub rmt_rx: u64,
    pub rmt_base_mhz: u16,
    pub adc1: u64,
    pub adc2: u64,
}

impl Chip {
    #[inline]
    pub const fn has_pin(&self, pin: u8) -> bool {
        pin < self.pins && pin < 64
    }

    #[inline]
    pub const fn is_flash_pin(&self, pin: u8) -> bool {
        pin < 64 && (self.flash & (1u64 << pin)) != 0
    }

    #[inline]
    pub const fn is_input_only(&self, pin: u8) -> bool {
        pin < 64 && (self.input_only & (1u64 << pin)) != 0
    }

    #[inline]
    pub const fn is_strapping(&self, pin: u8) -> bool {
        pin < 64 && (self.strapping & (1u64 << pin)) != 0
    }
}

/// Generated at build time from `data/chips.kdl` + `esp-metadata-generated`.
pub mod generated {
    use super::Chip;
    include!(concat!(env!("OUT_DIR"), "/chips.rs"));
}

pub use generated::{CHIPS, NOT_YET_SUPPORTED, SUPPORTED_CHIPS};

pub fn find(name: &str) -> Option<&'static Chip> {
    CHIPS.iter().find(|c| c.name == name)
}

pub fn is_supported(name: &str) -> bool {
    SUPPORTED_CHIPS.contains(&name)
}


