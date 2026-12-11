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

use kdl::{KdlDocument, KdlNode};

use super::children;

/// The chip catalogue, embedded at compile time.
pub const CHIPS_KDL: &str = include_str!("chips.kdl");

/// One chip's pin facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinCaps {
    /// How many pins the chip has: valid pin numbers are `0 .. pins`.
    pub pins: u8,
    /// Pins with no output driver: usable as inputs only.
    pub input_only: Vec<u8>,
    /// Pins wired to the SPI flash or PSRAM bus.
    pub flash: Vec<u8>,
    /// Pins whose level at reset selects a boot mode.
    pub strapping: Vec<u8>,
}

/// The LEDC (PWM) blocks a chip exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedcCaps {
    pub timers: u8,
    pub channels: u8,
    /// The hardware duty-resolution ceiling, not the range the catalogue
    /// offers.
    pub max_duty_bits: u8,
}

/// The RMT channels a chip exposes, and the clock their pulse lengths are
/// counted against.
///
/// `tx_channels` and `rx_channels` are the **channel numbers** `esp-hal`
/// exposes, not indices into a per-direction pool: on `esp32` and `esp32s2` the
/// same numbers appear in both lists because every channel can do either
/// direction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RmtCaps {
    pub tx_channels: Vec<u8>,
    pub rx_channels: Vec<u8>,
    pub base_mhz: u32,
}

/// Everything espforge decides itself about one chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipMeta {
    /// Chip id as ESPF spells it (`esp32c3`).
    pub name: String,
    /// One line for prompts and `doctor`.
    pub description: String,
    /// The Wokwi board id whose pinout matches this chip.
    pub wokwi_board: String,
    /// The pin table, consulted when a pin is claimed.
    pub pins: PinCaps,
    /// The LEDC table, or `None` where the chip has no block or no verified
    /// numbers.
    pub ledc: Option<LedcCaps>,
    /// The verifiable RMT channels, or `None` where the map is unverified.
    pub rmt: Option<RmtCaps>,
    /// The PCNT units, or `None` where the count is unverified or absent.
    pub pcnt_units: Option<u8>,
}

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
}
