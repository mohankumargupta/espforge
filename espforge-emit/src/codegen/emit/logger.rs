//! The log targets behind a `<logger>` category.
//!
//! `LoggerConfig` records the *levels* a project asked for; which crate
//! prefixes each category owns is emission knowledge, so the tables and the
//! two spellings they feed (`LOG_FILTERS` and the `ESP_LOG` string) live here.

use espforge_schema::{LogLevel, LoggerConfig};

/// The target prefixes the `drivers` category owns.
///
/// A prefix matches a `log` target at a module boundary (`esp_hal` matches
/// `esp_hal::gpio` but not `esp_halo`), so a rule names a crate once and covers
/// every module in it.
const DRIVER_TARGETS: &[&str] = &["espforge_drivers", "ssd1306", "sky_ili9341"];

/// The prefixes `network` owns: esp-radio's baseband, the two protocol stacks
/// and the runtime's Wi-Fi station.
const NETWORK_TARGETS: &[&str] = &[
    "esp_radio",
    "smoltcp",
    "embassy_net",
    "espforge_runtime::hw::wifi",
];

/// The prefixes `hal` owns: the silicon layer the generated `main()` sits on.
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

/// `(target prefix, level)` pairs for the runtime filter, most specific
/// first.
///
/// A category that inherits the default needs no rule: the default already
/// covers it, and an inherited level would only repeat it.
pub fn log_filters(config: LoggerConfig) -> Vec<(&'static str, LogLevel)> {
    if config.silenced() {
        return Vec::new();
    }
    let mut filters = Vec::new();
    for (level, targets) in [
        (config.drivers, DRIVER_TARGETS),
        (config.network, NETWORK_TARGETS),
        (config.hal, HAL_TARGETS),
    ] {
        let Some(level) = level else { continue };
        if level == config.level {
            continue;
        }
        filters.extend(targets.iter().map(|target| (*target, level)));
    }
    filters
}

/// The `ESP_LOG` string esp-println's parser reads.
///
/// Kept in step with the generated logger so a project that goes back to
/// `init_logger_from_env()` (or reads the value through `esp-config`)
/// filters the same way.
pub fn esp_log(config: LoggerConfig) -> String {
    let mut text = config.level.esp_log().to_string();
    for (target, level) in log_filters(config) {
        text.push_str(&format!(",{target}={}", level.esp_log()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inherited_category_adds_no_rule() {
        let config = LoggerConfig {
            level: LogLevel::Info,
            drivers: Some(LogLevel::Info),
            network: None,
            hal: Some(LogLevel::Warn),
        };
        let targets: Vec<&str> = log_filters(config)
            .into_iter()
            .map(|(target, _)| target)
            .collect();
        assert!(!targets.contains(&"espforge_drivers"));
        assert!(targets.contains(&"esp_hal"));
    }

    #[test]
    fn silence_emits_no_rule_at_all() {
        let config = LoggerConfig {
            level: LogLevel::Off,
            drivers: None,
            network: None,
            hal: None,
        };
        assert!(log_filters(config).is_empty());
        assert_eq!(esp_log(config), "off");
    }
}
