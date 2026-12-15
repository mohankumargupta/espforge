#![allow(dead_code, unused_variables)]
static __SPI2_STORAGE: espforge_runtime::SpiBusStorage = espforge_runtime::SpiBusStorage::new();
/// Constructed devices.
pub struct Devices {
    pub tft: espforge_drivers::Ili9341Display,
    pub accel: espforge_drivers::Adxl345,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO10: esp_hal::peripherals::GPIO10<'static>,
        GPIO3: esp_hal::peripherals::GPIO3<'static>,
        GPIO4: esp_hal::peripherals::GPIO4<'static>,
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        GPIO9: esp_hal::peripherals::GPIO9<'static>,
        SPI2: esp_hal::peripherals::SPI2<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let spi2_bus: espforge_runtime::SpiBus = espforge_runtime::SpiBus::build_in(
                &__SPI2_STORAGE,
                SPI2,
                GPIO8,
                GPIO7,
                GPIO6,
                espforge_runtime::SpiConfig {
                    frequency: espforge_runtime::Frequency::from_khz(40000),
                    mode: espforge_runtime::SpiMode::_0,
                },
            )
            .expect("SPI bus configuration failed");
        Ok(Self {
            tft: espforge_drivers::Ili9341Display::new(
                    espforge_runtime::ConfiguredSpiDevice::new(
                        spi2_bus,
                        espforge_runtime::output_pin(
                            GPIO9,
                            espforge_runtime::Level::High,
                        ),
                        espforge_runtime::Delay::new(),
                        espforge_runtime::SpiConfig {
                            frequency: espforge_runtime::Frequency::from_khz(40000),
                            mode: espforge_runtime::SpiMode::_0,
                        },
                        espforge_runtime::CsPolarity::ActiveLow,
                    ),
                    espforge_runtime::output_pin(GPIO4, espforge_runtime::Level::Low),
                    espforge_runtime::output_pin(GPIO5, espforge_runtime::Level::High),
                    Some(
                        espforge_runtime::output_pin(
                            GPIO3,
                            espforge_runtime::Level::High,
                        ),
                    ),
                    espforge_drivers::Orientation::Landscape,
                    espforge_drivers::ColorOrder::Bgr,
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "tft",
                    kind,
                })?,
            accel: espforge_drivers::Adxl345::new(
                    espforge_runtime::ConfiguredSpiDevice::new(
                        spi2_bus,
                        espforge_runtime::output_pin(
                            GPIO10,
                            espforge_runtime::Level::High,
                        ),
                        espforge_runtime::Delay::new(),
                        espforge_runtime::SpiConfig {
                            frequency: espforge_runtime::Frequency::from_khz(5000),
                            mode: espforge_runtime::SpiMode::_3,
                        },
                        espforge_runtime::CsPolarity::ActiveLow,
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "accel",
                    kind,
                })?,
        })
    }
}
/// Constructed services.
pub struct Services {}
