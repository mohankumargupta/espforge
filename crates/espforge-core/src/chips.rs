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

use crate::catalogue::{
    CHIP_DEFS, CHIP_DESCRIPTIONS, CHIP_HAS_LEDC, CHIP_HAS_RMT, CHIP_HAS_USB_JTAG, CHIP_HAS_WIFI,
    CHIP_NAMES, CHIP_PERIPHERALS, CHIP_TARGETS, CHIP_WOKWI_BOARDS,
};
use crate::chip::ChipDef;
use crate::chips_model::{AdcCaps, LedcCaps, PinCaps, RmtCaps};

/// The chip slot tables a catalogue `slot` may name.
pub use crate::schema::SLOT_TABLES;

fn index_of(name: &str) -> Option<usize> {
    CHIP_NAMES.iter().position(|known| *known == name)
}

/// Every chip name in catalogue order.
pub fn names() -> &'static [&'static str] {
    CHIP_NAMES
}

/// Every chip definition in catalogue order, parallel to [`names`].
pub fn defs() -> &'static [ChipDef] {
    CHIP_DEFS
}

/// The definition for `chip`, if espforge supports it.
pub fn def(chip: &str) -> Option<&'static ChipDef> {
    let index = index_of(chip)?;
    CHIP_DEFS.get(index)
}

/// The catalogue entry for `name`, if the catalogue declares it.
pub fn get(name: &str) -> Option<&'static ChipDef> {
    def(name)
}

/// The pin table for `chip`, if espforge has one.
pub fn caps(chip: &str) -> Option<PinCaps> {
    let def = def(chip)?;
    let bits = |mask: u64| -> Vec<u8> {
        (0..def.pin_count)
            .filter(|pin| mask & (1u64 << pin) != 0)
            .collect()
    };
    Some(PinCaps {
        pins: def.pin_count,
        input_only: bits(def.input_only),
        flash: bits(def.flash),
        strapping: bits(def.strapping),
    })
}

/// A one-line summary of a chip.
pub fn description(name: &str) -> Option<&'static str> {
    let index = index_of(name)?;
    CHIP_DESCRIPTIONS.get(index).copied()
}

/// The Wokwi board id whose pinout matches this chip.
pub fn wokwi_board(name: &str) -> Option<&'static str> {
    let index = index_of(name)?;
    CHIP_WOKWI_BOARDS.get(index).copied()
}

/// Whether the chip uses the Tensilica Xtensa ISA.
pub fn is_xtensa(name: &str) -> bool {
    def(name).is_some_and(|def| def.is_xtensa)
}

/// The Rust target triple for the chip.
pub fn target(name: &str) -> Option<&'static str> {
    let index = index_of(name)?;
    CHIP_TARGETS.get(index).copied()
}

/// The LEDC table for `chip`, when the chip has LEDC and verified numbers.
pub fn ledc_caps(chip: &str) -> Option<LedcCaps> {
    if !has_ledc(chip) {
        return None;
    }
    let def = def(chip)?;
    if def.ledc_channels == 0 {
        return None;
    }
    Some(LedcCaps {
        timers: def.ledc_timers,
        channels: def.ledc_channels,
        max_duty_bits: def.ledc_max_duty_bits,
    })
}

/// The PCNT unit count, when verified.
pub fn pcnt_units(chip: &str) -> Option<u8> {
    let def = def(chip)?;
    (def.pcnt_units > 0).then_some(def.pcnt_units)
}

/// The RMT table for `chip`, when the catalogue has verified channels.
pub fn rmt_caps(chip: &str) -> Option<RmtCaps> {
    let def = def(chip)?;
    if !def.has_rmt() {
        return None;
    }
    let bits = |mask: u64| -> Vec<u8> {
        (0..64u8)
            .filter(|channel| mask & (1u64 << channel) != 0)
            .collect()
    };
    Some(RmtCaps {
        tx_channels: bits(def.rmt_tx),
        rx_channels: bits(def.rmt_rx),
        base_mhz: u32::from(def.rmt_base_mhz),
    })
}

/// The ADC analog pin tables for `chip`, when the catalogue has verified them.
pub fn adc_caps(chip: &str) -> Option<AdcCaps> {
    let def = def(chip)?;
    if !def.has_adc() {
        return None;
    }
    let bits =
        |mask: u64| -> Vec<u8> { (0..64u8).filter(|pin| mask & (1u64 << pin) != 0).collect() };
    Some(AdcCaps {
        adc1: bits(def.adc1),
        adc2: bits(def.adc2),
    })
}

/// The carrier high/low ticks `esp-hal` wants, or `None` when unrepresentable.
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

/// The slot numbers `table` names on `chip`.
pub fn slot_table(chip: &str, table: &str) -> Option<Vec<u8>> {
    match table {
        "ledc_timers" => Some((0..ledc_caps(chip)?.timers).collect()),
        "ledc_channels" => Some((0..ledc_caps(chip)?.channels).collect()),
        "pcnt_units" => Some((0..pcnt_units(chip)?).collect()),
        "rmt_tx_channels" => Some(rmt_caps(chip)?.tx_channels),
        "rmt_rx_channels" => Some(rmt_caps(chip)?.rx_channels),
        _ => None,
    }
}

/// Every chip `esp-metadata-generated` knows, by name.
pub fn supported_chips() -> Vec<&'static str> {
    SUPPORTED_CHIPS.to_vec()
}

/// The chips to offer in prompts: everything known except `NOT_YET_SUPPORTED`.
pub fn offered_chips() -> Vec<&'static str> {
    supported_chips()
        .into_iter()
        .filter(|c| !NOT_YET_SUPPORTED.contains(c))
        .collect()
}

pub fn is_supported_chip(name: &str) -> bool {
    SUPPORTED_CHIPS.contains(&name)
}

/// Why `name` cannot be the target of a project, or nothing when it can.
pub fn check_chip(name: &str) -> Result<(), String> {
    if NOT_YET_SUPPORTED.contains(&name) {
        return Err(format!(
            "chip \"{name}\" is known to esp-metadata but not supported by espforge yet (expected one of: {})",
            offered_chips().join(", ")
        ));
    }
    if !is_supported_chip(name) {
        return Err(format!(
            "unknown chip \"{name}\" for --chip (expected one of: {})",
            supported_chips().join(", ")
        ));
    }
    Ok(())
}

/// Whether the chip has the Wi-Fi radio block.
pub fn has_wifi(name: &str) -> bool {
    index_of(name).is_some_and(|index| CHIP_HAS_WIFI[index])
}

/// Whether the chip has an RMT block in `esp-metadata`.
pub fn has_rmt(name: &str) -> bool {
    index_of(name).is_some_and(|index| CHIP_HAS_RMT[index])
}

/// Whether the chip has an LEDC block in `esp-metadata`.
pub fn has_ledc(name: &str) -> bool {
    index_of(name).is_some_and(|index| CHIP_HAS_LEDC[index])
}

/// Whether the chip has the named peripheral block (`I2S0`, `DMA_CH0`).
pub fn has_peripheral(chip: &str, name: &str) -> bool {
    let Some(index) = index_of(chip) else {
        return false;
    };
    let suffix = name.to_ascii_lowercase();
    CHIP_PERIPHERALS
        .get(index)
        .is_some_and(|list| list.contains(&suffix.as_str()))
}

fn count_symbol(chip: &str, suffix: &str) -> usize {
    let Some(index) = index_of(chip) else {
        return 0;
    };
    CHIP_PERIPHERALS.get(index).map_or(0, |list| {
        list.iter().filter(|symbol| **symbol == suffix).count()
    })
}

/// How many I2C controllers the chip has.
pub fn i2c_instances(chip: &str) -> usize {
    count_symbol(chip, "i2c0") + count_symbol(chip, "i2c1")
}

/// How many UART ports the chip has.
pub fn uart_instances(chip: &str) -> usize {
    count_symbol(chip, "uart0") + count_symbol(chip, "uart1") + count_symbol(chip, "uart2")
}

/// How many general-purpose SPI controllers the chip has.
pub fn spi_instances(chip: &str) -> usize {
    count_symbol(chip, "spi2") + count_symbol(chip, "spi3")
}

/// Whether the chip has the built-in USB-Serial-JTAG peripheral.
pub fn has_usb_serial_jtag(chip: &str) -> bool {
    index_of(chip).is_some_and(|index| CHIP_HAS_USB_JTAG[index])
}
