#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub red_led: espforge_runtime::AsyncMutex<espforge_runtime::Led>,
    pub button: espforge_runtime::AsyncMutex<espforge_runtime::Button>,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        GPIO9: esp_hal::peripherals::GPIO9<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        Ok(Self {
            red_led: espforge_runtime::AsyncMutex::new(
                espforge_runtime::Led::new(GPIO7, false),
            ),
            button: espforge_runtime::AsyncMutex::new(
                espforge_runtime::Button::new(GPIO9, true),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
