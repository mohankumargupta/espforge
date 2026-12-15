#![allow(dead_code, unused_variables)]
static __SPI2_STORAGE: espforge_runtime::AsyncSpiBusStorage = espforge_runtime::AsyncSpiBusStorage::new();
/// Constructed devices.
pub struct Devices {
    pub spi2: espforge_runtime::AsyncMutex<espforge_runtime::ConfiguredAsyncSpiDevice>,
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
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        GPIO9: esp_hal::peripherals::GPIO9<'static>,
        SPI2: esp_hal::peripherals::SPI2<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let spi2_bus: espforge_runtime::AsyncSpiBus = espforge_runtime::AsyncSpiBus::build_in(
                &__SPI2_STORAGE,
                SPI2,
                GPIO8,
                GPIO7,
                GPIO6,
                espforge_runtime::SpiConfig {
                    frequency: espforge_runtime::Frequency::from_khz(100),
                    mode: espforge_runtime::SpiMode::_0,
                },
            )
            .expect("SPI bus configuration failed");
        Ok(Self {
            spi2: espforge_runtime::AsyncMutex::new(
                espforge_runtime::ConfiguredAsyncSpiDevice::new(
                    spi2_bus,
                    espforge_runtime::output_pin(GPIO9, espforge_runtime::Level::High),
                    espforge_runtime::Delay::new(),
                    espforge_runtime::SpiConfig {
                        frequency: espforge_runtime::Frequency::from_khz(100),
                        mode: espforge_runtime::SpiMode::_0,
                    },
                    espforge_runtime::CsPolarity::ActiveLow,
                ),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
