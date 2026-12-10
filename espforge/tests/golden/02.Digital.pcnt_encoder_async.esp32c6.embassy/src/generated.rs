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
                    esp_hal::gpio::Input::new(
                        self.pin_pin,
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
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
                    esp_hal::gpio::Input::new(
                        self.pin_pin_a,
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
                    ),
                    esp_hal::gpio::Input::new(
                        self.pin_pin_b,
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "knob",
                    kind,
                })
        }
    }
}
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
    pub flow: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<FlowFactory>>,
    pub knob: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<KnobFactory>>,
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
        let pcnt0_bus = esp_hal::pcnt::Pcnt::new(unsafe {
            registry.peripherals.PCNT.clone_unchecked()
        });
        Ok(Self {
            flow: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(FlowFactory {
                    endpoint: espforge_runtime::PcntUnit::U0(pcnt0_bus.unit0),
                    pin_pin: unsafe { registry.peripherals.GPIO4.clone_unchecked() },
                }),
            ),
            knob: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(KnobFactory {
                    endpoint: espforge_runtime::PcntUnit::U1(pcnt0_bus.unit1),
                    pin_pin_a: unsafe { registry.peripherals.GPIO5.clone_unchecked() },
                    pin_pin_b: unsafe { registry.peripherals.GPIO6.clone_unchecked() },
                }),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
