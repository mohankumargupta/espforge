//! Fixed-size resolved option values.
//!
//! Boolean options are bits in `flags`; choice options are packed enum bytes.
//! There is no map and no heap allocation. Resolution rules live in lowering;
//! this type only stores the sealed result.

use super::consts::{
    ConsoleKind, FlashSize, LOG_RULE_INHERIT, LogLevel, RuntimeKind, log_rule_name,
};

/// The project's resolved option values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    /// Bits for boolean options; see the `UNSTABLE_HAL`..`DEFAULTS` constants.
    pub flags: u32,
    /// Packed `RuntimeKind`.
    pub runtime: u8,
    /// Packed `ConsoleKind`.
    pub console: u8,
    /// Packed `FlashSize`.
    pub flash_size: u8,
    /// Whether OTA rollback is on.
    pub ota_rollback: bool,
    /// Packed `LogLevel` for `logger_level`.
    pub logger_level: u8,
    /// Packed logger rule for `logger_drivers`.
    pub logger_drivers: u8,
    /// Packed logger rule for `logger_network`.
    pub logger_network: u8,
    /// Packed logger rule for `logger_hal`.
    pub logger_hal: u8,
}

impl Options {
    pub const UNSTABLE_HAL: u32 = 1 << 0;
    pub const ALLOC: u32 = 1 << 1;
    pub const EMBASSY: u32 = 1 << 2;
    pub const WIFI: u32 = 1 << 3;
    pub const OTA: u32 = 1 << 4;
    pub const PROBE_RS: u32 = 1 << 5;
    pub const STACK_SMASHING_PROTECTION: u32 = 1 << 6;
    pub const WOKWI: u32 = 1 << 7;
    pub const KEEP_ZIG_SOURCE: u32 = 1 << 8;
    pub const LOGGER: u32 = 1 << 9;
    pub const DEFAULTS: u32 = 1 << 10;

    /// Whether the option bit is on.
    pub const fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// Turn the option bit on or off.
    pub fn set(&mut self, flag: u32, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

    /// The resolved runtime.
    pub const fn runtime_kind(&self) -> RuntimeKind {
        match RuntimeKind::from_u8(self.runtime) {
            Some(kind) => kind,
            None => RuntimeKind::Blocking,
        }
    }

    /// The resolved console.
    pub const fn console_kind(&self) -> ConsoleKind {
        match ConsoleKind::from_u8(self.console) {
            Some(kind) => kind,
            None => ConsoleKind::Uart,
        }
    }

    /// The resolved flash size.
    pub const fn flash_size_kind(&self) -> FlashSize {
        match FlashSize::from_u8(self.flash_size) {
            Some(size) => size,
            None => FlashSize::Mb4,
        }
    }

    /// The runtime spelling.
    pub const fn runtime_name(&self) -> &'static str {
        self.runtime_kind().as_str()
    }

    /// The console spelling.
    pub const fn console_name(&self) -> &'static str {
        self.console_kind().as_str()
    }

    /// The flash size spelling.
    pub const fn flash_size_name(&self) -> &'static str {
        self.flash_size_kind().choice()
    }

    /// The logger level spelling.
    pub const fn logger_level_name(&self) -> &'static str {
        match LogLevel::from_u8(self.logger_level) {
            Some(level) => level.choice(),
            None => "unset",
        }
    }

    /// The logger drivers rule spelling.
    pub const fn logger_drivers_name(&self) -> &'static str {
        log_rule_name(self.logger_drivers)
    }

    /// The logger network rule spelling.
    pub const fn logger_network_name(&self) -> &'static str {
        log_rule_name(self.logger_network)
    }

    /// The logger HAL rule spelling.
    pub const fn logger_hal_name(&self) -> &'static str {
        log_rule_name(self.logger_hal)
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            flags: 0,
            runtime: RuntimeKind::Blocking as u8,
            console: ConsoleKind::Uart as u8,
            flash_size: FlashSize::Mb4 as u8,
            ota_rollback: true,
            logger_level: LogLevel::Info as u8,
            logger_drivers: LOG_RULE_INHERIT,
            logger_network: LOG_RULE_INHERIT,
            logger_hal: LOG_RULE_INHERIT,
        }
    }
}

const _: () = assert!(core::mem::size_of::<Options>() <= 16);

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn options_are_fixed_size_and_copy() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<Options>();
        assert!(
            size_of::<Options>() <= 16,
            "Options is {} bytes",
            size_of::<Options>()
        );
    }

    #[test]
    fn flags_toggle_independently() {
        let mut options = Options::default();
        assert!(!options.has(Options::UNSTABLE_HAL));
        assert_eq!(options.flags, 0);
        options.set(Options::UNSTABLE_HAL, true);
        options.set(Options::ALLOC, true);
        options.set(Options::WOKWI, true);
        assert!(options.has(Options::UNSTABLE_HAL));
        assert!(options.has(Options::ALLOC));
        assert!(options.has(Options::WOKWI));
        assert!(!options.has(Options::PROBE_RS));
        options.set(Options::ALLOC, false);
        assert!(!options.has(Options::ALLOC));
        assert!(options.has(Options::UNSTABLE_HAL));
        assert_eq!(options.flags, Options::UNSTABLE_HAL | Options::WOKWI);
    }

    #[test]
    fn defaults_and_names_are_stable() {
        let options = Options::default();
        assert_eq!(options.runtime_kind(), RuntimeKind::Blocking);
        assert_eq!(options.console_kind(), ConsoleKind::Uart);
        assert_eq!(options.flash_size_kind(), FlashSize::Mb4);
        assert!(options.ota_rollback);
        assert_eq!(options.runtime_name(), "blocking");
        assert_eq!(options.console_name(), "uart");
        assert_eq!(options.flash_size_name(), "4MB");
        assert_eq!(options.logger_level_name(), "info");
        assert_eq!(options.logger_drivers_name(), "inherit");
        assert_eq!(options.logger_network_name(), "inherit");
        assert_eq!(options.logger_hal_name(), "inherit");

        let custom = Options {
            runtime: RuntimeKind::Embassy as u8,
            console: ConsoleKind::JtagSerial as u8,
            flash_size: FlashSize::Mb8 as u8,
            logger_level: LogLevel::Debug as u8,
            logger_drivers: LOG_RULE_INHERIT,
            logger_network: LogLevel::Error as u8,
            logger_hal: LogLevel::Warn as u8,
            ..Options::default()
        };
        assert_eq!(custom.runtime_name(), "embassy");
        assert_eq!(custom.console_name(), "jtag-serial");
        assert_eq!(custom.flash_size_name(), "8MB");
        assert_eq!(custom.logger_level_name(), "debug");
        assert_eq!(custom.logger_drivers_name(), "inherit");
        assert_eq!(custom.logger_network_name(), "error");
        assert_eq!(custom.logger_hal_name(), "warn");
    }

    #[test]
    fn invalid_packed_bytes_fall_back_safely() {
        let options = Options {
            runtime: 99,
            console: 99,
            flash_size: 99,
            logger_level: 99,
            logger_drivers: 99,
            ..Options::default()
        };
        assert_eq!(options.runtime_kind(), RuntimeKind::Blocking);
        assert_eq!(options.console_kind(), ConsoleKind::Uart);
        assert_eq!(options.flash_size_kind(), FlashSize::Mb4);
        assert_eq!(options.logger_level_name(), "unset");
        assert_eq!(options.logger_drivers_name(), "unset");
    }
}
