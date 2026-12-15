#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub uart1: espforge_runtime::UartDevice<espforge_runtime::Async>,
    pub uart_tx: espforge_runtime::AsyncMutex<espforge_runtime::AsyncRmtTxEndpoint>,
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
        RMT: esp_hal::peripherals::RMT<'static>,
        UART1: esp_hal::peripherals::UART1<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let rmt0_bus = espforge_runtime::Rmt::new(
                RMT,
                espforge_runtime::Frequency::from_khz(80000),
            )
            .expect("RMT configuration failed")
            .into_async();
        Ok(Self {
            uart1: espforge_runtime::UartDevice::build(
                    UART1,
                    GPIO6,
                    GPIO5,
                    espforge_runtime::UartConfig {
                        baudrate: 115200,
                        data_bits: espforge_runtime::DataBits::_8,
                        parity: espforge_runtime::Parity::None,
                        stop_bits: espforge_runtime::StopBits::_1,
                    },
                )
                .expect("UART configuration failed"),
            uart_tx: espforge_runtime::AsyncMutex::new(
                espforge_runtime::RmtTxChannel::with_clock(
                    espforge_runtime::TxChannelCreator::configure_tx(
                            rmt0_bus.channel0,
                            &espforge_runtime::TxChannelConfig::default()
                                .with_clk_divider(1)
                                .with_idle_output(true)
                                .with_idle_output_level(espforge_runtime::Level::High),
                        )
                        .expect("RMT TX channel configuration failed")
                        .with_pin(GPIO4),
                    80000,
                    1,
                ),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
