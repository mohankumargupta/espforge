//! Protocol and platform vocabulary owned by the schema.
//!
//! These types are not board structure: the IR stores neutral values, and the
//! schema owns the meaning and spellings of the choices lowering resolves.

/// Which async model the generated project uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    Blocking,
    Embassy,
}

impl Runtime {
    /// The spelling `<runtime type="...">` and the machine format use.
    pub fn as_str(self) -> &'static str {
        match self {
            Runtime::Blocking => "blocking",
            Runtime::Embassy => "embassy",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "blocking" => Some(Runtime::Blocking),
            "embassy" => Some(Runtime::Embassy),
            _ => None,
        }
    }
}

/// Where `print!`/log output goes (esp-println's backend).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Console {
    #[default]
    Uart,
    JtagSerial,
}

impl Console {
    pub fn as_str(self) -> &'static str {
        match self {
            Console::Uart => "uart",
            Console::JtagSerial => "jtag-serial",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "uart" => Some(Console::Uart),
            "jtag-serial" => Some(Console::JtagSerial),
            _ => None,
        }
    }
}

/// The flash chip size an `<ota>` element lays its partition table out for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FlashSize {
    Mb2,
    #[default]
    Mb4,
    Mb8,
    Mb16,
}

impl FlashSize {
    pub const CHOICES: [&'static str; 4] = ["2MB", "4MB", "8MB", "16MB"];

    pub const fn bytes(self) -> u32 {
        match self {
            FlashSize::Mb2 => 2 * 1024 * 1024,
            FlashSize::Mb4 => 4 * 1024 * 1024,
            FlashSize::Mb8 => 8 * 1024 * 1024,
            FlashSize::Mb16 => 16 * 1024 * 1024,
        }
    }

    pub fn choice(self) -> &'static str {
        match self {
            FlashSize::Mb2 => "2MB",
            FlashSize::Mb4 => "4MB",
            FlashSize::Mb8 => "8MB",
            FlashSize::Mb16 => "16MB",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "2MB" => Some(FlashSize::Mb2),
            "4MB" => Some(FlashSize::Mb4),
            "8MB" => Some(FlashSize::Mb8),
            "16MB" => Some(FlashSize::Mb16),
            _ => None,
        }
    }
}

/// What `<ota />` asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtaMeta {
    pub flash_size: FlashSize,
    pub rollback: bool,
}

/// A log level, in the `<logger>` element's vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const CHOICES: [&'static str; 6] = ["none", "error", "warn", "info", "debug", "trace"];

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
    pub fn choice(self) -> &'static str {
        match self {
            LogLevel::Off => "none",
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    pub fn esp_log(self) -> &'static str {
        match self {
            LogLevel::Off => "off",
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    pub fn variant(self) -> &'static str {
        match self {
            LogLevel::Off => "Off",
            LogLevel::Error => "Error",
            LogLevel::Warn => "Warn",
            LogLevel::Info => "Info",
            LogLevel::Debug => "Debug",
            LogLevel::Trace => "Trace",
        }
    }
}

/// What `<logger>` asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggerConfig {
    pub level: LogLevel,
    pub drivers: Option<LogLevel>,
    pub network: Option<LogLevel>,
    pub hal: Option<LogLevel>,
}

impl LoggerConfig {
    pub fn silenced(self) -> bool {
        self.level == LogLevel::Off
    }
}

/// Which level asserts an SPI device's chip select.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CsPolarity {
    #[default]
    ActiveLow,
    ActiveHigh,
}

/// A device's own SPI transfer configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpiConfig {
    pub khz: u32,
    pub mode: u8,
}

/// Which way a raw RMT channel moves pulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtDirection {
    Tx,
    Rx,
}

impl RmtDirection {
    pub fn tag(self) -> &'static str {
        match self {
            RmtDirection::Tx => "rmt_tx",
            RmtDirection::Rx => "rmt_rx",
        }
    }

    pub fn channels<'a>(self, tx: &'a [u8], rx: &'a [u8]) -> &'a [u8] {
        match self {
            RmtDirection::Tx => tx,
            RmtDirection::Rx => rx,
        }
    }
}

/// A channel's idle output level (TX only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtLevel {
    Low,
    High,
}

/// UART parity, in the schema's own vocabulary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Parity {
    #[default]
    None,
    Even,
    Odd,
}

/// UART stop bits, in the schema's own vocabulary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StopBits {
    #[default]
    One,
    Two,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Framing {
    pub parity: Parity,
    pub stop_bits: StopBits,
}
