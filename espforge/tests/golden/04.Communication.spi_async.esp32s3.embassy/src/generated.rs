#![allow(dead_code, unused_variables)]
static __SPI2_STORAGE: espforge_runtime::AsyncSpiBusStorage = espforge_runtime::AsyncSpiBusStorage::new();
/// Built during `Devices::new`, initialised after boot.
pub struct AccelFactory {
    endpoint: espforge_drivers::AsyncAdxl345Endpoint,
}
impl espforge_runtime::AsyncDeferredInit for AccelFactory {
    type Device = espforge_drivers::AsyncAdxl345;
    fn init(
        self,
    ) -> impl core::future::Future<
        Output = Result<Self::Device, espforge_runtime::DeviceError>,
    > {
        async move {
            espforge_drivers::AsyncAdxl345::new(self.endpoint)
                .await
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "accel",
                    kind,
                })
        }
    }
}
/// Constructed devices.
pub struct Devices {
    pub accel: espforge_runtime::AsyncMutex<
        espforge_runtime::AsyncDeferred<AccelFactory>,
    >,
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
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        SPI2: esp_hal::peripherals::SPI2<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let spi2_bus: espforge_runtime::AsyncSpiBus = espforge_runtime::AsyncSpiBus::build_in(
                &__SPI2_STORAGE,
                SPI2,
                GPIO8,
                GPIO7,
                GPIO6,
                espforge_runtime::SpiConfig {
                    frequency: espforge_runtime::Frequency::from_khz(5000),
                    mode: espforge_runtime::SpiMode::_3,
                },
            )
            .expect("SPI bus configuration failed");
        Ok(Self {
            accel: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(AccelFactory {
                    endpoint: espforge_runtime::ConfiguredAsyncSpiDevice::new(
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
                }),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
