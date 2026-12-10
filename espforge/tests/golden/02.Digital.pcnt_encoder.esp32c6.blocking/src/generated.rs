#![allow(dead_code, unused_variables)]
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
    #[allow(non_snake_case)]
    pub fn new(
        GPIO4: esp_hal::peripherals::GPIO4<'static>,
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        PCNT: esp_hal::peripherals::PCNT<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let pcnt0_bus = espforge_runtime::pcnt_block(PCNT);
        Ok(Self {
            flow: espforge_drivers::PulseCounter::new(
                    espforge_runtime::PcntUnit::U0(pcnt0_bus.unit0),
                    espforge_runtime::input_pin(GPIO4, espforge_runtime::Pull::None),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "flow",
                    kind,
                })?,
            knob: espforge_drivers::RotaryEncoder::new(
                    espforge_runtime::PcntUnit::U1(pcnt0_bus.unit1),
                    espforge_runtime::input_pin(GPIO5, espforge_runtime::Pull::None),
                    espforge_runtime::input_pin(GPIO6, espforge_runtime::Pull::None),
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
