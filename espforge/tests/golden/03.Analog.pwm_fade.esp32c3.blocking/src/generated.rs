#![allow(dead_code, unused_variables)]
static __PWM_LEDS_STORAGE: espforge_runtime::LedcTimerStorage = espforge_runtime::LedcTimerStorage::new();
static __PWM_SERVOS_STORAGE: espforge_runtime::LedcTimerStorage = espforge_runtime::LedcTimerStorage::new();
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
    pub status: espforge_drivers::PwmChannel,
    pub servo: espforge_drivers::PwmChannel,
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
        let pwm_leds_bus: espforge_runtime::LedcTimer = espforge_runtime::LedcTimer::build_in(
                &__PWM_LEDS_STORAGE,
                unsafe { registry.peripherals.LEDC.clone_unchecked() },
                espforge_runtime::LedcTimerId::Timer0,
                espforge_runtime::LedcTimerConfig {
                    frequency: espforge_runtime::Frequency::from_hz(24000),
                    duty_bits: 8,
                },
            )
            .expect("LEDC timer configuration failed");
        let pwm_servos_bus: espforge_runtime::LedcTimer = espforge_runtime::LedcTimer::build_in(
                &__PWM_SERVOS_STORAGE,
                unsafe { registry.peripherals.LEDC.clone_unchecked() },
                espforge_runtime::LedcTimerId::Timer1,
                espforge_runtime::LedcTimerConfig {
                    frequency: espforge_runtime::Frequency::from_hz(50),
                    duty_bits: 14,
                },
            )
            .expect("LEDC timer configuration failed");
        Ok(Self {
            status: espforge_drivers::PwmChannel::from_endpoint(
                    espforge_runtime::PwmChannel::build(
                            pwm_leds_bus,
                            espforge_runtime::LedcChannelId::Channel0,
                            unsafe { registry.peripherals.GPIO4.clone_unchecked() },
                            25,
                        )
                        .expect("PWM channel configuration failed"),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "status",
                    kind,
                })?,
            servo: espforge_drivers::PwmChannel::from_endpoint(
                    espforge_runtime::PwmChannel::build(
                            pwm_servos_bus,
                            espforge_runtime::LedcChannelId::Channel1,
                            unsafe { registry.peripherals.GPIO5.clone_unchecked() },
                            7,
                        )
                        .expect("PWM channel configuration failed"),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "servo",
                    kind,
                })?,
        })
    }
}
/// Constructed services.
pub struct Services {}
