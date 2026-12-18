//! PWM outputs on the chip's LEDC block (`<ledc>`, `bus "ledc"`).
//!
//! `esp-hal`'s LEDC types borrow: a `Channel<'a, S>` names the `Timer<'a, S>` it
//! takes its period from. A channel stored on `Devices` must therefore borrow a
//! timer that lives for the whole program, so the *generated* code declares two
//! kinds of storage (`no_static_storage_in_runtime`): one
//! [`LedcControllerStorage`] per project, because every `<ledc>` timer borrows
//! the same controller block and the block is built exactly once; and one
//! [`LedcTimerStorage`] per `<ledc>` element, for that element's timer.
//!
//! The timer number and the channel number are `esp-hal` enums whose variants
//! are chip-specific (`Channel6` does not exist on `esp32c3`). The generated
//! template spells the variant it needs — lowering has already bounded it by
//! the chip's channel count — and this module never maps a `u8` onto one.
//!
//! [`PwmChannel`] forwards to `embedded-hal`'s `SetDutyCycle`, so a driver
//! written against the trait accepts it directly; `set_duty_pct`, `start_fade`
//! and `is_fade_running` are the percentage-scale conveniences `esp-hal`
//! exposes. PWM is a blocking peripheral: an embassy project stores the channel
//! as a plain field (not an `AsyncMutex`) because there is no async half.

use esp_hal::gpio::DriveMode;
use esp_hal::ledc::channel::{Channel, ChannelIFace};
use esp_hal::ledc::timer::{Timer, TimerIFace};
use esp_hal::ledc::{LSGlobalClkSource, Ledc, LowSpeed};
use esp_hal::time::Rate;

/// The timer number a generated `LedcTimer::build_in` call names
/// (`espforge_runtime::LedcTimerId::Timer0`). A re-export rather than a runtime
/// enum because `esp-hal` gates `Channel6`/`Channel7` on the chip's channel
/// count, and a runtime match over them would not compile on a six-channel
/// part.
pub use esp_hal::ledc::timer::Number as LedcTimerId;

/// The channel number a generated `PwmChannel::build` call names
/// (`espforge_runtime::LedcChannelId::Channel0`). See [`LedcTimerId`] for why
/// this is a re-export.
pub use esp_hal::ledc::channel::Number as LedcChannelId;

/// The LEDC driver's error, named once so a manifest never spells the
/// `esp-hal` types.
///
/// `esp-hal` has a separate error for timers and channels; this joins them so
/// one `Result` covers building both. `Duty` is the bit count the schema let
/// through and no `esp-hal` variant names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LedcError {
    Timer(esp_hal::ledc::timer::Error),
    Channel(esp_hal::ledc::channel::Error),
    Duty(u8),
}

impl From<esp_hal::ledc::timer::Error> for LedcError {
    fn from(error: esp_hal::ledc::timer::Error) -> Self {
        LedcError::Timer(error)
    }
}

impl From<esp_hal::ledc::channel::Error> for LedcError {
    fn from(error: esp_hal::ledc::channel::Error) -> Self {
        LedcError::Channel(error)
    }
}

impl embedded_hal::pwm::Error for LedcError {
    fn kind(&self) -> embedded_hal::pwm::ErrorKind {
        embedded_hal::pwm::ErrorKind::Other
    }
}

/// The `static` a project's LEDC controller needs.
///
/// Declared **once per project** in the generated code, however many `<ledc>`
/// timers exist: two controllers over one block would own the same silicon
/// twice. The first timer to be built installs the slow clock source.
pub struct LedcControllerStorage {
    ledc: static_cell::StaticCell<Ledc<'static>>,
}

impl LedcControllerStorage {
    pub const fn new() -> Self {
        Self {
            ledc: static_cell::StaticCell::new(),
        }
    }
}

impl Default for LedcControllerStorage {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the project's LEDC block from the chip's `LEDC` peripheral.
///
/// The generated `Devices::new` calls this exactly once, before the first
/// timer, and every timer borrows the `&'static Ledc` it returns.
pub fn ledc_controller(
    storage: &'static LedcControllerStorage,
    peripheral: esp_hal::peripherals::LEDC<'static>,
) -> &'static Ledc<'static> {
    let ledc = storage.ledc.init(Ledc::new(peripheral));
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    ledc
}

/// The `static` one `<ledc>` timer needs: that element's timer.
///
/// Declared once per element, so two `<ledc>` timers can never initialise the
/// same cell.
pub struct LedcTimerStorage {
    timer: static_cell::StaticCell<Timer<'static, LowSpeed>>,
}

impl LedcTimerStorage {
    pub const fn new() -> Self {
        Self {
            timer: static_cell::StaticCell::new(),
        }
    }
}

impl Default for LedcTimerStorage {
    fn default() -> Self {
        Self::new()
    }
}

/// The timer configuration an `<ledc>` element records.
#[derive(Debug, Clone, Copy)]
pub struct LedcTimerConfig {
    /// The waveform period, e.g. 24 kHz for an LED, 50 Hz for a servo.
    pub frequency: Rate,
    /// The duty resolution in bits (`5bit`..`14bit` in the catalogue).
    pub duty_bits: u8,
}

/// One configured low-speed timer, as `Devices` stores it.
///
/// `Copy`: the handle is two shared references, and every channel built from
/// it ties itself to the same `'static` timer.
#[derive(Clone, Copy)]
pub struct LedcTimer {
    ledc: &'static Ledc<'static>,
    timer: &'static Timer<'static, LowSpeed>,
}

impl LedcTimer {
    /// Build and configure a timer on the project's LEDC block.
    ///
    /// The generated code passes the `&'static Ledc` that
    /// [`ledc_controller`] returned and `LedcTimerId::Timer0..3`; no arithmetic
    /// hides in this module.
    pub fn build_in(
        storage: &'static LedcTimerStorage,
        ledc: &'static Ledc<'static>,
        number: LedcTimerId,
        config: LedcTimerConfig,
    ) -> Result<Self, LedcError> {
        let timer = storage.timer.init(ledc.timer::<LowSpeed>(number));
        timer.configure(esp_hal::ledc::timer::config::Config {
            duty: duty(config.duty_bits)?,
            clock_source: esp_hal::ledc::timer::LSClockSource::APBClk,
            frequency: config.frequency,
        })?;
        Ok(Self { ledc, timer })
    }

    /// The waveform period the timer was configured at.
    pub fn frequency(&self) -> Rate {
        self.timer.freq().unwrap_or(Rate::from_hz(0))
    }
}

/// The duty resolution variant for a bit count the catalogue offers.
fn duty(bits: u8) -> Result<esp_hal::ledc::timer::config::Duty, LedcError> {
    Ok(match bits {
        5 => esp_hal::ledc::timer::config::Duty::Duty5Bit,
        6 => esp_hal::ledc::timer::config::Duty::Duty6Bit,
        7 => esp_hal::ledc::timer::config::Duty::Duty7Bit,
        8 => esp_hal::ledc::timer::config::Duty::Duty8Bit,
        9 => esp_hal::ledc::timer::config::Duty::Duty9Bit,
        10 => esp_hal::ledc::timer::config::Duty::Duty10Bit,
        11 => esp_hal::ledc::timer::config::Duty::Duty11Bit,
        12 => esp_hal::ledc::timer::config::Duty::Duty12Bit,
        13 => esp_hal::ledc::timer::config::Duty::Duty13Bit,
        14 => esp_hal::ledc::timer::config::Duty::Duty14Bit,
        // The schema's `choices` bound this; a value outside them is a
        // template that drifted, not a user error.
        other => return Err(LedcError::Duty(other)),
    })
}

/// One configured PWM output, as `Devices` stores it.
pub struct PwmChannel {
    channel: Channel<'static, LowSpeed>,
}

impl PwmChannel {
    /// Build and configure a channel on `timer`, driving `pin`.
    ///
    /// `number` is the `LedcChannelId` variant the generated template spells;
    /// `duty_pct` is the channel's initial brightness (0..=100).
    pub fn build(
        timer: LedcTimer,
        number: LedcChannelId,
        pin: impl esp_hal::gpio::interconnect::PeripheralOutput<'static>,
        duty_pct: u8,
    ) -> Result<Self, LedcError> {
        let mut channel = timer.ledc.channel::<LowSpeed>(number, pin);
        channel.configure(esp_hal::ledc::channel::config::Config {
            timer: timer.timer,
            duty_pct,
            drive_mode: DriveMode::PushPull,
        })?;
        Ok(Self { channel })
    }

    /// The constructor a manifest names: the bus template already built and
    /// configured the channel, so this keeps the driver's field type stable.
    ///
    /// Fallible to match every bundled driver constructor: the channel itself
    /// was built and reported at boot, and this step cannot fail.
    pub fn from_endpoint(channel: Self) -> Result<Self, crate::DeviceErrorKind> {
        Ok(channel)
    }

    /// Set the duty cycle as a percentage (0..=100).
    pub fn set_duty_pct(&self, duty_pct: u8) -> Result<(), LedcError> {
        self.channel.set_duty(duty_pct).map_err(Into::into)
    }

    /// Fade from `start_duty_pct` to `end_duty_pct` over `duration_ms`.
    pub fn start_fade(
        &self,
        start_duty_pct: u8,
        end_duty_pct: u8,
        duration_ms: u16,
    ) -> Result<(), LedcError> {
        self.channel
            .start_duty_fade(start_duty_pct, end_duty_pct, duration_ms)
            .map_err(Into::into)
    }

    /// Whether a fade started with [`Self::start_fade`] is still running.
    pub fn is_fade_running(&self) -> bool {
        self.channel.is_duty_fade_running()
    }
}

impl embedded_hal::pwm::ErrorType for PwmChannel {
    type Error = LedcError;
}

/// `embedded-hal`'s duty-cycle trait, so a crate generic over it accepts a
/// channel directly. The range is the timer's resolution: `max_duty_cycle` is
/// `2^bits`, matching `esp-hal`'s own channel implementation.
impl embedded_hal::pwm::SetDutyCycle for PwmChannel {
    fn max_duty_cycle(&self) -> u16 {
        embedded_hal::pwm::SetDutyCycle::max_duty_cycle(&self.channel)
    }

    fn set_duty_cycle(&mut self, duty: u16) -> Result<(), Self::Error> {
        embedded_hal::pwm::SetDutyCycle::set_duty_cycle(&mut self.channel, duty).map_err(Into::into)
    }
}
