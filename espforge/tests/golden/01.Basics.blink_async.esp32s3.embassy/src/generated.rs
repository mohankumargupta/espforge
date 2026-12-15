#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub red_led: espforge_runtime::AsyncMutex<espforge_runtime::Led>,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO18: esp_hal::peripherals::GPIO18<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        Ok(Self {
            red_led: espforge_runtime::AsyncMutex::new(
                espforge_runtime::Led::new(GPIO18, false),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
