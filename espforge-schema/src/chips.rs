//! The chip catalogue: one `chip` block per part espforge can target.
//!
//! The facts espforge decides itself live as data rather than as a Rust table:
//! the pin table, the Wokwi board, the description, the RMT channel map, the
//! LEDC numbers and the PCNT unit count. The questions
//! `esp-metadata-generated` can answer itself (instance counts, block
//! presence) are answered here too, so a new part is one block.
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
//! `the_tables_agree_with_esp_metadata` is what keeps the numbers honest, by
//! comparing every block with `esp-metadata-generated`.

use std::sync::LazyLock;

use kdl::{KdlDocument, KdlNode};

use super::children;

/// Chips `esp-metadata-generated` knows about that espforge has no template
/// or Wokwi board for yet. Remove an entry once it is supported.
pub const NOT_YET_SUPPORTED: [&str; 1] = ["esp32p4"];

/// The chip slot tables a catalogue `slot` may name.
pub const SLOT_TABLES: &[&str] = &[
    "ledc_timers",
    "ledc_channels",
    "pcnt_units",
    "rmt_tx_channels",
    "rmt_rx_channels",
];

/// One chip's pin facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinCaps {
    /// How many pins the chip has: valid pin numbers are `0 .. pins`.
    pub pins: u8,
    /// Pins with no output driver: usable as inputs only.
    pub input_only: Vec<u8>,
    /// Pins wired to the SPI flash or PSRAM bus. Never usable by application
    /// code: driving one corrupts the bus the CPU executes from.
    pub flash: Vec<u8>,
    /// Pins whose level at reset selects a boot mode. Usable, but a warning,
    /// because an external driver can change how the chip boots.
    pub strapping: Vec<u8>,
}

/// The RMT channels a chip exposes, and the clock their pulse lengths are
/// counted against.
///
/// `tx_channels` and `rx_channels` are the **channel numbers** `esp-hal`
/// exposes, not indices into a per-direction pool. On `esp32` and `esp32s2`
/// the same numbers appear in both lists because every channel can do either
/// direction; on the others the two lists are disjoint. A caller must claim
/// the number itself, never `(number, direction)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RmtCaps {
    pub tx_channels: Vec<u8>,
    pub rx_channels: Vec<u8>,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipDef {
    /// Chip id as ESPF spells it (`esp32c3`).
    pub name: String,
    /// One line for prompts and `doctor`.
    pub description: String,
    /// The pin table, consulted when a pin is claimed.
    pub pins: PinCaps,
    /// The Wokwi board id whose pinout matches this chip.
    pub wokwi_board: String,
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
        chip_config(&self.name)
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

/// The chip catalogue, embedded at compile time.
pub const CHIPS_KDL: &str = include_str!("chips.kdl");

/// The catalogue, parsed on first use.
///
/// A catalogue that fails to load is a bug in this crate, not in a user's file:
/// `espforge-elements`' build script loads it, so a broken block cannot reach a
/// user, and the workspace tests load it too. A debug build says so loudly; a
/// release build keeps going with an empty catalogue instead of aborting a
/// command that could still report a plain user error.
pub fn all() -> &'static [ChipDef] {
    static CHIPS: LazyLock<Vec<ChipDef>> = LazyLock::new(|| match load(CHIPS_KDL) {
        Ok(chips) => chips,
        Err(errors) => {
            debug_assert!(false, "chips.kdl does not load: {}", errors.join("; "));
            Vec::new()
        }
    });
    &CHIPS
}

/// The catalogue entry for `name`, if the catalogue declares it.
pub fn get(name: &str) -> Option<&'static ChipDef> {
    all().iter().find(|chip| chip.name == name)
}

/// Parse a chip catalogue, reporting every problem in it.
///
/// The bundled [`CHIPS_KDL`] is parsed by [`all`]; this is the same parse, for
/// the build script that refuses a broken catalogue and for tests.
pub fn load(src: &str) -> Result<Vec<ChipDef>, Vec<String>> {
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

    let mut chips: Vec<ChipDef> = Vec::new();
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
fn parse_chip(node: &KdlNode) -> Result<ChipDef, Vec<String>> {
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
    Ok(ChipDef {
        name,
        description,
        wokwi_board,
        pins,
        rmt,
        ledc,
        pcnt_units,
    })
}

fn parse_pins(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<PinCaps> {
    reject_unknown_props(
        node,
        &["total", "input_only", "flash", "strapping"],
        chip,
        errors,
    );
    Some(PinCaps {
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

fn parse_rmt(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<RmtCaps> {
    reject_unknown_props(node, &["tx", "rx", "base_mhz"], chip, errors);
    let base_mhz = unsigned_prop(node, "base_mhz", chip, errors)?;
    Some(RmtCaps {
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
    all()
}

/// The definition for `chip`, if espforge supports it.
pub fn def(chip: &str) -> Option<&'static ChipDef> {
    get(chip)
}

/// The pin table for `chip`, if espforge has one.
pub fn caps(chip: &str) -> Option<&'static PinCaps> {
    def(chip).map(|def| &def.pins)
}

/// A one-line summary of a chip, for prompts; `None` for a chip espforge has
/// no blurb for yet.
pub fn description(name: &str) -> Option<&'static str> {
    def(name).map(|def| def.description.as_str())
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
pub fn rmt_caps(chip: &str) -> Option<RmtCaps> {
    def(chip).and_then(|def| def.rmt.clone())
}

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
        "rmt_tx_channels" => Some(rmt_caps(chip)?.tx_channels),
        "rmt_rx_channels" => Some(rmt_caps(chip)?.rx_channels),
        _ => None,
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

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
                    for channel in caps.tx_channels.iter().chain(caps.rx_channels.iter()) {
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
                .chain(def.pins.flash.iter())
                .chain(def.pins.strapping.iter())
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
            let Some(chip) = chip_config(&def.name) else {
                problems.push(format!(
                    "{}.metadata: chip not known to esp-metadata",
                    def.name
                ));
                continue;
            };
            let name = def.name.as_str();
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
        let mut catalogued: Vec<&str> = defs().iter().map(|def| def.name.as_str()).collect();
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

    #[test]
    fn an_unknown_chip_has_no_table() {
        assert!(caps("nonesuch").is_none());
        assert!(def("nonesuch").is_none());
    }
}
