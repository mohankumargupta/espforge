#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub strip: espforge_drivers::Ws2812Rmt,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        RMT: esp_hal::peripherals::RMT<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let rmt0_bus = espforge_runtime::Rmt::new(
                RMT,
                espforge_runtime::Frequency::from_khz(80000),
            )
            .expect("RMT configuration failed");
        Ok(Self {
            strip: espforge_drivers::Ws2812Rmt::new(
                    espforge_runtime::RmtTxChannel::with_clock(
                        espforge_runtime::TxChannelCreator::configure_tx(
                                rmt0_bus.channel0,
                                &espforge_runtime::TxChannelConfig::default()
                                    .with_clk_divider(1)
                                    .with_idle_output(true)
                                    .with_idle_output_level(espforge_runtime::Level::Low),
                            )
                            .expect("RMT TX channel configuration failed")
                            .with_pin(GPIO8),
                        80000,
                        1,
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "strip",
                    kind,
                })?,
        })
    }
}
/// Constructed services.
pub struct Services {}
