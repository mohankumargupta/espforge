#![allow(dead_code, unused_variables)]
/// Built during `Devices::new`, initialised after boot.
pub struct FlowFactory {
    endpoint: espforge_runtime::PcntUnit,
    pin_pin: esp_hal::peripherals::GPIO4<'static>,
}
impl espforge_runtime::AsyncDeferredInit for FlowFactory {
    type Device = espforge_drivers::PulseCounter;
    fn init(
        self,
    ) -> impl core::future::Future<
        Output = Result<Self::Device, espforge_runtime::DeviceError>,
    > {
        async move {
            espforge_drivers::PulseCounter::new(
                    self.endpoint,
                    espforge_runtime::input_pin(
                        self.pin_pin,
                        espforge_runtime::Pull::None,
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "flow",
                    kind,
                })
        }
    }
}
/// Built during `Devices::new`, initialised after boot.
pub struct KnobFactory {
    endpoint: espforge_runtime::PcntUnit,
    pin_pin_a: esp_hal::peripherals::GPIO5<'static>,
    pin_pin_b: esp_hal::peripherals::GPIO6<'static>,
}
impl espforge_runtime::AsyncDeferredInit for KnobFactory {
    type Device = espforge_drivers::RotaryEncoder;
    fn init(
        self,
    ) -> impl core::future::Future<
        Output = Result<Self::Device, espforge_runtime::DeviceError>,
    > {
        async move {
            espforge_drivers::RotaryEncoder::new(
                    self.endpoint,
                    espforge_runtime::input_pin(
                        self.pin_pin_a,
                        espforge_runtime::Pull::None,
                    ),
                    espforge_runtime::input_pin(
                        self.pin_pin_b,
                        espforge_runtime::Pull::None,
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "knob",
                    kind,
                })
        }
    }
}
/// Constructed devices.
pub struct Devices {
    pub flow: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<FlowFactory>>,
    pub knob: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<KnobFactory>>,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO4: esp_hal::peripherals::GPIO4<'static>,
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        PCNT: esp_hal::peripherals::PCNT<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let pcnt0_bus = espforge_runtime::pcnt_block(PCNT);
        Ok(Self {
            flow: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(FlowFactory {
                    endpoint: espforge_runtime::PcntUnit::U0(pcnt0_bus.unit0),
                    pin_pin: GPIO4,
                }),
            ),
            knob: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(KnobFactory {
                    endpoint: espforge_runtime::PcntUnit::U1(pcnt0_bus.unit1),
                    pin_pin_a: GPIO5,
                    pin_pin_b: GPIO6,
                }),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
