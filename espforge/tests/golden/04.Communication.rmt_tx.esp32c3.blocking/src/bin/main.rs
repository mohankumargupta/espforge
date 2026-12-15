#![no_std]
#![no_main]
use esp_backtrace as _;
use rmt_tx::{app, Context, Devices, CTX};
use rmt_tx::Services;
#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    esp_println::print!("\x1b[20h");
    esp_bootloader_esp_idf::esp_app_desc!();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let esp_hal::peripherals::Peripherals { GPIO4, GPIO5, GPIO6, RMT, UART1, .. } = peripherals;
    let logger = espforge_runtime::Logger::new();
    let delay = espforge_runtime::Delay::new();
    let devices = match Devices::new(GPIO4, GPIO5, GPIO6, RMT, UART1) {
        Ok(devices) => devices,
        Err(error) => {
            logger.error(format_args!("{}", error));
            loop {
                esp_hal::delay::Delay::new().delay_millis(1_000);
            }
        }
    };
    let services = Services {};
    let ctx = Context {
        logger,
        delay,
        devices,
        services,
    };
    let ctx = CTX.init(ctx);
    app::setup(ctx);
    loop {
        app::forever(ctx);
    }
}
