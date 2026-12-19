//! Parsing the chip catalogue. Shared by the build script and the runtime.

use super::kdl_read::{KdlDocument, KdlNode};

/// One chip's pin facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinCaps {
    pub pins: u8,
    pub input_only: Vec<u8>,
    pub flash: Vec<u8>,
    pub strapping: Vec<u8>,
}

/// The RMT channels a chip exposes and their source clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RmtCaps {
    pub tx_channels: Vec<u8>,
    pub rx_channels: Vec<u8>,
    pub base_mhz: u32,
}

/// The analog pins each ADC unit can read, in channel order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdcCaps {
    pub adc1: Vec<u8>,
    pub adc2: Vec<u8>,
}

/// The LEDC blocks a chip exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedcCaps {
    pub timers: u8,
    pub channels: u8,
    pub max_duty_bits: u8,
}

/// One parsed chip catalogue entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipInfo {
    pub name: String,
    pub description: String,
    pub wokwi_board: String,
    pub pins: PinCaps,
    pub rmt: Option<RmtCaps>,
    pub ledc: Option<LedcCaps>,
    pub pcnt_units: Option<u8>,
    pub adc: Option<AdcCaps>,
}

/// Parse a chip catalogue, reporting every problem in it.
pub fn load(src: &str) -> Result<Vec<ChipInfo>, Vec<String>> {
    let doc = match KdlDocument::parse_v2(src) {
        Ok(doc) => doc,
        Err(errors) => {
            let messages: Vec<String> = errors.into_iter().map(|e| e.message).collect();
            return Err(if messages.is_empty() {
                vec!["the file is not valid KDL v2".to_string()]
            } else {
                messages
            });
        }
    };

    let mut chips: Vec<ChipInfo> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for node in &doc.nodes {
        match node.name.as_str() {
            "format_version" => {
                if node.first_integer() != Some(2) {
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

fn parse_chip(node: &KdlNode) -> Result<ChipInfo, Vec<String>> {
    let Some(name) = node.first_string().map(str::to_string) else {
        return Err(vec!["a `chip` block has no name".to_string()]);
    };

    let mut errors = Vec::new();
    let mut description = None;
    let mut wokwi_board = None;
    let mut pins = None;
    let mut ledc = None;
    let mut rmt = None;
    let mut pcnt_units = None;
    let mut adc = None;

    for child in node.children() {
        match child.name.as_str() {
            "description" => description = child_string(child, &name, &mut errors),
            "wokwi_board" => wokwi_board = child_string(child, &name, &mut errors),
            "pins" => pins = parse_pins(child, &name, &mut errors),
            "ledc" => ledc = parse_ledc(child, &name, &mut errors),
            "rmt" => rmt = parse_rmt(child, &name, &mut errors),
            "pcnt" => {
                reject_unknown_props(child, &["units"], &name, &mut errors);
                pcnt_units = byte_prop(child, "units", &name, &mut errors);
            }
            "adc" => adc = parse_adc(child, &name, &mut errors),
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
    Ok(ChipInfo {
        name,
        description,
        wokwi_board,
        pins,
        rmt,
        ledc,
        pcnt_units,
        adc,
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

fn parse_adc(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<AdcCaps> {
    reject_unknown_props(node, &["adc1", "adc2"], chip, errors);
    let adc1 = pin_list(node, "adc1", chip, errors);
    let adc2 = pin_list(node, "adc2", chip, errors);
    if adc1.is_empty() {
        errors.push(format!(
            "chip `{chip}`: `adc` needs a non-empty `adc1` pin list"
        ));
        return None;
    }
    Some(AdcCaps { adc1, adc2 })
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

fn reject_unknown_props(node: &KdlNode, allowed: &[&str], chip: &str, errors: &mut Vec<String>) {
    for entry in &node.entries {
        if let Some(name) = &entry.name
            && !allowed.contains(&name.as_str())
        {
            errors.push(format!("chip `{chip}`: `{}` has no `{name}`", node.name));
        }
    }
}

fn child_string(node: &KdlNode, chip: &str, errors: &mut Vec<String>) -> Option<String> {
    match node.first_string() {
        Some(value) => Some(value.to_string()),
        None => {
            errors.push(format!("chip `{chip}`: `{}` takes a string", node.name));
            None
        }
    }
}

fn prop_integer(node: &KdlNode, key: &str) -> Option<i128> {
    node.prop(key).and_then(|entry| entry.value.as_integer())
}

fn prop_string<'a>(node: &'a KdlNode, key: &str) -> Option<&'a str> {
    node.prop(key).and_then(|entry| entry.value.as_string())
}

fn unsigned_prop(node: &KdlNode, key: &str, chip: &str, errors: &mut Vec<String>) -> Option<u32> {
    let Some(value) = prop_integer(node, key) else {
        errors.push(format!(
            "chip `{chip}`: `{}` needs `{key}=<number>`",
            node.name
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

/// Parse the bundled chip catalogue source.
pub const CHIPS_KDL: &str = include_str!("../../data/chips.kdl");
