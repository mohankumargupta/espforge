#![no_std]
#![no_main]
use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::timer::timg::TimerGroup;
use spi_example_async::{app, Context, Devices, CTX};
use spi_example_async::Services;
#[esp_rtos::main]
async fn main(spawner: Spawner) {
    esp_println::logger::init_logger_from_env();
    esp_println::print!("\x1b[20h");
    esp_bootloader_esp_idf::esp_app_desc!();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let esp_hal::peripherals::Peripherals {
        FROM_CPU_INTR0,
        GPIO6,
        GPIO7,
        GPIO8,
        GPIO9,
        SPI2,
        TIMG0,
        ..
    } = peripherals;
    let logger = espforge_runtime::Logger::new();
    let delay = espforge_runtime::Delay::new();
    let devices = match Devices::new(GPIO6, GPIO7, GPIO8, GPIO9, SPI2) {
        Ok(devices) => devices,
        Err(error) => {
            logger.error(format_args!("{}", error));
            loop {
                esp_hal::delay::Delay::new().delay_millis(1_000);
            }
        }
    };
    let timg0 = TimerGroup::new(TIMG0);
    esp_rtos::start(timg0.timer0, FROM_CPU_INTR0);
    let services = Services {};
    let ctx = Context {
        logger,
        delay,
        devices,
        services,
    };
    let ctx = CTX.init(ctx);
    app::setup(ctx, spawner).await;
    loop {
        app::forever(ctx).await;
    }
}
