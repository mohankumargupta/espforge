#![allow(dead_code, unused_variables)]
static __LEDC_STORAGE: espforge_runtime::LedcControllerStorage = espforge_runtime::LedcControllerStorage::new();
static __PWM_LEDS_STORAGE: espforge_runtime::LedcTimerStorage = espforge_runtime::LedcTimerStorage::new();
static __PWM_SERVOS_STORAGE: espforge_runtime::LedcTimerStorage = espforge_runtime::LedcTimerStorage::new();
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
    #[allow(non_snake_case)]
    pub fn new(
        GPIO4: esp_hal::peripherals::GPIO4<'static>,
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        LEDC: esp_hal::peripherals::LEDC<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let __ledc = espforge_runtime::ledc_controller(&__LEDC_STORAGE, LEDC);
        let pwm_leds_bus: espforge_runtime::LedcTimer = espforge_runtime::LedcTimer::build_in(
                &__PWM_LEDS_STORAGE,
                __ledc,
                espforge_runtime::LedcTimerId::Timer0,
                espforge_runtime::LedcTimerConfig {
                    frequency: espforge_runtime::Frequency::from_hz(24000),
                    duty_bits: 8,
                },
            )
            .expect("LEDC timer configuration failed");
        let pwm_servos_bus: espforge_runtime::LedcTimer = espforge_runtime::LedcTimer::build_in(
                &__PWM_SERVOS_STORAGE,
                __ledc,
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
                            GPIO4,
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
                            GPIO5,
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
