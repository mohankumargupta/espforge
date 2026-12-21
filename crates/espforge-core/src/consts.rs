//! Packed `u8` vocabulary discriminants shared by the board model.

use std::fmt;

/// When a node is brought up or built.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InitStage {
    Hardware = 0,
    Software = 1,
}

impl InitStage {
    /// The spelling used by diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            InitStage::Hardware => "hardware",
            InitStage::Software => "software",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(InitStage::Hardware),
            1 => Some(InitStage::Software),
            _ => None,
        }
    }
}

/// When a device is brought up.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Init {
    #[default]
    Boot = 0,
    Deferred = 1,
}

impl Init {
    /// The spelling used by diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Init::Boot => "boot",
            Init::Deferred => "deferred",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Init::Boot),
            1 => Some(Init::Deferred),
            _ => None,
        }
    }
}

/// The generic kind of a `Scalar` value.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Int = 0,
    Text = 1,
    Flag = 2,
    Enum = 3,
}

impl ValueKind {
    /// The spelling used by dumps.
    pub const fn as_str(self) -> &'static str {
        match self {
            ValueKind::Int => "int",
            ValueKind::Text => "text",
            ValueKind::Flag => "flag",
            ValueKind::Enum => "enum",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(ValueKind::Int),
            1 => Some(ValueKind::Text),
            2 => Some(ValueKind::Flag),
            3 => Some(ValueKind::Enum),
            _ => None,
        }
    }
}

/// Which async model the generated project uses.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuntimeKind {
    Blocking = 0,
    Embassy = 1,
}

impl RuntimeKind {
    /// The spelling `<runtime type="...">` uses.
    pub const fn as_str(self) -> &'static str {
        match self {
            RuntimeKind::Blocking => "blocking",
            RuntimeKind::Embassy => "embassy",
        }
    }

    /// Parse the runtime spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "blocking" => Some(RuntimeKind::Blocking),
            "embassy" => Some(RuntimeKind::Embassy),
            _ => None,
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(RuntimeKind::Blocking),
            1 => Some(RuntimeKind::Embassy),
            _ => None,
        }
    }
}

/// Where `print!`/log output goes.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum ConsoleKind {
    #[default]
    Uart = 0,
    JtagSerial = 1,
}

impl ConsoleKind {
    /// The spelling `<console type="...">` uses.
    pub const fn as_str(self) -> &'static str {
        match self {
            ConsoleKind::Uart => "uart",
            ConsoleKind::JtagSerial => "jtag-serial",
        }
    }

    /// Parse the console spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "uart" => Some(ConsoleKind::Uart),
            "jtag-serial" => Some(ConsoleKind::JtagSerial),
            _ => None,
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(ConsoleKind::Uart),
            1 => Some(ConsoleKind::JtagSerial),
            _ => None,
        }
    }
}

/// The flash chip size an `<ota>` element lays its partition table out for.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum FlashSize {
    Mb2 = 0,
    #[default]
    Mb4 = 1,
    Mb8 = 2,
    Mb16 = 3,
}

impl FlashSize {
    /// Every choice, in size order.
    pub const CHOICES: [&'static str; 4] = ["2MB", "4MB", "8MB", "16MB"];

    /// The size in bytes.
    pub const fn bytes(self) -> u32 {
        match self {
            FlashSize::Mb2 => 2 * 1024 * 1024,
            FlashSize::Mb4 => 4 * 1024 * 1024,
            FlashSize::Mb8 => 8 * 1024 * 1024,
            FlashSize::Mb16 => 16 * 1024 * 1024,
        }
    }

    /// The choice spelling.
    pub const fn choice(self) -> &'static str {
        match self {
            FlashSize::Mb2 => "2MB",
            FlashSize::Mb4 => "4MB",
            FlashSize::Mb8 => "8MB",
            FlashSize::Mb16 => "16MB",
        }
    }

    /// Parse a flash size choice.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "2MB" => Some(FlashSize::Mb2),
            "4MB" => Some(FlashSize::Mb4),
            "8MB" => Some(FlashSize::Mb8),
            "16MB" => Some(FlashSize::Mb16),
            _ => None,
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(FlashSize::Mb2),
            1 => Some(FlashSize::Mb4),
            2 => Some(FlashSize::Mb8),
            3 => Some(FlashSize::Mb16),
            _ => None,
        }
    }
}

/// A log level, in the `<logger>` element's vocabulary.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LogLevel {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl LogLevel {
    /// Every choice, in severity order.
    pub const CHOICES: [&'static str; 6] = ["none", "error", "warn", "info", "debug", "trace"];

    /// Parse a `<logger>` level or rule.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => LogLevel::Off,
            "error" => LogLevel::Error,
            "warn" => LogLevel::Warn,
            "info" => LogLevel::Info,
            "debug" => LogLevel::Debug,
            "trace" => LogLevel::Trace,
            _ => return None,
        })
    }

    /// The `<logger>` option spelling (`none` for `Off`).
    pub const fn choice(self) -> &'static str {
        match self {
            LogLevel::Off => "none",
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    /// The ESP_LOG spelling (`off` for `Off`).
    pub const fn esp_log(self) -> &'static str {
        match self {
            LogLevel::Off => "off",
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    /// The generated logger filter variant spelling.
    pub const fn variant(self) -> &'static str {
        match self {
            LogLevel::Off => "Off",
            LogLevel::Error => "Error",
            LogLevel::Warn => "Warn",
            LogLevel::Info => "Info",
            LogLevel::Debug => "Debug",
            LogLevel::Trace => "Trace",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(LogLevel::Off),
            1 => Some(LogLevel::Error),
            2 => Some(LogLevel::Warn),
            3 => Some(LogLevel::Info),
            4 => Some(LogLevel::Debug),
            5 => Some(LogLevel::Trace),
            _ => None,
        }
    }
}

/// Packed logger-rule value for "inherit".
pub const LOG_RULE_INHERIT: u8 = 6;
/// Packed logger-rule value for "no value".
pub const LOG_RULE_UNSET: u8 = 0xFF;

/// The spelling of a packed logger rule (`inherit`, a level, or `unset`).
pub const fn log_rule_name(value: u8) -> &'static str {
    match value {
        LOG_RULE_INHERIT => "inherit",
        0 => "none",
        1 => "error",
        2 => "warn",
        3 => "info",
        4 => "debug",
        5 => "trace",
        _ => "unset",
    }
}

/// The idle output level or starting level of a pin line.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinLevel {
    None = 0,
    Low = 1,
    High = 2,
}

impl PinLevel {
    /// The spelling used by dumps.
    pub const fn as_str(self) -> &'static str {
        match self {
            PinLevel::None => "none",
            PinLevel::Low => "low",
            PinLevel::High => "high",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(PinLevel::None),
            1 => Some(PinLevel::Low),
            2 => Some(PinLevel::High),
            _ => None,
        }
    }
}

/// The input pull resistor of a pin line.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinPull {
    None = 0,
    Up = 1,
    Down = 2,
}

impl PinPull {
    /// The spelling used by dumps.
    pub const fn as_str(self) -> &'static str {
        match self {
            PinPull::None => "none",
            PinPull::Up => "up",
            PinPull::Down => "down",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(PinPull::None),
            1 => Some(PinPull::Up),
            2 => Some(PinPull::Down),
            _ => None,
        }
    }
}

/// How a device binding attaches to a provider.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingStyle {
    None = 0,
    Address = 1,
    SpiConfig = 2,
    Pool = 3,
    Rmt = 4,
}

impl BindingStyle {
    /// The manifest spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            BindingStyle::None => "none",
            BindingStyle::Address => "address",
            BindingStyle::SpiConfig => "spi_config",
            BindingStyle::Pool => "pool",
            BindingStyle::Rmt => "rmt",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(BindingStyle::None),
            1 => Some(BindingStyle::Address),
            2 => Some(BindingStyle::SpiConfig),
            3 => Some(BindingStyle::Pool),
            4 => Some(BindingStyle::Rmt),
            _ => None,
        }
    }
}

/// Which recipe door lowers a tag.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeKind {
    Pin = 0,
    Driver = 1,
    Service = 2,
    Peripheral = 3,
}

impl RecipeKind {
    /// The spelling used by dumps.
    pub const fn as_str(self) -> &'static str {
        match self {
            RecipeKind::Pin => "pin",
            RecipeKind::Driver => "driver",
            RecipeKind::Service => "service",
            RecipeKind::Peripheral => "peripheral",
        }
    }

    /// The variant for a packed byte.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(RecipeKind::Pin),
            1 => Some(RecipeKind::Driver),
            2 => Some(RecipeKind::Service),
            3 => Some(RecipeKind::Peripheral),
            _ => None,
        }
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for ConsoleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for FlashSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.choice())
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.choice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_and_console_round_trip() {
        for kind in [RuntimeKind::Blocking, RuntimeKind::Embassy] {
            assert_eq!(RuntimeKind::parse(kind.as_str()), Some(kind));
            assert_eq!(RuntimeKind::from_u8(kind as u8), Some(kind));
        }
        for kind in [ConsoleKind::Uart, ConsoleKind::JtagSerial] {
            assert_eq!(ConsoleKind::parse(kind.as_str()), Some(kind));
            assert_eq!(ConsoleKind::from_u8(kind as u8), Some(kind));
        }
        assert_eq!(RuntimeKind::parse("other"), None);
        assert_eq!(ConsoleKind::parse("other"), None);
    }

    #[test]
    fn flash_and_log_levels_round_trip() {
        for size in [
            FlashSize::Mb2,
            FlashSize::Mb4,
            FlashSize::Mb8,
            FlashSize::Mb16,
        ] {
            assert_eq!(FlashSize::parse(size.choice()), Some(size));
            assert_eq!(FlashSize::from_u8(size as u8), Some(size));
        }
        assert_eq!(FlashSize::Mb2.bytes(), 2 * 1024 * 1024);
        assert_eq!(FlashSize::Mb16.bytes(), 16 * 1024 * 1024);
        assert_eq!(FlashSize::default(), FlashSize::Mb4);
        for level in [
            LogLevel::Off,
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ] {
            assert_eq!(LogLevel::parse(level.choice()), Some(level));
            assert_eq!(LogLevel::from_u8(level as u8), Some(level));
        }
        assert_eq!(LogLevel::Off.esp_log(), "off");
        assert_eq!(LogLevel::Info.variant(), "Info");
        assert_eq!(log_rule_name(LOG_RULE_INHERIT), "inherit");
        assert_eq!(log_rule_name(LOG_RULE_UNSET), "unset");
        assert_eq!(log_rule_name(LogLevel::Warn as u8), "warn");
    }

    #[test]
    fn packed_enums_round_trip() {
        assert_eq!(InitStage::from_u8(0), Some(InitStage::Hardware));
        assert_eq!(InitStage::from_u8(1), Some(InitStage::Software));
        assert_eq!(InitStage::from_u8(2), None);
        assert_eq!(Init::default(), Init::Boot);
        assert_eq!(Init::from_u8(1), Some(Init::Deferred));
        assert_eq!(Init::from_u8(2), None);
        assert_eq!(ValueKind::from_u8(3), Some(ValueKind::Enum));
        assert_eq!(ValueKind::from_u8(9), None);
        assert_eq!(BindingStyle::from_u8(2), Some(BindingStyle::SpiConfig));
        assert_eq!(BindingStyle::from_u8(9), None);
        assert_eq!(RecipeKind::from_u8(3), Some(RecipeKind::Peripheral));
        assert_eq!(RecipeKind::from_u8(9), None);
        assert_eq!(PinLevel::from_u8(2), Some(PinLevel::High));
        assert_eq!(PinLevel::from_u8(9), None);
        assert_eq!(PinPull::from_u8(1), Some(PinPull::Up));
        assert_eq!(PinPull::from_u8(9), None);
    }
}
