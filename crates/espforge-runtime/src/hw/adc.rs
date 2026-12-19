//! On-chip ADC input.
//!
//! One [`AdcInput`] (or [`AsyncAdcInput`] under the `embassy` feature) owns
//! one ADC unit and the analog pin it reads. The generated `Devices` struct
//! builds it from the HAL peripherals, so the app never names `esp-hal`.

#[cfg(feature = "embassy")]
use esp_hal::Async;
use esp_hal::Blocking;
#[cfg(feature = "embassy")]
use esp_hal::analog::adc::Instance;
use esp_hal::analog::adc::{Adc, AdcChannel, AdcConfig, AdcPin, RegisterAccess};
use esp_hal::gpio::AnalogPin;

use crate::DeviceErrorKind;

/// Re-exported so a generated `Devices` field spells
/// `espforge_runtime::Attenuation::_11dB` rather than the `esp-hal` path.
pub use esp_hal::analog::adc::Attenuation;

/// A blocking on-chip ADC input: one unit and the pin it samples.
pub struct AdcInput<ADCX, PIN> {
    adc: Adc<'static, ADCX, Blocking>,
    pin: AdcPin<PIN, ADCX>,
}

impl<ADCX, PIN> AdcInput<ADCX, PIN>
where
    ADCX: RegisterAccess + 'static,
    PIN: AdcChannel + AnalogPin + 'static,
{
    /// Configure the pin at `attenuation` and build the blocking reader.
    ///
    /// `attenuation` is the `esp_hal::analog::adc::Attenuation` variant the
    /// generated code selects from the element's `attenuation` attribute.
    pub fn new(unit: ADCX, pin: PIN, attenuation: Attenuation) -> Self {
        let mut config = AdcConfig::<ADCX>::new();
        let pin = config.enable_pin(pin, attenuation);
        let adc = Adc::new(unit, config);
        Self { adc, pin }
    }

    /// Take one sample, polling until the conversion finishes.
    ///
    /// Returns the calibrated sample (0-4095 for the 12-bit converters) or
    /// [`DeviceErrorKind::Bus`] when the HAL reports a conversion error.
    pub fn read(&mut self) -> Result<u16, DeviceErrorKind> {
        nb::block!(self.adc.read_oneshot(&mut self.pin)).map_err(|()| DeviceErrorKind::Bus)
    }
}

/// An async on-chip ADC input, behind the `embassy` feature.
#[cfg(feature = "embassy")]
pub struct AsyncAdcInput<ADCX, PIN> {
    adc: Adc<'static, ADCX, Async>,
    pin: AdcPin<PIN, ADCX>,
}

#[cfg(feature = "embassy")]
impl<ADCX, PIN> AsyncAdcInput<ADCX, PIN>
where
    ADCX: RegisterAccess + Instance + 'static,
    PIN: AdcChannel + AnalogPin + 'static,
{
    /// Configure the pin at `attenuation` and build the async reader.
    pub fn new(unit: ADCX, pin: PIN, attenuation: Attenuation) -> Self {
        let mut config = AdcConfig::<ADCX>::new();
        let pin = config.enable_pin(pin, attenuation);
        let adc = Adc::new(unit, config).into_async();
        Self { adc, pin }
    }

    /// Take one sample, yielding to the executor until the interrupt fires.
    pub async fn read(&mut self) -> Result<u16, DeviceErrorKind> {
        Ok(self.adc.read_oneshot(&mut self.pin).await)
    }
}
