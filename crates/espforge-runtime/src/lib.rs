//! espforge-runtime: no_std runtime support for generated firmware projects.
//!
//! The generated entry point builds a [`Logger`] and a [`Delay`], stores them
//! on the project's `Context`, and hands that to the user's `app`. Everything
//! the app touches comes from here, so the app never names `esp-hal` itself.
//!
//! Target-only in practice, but it compiles on the host too (the esp-hal parts
//! live behind one cfg), so `cargo build`/`cargo test` on the workspace work.
//!
//! # Per-instance storage
//!
//! A singleton never hides its storage in a `static`: `I2cBus::build_in`,
//! `SpiBus::build_in`/`build_write_only_in`, `WifiStation::new` and
//! `HttpClient::new_in` take a `&'static` storage value (`I2cBusStorage`,
//! `SpiBusStorage`, `WifiStorage`, `HttpClientStorage`) that the generated code
//! declares once per element. Two buses, two radios or two clients therefore
//! cannot share a cell, and a cell can never be initialised twice because no
//! element's storage is reused. The older constructors (`I2cBus::build`,
//! `SpiBus::build`, `HttpClient::new`) are gone: a project that
//! pins an earlier runtime must be regenerated to get the `*_in` call sites.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_types,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_types,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]

/// Wall time and the NTP era. Host-testable: the arithmetic names no chip API,
/// and the `Clock` handle only appears once the `embassy` feature is on.
pub mod clock;
pub use clock::*;

/// Deferred device construction: build the handle at boot, initialise the part
/// after `app::setup`. Host-testable: a factory is plain Rust, and only the
/// async half needs the `embassy` feature.
mod deferred;
pub use deferred::*;

/// The target-aware logger `<logger>` configures.
///
/// The generated code owns the one logger `static` (and the rule table), so
/// this module adds no storage of its own: `espforge_runtime::FilteredLogger`
/// is a value, and [`init`] installs the reference the project declared.
pub mod logger;
pub use logger::{FilterRule, FilteredLogger, init as init_logger};

/// Logging handle stored on the generated `Context`. Forwards to the `log`
/// facade; the generated project installs the sink (esp-println, directly or
/// through [`FilteredLogger`]).
#[derive(Clone, Copy)]
pub struct Logger;

impl Logger {
    pub fn new() -> Self {
        Logger
    }
    pub fn info(&self, msg: impl core::fmt::Display) {
        log::info!("{}", msg);
    }
    pub fn warn(&self, msg: impl core::fmt::Display) {
        log::warn!("{}", msg);
    }
    pub fn error(&self, msg: impl core::fmt::Display) {
        log::error!("{}", msg);
    }
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a device could not be constructed.
///
/// A driver returns this, not a panic: one loose jumper is a named, logged
/// failure instead of an infinite boot loop before `app::setup()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceErrorKind {
    /// The part did not answer, or rejected its initialization sequence.
    Init,
    /// The bus rejected a transaction while the device was being set up.
    Bus,
}

impl core::fmt::Display for DeviceErrorKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DeviceErrorKind::Init => f.write_str("initialization failed"),
            DeviceErrorKind::Bus => f.write_str("bus setup failed"),
        }
    }
}

/// A device that failed to construct, named by its `.espf` id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceError {
    /// The element id as written in the project file (`oled`).
    pub device: &'static str,
    /// Why the driver refused.
    pub kind: DeviceErrorKind,
}

impl core::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "device `{}`: {}", self.device, self.kind)
    }
}

/// Everything that needs esp-hal. One module, one re-export: adding a runtime
/// type costs a `pub use` here instead of another repeated `cfg` on every
/// call site.
#[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
mod hw {
    mod config;
    mod i2c;
    mod ledc;
    mod spi;
    mod uart;
    pub use config::*;
    pub use i2c::*;
    pub use ledc::*;
    pub use spi::*;
    pub use uart::*;

    // The two driver modes, re-exported so a generated `Devices` field spells
    // `espforge_runtime::UartDevice<espforge_runtime::Blocking>` rather than the
    // `esp-hal` path.
    pub use esp_hal::{Async, Blocking};

    /// Raw RMT pulse channels ([`PulseCode`], [`RmtError`], the channel
    /// endpoint aliases), behind the `rmt` feature: a project with no RMT
    /// element never compiles `esp_hal::rmt`, which does not exist on
    /// `esp32c2`/`esp32c61`.
    #[cfg(feature = "rmt")]
    mod rmt;
    #[cfg(feature = "rmt")]
    pub use rmt::*;

    /// Hardware pulse counters ([`PcntUnit`], [`PulseCounter`],
    /// [`RotaryEncoder`]), behind the `pcnt` feature: a project with no
    /// `<pcnt>` never compiles `esp_hal::pcnt`, which does not exist on
    /// `esp32c2`/`esp32c3`/`esp32c61`.
    #[cfg(feature = "pcnt")]
    mod pcnt;
    #[cfg(feature = "pcnt")]
    pub use pcnt::*;

    /// On-chip ADC inputs ([`AdcInput`], [`AsyncAdcInput`], [`Attenuation`]),
    /// behind the `adc` feature: a project with no `<adc>` never compiles
    /// `esp_hal::analog::adc`.
    #[cfg(feature = "adc")]
    mod adc;
    #[cfg(feature = "adc")]
    pub use adc::*;

    /// The Wi-Fi station driver ([`WifiStation`], [`WifiConfig`], [`WifiError`]),
    /// behind the `wifi` feature: a project with no radio never compiles it.
    #[cfg(feature = "wifi")]
    mod wifi;
    #[cfg(feature = "wifi")]
    pub use wifi::*;

    /// Dual-slot A/B OTA updates ([`Ota`], [`OtaStorage`], [`OtaError`]),
    /// behind the `ota` feature: a project without `<ota />` never compiles
    /// `esp-hal-ota` or touches flash.
    #[cfg(feature = "ota")]
    mod ota;
    #[cfg(feature = "ota")]
    pub use ota::*;

    // `InputPin` names the esp-hal trait here; the public `InputPin`/`OutputPin`
    // names below are the concrete wrappers a manifest's type string spells.
    use esp_hal::gpio::InputPin as EspInputPin;
    use esp_hal::gpio::{Flex, Input, InputConfig, Pin};

    /// The concrete output wrapper a manifest names in its `type` string.
    pub type OutputPin = esp_hal::gpio::Output<'static>;

    /// The concrete input wrapper a manifest names in its `type` string.
    pub type InputPin = esp_hal::gpio::Input<'static>;

    /// The pin wrappers, re-exported so a manifest never spells
    /// `esp_hal::gpio::..` itself: an `esp-hal` upgrade then changes this crate
    /// and no external manifest.
    pub mod gpio {
        pub use esp_hal::gpio::{Flex, Input, Output};
    }

    /// Delay handle stored on the generated `Context`.
    ///
    /// - blocking (default): `delay_ms` blocks via `esp_hal::delay::Delay`.
    /// - `embassy` feature: `delay_ms` is `async` and yields via `embassy_time`.
    #[derive(Clone, Copy)]
    pub struct Delay {
        inner: esp_hal::delay::Delay,
    }

    impl Delay {
        pub fn new() -> Self {
            Delay {
                inner: esp_hal::delay::Delay::new(),
            }
        }

        #[cfg(not(feature = "embassy"))]
        pub fn delay_ms(&self, ms: u32) {
            self.inner.delay_millis(ms);
        }

        #[cfg(feature = "embassy")]
        pub async fn delay_ms(&self, ms: u32) {
            embassy_time::Timer::after(embassy_time::Duration::from_millis(ms as u64)).await;
        }

        /// Busy-waits for `ns` nanoseconds. Used by the SPI device for the
        /// `DelayNs` op inside a transaction; those waits are microsecond
        /// scale, so a busy wait is fine even under embassy.
        pub fn delay_ns(&self, ns: u32) {
            self.inner.delay_nanos(ns);
        }

        /// Busy-waits for `us` microseconds, always synchronously.
        ///
        /// Bit-banged parts (`hx711`'s clock, a DHT start pulse, a TM1637
        /// start condition) need microsecond-scale slots that must not yield
        /// mid-transfer, so this is deliberately not `delay_ms`: on an embassy
        /// board `delay_ms` is async and would let another task run between two
        /// edges of one frame.
        pub fn delay_us_blocking(&self, us: u32) {
            self.inner.delay_micros(us);
        }
    }

    impl Default for Delay {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The blocking wait `embedded-hal-bus`'s SPI adapters take, so a
    /// configured device endpoint can honour a transaction's `DelayNs` operation.
    impl embedded_hal::delay::DelayNs for Delay {
        fn delay_ns(&mut self, ns: u32) {
            self.inner.delay_nanos(ns);
        }
    }

    /// The async wait an embassy-only crate takes. Both traits are implemented:
    /// a blocking driver keeps the busy-wait above, and an async one awaits the
    /// executor's timer instead of spinning.
    #[cfg(feature = "embassy")]
    impl embedded_hal_async::delay::DelayNs for Delay {
        async fn delay_ns(&mut self, ns: u32) {
            embassy_time::Timer::after(embassy_time::Duration::from_nanos(ns as u64)).await;
        }
    }

    /// The standard bus-sharing adapters, re-exported so generated code names
    /// them through this crate and a project never adds the dependency itself.
    pub use embedded_hal_bus;

    /// An LED on a GPIO output.
    ///
    /// Interior mutability lives in the container, not here: on a blocking
    /// board the app holds `&mut Led`, and on an embassy board it holds an
    /// `AsyncMutexGuard<'_, Led>`. Both reach these `&mut self` methods.
    pub struct Led {
        pin: esp_hal::gpio::Output<'static>,
        active_low: bool,
    }

    impl Led {
        /// `pin` is the output pin moved in by value. The LED starts *off*:
        /// an active-low LED is off while the pin reads high.
        pub fn new(pin: impl esp_hal::gpio::OutputPin + 'static, active_low: bool) -> Self {
            let off = if active_low { Level::High } else { Level::Low };
            Led {
                pin: esp_hal::gpio::Output::new(pin, off, OutputConfig::default()),
                active_low,
            }
        }

        pub fn on(&mut self) {
            let level = if self.active_low {
                Level::Low
            } else {
                Level::High
            };
            self.pin.set_level(level);
        }

        pub fn off(&mut self) {
            let level = if self.active_low {
                Level::High
            } else {
                Level::Low
            };
            self.pin.set_level(level);
        }

        pub fn toggle(&mut self) {
            self.pin.toggle();
        }
    }

    /// `button` device: a single GPIO input with an optional pull-up, wired
    /// move-by-value (ADR-008).
    ///
    /// Like [`Led`], the pin is a plain field: the device's container supplies
    /// the mutability (`&mut Button` on blocking, an `AsyncMutexGuard` on
    /// embassy), so a spawned task reaches `wait_for_pressed` through its
    /// guard rather than an inner `RefCell`.
    pub struct Button {
        pin: Input<'static>,
        pull_up: bool,
    }

    impl Button {
        /// `pin` is the input pin moved in by value. `pull_up` selects the
        /// internal pull resistor: a pulled-up button reads low when pressed
        /// (the pin wired to ground through the switch).
        pub fn new(pin: impl EspInputPin + 'static, pull_up: bool) -> Self {
            let pull = if pull_up { Pull::Up } else { Pull::None };
            Button {
                pin: Input::new(pin, InputConfig::default().with_pull(pull)),
                pull_up,
            }
        }

        /// Current pressed state. Pulled-up buttons read low when pressed.
        pub fn is_pressed(&mut self) -> bool {
            if self.pull_up {
                self.pin.is_low()
            } else {
                self.pin.is_high()
            }
        }

        /// Asynchronously wait until the button is pressed (edge-triggered, not
        /// polled). Pulled-up buttons read low when pressed, so we wait for low;
        /// otherwise we wait for high. Requires the `embassy` feature so the
        /// shared context can be borrowed by a spawned task while waiting.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_pressed(&mut self) {
            if self.pull_up {
                self.pin.wait_for_low().await;
            } else {
                self.pin.wait_for_high().await;
            }
        }
    }

    /// A GPIO line the app both drives and reads.
    ///
    /// A one-wire part (a DHT11/DHT22, a DS18B20) shares one line: the app
    /// pulls it low to start a transfer, then releases it so the pull-up — or
    /// the part — sets the level it reads. `esp-hal`'s `Flex` is the pin, and
    /// this type keeps the two states explicit so a driver cannot leave a line
    /// it drove still driven.
    ///
    /// The line starts released: nothing drives it until the driver asks.
    pub struct Bidirectional {
        pin: Flex<'static>,
    }

    impl Bidirectional {
        /// `pin` is the line moved in by value; `pull` is the resistor it reads
        /// through while released.
        pub fn new(pin: impl Pin + 'static, pull: Pull) -> Self {
            let mut pin = Flex::new(pin);
            pin.apply_input_config(&InputConfig::default().with_pull(pull));
            pin.set_input_enable(true);
            pin.set_output_enable(false);
            Self { pin }
        }

        /// Drive the line as an output at `level`.
        pub fn drive(&mut self, level: Level) {
            self.pin.set_level(level);
            self.pin.set_output_enable(true);
        }

        /// Release the line: the output driver off, so the pull resistor sets
        /// the level other devices and this one read.
        pub fn release(&mut self) {
            self.pin.set_output_enable(false);
        }

        /// The level the line reads.
        pub fn level(&self) -> Level {
            self.pin.level()
        }

        /// Whether the line reads high.
        pub fn is_high(&self) -> bool {
            self.pin.is_high()
        }

        /// Whether the line reads low.
        pub fn is_low(&self) -> bool {
            self.pin.is_low()
        }
    }

    /// The standard digital traits, so a crate generic over
    /// `InputPin + OutputPin` accepts a shared line directly.
    ///
    /// `set_high` drives the line high; `release` stays the way to go high-Z,
    /// because a driver that relies on the pull-up must not drive high.
    impl embedded_hal::digital::ErrorType for Bidirectional {
        type Error = core::convert::Infallible;
    }

    impl embedded_hal::digital::InputPin for Bidirectional {
        fn is_high(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_high())
        }

        fn is_low(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_low())
        }
    }

    impl embedded_hal::digital::OutputPin for Bidirectional {
        fn set_low(&mut self) -> Result<(), Self::Error> {
            self.drive(Level::Low);
            Ok(())
        }

        fn set_high(&mut self) -> Result<(), Self::Error> {
            self.drive(Level::High);
            Ok(())
        }
    }

    /// A GPIO line that is only ever pulled low or released.
    ///
    /// This is the electrical contract `tm1637`, `dht11`/`dht22` and 1-Wire
    /// share: an external pull-up supplies the high level, the driver shorts the
    /// line to ground to signal a zero, and letting go is how it signals a one.
    /// Driving the line high would fight another device that is driving it low,
    /// so `set_high` releases instead of driving.
    pub struct OpenDrainPin {
        pin: Flex<'static>,
        pull: Pull,
    }

    impl OpenDrainPin {
        /// `pin` is the line moved in by value; `level` is the idle level it is
        /// left at (high for a released bus line) and `pull` the resistor it
        /// reads through.
        pub fn new(pin: impl Pin + 'static, level: Level, pull: Pull) -> Self {
            let mut pin = Flex::new(pin);
            pin.apply_input_config(&InputConfig::default().with_pull(pull));
            pin.set_input_enable(true);
            pin.set_level(level);
            pin.set_output_enable(false);
            Self { pin, pull }
        }

        /// Pull the line low: the output driver on, sinking the pull-up.
        pub fn drive_low(&mut self) {
            self.pin.set_level(Level::Low);
            self.pin.set_output_enable(true);
        }

        /// Release the line: the output driver off, so the pull-up sets it high.
        pub fn release(&mut self) {
            self.pin.set_output_enable(false);
        }

        /// The level the line reads.
        pub fn level(&self) -> Level {
            self.pin.level()
        }

        /// The resistor this line reads through.
        pub fn pull(&self) -> Pull {
            self.pull
        }
    }

    impl embedded_hal::digital::ErrorType for OpenDrainPin {
        type Error = core::convert::Infallible;
    }

    impl embedded_hal::digital::InputPin for OpenDrainPin {
        fn is_high(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_high())
        }

        fn is_low(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_low())
        }
    }

    /// `set_high` **releases** the line rather than driving it: on an open-drain
    /// bus a driven high would fight any other device pulling low.
    impl embedded_hal::digital::OutputPin for OpenDrainPin {
        fn set_low(&mut self) -> Result<(), Self::Error> {
            self.drive_low();
            Ok(())
        }

        fn set_high(&mut self) -> Result<(), Self::Error> {
            self.release();
            Ok(())
        }
    }

    /// An interrupt-capable input line.
    ///
    /// A manifest declares `pin "irq" direction="input" pull="up" irq=#true`
    /// and the driver receives this wrapper instead of a plain `InputPin`.
    /// It implements [`embedded_hal::digital::InputPin`] for drivers that only
    /// read the level, and adds async edge-wait helpers: on an embassy board
    /// `wait_for_rising_edge().await` (and its siblings) suspends the task until
    /// the line changes.
    pub struct IrqPin {
        pin: Input<'static>,
    }

    impl IrqPin {
        /// `pin` is the line moved in by value; `pull` is the resistor it reads
        /// through.
        pub fn new(pin: impl EspInputPin + 'static, pull: Pull) -> Self {
            Self {
                pin: Input::new(pin, InputConfig::default().with_pull(pull)),
            }
        }

        /// Whether the line reads high.
        pub fn is_high(&self) -> bool {
            self.pin.is_high()
        }

        /// Whether the line reads low.
        pub fn is_low(&self) -> bool {
            self.pin.is_low()
        }

        /// Wait until the line is high.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_high(&mut self) {
            self.pin.wait_for_high().await;
        }

        /// Wait until the line is low.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_low(&mut self) {
            self.pin.wait_for_low().await;
        }

        /// Wait for a low-to-high transition.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_rising_edge(&mut self) {
            self.pin.wait_for_rising_edge().await;
        }

        /// Wait for a high-to-low transition.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_falling_edge(&mut self) {
            self.pin.wait_for_falling_edge().await;
        }

        /// Wait for either edge.
        #[cfg(feature = "embassy")]
        pub async fn wait_for_any_edge(&mut self) {
            self.pin.wait_for_any_edge().await;
        }
    }

    impl embedded_hal::digital::ErrorType for IrqPin {
        type Error = core::convert::Infallible;
    }

    impl embedded_hal::digital::InputPin for IrqPin {
        fn is_high(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_high())
        }

        fn is_low(&mut self) -> Result<bool, Self::Error> {
            Ok(self.pin.is_low())
        }
    }

    /// The embedded-hal traits, re-exported so generated projects can name
    /// `embedded_hal::...` through their own crate without adding the
    /// dependency themselves.
    pub use embedded_hal;

    /// The standard stream traits `UartDevice` implements, re-exported for the
    /// same reason: a manifest can spell
    /// `espforge_runtime::embedded_io::Write` without a dependency of its own.
    pub use embedded_io;
}

#[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
pub use hw::*;

/// The TLS client allocates its record buffers from the heap (the radio
/// already installed one: `wifi` requires the `alloc` option).
#[cfg(feature = "https-client")]
extern crate alloc;

/// Network services: the outgoing HTTP/HTTPS, WebSocket and NTP clients.
/// Gated on the target like `hw`, and on the client features so a project
/// with no service never pulls in `edge-http`, `edge-ws`, `embedded-tls` or
/// `sntpc`.
///
/// On the ESP target each protocol is behind its feature; on the host the
/// target-free pieces stay available so the deterministic simulation tests can
/// poll them with mock sockets. See `services/mod.rs` for the per-module gates.
#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    feature = "http-client",
    feature = "ws-client",
    feature = "https-client",
    feature = "wss-client",
    feature = "ntp"
))]
mod services;
#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    feature = "http-client",
    feature = "ws-client",
    feature = "https-client",
    feature = "wss-client",
    feature = "ntp"
))]
pub use services::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logger_is_a_cheap_handle() {
        let logger = Logger::new();
        let copy = logger;
        logger.info("hello");
        copy.warn("still usable");
        let _ = Logger;
    }
}
