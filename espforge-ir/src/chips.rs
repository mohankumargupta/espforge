//! Chip facts: the data types and the questions `esp-metadata-generated` can
//! answer itself.
//!
//! The catalogue text (`chips.kdl`) and its KDL parser live in
//! `espforge-schema`; this module owns the shapes a parsed catalogue produces
//! ([`ChipMeta`], projected into the `Copy` [`ChipDef`]) and every query that
//! needs no parser: controller counts, block presence and the USB-Serial-JTAG
//! gate are symbols in `esp-metadata`, so a new part is right without editing
//! a hand-kept table.
//!
//! The functions that read the parsed catalogue (`defs`, `def`, `caps`,
//! `ledc_caps`, `rmt_caps`, `slot_table`, `description`) stay in
//! `espforge-schema::chips`, next to the KDL loader they read.

/// Chips `esp-metadata-generated` knows about that espforge has no template
/// or Wokwi board for yet. Remove an entry once it is supported.
pub const NOT_YET_SUPPORTED: [&str; 1] = ["esp32p4"];

/// One chip's pin facts, borrowed from the static catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinCaps {
    /// How many pins the chip has: valid pin numbers are `0 .. pins`.
    pub pins: u8,
    /// Pins with no output driver: usable as inputs only.
    pub input_only: &'static [u8],
    /// Pins wired to the SPI flash or PSRAM bus. Never usable by application
    /// code: driving one corrupts the bus the CPU executes from.
    pub flash: &'static [u8],
    /// Pins whose level at reset selects a boot mode. Usable, but a warning,
    /// because an external driver can change how the chip boots.
    pub strapping: &'static [u8],
}

/// The RMT channels a chip exposes, and the clock their pulse lengths are
/// counted against.
///
/// `tx_channels` and `rx_channels` are the **channel numbers** `esp-hal`
/// exposes, not indices into a per-direction pool. On `esp32` and `esp32s2`
/// the same numbers appear in both lists because every channel can do either
/// direction; on the others the two lists are disjoint. A caller must claim
/// the number itself, never `(number, direction)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmtCaps {
    pub tx_channels: &'static [u8],
    pub rx_channels: &'static [u8],
    /// The RMT source clock in MHz: 80 on every supported chip but `esp32h2`.
    pub base_mhz: u32,
}

/// The LEDC (PWM) blocks a chip exposes.
///
/// Every supported chip has four low-speed timers; the channel count and the
/// widest duty resolution are what differ. `max_duty_bits` is the hardware
/// ceiling, not the range the catalogue offers (`5bit`..`14bit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedcCaps {
    pub timers: u8,
    pub channels: u8,
    pub max_duty_bits: u8,
}

/// Everything espforge decides itself about one chip.
#[derive(Debug, Clone, Copy)]
pub struct ChipDef {
    /// Chip id as ESPF spells it (`esp32c3`).
    pub name: &'static str,
    /// One line for prompts and `doctor`.
    pub description: &'static str,
    /// The pin table, consulted when a pin is claimed.
    pub pins: PinCaps,
    /// The Wokwi board id whose pinout matches this chip.
    pub wokwi_board: &'static str,
    /// The verifiable RMT channels, or `None` where the map is unverified.
    pub rmt: Option<RmtCaps>,
    /// The LEDC table, or `None` where the chip has no block or no verified
    /// numbers.
    pub ledc: Option<LedcCaps>,
    /// The PCNT units, or `None` where the count is unverified or absent.
    pub pcnt_units: Option<u8>,
}

impl ChipDef {
    /// The `esp-metadata-generated` entry this definition describes.
    pub fn metadata(&self) -> Option<esp_metadata_generated::Chip> {
        chip_config(self.name)
    }

    /// Whether the chip uses the Tensilica Xtensa ISA.
    pub fn is_xtensa(&self) -> bool {
        self.metadata().is_some_and(|chip| chip.is_xtensa())
    }

    /// The Rust target triple `esp-metadata-generated` assigns the chip.
    pub fn target(&self) -> Option<&'static str> {
        self.metadata().map(|chip| chip.target())
    }
}

/// One catalogue entry as the KDL loader produces it: owned, so a parsed
/// catalogue is a plain `Vec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipMeta {
    /// Chip id as ESPF spells it (`esp32c3`).
    pub name: String,
    /// One line for prompts and `doctor`.
    pub description: String,
    /// The Wokwi board id whose pinout matches this chip.
    pub wokwi_board: String,
    /// The pin table, consulted when a pin is claimed.
    pub pins: ChipPins,
    /// The LEDC table, or `None` where the chip has no block or no verified
    /// numbers.
    pub ledc: Option<LedcCaps>,
    /// The verifiable RMT channels, or `None` where the map is unverified.
    pub rmt: Option<ChipRmt>,
    /// The PCNT units, or `None` where the count is unverified or absent.
    pub pcnt_units: Option<u8>,
}

/// The owned pin table a parsed catalogue carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipPins {
    /// How many pins the chip has: valid pin numbers are `0 .. pins`.
    pub pins: u8,
    /// Pins with no output driver: usable as inputs only.
    pub input_only: Vec<u8>,
    /// Pins wired to the SPI flash or PSRAM bus.
    pub flash: Vec<u8>,
    /// Pins whose level at reset selects a boot mode.
    pub strapping: Vec<u8>,
}

/// The owned RMT table a parsed catalogue carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipRmt {
    pub tx_channels: Vec<u8>,
    pub rx_channels: Vec<u8>,
    pub base_mhz: u32,
}

/// Project one catalogue entry onto the shape consumers read.
///
/// The projection borrows the catalogue's static strings and pin lists, so a
/// [`ChipDef`] stays `Copy` and no lookup allocates.
pub fn project(meta: &'static ChipMeta) -> ChipDef {
    ChipDef {
        name: &meta.name,
        description: &meta.description,
        pins: PinCaps {
            pins: meta.pins.pins,
            input_only: &meta.pins.input_only,
            flash: &meta.pins.flash,
            strapping: &meta.pins.strapping,
        },
        wokwi_board: &meta.wokwi_board,
        rmt: meta.rmt.as_ref().map(|rmt| RmtCaps {
            tx_channels: &rmt.tx_channels,
            rx_channels: &rmt.rx_channels,
            base_mhz: rmt.base_mhz,
        }),
        ledc: meta.ledc,
        pcnt_units: meta.pcnt_units,
    }
}

/// The chip slot tables a catalogue `slot` may name.
///
/// `espforge-schema` validates the name against its own copy of this list (it
/// cannot reach this crate), and `the_slot_tables_match_the_schema` keeps the
/// two identical.
pub const SLOT_TABLES: &[&str] = &["ledc_timers", "ledc_channels", "pcnt_units"];

/// The metadata entry for a chip name, if the catalog knows it.
pub(crate) fn chip_config(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|c| c.name() == name)
}

/// Every chip `esp-metadata-generated` knows, by name.
pub fn supported_chips() -> Vec<&'static str> {
    esp_metadata_generated::Chip::iter()
        .map(|c| c.name())
        .collect()
}

/// The chips to offer in prompts: everything known except
/// [`NOT_YET_SUPPORTED`].
pub fn offered_chips() -> Vec<&'static str> {
    supported_chips()
        .into_iter()
        .filter(|c| !NOT_YET_SUPPORTED.contains(c))
        .collect()
}

pub fn is_supported_chip(name: &str) -> bool {
    chip_config(name).is_some()
}

/// Why `name` cannot be the target of a project, or nothing when it can.
///
/// `--chip` and the `new` prompt both ask here, so a chip that
/// `esp-metadata-generated` knows but espforge has no template or Wokwi board
/// for ([`NOT_YET_SUPPORTED`]) is refused with that reason instead of being
/// accepted and discovered much later, by `build`.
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

/// The name `doctor` prints for a chip id: `esp32c3` becomes `ESP32-C3`.
pub fn display_name(chip: &str) -> String {
    match chip.strip_prefix("esp32") {
        Some(rest) if !rest.is_empty() => format!("ESP32-{}", rest.to_uppercase()),
        _ => chip.to_uppercase(),
    }
}

/// Whether the chip has the Wi-Fi radio block.
///
/// The answer is a symbol in `esp-metadata`'s per-chip data (`soc_has_wifi`),
/// so a new chip is right without editing this file — which is why `<wifi>`
/// has no `compatible` chip list. A name the catalog does not know has no
/// radio rather than panicking: the chip name itself is validated elsewhere.
pub fn has_wifi(name: &str) -> bool {
    chip_config(name).is_some_and(|chip| chip.contains("soc_has_wifi"))
}

/// Whether the chip has an RMT (remote control transceiver) block.
///
/// Read from `esp-metadata`'s per-chip data (`soc_has_rmt`), like
/// [`has_wifi`]: a name the catalog does not know has no RMT rather than
/// panicking, because the chip name itself is validated elsewhere.
pub fn has_rmt(name: &str) -> bool {
    chip_config(name).is_some_and(|chip| chip.contains("soc_has_rmt"))
}

/// Whether the chip has the LEDC (LED PWM) block.
///
/// Read from `esp-metadata`'s `soc_has_ledc` symbol, like [`has_wifi`]: a name
/// the catalog does not know has no LEDC rather than panicking.
pub fn has_ledc(name: &str) -> bool {
    chip_config(name).is_some_and(|chip| chip.contains("soc_has_ledc"))
}

/// Whether the chip has the named peripheral block (`I2S0`, `DMA_CH0`).
///
/// Read from `esp-metadata`'s `soc_has_<name>` symbol, like [`has_wifi`] and
/// [`has_rmt`]: `<reserve>` uses it to refuse a name no element could build on
/// this chip instead of letting it reach `generated.rs`. A name the catalog
/// does not know has no peripheral rather than panicking.
pub fn has_peripheral(chip: &str, name: &str) -> bool {
    let symbol = format!("soc_has_{}", name.to_ascii_lowercase());
    chip_config(chip).is_some_and(|chip| chip.contains(&symbol))
}

/// How many of `symbols` `esp-metadata` reports for `chip`.
fn count(chip: &str, symbols: &[&str]) -> usize {
    chip_config(chip).map_or(0, |c| {
        symbols.iter().filter(|symbol| c.contains(symbol)).count()
    })
}

/// How many I2C controllers the chip has.
///
/// Read from `esp-metadata`'s `soc_has_i2c0`/`soc_has_i2c1` symbols rather
/// than hand-kept, so a new single-controller part is right without editing
/// this file.
pub fn i2c_instances(chip: &str) -> usize {
    count(chip, &["soc_has_i2c0", "soc_has_i2c1"])
}

/// How many UART ports the chip has.
///
/// `soc_has_uart0..=soc_has_uart2`: `esp32s2` and the single-UART entries are
/// two-port parts, not three.
pub fn uart_instances(chip: &str) -> usize {
    count(chip, &["soc_has_uart0", "soc_has_uart1", "soc_has_uart2"])
}

/// How many general-purpose SPI controllers the chip has, counting from
/// `SPI2`: `SPI0`/`SPI1` are the flash bus.
pub fn spi_instances(chip: &str) -> usize {
    count(chip, &["soc_has_spi2", "soc_has_spi3"])
}

/// Whether the chip has the built-in USB-Serial-JTAG peripheral.
///
/// `usb_serial_jtag_driver_supported` is `esp-metadata`'s answer, so this no
/// longer hand-keeps a list that missed `esp32c61` and `esp32s31`.
pub fn has_usb_serial_jtag(chip: &str) -> bool {
    chip_config(chip).is_some_and(|chip| chip.contains("usb_serial_jtag_driver_supported"))
}
