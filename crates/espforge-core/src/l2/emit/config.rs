//! `.cargo/config.toml`, `.cargo/esp-config.toml`, `rust-toolchain.toml` and logger filters.

use crate::l0::consts::{LOG_RULE_INHERIT, LOG_RULE_UNSET, LogLevel};
use crate::l1::chips;
use crate::l2::board::ResolvedBoard;

use super::templates::{EmitResult, board_text, bug, is_embassy};
use super::writer::{toml_array, toml_string};

/// The chip name of the board.
pub fn chip_name(board: &ResolvedBoard) -> EmitResult<&str> {
    let chip = board_text(board, board.meta.chip);
    if chip.is_empty() {
        return Err(bug("the board has no chip name"));
    }
    Ok(chip)
}

/// The Rust target triple of the board's chip.
pub fn target(board: &ResolvedBoard) -> EmitResult<&'static str> {
    chips::target(chip_name(board)?).ok_or_else(|| bug("the chip has no catalogued target"))
}

/// The emitted `.cargo/config.toml`.
pub fn cargo_config(board: &ResolvedBoard) -> EmitResult<String> {
    let chip = chip_name(board)?;
    let target = target(board)?;
    let options = &board.options;
    let runner = if options.has(crate::l0::options::Options::PROBE_RS) {
        format!("probe-rs run --chip={chip} --preverify --always-print-stacktrace --no-location")
    } else if options.has(crate::l0::options::Options::OTA) {
        format!(
            "espflash flash --monitor --chip {chip} --partition-table ./partitions.csv --erase-parts otadata"
        )
    } else {
        format!("espflash flash --monitor --chip {chip}")
    };
    let mut flags: Vec<&str> = if chips::is_xtensa(chip) {
        vec!["-C", "link-arg=-nostartfiles"]
    } else {
        vec!["-C", "force-frame-pointers"]
    };
    if options.has(crate::l0::options::Options::STACK_SMASHING_PROTECTION) {
        flags.push("-Z");
        flags.push("stack-protector=all");
    }
    let mut out = String::new();
    out.push_str("# Keep compilation settings in this file and user/runtime settings in `esp-config.toml`.\n");
    out.push_str(&format!(
        "include = {}\n\n",
        toml_array(&["esp-config.toml"])
    ));
    out.push_str(&format!("[target.{target}]\n"));
    out.push_str(&format!("runner = {}\n\n", toml_string(&runner)));
    out.push_str("[build]\n");
    if !chips::is_xtensa(chip) {
        out.push_str(
            "# Required to obtain backtraces (e.g. when using the \"esp-backtrace\" crate.)\n",
        );
        out.push_str("# NOTE: May negatively impact performance of produced code\n");
    }
    out.push_str(&format!("rustflags = {}\n", toml_array(&flags)));
    out.push_str(&format!("target = {}\n\n", toml_string(target)));
    out.push_str("[unstable]\n");
    let build_std: &[&str] = if options.has(crate::l0::options::Options::ALLOC) {
        &["alloc", "core"]
    } else {
        &["core"]
    };
    out.push_str(&format!("build-std = {}\n", toml_array(build_std)));
    Ok(out)
}

/// The emitted `.cargo/esp-config.toml`.
pub fn esp_config(board: &ResolvedBoard) -> String {
    let level = match logger_config(board) {
        Some(config) => esp_log(&config),
        None => "info".to_string(),
    };
    format!("# Keep user/runtime configuration values in this file.\n[env]\nESP_LOG=\"{level}\"\n")
}

/// The emitted `rust-toolchain.toml`.
pub fn toolchain(board: &ResolvedBoard) -> EmitResult<String> {
    let chip = chip_name(board)?;
    let mut out = String::from("[toolchain]\n");
    if chips::is_xtensa(chip) {
        out.push_str("channel = \"esp\"\n");
    } else {
        out.push_str("channel = \"stable\"\n");
        out.push_str("components = [\"rust-src\"]\n");
        out.push_str(&format!("targets = [{}]\n", toml_string(target(board)?)));
    }
    Ok(out)
}

/// The logger configuration from the resolved options.
pub fn logger_config(board: &ResolvedBoard) -> Option<crate::l2::core::LoggerConfig> {
    let options = &board.options;
    if !options.has(crate::l0::options::Options::LOGGER) {
        return None;
    }
    let level = LogLevel::from_u8(options.logger_level).unwrap_or(LogLevel::Info);
    Some(crate::l2::core::LoggerConfig {
        level,
        drivers: rule_level(options.logger_drivers),
        network: rule_level(options.logger_network),
        hal: rule_level(options.logger_hal),
    })
}

fn rule_level(value: u8) -> Option<LogLevel> {
    if value == LOG_RULE_INHERIT || value == LOG_RULE_UNSET {
        None
    } else {
        LogLevel::from_u8(value)
    }
}

const DRIVER_TARGETS: &[&str] = &["espforge_drivers", "ssd1306", "sky_ili9341"];
const NETWORK_TARGETS: &[&str] = &[
    "esp_radio",
    "smoltcp",
    "embassy_net",
    "espforge_runtime::hw::wifi",
];
const HAL_TARGETS: &[&str] = &[
    "esp_hal",
    "esp_rtos",
    "esp_bootloader_esp_idf",
    "esp_println",
    "esp_alloc",
    "esp_backtrace",
    "esp_hal_ota",
    "esp_storage",
];

/// The `(target prefix, level)` runtime filters.
pub fn log_filters(config: &crate::l2::core::LoggerConfig) -> Vec<(&'static str, LogLevel)> {
    if config.silenced() {
        return Vec::new();
    }
    let mut filters = Vec::new();
    for (level, targets) in [
        (config.drivers, DRIVER_TARGETS),
        (config.network, NETWORK_TARGETS),
        (config.hal, HAL_TARGETS),
    ] {
        let Some(level) = level else {
            continue;
        };
        if level == config.level {
            continue;
        }
        filters.extend(targets.iter().map(|target| (*target, level)));
    }
    filters
}

/// The `ESP_LOG` string esp-println reads.
pub fn esp_log(config: &crate::l2::core::LoggerConfig) -> String {
    let mut text = config.level.esp_log().to_string();
    for (target, level) in log_filters(config) {
        text.push_str(&format!(",{target}={}", level.esp_log()));
    }
    text
}

/// Whether the board derives OTA support.
pub fn ota_on(board: &ResolvedBoard) -> bool {
    board.options.has(crate::l0::options::Options::OTA)
}

/// Whether the board derives Wi-Fi support.
pub fn wifi_on(board: &ResolvedBoard) -> bool {
    board.options.has(crate::l0::options::Options::WIFI)
}

/// Whether the board is on the embassy runtime.
pub fn embassy(board: &ResolvedBoard) -> bool {
    is_embassy(board)
}
