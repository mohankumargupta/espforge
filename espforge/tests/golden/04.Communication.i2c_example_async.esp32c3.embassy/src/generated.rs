#![allow(dead_code, unused_variables)]
static __I2C0_STORAGE: espforge_runtime::AsyncI2cBusStorage = espforge_runtime::AsyncI2cBusStorage::new();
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
    #[allow(non_snake_case)]
    pub fn new(
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        I2C0: esp_hal::peripherals::I2C0<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let i2c0_bus: espforge_runtime::AsyncI2cBus = espforge_runtime::AsyncI2cBus::build_in(
                &__I2C0_STORAGE,
                I2C0,
                GPIO6,
                GPIO7,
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
