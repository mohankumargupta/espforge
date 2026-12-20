//! Build-time chip catalogue.
//!
//! Parses `data/chips.kdl`, validates it against `esp-metadata-generated`,
//! and writes `OUT_DIR/chips.rs` with the static `CHIPS` table.

#![allow(dead_code)]

#[path = "src/l1/chips_model.rs"]
mod chips_model;
#[path = "src/l1/deps.rs"]
mod deps;
#[path = "src/l1/error.rs"]
mod error;
#[path = "src/l1/kdl_read.rs"]
mod kdl_read;

use std::fmt::Write as _;
use std::path::PathBuf;

use chips_model::ChipInfo;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data/chips.kdl");
    println!("cargo:rerun-if-changed=src/l1/chips_model.rs");
    println!("cargo:rerun-if-changed=src/l1/deps.rs");
    println!("cargo:rerun-if-changed=src/l1/kdl_read.rs");
    println!("cargo:rerun-if-changed=src/l1/error.rs");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    let src = std::fs::read_to_string(manifest_dir.join("data/chips.kdl"))
        .expect("data/chips.kdl must be readable");
    let chips = chips_model::load(&src).unwrap_or_else(|errors| {
        panic!("data/chips.kdl is invalid:\n{}", errors.join("\n"))
    });

    validate_chips_against_metadata(&chips);

    let mut out = String::new();
    emit_chips(&mut out, &chips);
    emit_lists(&mut out);
    std::fs::write(out_dir.join("chips.rs"), out).expect("failed to write OUT_DIR/chips.rs");
}

fn metadata_chip(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|chip| chip.name() == name)
}

fn metadata_pins(chip: esp_metadata_generated::Chip, words: &[&str]) -> Vec<u8> {
    let mut pins: Vec<u8> = chip
        .pins()
        .iter()
        .filter(|info| info.limitations.iter().any(|limitation| words.contains(limitation)))
        .map(|info| info.pin as u8)
        .collect();
    pins.sort_unstable();
    pins
}

fn metadata_value(chip: esp_metadata_generated::Chip, name: &str) -> Option<u8> {
    let prefix = format!("{name}=\"");
    chip.all_symbols()
        .iter()
        .find_map(|symbol| symbol.strip_prefix(&prefix))
        .and_then(|rest| rest.strip_suffix('"'))
        .and_then(|value| value.parse().ok())
}

fn metadata_has(chip: esp_metadata_generated::Chip, symbols: &[&str]) -> usize {
    symbols.iter().filter(|symbol| chip.contains(symbol)).count()
}

fn validate_chips_against_metadata(chips: &[ChipInfo]) {
    let mut errors = Vec::new();
    for metadata in esp_metadata_generated::Chip::iter() {
        if !chips.iter().any(|chip| chip.name == metadata.name()) {
            errors.push(format!(
                "metadata chip `{}` has no catalogue block",
                metadata.name()
            ));
        }
    }
    for chip in chips {
        let Some(metadata) = metadata_chip(&chip.name) else {
            errors.push(format!("chip `{}` is not in esp-metadata", chip.name));
            continue;
        };
        let total = metadata
            .pins()
            .iter()
            .map(|info| info.pin as u8 + 1)
            .max()
            .unwrap_or(0);
        if chip.pins.pins != total {
            errors.push(format!(
                "chip `{}`: pins total {} != metadata {}",
                chip.name, chip.pins.pins, total
            ));
        }
        for (word, expected, actual) in [
            (
                "input_only",
                metadata_pins(metadata, &["input_only"]),
                &chip.pins.input_only,
            ),
            (
                "strapping",
                metadata_pins(metadata, &["strapping"]),
                &chip.pins.strapping,
            ),
            (
                "flash",
                metadata_pins(
                    metadata,
                    &["spi_flash", "spi_psram", "octal_flash", "octal_psram"],
                ),
                &chip.pins.flash,
            ),
        ] {
            if expected != *actual {
                errors.push(format!(
                    "chip `{}`: {word} pins {actual:?} != metadata {expected:?}",
                    chip.name
                ));
            }
        }
        if let Some(adc) = &chip.adc {
            for (unit, symbol, pins) in [
                ("adc1", "soc_has_adc1", &adc.adc1),
                ("adc2", "soc_has_adc2", &adc.adc2),
            ] {
                let has = metadata_has(metadata, &[symbol]) > 0;
                if has && pins.is_empty() {
                    errors.push(format!(
                        "chip `{}`: metadata has {symbol} but the catalogue has no {unit} pin list",
                        chip.name
                    ));
                }
                if !has && !pins.is_empty() {
                    errors.push(format!(
                        "chip `{}`: catalogue lists {unit} pins but metadata has no {symbol}",
                        chip.name
                    ));
                }
            }
            for (unit, pins) in [("adc1", &adc.adc1), ("adc2", &adc.adc2)] {
                if let Some(pin) = pins.iter().find(|pin| **pin >= chip.pins.pins) {
                    errors.push(format!(
                        "chip `{}`: {unit} pin {pin} is outside 0..{}",
                        chip.name, chip.pins.pins
                    ));
                }
                if pins.windows(2).any(|pair| pair[0] == pair[1]) {
                    errors.push(format!(
                        "chip `{}`: {unit} pin list repeats a pin",
                        chip.name
                    ));
                }
            }
        }
        if let Some(count) = metadata_value(metadata, "ledc_channel_count")
            && let Some(ledc) = chip.ledc
            && ledc.channels != count
        {
            errors.push(format!(
                "chip `{}`: ledc channels {} != metadata {}",
                chip.name, ledc.channels, count
            ));
        }
    }
    if !errors.is_empty() {
        panic!(
            "chip catalogue disagrees with esp-metadata:\n{}",
            errors.join("\n")
        );
    }
}

fn mask(pins: &[u8]) -> u64 {
    pins.iter().fold(0u64, |mask, pin| mask | (1u64 << pin))
}

fn emit_chips(out: &mut String, chips: &[ChipInfo]) {
    let _ = writeln!(out, "pub static CHIPS: &[Chip] = &[");
    for chip in chips {
        let metadata = metadata_chip(&chip.name).expect("validated above");
        let pins = &chip.pins;
        let rmt_tx = chip.rmt.as_ref().map(|r| mask(&r.tx_channels)).unwrap_or(0);
        let rmt_rx = chip.rmt.as_ref().map(|r| mask(&r.rx_channels)).unwrap_or(0);
        let rmt_base_mhz = chip.rmt.as_ref().map(|r| r.base_mhz).unwrap_or(0);
        let adc1 = chip.adc.as_ref().map(|a| mask(&a.adc1)).unwrap_or(0);
        let adc2 = chip.adc.as_ref().map(|a| mask(&a.adc2)).unwrap_or(0);
        let ledc = chip.ledc.unwrap_or(chips_model::LedcCaps {
            timers: 0,
            channels: 0,
            max_duty_bits: 0,
        });
        let _ = writeln!(
            out,
            "    Chip {{ name: {:?}, description: {:?}, target: {:?}, wokwi_board: {:?}, is_xtensa: {}, has_usb_jtag: {}, has_wifi: {}, pins: {}u8, input_only: {}u64, flash: {}u64, strapping: {}u64, i2c_count: {}u8, spi_count: {}u8, uart_count: {}u8, ledc_timers: {}u8, ledc_channels: {}u8, ledc_max_duty_bits: {}u8, pcnt_units: {}u8, rmt_tx: {}u64, rmt_rx: {}u64, rmt_base_mhz: {}u16, adc1: {}u64, adc2: {}u64 }},",
            chip.name,
            chip.description,
            metadata.target(),
            chip.wokwi_board,
            metadata.is_xtensa(),
            metadata.contains("usb_serial_jtag_driver_supported"),
            metadata.contains("soc_has_wifi"),
            pins.pins,
            mask(&pins.input_only),
            mask(&pins.flash),
            mask(&pins.strapping),
            metadata_has(metadata, &["soc_has_i2c0", "soc_has_i2c1"]) as u8,
            metadata_has(metadata, &["soc_has_spi2", "soc_has_spi3"]) as u8,
            metadata_has(metadata, &["soc_has_uart0", "soc_has_uart1", "soc_has_uart2"]) as u8,
            ledc.timers,
            ledc.channels,
            ledc.max_duty_bits,
            chip.pcnt_units.unwrap_or(0),
            rmt_tx,
            rmt_rx,
            rmt_base_mhz,
            adc1,
            adc2,
        );
    }
    let _ = writeln!(out, "];");
}

fn emit_lists(out: &mut String) {
    let supported = esp_metadata_generated::Chip::iter()
        .map(|chip| format!("{:?}", chip.name()))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "pub static SUPPORTED_CHIPS: &[&str] = &[{supported}];");
    let _ = writeln!(out, "pub static NOT_YET_SUPPORTED: &[&str] = &[\"esp32p4\"];");
}
