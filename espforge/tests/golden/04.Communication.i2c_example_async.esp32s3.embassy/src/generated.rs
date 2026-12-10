#![allow(dead_code, unused_variables)]
static __I2C0_STORAGE: espforge_runtime::AsyncI2cBusStorage = espforge_runtime::AsyncI2cBusStorage::new();
/// Raw ESP32 peripherals, moved out of `esp_hal::peripherals::Peripherals` once at init.
pub struct PeripheralRegistry {
    pub peripherals: esp_hal::peripherals::Peripherals,
}
impl PeripheralRegistry {
    pub fn new(peripherals: esp_hal::peripherals::Peripherals) -> Self {
        Self { peripherals }
    }
}
/// Constructed devices.
pub struct Devices {
    pub i2c0: espforge_runtime::AsyncMutex<espforge_runtime::AsyncI2cBus>,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    pub fn new(
        registry: &mut PeripheralRegistry,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let i2c0_bus: espforge_runtime::AsyncI2cBus = espforge_runtime::AsyncI2cBus::build_in(
                &__I2C0_STORAGE,
                unsafe { registry.peripherals.I2C0.clone_unchecked() },
                unsafe { registry.peripherals.GPIO6.clone_unchecked() },
                unsafe { registry.peripherals.GPIO7.clone_unchecked() },
                espforge_runtime::I2cConfig {
                    frequency: espforge_runtime::Frequency::from_khz(100),
                },
            )
            .expect("I2C bus configuration failed");
        Ok(Self {
            i2c0: espforge_runtime::AsyncMutex::new(i2c0_bus),
        })
    }
}
/// Constructed services.
pub struct Services {}
