//! Chip facts used by validation and emission: one catalogue, projected here.
//!
//! The data lives in `espforge-schema/src/chips.kdl`, one `chip` block per
//! part; this module projects it onto [`ChipDef`] and answers the questions the
//! catalogue cannot. Adding a chip means one data block there and removing its
//! name from [`NOT_YET_SUPPORTED`]; every consumer (pin checks, `doctor`,
//! `wokwi`) iterates [`defs`] rather than repeating a list.
//!
//! Controller counts, the USB-Serial-JTAG gate and block presence are **not**
//! in the catalogue: `esp-metadata-generated` names each instance
//! (`soc_has_uart2`, `soc_has_spi3`, …), so they are read from it. A new chip
//! with a third UART is right without editing either file.
//!
//! `the_tables_agree_with_esp_metadata` is what keeps the catalogue honest: it
//! compares every block with `esp-metadata-generated`.

use std::sync::LazyLock;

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

/// One catalogue entry projected onto the shape this crate serves.
///
/// The projection borrows the catalogue's static strings and pin lists, so a
/// [`ChipDef`] stays `Copy` and no lookup allocates.
fn project(meta: &'static espforge_schema::chips::ChipMeta) -> ChipDef {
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
        ledc: meta.ledc.map(|ledc| LedcCaps {
            timers: ledc.timers,
            channels: ledc.channels,
            max_duty_bits: ledc.max_duty_bits,
        }),
        pcnt_units: meta.pcnt_units,
    }
}

/// The metadata entry for a chip name, if the catalog knows it.
fn chip_config(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|c| c.name() == name)
}

/// Every chip espforge has a definition for.
pub fn defs() -> &'static [ChipDef] {
    static DEFS: LazyLock<Vec<ChipDef>> =
        LazyLock::new(|| espforge_schema::chips::all().iter().map(project).collect());
    &DEFS
}

/// The definition for `chip`, if espforge supports it.
pub fn def(chip: &str) -> Option<&'static ChipDef> {
    defs().iter().find(|def| def.name == chip)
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
/// A chip `esp-metadata` says has LEDC but the catalogue does not describe is
/// refused with the same gate as a chip without the block: a guessed channel
/// count compiles and fails on hardware. `esp32s31` is the one deliberate
/// `None` today.
pub fn ledc_caps(chip: &str) -> Option<LedcCaps> {
    if !has_ledc(chip) {
        return None;
    }
    def(chip).and_then(|def| def.ledc)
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
/// Every table is answered by the chip's catalogue entry through [`ledc_caps`]:
/// a chip whose counts nobody checked has no table, because a guessed number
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
/// The number is the catalogue's `pcnt units`: esp-idf's
/// `SOC_PCNT_UNITS_PER_GROUP` counts `esp32` as two groups of four and
/// `esp32c5`/`c6`/`h2`/`s2`/`s3` as one. A chip with no block (`esp32c2`,
/// `esp32c3`, `esp32c61`), whose driver is off (`esp32p4`), or with no verified
/// count (`esp32s31`) has no `pcnt` block in the catalogue, because a guessed
/// count compiles and fails on hardware.
fn pcnt_units(chip: &str) -> Option<u8> {
    def(chip).and_then(|def| def.pcnt_units)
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
/// Every chip the catalogue knows is described there, including the ones that
/// deliberately have no answer: a new chip must be added with its channels
/// checked against `esp-metadata`, instead of silently inheriting another
/// chip's table. `esp32c5`, `esp32s31` and `esp32p4` advertise RMT in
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
        for def in defs() {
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

    /// The number `esp-metadata` reports for a value symbol such as
    /// `ledc_channel_count="6"`.
    fn metadata_value(chip: esp_metadata_generated::Chip, name: &str) -> Option<u8> {
        let prefix = format!("{name}=\"");
        chip.all_symbols()
            .iter()
            .find_map(|symbol| symbol.strip_prefix(prefix.as_str()))
            .and_then(|rest| rest.strip_suffix('"'))
            .and_then(|digits| digits.parse().ok())
    }

    /// The pin numbers `chip` restricts with `limitation`, in pin order.
    fn metadata_pins(chip: esp_metadata_generated::Chip, limitation: &str) -> Vec<u8> {
        let mut pins: Vec<u8> = chip
            .pins()
            .iter()
            .filter(|info| info.limitations.contains(&limitation))
            .map(|info| info.pin as u8)
            .collect();
        pins.sort_unstable();
        pins
    }

    /// Phase H's entry gate, kept as a standing check: the catalogue must be
    /// exactly what `esp-metadata-generated` reports, or it is not worth
    /// having — data that is wrong is worse than data that is scattered.
    ///
    /// The cross-check is by pin *set*, not by the literal in `chips.kdl`, so a
    /// regenerated table that gains or loses a restriction fails here.
    #[test]
    fn the_tables_agree_with_esp_metadata() {
        fn compare(
            problems: &mut Vec<String>,
            name: &str,
            field: &str,
            ours: String,
            theirs: String,
        ) {
            if ours != theirs {
                problems.push(format!("{name}.{field}: table {ours} vs metadata {theirs}"));
            }
        }
        let mut problems: Vec<String> = Vec::new();

        for def in defs() {
            let Some(chip) = chip_config(def.name) else {
                problems.push(format!(
                    "{}.metadata: chip not known to esp-metadata",
                    def.name
                ));
                continue;
            };
            let name = def.name;
            let total = chip
                .pins()
                .iter()
                .map(|info| info.pin as u8 + 1)
                .max()
                .unwrap_or(0);
            compare(
                &mut problems,
                name,
                "pins",
                def.pins.pins.to_string(),
                total.to_string(),
            );
            compare(
                &mut problems,
                name,
                "input_only",
                format!("{:?}", def.pins.input_only),
                format!("{:?}", metadata_pins(chip, "input_only")),
            );
            compare(
                &mut problems,
                name,
                "strapping",
                format!("{:?}", def.pins.strapping),
                format!("{:?}", metadata_pins(chip, "strapping")),
            );
            // A pin counts as flash-reserved when any of the four bus
            // restrictions names it: esp-metadata splits flash from PSRAM, and
            // driving either corrupts the bus the CPU executes from.
            let mut flash: Vec<u8> = chip
                .pins()
                .iter()
                .filter(|info| {
                    info.limitations.iter().any(|limitation| {
                        matches!(
                            *limitation,
                            "spi_flash" | "spi_psram" | "octal_flash" | "octal_psram"
                        )
                    })
                })
                .map(|info| info.pin as u8)
                .collect();
            flash.sort_unstable();
            compare(
                &mut problems,
                name,
                "flash",
                format!("{:?}", def.pins.flash),
                format!("{flash:?}"),
            );
            // `esp32p4` has the block but no `ledc_channel_count` symbol, so
            // there is nothing to compare and the catalogue keeps esp-hal's
            // number; every chip the symbol describes is checked.
            if let Some(theirs) = metadata_value(chip, "ledc_channel_count") {
                compare(
                    &mut problems,
                    name,
                    "ledc_channels",
                    ledc_caps(name).map_or("none".into(), |caps| caps.channels.to_string()),
                    theirs.to_string(),
                );
            }
        }

        assert!(
            problems.is_empty(),
            "chips.rs disagrees with esp-metadata-generated:\n  {}",
            problems.join("\n  ")
        );
    }

    /// Every chip `esp-metadata` knows has a catalogue block, so a new part is
    /// never silently missing from [`defs`].
    #[test]
    fn every_metadata_chip_has_a_catalogue_block() {
        let mut catalogued: Vec<&str> = defs().iter().map(|def| def.name).collect();
        catalogued.sort_unstable();
        let mut known = supported_chips();
        known.sort_unstable();
        assert_eq!(catalogued, known);
    }

    /// The PCNT count is only there where the block exists: a number without
    /// the peripheral would be a table no hardware can honour.
    #[test]
    fn every_pcnt_count_has_a_block() {
        for chip in offered_chips() {
            if def(chip).and_then(|def| def.pcnt_units).is_some() {
                assert!(has_peripheral(chip, "PCNT"), "{chip}");
            }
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
