//! Chip facts used by validation and emission: one table, plus the questions
//! `esp-metadata-generated` can answer itself.
//!
//! A chip that espforge supports is one [`ChipDef`] here: its pin table, its
//! Wokwi board, its RMT channels and its blurb. Adding a chip means adding an
//! entry and removing its name from [`NOT_YET_SUPPORTED`]; every consumer
//! (pin checks, `doctor`, `wokwi`) iterates [`defs`] rather than
//! repeating a list.
//!
//! Controller counts, the USB-Serial-JTAG gate and the radio/RMT presence are
//! **not** in the table: `esp-metadata-generated` names each instance
//! (`soc_has_uart2`, `soc_has_spi3`, …), so they are read from it. A new chip
//! with a third UART is right without editing this file.

/// Chips `esp-metadata-generated` knows about that espforge has no template
/// or Wokwi board for yet. Remove an entry once it is supported.
pub const NOT_YET_SUPPORTED: [&str; 1] = ["esp32p4"];

/// One chip's pin facts.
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

const CH_0_1: &[u8] = &[0, 1];
const CH_2_3: &[u8] = &[2, 3];
const CH_0_3: &[u8] = &[0, 1, 2, 3];
const CH_4_7: &[u8] = &[4, 5, 6, 7];
const CH_0_7: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7];

/// Wokwi's ESP32 DevKit board: the pinout Wokwi assumes when it has no board
/// dedicated to the chip.
const WOKWI_DEVKIT: &str = "board-esp32-devkit-c-v4";

/// The single chip registry.
///
/// The pin table is generated from `esp-metadata-generated` 0.5.3 (the per-chip
/// `pins` data it is itself generated from) and committed, because the crate
/// does not expose it at run time. `the_documented_pin_counts_match` keeps the
/// copy honest.
pub(crate) const CHIPS: &[ChipDef] = &[
    ChipDef {
        name: "esp32",
        description: "Xtensa dual-core, Wi-Fi + Bluetooth Classic/BLE",
        pins: PinCaps {
            pins: 40,
            input_only: &[34, 35, 36, 37, 38, 39],
            flash: &[6, 7, 8, 9, 10, 11, 16, 17],
            strapping: &[0, 2, 5, 12, 15],
        },
        wokwi_board: WOKWI_DEVKIT,
        rmt: Some(RmtCaps {
            tx_channels: CH_0_7,
            rx_channels: CH_0_7,
            base_mhz: 80,
        }),
    },
    ChipDef {
        name: "esp32c2",
        description: "RISC-V single-core, Wi-Fi 4 + BLE 5 (entry-level)",
        pins: PinCaps {
            pins: 21,
            input_only: &[],
            flash: &[11, 12, 13, 14, 15, 16, 17],
            strapping: &[8, 9],
        },
        wokwi_board: WOKWI_DEVKIT,
        rmt: None,
    },
    ChipDef {
        name: "esp32c3",
        description: "RISC-V single-core, Wi-Fi 4 + BLE 5",
        pins: PinCaps {
            pins: 22,
            input_only: &[],
            flash: &[11, 12, 13, 14, 15, 16, 17],
            strapping: &[2, 8, 9],
        },
        wokwi_board: "board-esp32-c3-devkitm-1",
        rmt: Some(RmtCaps {
            tx_channels: CH_0_1,
            rx_channels: CH_2_3,
            base_mhz: 80,
        }),
    },
    ChipDef {
        name: "esp32c5",
        description: "RISC-V single-core, dual-band Wi-Fi 6 + BLE 5 + 802.15.4",
        pins: PinCaps {
            pins: 29,
            input_only: &[],
            flash: &[15, 16, 17, 18, 19, 20, 21, 22],
            strapping: &[2, 3, 7, 25, 26, 27, 28],
        },
        wokwi_board: WOKWI_DEVKIT,
        // Advertised by esp-metadata, but the channel map is unverified: a
        // wrong table compiles and fails on hardware.
        rmt: None,
    },
    ChipDef {
        name: "esp32c6",
        description: "RISC-V single-core, Wi-Fi 6 + BLE 5 + 802.15.4",
        pins: PinCaps {
            pins: 31,
            input_only: &[],
            flash: &[24, 25, 26, 27, 28, 29, 30],
            strapping: &[4, 5, 8, 9, 15],
        },
        wokwi_board: "board-esp32-c6-devkitc-1",
        rmt: Some(RmtCaps {
            tx_channels: CH_0_1,
            rx_channels: CH_2_3,
            base_mhz: 80,
        }),
    },
    ChipDef {
        name: "esp32c61",
        description: "RISC-V single-core, Wi-Fi 6 + BLE 5 + 802.15.4",
        pins: PinCaps {
            pins: 30,
            input_only: &[],
            flash: &[14, 15, 16, 17, 18, 19, 20, 21],
            strapping: &[3, 4, 7, 8, 9],
        },
        wokwi_board: WOKWI_DEVKIT,
        rmt: None,
    },
    ChipDef {
        name: "esp32h2",
        description: "RISC-V single-core, BLE 5 + 802.15.4 (no Wi-Fi)",
        pins: PinCaps {
            pins: 28,
            input_only: &[],
            flash: &[6, 7],
            strapping: &[8, 9, 25],
        },
        wokwi_board: "board-esp32-h2-devkitm-1",
        // ESP32-H2's default RMT source is XTAL, a 32MHz crystal.
        rmt: Some(RmtCaps {
            tx_channels: CH_0_1,
            rx_channels: CH_2_3,
            base_mhz: 32,
        }),
    },
    ChipDef {
        name: "esp32p4",
        description: "RISC-V dual-core, Wi-Fi 6 + BLE 5 + Ethernet (not supported yet)",
        pins: PinCaps {
            pins: 55,
            input_only: &[],
            flash: &[],
            strapping: &[32, 33, 34, 35, 36, 37, 38],
        },
        wokwi_board: WOKWI_DEVKIT,
        // Advertised by esp-metadata, but the channel map is unverified.
        rmt: None,
    },
    ChipDef {
        name: "esp32s2",
        description: "Xtensa single-core, Wi-Fi 4, USB-OTG",
        pins: PinCaps {
            pins: 47,
            input_only: &[],
            flash: &[26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37],
            strapping: &[0, 45, 46],
        },
        wokwi_board: "board-esp32-s2-devkitm-1",
        rmt: Some(RmtCaps {
            tx_channels: CH_0_3,
            rx_channels: CH_0_3,
            base_mhz: 80,
        }),
    },
    ChipDef {
        name: "esp32s3",
        description: "Xtensa dual-core, Wi-Fi 4 + BLE 5, USB-OTG",
        pins: PinCaps {
            pins: 49,
            input_only: &[],
            flash: &[26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37],
            strapping: &[0, 3, 45, 46],
        },
        wokwi_board: "board-esp32-s3-devkitc-1",
        rmt: Some(RmtCaps {
            tx_channels: CH_0_3,
            rx_channels: CH_4_7,
            base_mhz: 80,
        }),
    },
    ChipDef {
        name: "esp32s31",
        description: "RISC-V dual-core, Wi-Fi 6 + BLE 5.4 + 802.15.4 + Ethernet",
        pins: PinCaps {
            pins: 62,
            input_only: &[],
            flash: &[26, 27, 28, 30, 31, 32],
            strapping: &[27, 28, 36, 37, 38, 39, 40, 60, 61],
        },
        wokwi_board: WOKWI_DEVKIT,
        // Advertised by esp-metadata, but the channel map is unverified.
        rmt: None,
    },
];

/// The metadata entry for a chip name, if the catalog knows it.
fn chip_config(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|c| c.name() == name)
}

/// Every chip espforge has a definition for.
pub fn defs() -> &'static [ChipDef] {
    CHIPS
}

/// The definition for `chip`, if espforge supports it.
pub fn def(chip: &str) -> Option<&'static ChipDef> {
    CHIPS.iter().find(|def| def.name == chip)
}

/// The pin table for `chip`, if espforge has one.
pub fn caps(chip: &str) -> Option<&'static PinCaps> {
    def(chip).map(|def| &def.pins)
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

/// A one-line summary of a chip, for prompts; `None` for a chip espforge has
/// no blurb for yet.
pub fn description(name: &str) -> Option<&'static str> {
    def(name).map(|def| def.description)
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

/// The LEDC table for `chip`, or `None` when espforge has no verified numbers.
///
/// A chip `esp-metadata` says has LEDC but this table does not describe is
/// refused with the same gate as a chip without the block: a guessed channel
/// count compiles and fails on hardware. `esp32s31` is the one deliberate
/// `None` today.
pub fn ledc_caps(chip: &str) -> Option<LedcCaps> {
    if !has_ledc(chip) {
        return None;
    }
    let (channels, max_duty_bits) = match chip {
        "esp32" => (8, 20),
        "esp32s2" | "esp32s3" | "esp32p4" => (8, 14),
        "esp32c2" | "esp32c3" | "esp32c5" | "esp32c6" | "esp32c61" | "esp32h2" => (6, 14),
        _ => return None,
    };
    Some(LedcCaps {
        timers: 4,
        channels,
        max_duty_bits,
    })
}

/// The chip slot tables a catalogue `slot` may name.
///
/// `espforge-schema` validates the name against its own copy of this list (it
/// cannot reach this crate), and `the_slot_tables_match_the_schema` keeps the
/// two identical.
pub const SLOT_TABLES: &[&str] = &["ledc_timers", "ledc_channels", "pcnt_units"];

/// The slot numbers `table` names on `chip`, or `None` when the chip's numbers
/// are unverified or the table is unknown.
///
/// Every table is answered by an explicit chip arm through [`ledc_caps`]: a
/// chip whose counts nobody checked has no table, because a guessed number
/// compiles and fails on hardware.
pub fn slot_table(chip: &str, table: &str) -> Option<Vec<u8>> {
    match table {
        "ledc_timers" => Some((0..ledc_caps(chip)?.timers).collect()),
        "ledc_channels" => Some((0..ledc_caps(chip)?.channels).collect()),
        "pcnt_units" => Some((0..pcnt_units(chip)?).collect()),
        _ => None,
    }
}

/// The PCNT units a chip exposes, or `None` when the count is unverified.
///
/// esp-idf's `SOC_PCNT_UNITS_PER_GROUP`: `esp32` has two groups of four, and
/// `esp32c5`/`c6`/`h2`/`s2`/`s3` one group of four. Every other chip is `None`
/// on purpose: `esp32c2`, `esp32c3` and `esp32c61` have no PCNT block at all,
/// `esp32p4` has it with `pcnt_driver_supported` off, and `esp32s31` is
/// unverified. A guessed count compiles and fails on hardware.
fn pcnt_units(chip: &str) -> Option<u8> {
    match chip {
        "esp32" => Some(8),
        "esp32c5" | "esp32c6" | "esp32h2" | "esp32s2" | "esp32s3" => Some(4),
        _ => None,
    }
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

/// The RMT table for `chip`, or `None` when the chip has no verified RMT.
///
/// Every chip the catalog knows is defined above, including the ones that
/// deliberately have no answer: a new chip must be added here, with its
/// channels checked against `esp-metadata`, instead of silently inheriting
/// another chip's table. `esp32c5`, `esp32s31` and `esp32p4` advertise RMT in
/// `esp-metadata` but lose it until their channel map is verified — a wrong
/// table compiles and fails on hardware.
pub fn rmt_caps(chip: &str) -> Option<RmtCaps> {
    def(chip).and_then(|def| def.rmt)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The LEDC channel counts and resolution ceilings the catalogue's channel
    /// pool and `resolution` choices are read against.
    #[test]
    fn the_ledc_counts_follow_the_chip() {
        let c3 = ledc_caps("esp32c3").unwrap();
        assert_eq!((c3.timers, c3.channels, c3.max_duty_bits), (4, 6, 14));
        let s3 = ledc_caps("esp32s3").unwrap();
        assert_eq!((s3.timers, s3.channels, s3.max_duty_bits), (4, 8, 14));
        let esp32 = ledc_caps("esp32").unwrap();
        assert_eq!(esp32.max_duty_bits, 20);
        assert!(
            ledc_caps("esp32c2").is_some(),
            "c2 has LEDC, unlike its RMT"
        );
        assert!(
            !has_ledc("esp32c5") && !has_ledc("esp32c61"),
            "esp-metadata reports no LEDC block for c5/c61, so esp-hal has none"
        );
        assert!(ledc_caps("esp32c5").is_none());
        assert!(ledc_caps("nonesuch").is_none());
        assert!(
            ledc_caps("esp32s31").is_none(),
            "esp32s31 has no verified channel table yet"
        );
        for chip in offered_chips() {
            if let Some(caps) = ledc_caps(chip) {
                assert!((5..=caps.max_duty_bits).contains(&14) || caps.max_duty_bits >= 14);
                assert!(caps.channels >= 6 && caps.channels <= 8, "{chip}");
            }
        }
    }

    /// The gate `<wifi>` lowers through. h2 and p4 are the two chips
    /// `esp-metadata` reports without a radio, and they are the reason there is
    /// no `compatible` chip list in the schema.
    #[test]
    fn the_radio_follows_the_chip() {
        assert!(has_wifi("esp32c3"));
        assert!(has_wifi("esp32s3"));
        assert!(has_wifi("esp32"));
        assert!(!has_wifi("esp32h2"));
        assert!(!has_wifi("esp32p4"));
    }

    /// The controller counts the peripheral rules read: a single-I2C chip
    /// cannot be asked for `i2c1`, and a two-UART chip has no `UART2`.
    #[test]
    fn the_controller_counts_follow_the_chip() {
        assert_eq!(i2c_instances("esp32c3"), 1);
        assert_eq!(i2c_instances("esp32c6"), 1);
        assert_eq!(i2c_instances("esp32c61"), 1);
        assert_eq!(i2c_instances("esp32c5"), 1);
        assert_eq!(i2c_instances("esp32s3"), 2);
        assert_eq!(uart_instances("esp32c3"), 2);
        assert_eq!(uart_instances("esp32s2"), 2);
        assert_eq!(uart_instances("esp32c5"), 2);
        assert_eq!(uart_instances("esp32c61"), 3);
        assert_eq!(uart_instances("esp32s3"), 3);
        assert_eq!(spi_instances("esp32c3"), 1);
        assert_eq!(spi_instances("esp32s3"), 2);
        assert_eq!(spi_instances("esp32s2"), 2);
        assert_eq!(spi_instances("esp32"), 2);
    }

    /// `<reserve>` refuses a name no element could build on this chip.
    #[test]
    fn the_reservable_peripherals_follow_the_chip() {
        assert!(has_peripheral("esp32c3", "I2S0"));
        assert!(has_peripheral("esp32c3", "DMA_CH0"));
        assert!(has_peripheral("esp32c3", "TWAI0"));
        assert!(
            has_peripheral("esp32c3", "i2s0"),
            "the lookup is case-insensitive"
        );
        assert!(!has_peripheral("esp32c3", "I2S1"));
        assert!(!has_peripheral("esp32h2", "WIFI"));
        assert!(!has_peripheral("nonesuch", "I2S0"));
    }

    #[test]
    fn the_usb_serial_jtag_follows_the_chip() {
        assert!(has_usb_serial_jtag("esp32c3"));
        assert!(has_usb_serial_jtag("esp32c61"));
        assert!(has_usb_serial_jtag("esp32s31"));
        assert!(!has_usb_serial_jtag("esp32"));
        assert!(!has_usb_serial_jtag("esp32s2"));
    }

    #[test]
    fn an_unknown_chip_has_no_radio() {
        assert!(!has_wifi("nonesuch"));
        assert!(!is_supported_chip("nonesuch"));
        assert!(is_supported_chip("esp32c3"));
    }

    #[test]
    fn an_unknown_chip_is_refused_by_name() {
        let err = check_chip("nonesuch").unwrap_err();
        assert!(err.contains("unknown chip \"nonesuch\""), "{err}");
        assert!(check_chip("esp32c3").is_ok());
    }

    #[test]
    fn a_recognised_chip_espforge_cannot_build_is_refused_for_that_reason() {
        let err = check_chip(NOT_YET_SUPPORTED[0]).unwrap_err();
        assert!(err.contains("not supported by espforge yet"), "{err}");
        assert!(!err.contains("unknown chip"), "{err}");
    }

    #[test]
    fn the_rmt_gate_follows_the_chip() {
        assert!(!has_rmt("esp32c2"));
        assert!(!has_rmt("esp32c61"));
        assert!(has_rmt("esp32c3"));
        assert!(has_rmt("esp32s3"));
        assert!(has_rmt("esp32"));
        assert!(!has_rmt("nonesuch"));
    }

    /// The numbers a `slot table=".."` publishes, and the two ways a chip has
    /// none: no verified LEDC table (`esp32s31`), or no such table name.
    #[test]
    fn the_slot_tables_follow_the_chip() {
        assert_eq!(slot_table("esp32c3", "ledc_timers"), Some(vec![0, 1, 2, 3]));
        assert_eq!(
            slot_table("esp32c3", "ledc_channels"),
            Some((0..6).collect())
        );
        assert_eq!(
            slot_table("esp32s3", "ledc_channels"),
            Some((0..8).collect())
        );
        assert!(
            slot_table("esp32s31", "ledc_channels").is_none(),
            "esp32s31 has no verified channel table yet"
        );
        assert!(slot_table("nonesuch", "ledc_timers").is_none());
        assert!(
            slot_table("esp32c3", "counter_units").is_none(),
            "an unknown table is refused, not guessed"
        );
    }

    /// The PCNT unit counts: `esp32` has two groups of four, the `c5`/`c6`/
    /// `h2`/`s2`/`s3` family one, and the chips that lack the block (or whose
    /// driver is off) deliberately have no table.
    #[test]
    fn the_pcnt_units_follow_the_chip() {
        assert_eq!(slot_table("esp32", "pcnt_units"), Some((0..8).collect()));
        assert_eq!(slot_table("esp32c6", "pcnt_units"), Some((0..4).collect()));
        assert_eq!(slot_table("esp32s3", "pcnt_units"), Some((0..4).collect()));
        assert!(
            slot_table("esp32c3", "pcnt_units").is_none(),
            "esp32c3 has no PCNT block"
        );
        assert!(
            slot_table("esp32p4", "pcnt_units").is_none(),
            "esp32p4's PCNT driver is not supported"
        );
        assert!(
            slot_table("esp32s31", "pcnt_units").is_none(),
            "esp32s31 has no verified unit count yet"
        );
    }

    /// The parser validates `slot table=".."` against its own list; this crate
    /// implements the tables. A name added to one list and not the other would
    /// parse into a `None` table, so the lists are asserted equal.
    #[test]
    fn the_slot_tables_match_the_schema() {
        assert_eq!(espforge_schema::SLOT_TABLES, SLOT_TABLES);
    }

    /// `esp32h2` counts pulse lengths against a 32MHz crystal, not the 80MHz
    /// APB clock every other RMT-capable chip uses.
    #[test]
    fn the_rmt_source_clock_follows_the_chip() {
        assert_eq!(rmt_caps("esp32h2").unwrap().base_mhz, 32);
        assert_eq!(rmt_caps("esp32c3").unwrap().base_mhz, 80);
        assert_eq!(rmt_caps("esp32s3").unwrap().base_mhz, 80);
    }

    /// The TX/RX pools overlap exactly where `esp-hal` says they do: esp32 and
    /// esp32s2 let any channel do either direction.
    #[test]
    fn the_shared_channel_chips_are_recorded_as_shared() {
        for chip in ["esp32", "esp32s2"] {
            let caps = rmt_caps(chip).unwrap();
            assert_eq!(caps.tx_channels, caps.rx_channels, "{chip}");
        }
        let c3 = rmt_caps("esp32c3").unwrap();
        assert!(
            c3.tx_channels.iter().all(|tx| !c3.rx_channels.contains(tx)),
            "esp32c3's TX and RX pools are disjoint"
        );
    }

    #[test]
    fn every_rmt_answer_is_well_formed() {
        for chip in offered_chips() {
            match rmt_caps(chip) {
                Some(caps) => {
                    assert!(has_rmt(chip), "{chip} has caps but no RMT");
                    for channel in caps.tx_channels.iter().chain(caps.rx_channels) {
                        assert!(*channel < 8, "{chip} names channel {channel}");
                    }
                }
                None => assert!(
                    matches!(
                        chip,
                        "esp32c2" | "esp32c5" | "esp32c61" | "esp32p4" | "esp32s31"
                    ),
                    "{chip} has neither RMT caps nor a deliberate `None`"
                ),
            }
        }
    }

    #[test]
    fn every_offered_chip_has_a_description_and_a_definition() {
        for chip in offered_chips() {
            assert!(def(chip).is_some(), "no definition for `{chip}`");
            assert!(description(chip).is_some(), "no description for `{chip}`");
        }
    }

    /// Every chip espforge can target has a table, so a pin check is never
    /// silently skipped.
    #[test]
    fn every_offered_chip_has_a_table() {
        for chip in offered_chips() {
            assert!(caps(chip).is_some(), "no pin table for `{chip}`");
        }
    }

    /// A pin listed as special must exist on the chip.
    #[test]
    fn the_tables_are_self_consistent() {
        for def in CHIPS {
            assert!(def.pins.pins > 0, "{}", def.name);
            for &pin in def
                .pins
                .input_only
                .iter()
                .chain(def.pins.flash)
                .chain(def.pins.strapping)
            {
                assert!(
                    pin < def.pins.pins,
                    "{}: GPIO{pin} is outside GPIO0..GPIO{}",
                    def.name,
                    def.pins.pins - 1
                );
            }
        }
    }

    /// The pin counts this file documents, cross-checked against the table so a
    /// regenerated table that loses a pin is caught here.
    #[test]
    fn the_documented_pin_counts_match() {
        let expected = [
            ("esp32", 40),
            ("esp32c2", 21),
            ("esp32c3", 22),
            ("esp32c5", 29),
            ("esp32c6", 31),
            ("esp32c61", 30),
            ("esp32h2", 28),
            ("esp32p4", 55),
            ("esp32s2", 47),
            ("esp32s3", 49),
            ("esp32s31", 62),
        ];
        for (name, pins) in expected {
            assert_eq!(caps(name).expect(name).pins, pins, "{name}");
        }
    }

    /// `doctor` prints these names; a chip id with an unknown shape must not
    /// lose its suffix.
    #[test]
    fn the_display_names_are_the_datasheet_names() {
        assert_eq!(display_name("esp32"), "ESP32");
        assert_eq!(display_name("esp32c3"), "ESP32-C3");
        assert_eq!(display_name("esp32s31"), "ESP32-S31");
    }

    #[test]
    fn an_unknown_chip_has_no_table() {
        assert!(caps("nonesuch").is_none());
        assert!(def("nonesuch").is_none());
    }
}
