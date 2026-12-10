#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub uart1: espforge_runtime::UartDevice<espforge_runtime::Blocking>,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        UART1: esp_hal::peripherals::UART1<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        Ok(Self {
            uart1: espforge_runtime::UartDevice::build(
                    UART1,
                    GPIO6,
                    GPIO5,
                    espforge_runtime::UartConfig {
                        baudrate: 9600,
                        data_bits: espforge_runtime::DataBits::_8,
                        parity: espforge_runtime::Parity::None,
                        stop_bits: espforge_runtime::StopBits::_1,
                    },
                )
                .expect("UART configuration failed"),
        })
    }
}
/// Constructed services.
pub struct Services {}
