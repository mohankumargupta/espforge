#![allow(dead_code, unused_variables)]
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
    pub flow: espforge_drivers::PulseCounter,
    pub knob: espforge_drivers::RotaryEncoder,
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
            flow: espforge_drivers::PulseCounter::new(
                    espforge_runtime::PcntUnit::U0(pcnt0_bus.unit0),
                    esp_hal::gpio::Input::new(
                        unsafe { registry.peripherals.GPIO4.clone_unchecked() },
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "flow",
                    kind,
                })?,
            knob: espforge_drivers::RotaryEncoder::new(
                    espforge_runtime::PcntUnit::U1(pcnt0_bus.unit1),
                    esp_hal::gpio::Input::new(
                        unsafe { registry.peripherals.GPIO5.clone_unchecked() },
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
                    ),
                    esp_hal::gpio::Input::new(
                        unsafe { registry.peripherals.GPIO6.clone_unchecked() },
                        esp_hal::gpio::InputConfig::default()
                            .with_pull(esp_hal::gpio::Pull::None),
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "knob",
                    kind,
                })?,
        })
    }
}
/// Constructed services.
pub struct Services {}
