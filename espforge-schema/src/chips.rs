//! The chip catalogue: one `chip` block per part espforge can target.
//!
//! The facts espforge decides itself live as data rather than as a Rust table:
//! the pin table, the Wokwi board, the description, the RMT channel map, the
//! LEDC numbers and the PCNT unit count. `espforge-elements` projects a
//! [`ChipMeta`] onto its `ChipDef` and keeps the questions
//! `esp-metadata-generated` can answer itself (instance counts, block
//! presence), so a new part is one block here.
//!
//! ```kdl
//! format_version 2
//! chip "esp32c3" {
//!     description "RISC-V single-core, Wi-Fi 4 + BLE 5"
//!     wokwi_board "board-esp32-c3-devkitm-1"
//!     pins total=22 flash="11,12,13,14,15,16,17" strapping="2,8,9"
//!     ledc timers=4 channels=6 max_duty_bits=14
//!     rmt tx="0,1" rx="2,3" base_mhz=80
//! }
//! ```
//!
//! An absent `ledc`, `rmt` or `pcnt` block is a deliberate "no verified table
//! yet", not an omission: a guessed number compiles and fails on hardware.
//! `espforge-elements`' `the_tables_agree_with_esp_metadata` is what keeps the
//! numbers honest, by comparing every block with `esp-metadata-generated`.

use std::sync::LazyLock;

use espforge_ir::chips::{ChipDef, ChipMeta, ChipPins, ChipRmt, LedcCaps};
use kdl::{KdlDocument, KdlNode};

use super::children;

/// The chip catalogue, embedded at compile time.
pub const CHIPS_KDL: &str = include_str!("chips.kdl");

/// The catalogue, parsed on first use.
///
/// A catalogue that fails to load is a bug in this crate, not in a user's file:
/// `espforge-elements`' build script loads it, so a broken block cannot reach a
/// user, and the workspace tests load it too. A debug build says so loudly; a
/// release build keeps going with an empty catalogue instead of aborting a
/// command that could still report a plain user error.
pub fn all() -> &'static [ChipMeta] {
    static CHIPS: LazyLock<Vec<ChipMeta>> = LazyLock::new(|| match load(CHIPS_KDL) {
        Ok(chips) => chips,
        Err(errors) => {
            debug_assert!(false, "chips.kdl does not load: {}", errors.join("; "));
            Vec::new()
        }
    });
    &CHIPS
}

/// The catalogue entry for `name`, if the catalogue declares it.
pub fn get(name: &str) -> Option<&'static ChipMeta> {
    all().iter().find(|chip| chip.name == name)
}

/// Parse a chip catalogue, reporting every problem in it.
///
/// The bundled [`CHIPS_KDL`] is parsed by [`all`]; this is the same parse, for
/// the build script that refuses a broken catalogue and for tests.
pub fn load(src: &str) -> Result<Vec<ChipMeta>, Vec<String>> {
    let doc = match KdlDocument::parse_v2(src) {
        Ok(doc) => doc,
        Err(error) => {
            let mut errors: Vec<String> = error
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    diagnostic
                        .message
                        .as_deref()
                        .unwrap_or("syntax error")
                        .to_string()
                })
                .collect();
            if errors.is_empty() {
                errors.push("the file is not valid KDL v2".to_string());
            }
            return Err(errors);
        }
    };

    let mut chips: Vec<ChipMeta> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for node in doc.nodes() {
        match node.name().value() {
            "format_version" => {
                if positional_integer(node) != Some(2) {
                    errors.push("`format_version` must be 2".to_string());
                }
            }
            "chip" => match parse_chip(node) {
                Ok(chip) => {
                    if chips.iter().any(|known| known.name == chip.name) {
                        errors.push(format!("chip `{}` is declared twice", chip.name));
                    } else {
                        chips.push(chip);
                    }
                }
                Err(problems) => errors.extend(problems),
            },
            other => errors.push(format!("unknown top-level node `{other}`")),
        }
    }
    if chips.is_empty() && errors.is_empty() {
        errors.push("the catalogue has no `chip` blocks".to_string());
    }
    if errors.is_empty() {
        Ok(chips)
    } else {
        Err(errors)
    }
}

/// Parse one `chip` block.
fn parse_chip(node: &KdlNode) -> Result<ChipMeta, Vec<String>> {
    let mut errors: Vec<String> = Vec::new();
    let Some(name) = positional_string(node).map(str::to_string) else {
        return Err(vec!["a `chip` block has no name".to_string()]);
    };

    let mut description = None;
    let mut wokwi_board = None;
    let mut pins = None;
    let mut ledc = None;
    let mut rmt = None;
    let mut pcnt_units = None;

    for child in children(node) {
        match child.name().value() {
            "description" => description = child_string(child, &name, &mut errors),
            "wokwi_board" => wokwi_board = child_string(child, &name, &mut errors),
            "pins" => pins = parse_pins(child, &name, &mut errors),
            "ledc" => ledc = parse_ledc(child, &name, &mut errors),
            "rmt" => rmt = parse_rmt(child, &name, &mut errors),
            "pcnt" => {
                reject_unknown_props(child, &["units"], &name, &mut errors);
                pcnt_units = byte_prop(child, "units", &name, &mut errors);
            }
            other => errors.push(format!("chip `{name}`: unknown property `{other}`")),
        }
    }

    let description = description.unwrap_or_else(|| {
        errors.push(format!("chip `{name}` has no `description`"));
        String::new()
    });
    let wokwi_board = wokwi_board.unwrap_or_else(|| {
        errors.push(format!("chip `{name}` has no `wokwi_board`"));
        String::new()
    });
    let Some(pins) = pins else {
        errors.push(format!("chip `{name}` has no `pins` block"));
        return Err(errors);
    };

    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(ChipMeta {
        name,
        description,
        wokwi_board,
        pins,
        ledc,
        rmt,
        pcnt_units,
    })
}

fn parse_pins(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<ChipPins> {
    reject_unknown_props(
        node,
        &["total", "input_only", "flash", "strapping"],
        chip,
        errors,
    );
    Some(ChipPins {
        pins: byte_prop(node, "total", chip, errors)?,
        input_only: pin_list(node, "input_only", chip, errors),
        flash: pin_list(node, "flash", chip, errors),
        strapping: pin_list(node, "strapping", chip, errors),
    })
}

fn parse_ledc(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<LedcCaps> {
    reject_unknown_props(node, &["timers", "channels", "max_duty_bits"], chip, errors);
    Some(LedcCaps {
        timers: byte_prop(node, "timers", chip, errors)?,
        channels: byte_prop(node, "channels", chip, errors)?,
        max_duty_bits: byte_prop(node, "max_duty_bits", chip, errors)?,
    })
}

fn parse_rmt(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<ChipRmt> {
    reject_unknown_props(node, &["tx", "rx", "base_mhz"], chip, errors);
    let base_mhz = unsigned_prop(node, "base_mhz", chip, errors)?;
    Some(ChipRmt {
        tx_channels: pin_list(node, "tx", chip, errors),
        rx_channels: pin_list(node, "rx", chip, errors),
        base_mhz,
    })
}

/// Refuse a named property the block does not take, so a typo (`stratup=`) is
/// an error rather than a silently empty list.
fn reject_unknown_props(node: &KdlNode, allowed: &[&str], chip: &str, errors: &mut Vec<String>) {
    for entry in node.entries() {
        let Some(name) = entry.name().map(|name| name.value()) else {
            continue;
        };
        if !allowed.contains(&name) {
            errors.push(format!(
                "chip `{chip}`: `{}` has no `{name}`",
                node.name().value()
            ));
        }
    }
}

/// A child that must carry a string, such as `description "..."`.
fn child_string(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<String> {
    match positional_string(node) {
        Some(value) => Some(value.to_string()),
        None => {
            errors.push(format!(
                "chip `{chip}`: `{}` takes a string",
                node.name().value()
            ));
            None
        }
    }
}

/// A named integer property, as `total=40`.
fn unsigned_prop(node: &KdlNode, key: &str, chip: &str, errors: &mut Vec<String>) -> Option<u32> {
    let Some(value) = prop_integer(node, key) else {
        errors.push(format!(
            "chip `{chip}`: `{}` needs `{key}=<number>`",
            node.name().value()
        ));
        return None;
    };
    match u32::try_from(value) {
        Ok(number) => Some(number),
        Err(_) => {
            errors.push(format!("chip `{chip}`: `{key}` is not positive: {value}"));
            None
        }
    }
}

/// [`unsigned_prop`] for a value that must fit a pin number or a count.
fn byte_prop(node: &KdlNode, key: &str, chip: &str, errors: &mut Vec<String>) -> Option<u8> {
    let number = unsigned_prop(node, key, chip, errors)?;
    match u8::try_from(number) {
        Ok(byte) => Some(byte),
        Err(_) => {
            errors.push(format!(
                "chip `{chip}`: `{key}` is larger than 255: {number}"
            ));
            None
        }
    }
}

/// A comma-separated pin list; an absent or empty property is an empty list.
fn pin_list(node: &KdlNode, key: &str, chip: &str, errors: &mut Vec<String>) -> Vec<u8> {
    let Some(text) = prop_string(node, key) else {
        return Vec::new();
    };
    let mut pins = Vec::new();
    for part in text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        match part.parse::<u8>() {
            Ok(pin) => pins.push(pin),
            Err(_) => {
                errors.push(format!(
                    "chip `{chip}`: `{key}` is not a pin list: {text:?}"
                ));
                return Vec::new();
            }
        }
    }
    pins
}

/// The first positional string of a node (`chip "esp32c3"`).
fn positional_string(node: &KdlNode) -> Option<&str> {
    node.entries()
        .iter()
        .find(|entry| entry.name().is_none())
        .and_then(|entry| entry.value().as_string())
}

/// The first positional integer of a node (`format_version 2`).
fn positional_integer(node: &KdlNode) -> Option<i128> {
    node.entries()
        .iter()
        .find(|entry| entry.name().is_none())
        .and_then(|entry| entry.value().as_integer())
}

/// The string value of a named property (`key="value"`).
fn prop_string<'a>(node: &'a KdlNode, key: &str) -> Option<&'a str> {
    node.entries()
        .iter()
        .find(|entry| entry.name().map(|name| name.value()) == Some(key))
        .and_then(|entry| entry.value().as_string())
}

/// The integer value of a named property (`key=40`).
fn prop_integer(node: &KdlNode, key: &str) -> Option<i128> {
    node.entries()
        .iter()
        .find(|entry| entry.name().map(|name| name.value()) == Some(key))
        .and_then(|entry| entry.value().as_integer())
}

/// Every chip espforge has a definition for.
pub fn defs() -> &'static [ChipDef] {
    static DEFS: LazyLock<Vec<ChipDef>> =
        LazyLock::new(|| all().iter().map(espforge_ir::chips::project).collect());
    &DEFS
}

/// The definition for `chip`, if espforge supports it.
pub fn def(chip: &str) -> Option<&'static ChipDef> {
    defs().iter().find(|def| def.name == chip)
}

/// The pin table for `chip`, if espforge has one.
pub fn caps(chip: &str) -> Option<&'static espforge_ir::chips::PinCaps> {
    def(chip).map(|def| &def.pins)
}

/// A one-line summary of a chip, for prompts; `None` for a chip espforge has
/// no blurb for yet.
pub fn description(name: &str) -> Option<&'static str> {
    def(name).map(|def| def.description)
}

/// The LEDC table for `chip`, or `None` when espforge has no verified numbers.
///
/// A chip `esp-metadata` says has LEDC but the catalogue does not describe is
/// refused with the same gate as a chip without the block: a guessed channel
/// count compiles and fails on hardware. `esp32s31` is the one deliberate
/// `None` today.
pub fn ledc_caps(chip: &str) -> Option<LedcCaps> {
    if !espforge_ir::chips::has_ledc(chip) {
        return None;
    }
    def(chip).and_then(|def| def.ledc)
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

/// The RMT table for `chip`, or `None` when the chip has no verified RMT.
///
/// Every chip the catalogue knows is described there, including the ones that
/// deliberately have no answer: a new chip must be added with its channels
/// checked against `esp-metadata`, instead of silently inheriting another
/// chip's table. `esp32c5`, `esp32s31` and `esp32p4` advertise RMT in
/// `esp-metadata` but lose it until their channel map is verified — a wrong
/// table compiles and fails on hardware.
pub fn rmt_caps(chip: &str) -> Option<espforge_ir::chips::RmtCaps> {
    def(chip).and_then(|def| def.rmt)
}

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

/// The metadata entry for a chip name, for the comparison tests.
#[cfg(test)]
fn chip_config(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|c| c.name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_ir::chips::{
        NOT_YET_SUPPORTED, SLOT_TABLES as IR_SLOT_TABLES, check_chip, display_name, has_ledc,
        has_peripheral, has_rmt, has_usb_serial_jtag, has_wifi, i2c_instances, is_supported_chip,
        offered_chips, spi_instances, supported_chips, uart_instances,
    };

    /// The bundled catalogue parses: every block a consumer can see, each with
    /// the facts `ChipDef` needs.
    #[test]
    fn the_bundled_catalogue_loads() {
        let chips = load(CHIPS_KDL).expect("chips.kdl loads");
        assert_eq!(chips.len(), 11, "one block per chip esp-metadata knows");
        for chip in &chips {
            assert!(!chip.description.is_empty(), "{}", chip.name);
            assert!(!chip.wokwi_board.is_empty(), "{}", chip.name);
            assert!(chip.pins.pins > 0, "{}", chip.name);
        }
    }

    /// A block without a pin table is refused instead of defaulting to a chip
    /// with no pins.
    #[test]
    fn a_chip_without_pins_is_refused() {
        let errors = load(
            r#"
            format_version 2
            chip "esp32c3" {
                description "a chip"
                wokwi_board "a-board"
            }
            "#,
        )
        .expect_err("a missing pin table is an error");
        assert!(
            errors.iter().any(|error| error.contains("no `pins` block")),
            "{errors:?}"
        );
    }

    /// A misspelled property fails the load rather than being ignored.
    #[test]
    fn an_unknown_property_is_refused() {
        let errors = load(
            r#"
            format_version 2
            chip "esp32c3" {
                description "a chip"
                wokwi_board "a-board"
                pins total=22 stratup="2,8"
            }
            "#,
        )
        .expect_err("an unknown property is an error");
        assert!(
            errors.iter().any(|error| error.contains("stratup")),
            "{errors:?}"
        );
    }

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
        assert_eq!(crate::SLOT_TABLES, IR_SLOT_TABLES);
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
