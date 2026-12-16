//! Companion crate for the external `fx_link` peripheral package.
//!
//! It re-exports the runtime's I2C-shaped bus so the manifest's codegen
//! templates name a crate that only exists in this fixture, and provides a
//! device type the companion driver constructs.

#![no_std]

pub use espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice;
pub use espforge_runtime::{BlockingI2cEndpoint, Frequency, I2cBus, I2cBusStorage, I2cConfig};

/// A minimal sensor on the fixture link bus.
pub struct FxLinkSensor {
    _device: BlockingI2cEndpoint,
    _address: u8,
}

impl FxLinkSensor {
    /// Take the endpoint and address the generated wiring passes.
    pub fn new(
        device: BlockingI2cEndpoint,
        address: u8,
    ) -> Result<Self, espforge_runtime::DeviceErrorKind> {
        Ok(Self {
            _device: device,
            _address: address,
        })
    }

    /// One sample: the fixture has no axes, so it reports zero.
    pub fn read(&mut self) -> Result<i16, ()> {
        Ok(0)
    }
}
