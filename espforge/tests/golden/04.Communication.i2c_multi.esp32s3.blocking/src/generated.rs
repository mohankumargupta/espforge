#![allow(dead_code, unused_variables)]
static __I2C0_STORAGE: espforge_runtime::I2cBusStorage = espforge_runtime::I2cBusStorage::new();
/// Built during `Devices::new`, initialised after boot.
pub struct AirFactory {
    endpoint: espforge_drivers::Scd4xI2cEndpoint,
}
impl espforge_runtime::DeferredInit for AirFactory {
    type Device = espforge_drivers::Scd4x;
    fn init(self) -> Result<Self::Device, espforge_runtime::DeviceError> {
        espforge_drivers::Scd4x::new(self.endpoint, 98)
            .map_err(|kind| espforge_runtime::DeviceError {
                device: "air",
                kind,
            })
    }
}
/// Constructed devices.
pub struct Devices {
    pub oled: espforge_drivers::Ssd1306Display<espforge_drivers::Oled128x64>,
    pub air: espforge_runtime::Deferred<AirFactory>,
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
        let i2c0_bus: espforge_runtime::I2cBus = espforge_runtime::I2cBus::build_in(
                &__I2C0_STORAGE,
                I2C0,
                GPIO6,
                GPIO7,
                espforge_runtime::I2cConfig {
                    frequency: espforge_runtime::Frequency::from_khz(400),
                },
            )
            .expect("I2C bus configuration failed");
        Ok(Self {
            oled: espforge_drivers::Ssd1306Display::new(
                    espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice::new(
                        i2c0_bus.cs_cell(),
                    ),
                    60,
                    espforge_drivers::Oled128x64,
                    espforge_drivers::DisplayRotation::Rotate0,
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "oled",
                    kind,
                })?,
            air: espforge_runtime::Deferred::new(AirFactory {
                endpoint: espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice::new(
                    i2c0_bus.cs_cell(),
                ),
            }),
        })
    }
}
/// Constructed services.
pub struct Services {}
