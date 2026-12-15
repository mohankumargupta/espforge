//! The vocabulary a generated project and a `.kdl` manifest use instead of
//! `esp-hal` types.
//!
//! Every name here is an `esp-hal` type under the hood: the point is not to
//! invent a second model, it is to keep `esp_hal::..` out of the emitted text.
//! A project then upgrades its HAL by bumping this crate, and a manifest that
//! names `espforge_runtime::Level` never has to change when `esp-hal` renames
//! its own module layout.
//!
//! The pin constructors are free functions rather than inherent `new`s: the
//! public `OutputPin`/`InputPin` names are type aliases for the esp-hal
//! wrappers (a manifest's `type` string spells them), and an alias cannot carry
//! an inherent constructor.

pub use esp_hal::gpio::Level;
pub use esp_hal::gpio::OutputConfig;
pub use esp_hal::gpio::Pull;

/// The SPI clock phase/polarity pair, spelled `SpiMode::_0`..`SpiMode::_3`.
pub use esp_hal::spi::Mode as SpiMode;

/// A bus or peripheral clock. `Frequency::from_khz`/`from_hz` are the two
/// constructors the catalogue templates use.
pub use esp_hal::time::Rate as Frequency;

/// Build an output line at `level`.
///
/// `pin` is the peripheral moved in by value; the resource graph has already
/// claimed it, which is what makes the generated `clone_unchecked()` sound.
pub fn output_pin(
    pin: impl esp_hal::gpio::OutputPin + 'static,
    level: Level,
) -> esp_hal::gpio::Output<'static> {
    esp_hal::gpio::Output::new(pin, level, OutputConfig::default())
}

/// Build an input line reading through `pull`.
///
/// The counterpart of [`output_pin`] for a line the app only reads: an
/// interrupt, a data-ready flag, a display's BUSY pin.
pub fn input_pin(
    pin: impl esp_hal::gpio::InputPin + 'static,
    pull: Pull,
) -> esp_hal::gpio::Input<'static> {
    esp_hal::gpio::Input::new(pin, esp_hal::gpio::InputConfig::default().with_pull(pull))
}
