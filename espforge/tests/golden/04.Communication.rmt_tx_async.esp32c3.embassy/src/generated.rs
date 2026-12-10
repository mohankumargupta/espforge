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
    pub uart1: espforge_runtime::UartDevice<espforge_runtime::Async>,
    pub uart_tx: espforge_runtime::AsyncMutex<espforge_runtime::AsyncRmtTxEndpoint>,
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
        let rmt0_bus = espforge_runtime::Rmt::new(
                unsafe { registry.peripherals.RMT.clone_unchecked() },
                espforge_runtime::Frequency::from_khz(80000),
            )
            .expect("RMT configuration failed")
            .into_async();
        Ok(Self {
            uart1: espforge_runtime::UartDevice::build(
                    unsafe { registry.peripherals.UART1.clone_unchecked() },
                    unsafe { registry.peripherals.GPIO6.clone_unchecked() },
                    unsafe { registry.peripherals.GPIO5.clone_unchecked() },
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
                        .with_pin(unsafe {
                            registry.peripherals.GPIO4.clone_unchecked()
                        }),
                    80000,
                    1,
                ),
            ),
        })
    }
}
/// Constructed services.
pub struct Services {}
