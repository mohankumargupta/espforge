#![no_std]
#![no_main]

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::timer::timg::TimerGroup;
use wifi_station::{app, Context, Devices, CTX};
use wifi_station::Services;

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    esp_println::logger::init_logger_from_env();
    esp_println::print!("\x1b[20h");
    esp_bootloader_esp_idf::esp_app_desc!();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    esp_alloc::heap_allocator!(size: 72 * 1024);
    let esp_hal::peripherals::Peripherals { FROM_CPU_INTR0, TIMG0, WIFI, .. } = peripherals;

    let logger = espforge_runtime::Logger::new();
    let delay = espforge_runtime::Delay::new();

    let devices = Devices {};

    let timg0 = TimerGroup::new(TIMG0);
    esp_rtos::start(timg0.timer0, FROM_CPU_INTR0);

    let services = Services::new();

    services.home.start(WIFI, &spawner).expect("wifi start failed");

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
