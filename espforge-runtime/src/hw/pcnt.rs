//! Hardware pulse counting on the chip's PCNT block (`<pcnt>`, `bus "pcnt"`).
//!
//! `esp-hal`'s `Pcnt::new` hands back a struct whose `unit0`..`unitN` fields are
//! independent counters, each typed `Unit<'static, N>`: the unit number is a
//! const parameter, so two units are two different Rust types. A device field
//! cannot name a type that depends on which slot lowering allocated, so
//! [`PcntUnit`] erases the number behind one enum. The generated code moves the
//! unit out of `Pcnt` (`PcntUnit::U3(pcnt0_bus.unit3)`); dropping the rest of
//! `Pcnt` is safe because every `Unit` keeps the block's clock enabled through
//! its own refcounted peripheral guard.
//!
//! The input pins live beside the unit: `peripheral_input()` freezes the pad as
//! a PCNT signal, so dropping the `Input` would release it. Two channels of one
//! unit take two pins — the quadrature case — and each physical GPIO is still
//! claimed once, by the driver's ordinary `pin` declarations.
//!
//! PCNT is poll-only: `value()` is a register read and `esp-hal` exposes no
//! future for it, so the blocking and embassy codegen templates are the same
//! code.

use esp_hal::gpio::Input;
use esp_hal::pcnt::channel::{Channel, CtrlMode, EdgeMode};
use esp_hal::pcnt::unit::Unit;

use crate::DeviceErrorKind;

/// Run `body` against whichever unit the enum holds.
///
/// The unit number is a const parameter, so the only way to reach a method on
/// every variant without repeating the match is to bind one arm at a time; the
/// match is exhaustive, so a new variant is a compile error here.
macro_rules! unit {
    ($this:expr, |$unit:ident| $body:expr) => {
        match $this {
            PcntUnit::U0($unit) => $body,
            PcntUnit::U1($unit) => $body,
            PcntUnit::U2($unit) => $body,
            PcntUnit::U3($unit) => $body,
            PcntUnit::U4($unit) => $body,
            PcntUnit::U5($unit) => $body,
            PcntUnit::U6($unit) => $body,
            PcntUnit::U7($unit) => $body,
        }
    };
}

/// Build the chip's PCNT block.
///
/// The generated constructor names this instead of `esp_hal::pcnt::Pcnt::new`;
/// the returned value is the block whose `unit0`..`unitN` fields the endpoint
/// templates move out.
pub fn pcnt_block(peripheral: esp_hal::peripherals::PCNT<'static>) -> esp_hal::pcnt::Pcnt<'static> {
    esp_hal::pcnt::Pcnt::new(peripheral)
}

/// One PCNT unit with its hardware number erased.
///
/// Every variant is a unit esp-hal can hand out: `esp32` exposes `U0`..`U7`,
/// every other PCNT chip `U0`..`U3`. The enum itself names all eight because a
/// const parameter in a type cannot be chosen at run time; a variant a chip
/// does not have can never be constructed, because the generated template
/// spells the unit the chip's slot table allocated.
pub enum PcntUnit {
    U0(Unit<'static, 0>),
    U1(Unit<'static, 1>),
    U2(Unit<'static, 2>),
    U3(Unit<'static, 3>),
    U4(Unit<'static, 4>),
    U5(Unit<'static, 5>),
    U6(Unit<'static, 6>),
    U7(Unit<'static, 7>),
}

impl PcntUnit {
    /// The counter's current value, signed because the counter counts down as
    /// well as up.
    pub fn count(&self) -> i16 {
        unit!(self, |unit| unit.value())
    }

    /// Reset the counter to zero without stopping it.
    pub fn clear(&self) {
        unit!(self, |unit| unit.clear())
    }

    /// Stop counting; the current value is kept.
    pub fn pause(&self) {
        unit!(self, |unit| unit.pause())
    }

    /// Resume counting after [`Self::pause`].
    pub fn resume(&self) {
        unit!(self, |unit| unit.resume())
    }

    /// Feed `pin` to channel 0 and count its rising edges.
    fn configure_pulse(&self, pin: &Input<'static>) {
        unit!(self, |unit| edge(&unit.channel0, pin))
    }

    /// Decode a quadrature encoder with both channels of this unit.
    fn configure_encoder(&self, pin_a: &Input<'static>, pin_b: &Input<'static>) {
        unit!(self, |unit| quadrature(
            &unit.channel0,
            &unit.channel1,
            pin_a,
            pin_b
        ))
    }
}

/// Count one edge per pulse: hold on the falling edge, increment on the rising
/// one.
fn edge<const UNIT: usize>(channel: &Channel<'static, UNIT, 0>, pin: &Input<'static>) {
    channel.set_edge_signal(pin.peripheral_input());
    channel.set_input_mode(EdgeMode::Hold, EdgeMode::Increment);
}

/// Cross-wire two pins into the two channels, so one rising edge on `A` before
/// `B` increments and the opposite order decrements: four counted edges per
/// detent.
fn quadrature<const UNIT: usize>(
    channel0: &Channel<'static, UNIT, 0>,
    channel1: &Channel<'static, UNIT, 1>,
    pin_a: &Input<'static>,
    pin_b: &Input<'static>,
) {
    let a = pin_a.peripheral_input();
    let b = pin_b.peripheral_input();

    channel0.set_ctrl_signal(a.clone());
    channel0.set_edge_signal(b.clone());
    channel0.set_ctrl_mode(CtrlMode::Reverse, CtrlMode::Keep);
    channel0.set_input_mode(EdgeMode::Increment, EdgeMode::Decrement);

    channel1.set_ctrl_signal(b);
    channel1.set_edge_signal(a);
    channel1.set_ctrl_mode(CtrlMode::Reverse, CtrlMode::Keep);
    channel1.set_input_mode(EdgeMode::Decrement, EdgeMode::Increment);
}

/// A single-channel edge counter on one PCNT unit.
///
/// Owns the unit and the input pin it counts: the generated code moved the unit
/// out of `Pcnt`, and the `Input` must outlive the signal the channel borrows.
/// Both are `Send`, so an embassy task can hold the counter without a hidden
/// `static`.
pub struct PulseCounter {
    unit: PcntUnit,
    _pin: Input<'static>,
}

impl PulseCounter {
    /// Build the counter: configure channel 0 from `pin`, then start from zero.
    ///
    /// Fallible to match every bundled driver constructor; nothing here can
    /// fail, and the boot site reports a `DeviceError` rather than a panic.
    pub fn new(unit: PcntUnit, pin: Input<'static>) -> Result<Self, DeviceErrorKind> {
        unit.configure_pulse(&pin);
        unit.clear();
        unit.resume();
        Ok(Self { unit, _pin: pin })
    }

    /// Edges counted since the last [`Self::clear`].
    pub fn count(&self) -> i16 {
        self.unit.count()
    }

    /// Reset the count to zero without stopping the counter.
    pub fn clear(&self) {
        self.unit.clear()
    }

    /// Stop counting; the value is kept.
    pub fn pause(&self) {
        self.unit.pause()
    }

    /// Resume counting after [`Self::pause`].
    pub fn resume(&self) {
        self.unit.resume()
    }
}

/// A quadrature rotary encoder on one PCNT unit.
///
/// Both channels of the unit are used, so each detent of a standard encoder is
/// four counted edges; [`Self::steps`] divides them back out.
pub struct RotaryEncoder {
    unit: PcntUnit,
    _pin_a: Input<'static>,
    _pin_b: Input<'static>,
}

impl RotaryEncoder {
    /// Build the decoder: cross-wire `pin_a` and `pin_b` into channels 0 and 1,
    /// then start from zero.
    ///
    /// Fallible to match every bundled driver constructor; nothing here can
    /// fail, and the boot site reports a `DeviceError` rather than a panic.
    pub fn new(
        unit: PcntUnit,
        pin_a: Input<'static>,
        pin_b: Input<'static>,
    ) -> Result<Self, DeviceErrorKind> {
        unit.configure_encoder(&pin_a, &pin_b);
        unit.clear();
        unit.resume();
        Ok(Self {
            unit,
            _pin_a: pin_a,
            _pin_b: pin_b,
        })
    }

    /// Raw counted edges, four per detent.
    pub fn count(&self) -> i16 {
        self.unit.count()
    }

    /// Whole detents turned since the last [`Self::clear`].
    ///
    /// Integer division: a part-way detent is not reported, which is what a
    /// menu knob wants.
    pub fn steps(&self) -> i16 {
        self.count() / 4
    }

    /// Reset the count to zero without stopping the decoder.
    pub fn clear(&self) {
        self.unit.clear()
    }
}
