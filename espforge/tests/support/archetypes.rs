//! The archetype compile matrix, shared by the compile gate and coverage.
//!
//! `generated_projects_compile.rs` compiles these cases; `golden_coverage.rs`
//! proves every golden cell is reachable from one. Keeping the list here means
//! the coverage proof cannot drift from the gate it is proving.

use espforge_ir::model::Runtime;

/// The runtime name as it appears in a golden slug.
impl Case {
    pub fn runtime_name(&self) -> &'static str {
        match self.runtime {
            Runtime::Blocking => "blocking",
            Runtime::Embassy => "embassy",
        }
    }
}

/// One generated project to compile: an example, a chip and a runtime.
pub struct Case {
    pub example: &'static str,
    pub chip: &'static str,
    pub runtime: Runtime,
    /// A spec to compile instead of the example's own text. The example still
    /// supplies the app logic, so only the hardware changes.
    pub inline: Option<&'static str>,
}

/// The cells this test compiles, all on `esp32c3`: the only target this
/// checkout installs. `esp32s3` is what would prove a non-default instance
/// (`I2C1` does not exist on the C3, `SPI3`/`UART2` are chip-dependent), but
/// the Xtensa toolchain is out of scope here — see `buses.md` §11.
pub const CASES: &[Case] = &[
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "01.Basics/blink",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "02.Digital/button",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "02.Digital/button_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "04.Communication/i2c_example",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    // The raw `I2cBus` shape: an unaddressed component is the bus itself, so
    // the scanner is a different emitted field from every addressed one.
    Case {
        example: "04.Communication/i2c_scanner",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "04.Communication/i2c_example_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "04.Communication/spi_example",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "04.Communication/spi_example_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "04.Communication/uart_example",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "04.Communication/uart_example_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "05.Networking/wifi_station",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "05.Networking/http_client",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    // Two HTTP slots: the `::<2>` the recipe bakes into the types is a const
    // argument of real types, not just emitted text.
    Case {
        example: "05.Networking/http_client",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"http_two_slots\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"embassy\" />\n\
             # peripherals\n\
             \x20 <wifi id=\"radio\" />\n\
             # devices\n\
             # services\n\
             \x20 <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n\
             \x20 <http_client id=\"client\" network=\"$home\" connections=\"2\" />\n",
        ),
    },
    Case {
        example: "05.Networking/https_client",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "05.Networking/ws_client",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "05.Networking/wss_client",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "05.Networking/ntp",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "06.Displays/ssd1306",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "06.Displays/ili9341",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    // Multi-drop: a display and a sensor on one `<i2c>`, each at its own
    // address. It is the only case that takes two devices on one controller
    // through `rustc`; the display's app supplies the logic.
    Case {
        example: "06.Displays/ssd1306",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"i2c_multidrop\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n\
             # devices\n\
             \x20 <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x64\" />\n\
             \x20 <scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" />\n\
             # services\n",
        ),
    },
    // A blocking-only driver on an embassy board. `AsyncMutex<T>` needs `T:
    // Send`, which is what the critical-section I2C adapter provides; before
    // it, `RefCellDevice` made this project unbuildable. The app comes from
    // `blink_async` because a spawned task is what forces the future `Send`;
    // its LED stays so the app's `device!` call still resolves.
    Case {
        example: "01.Basics/blink_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"embassy_blocking\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"embassy\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             \x20 <wifi id=\"radio\" />\n\
             # devices\n\
             \x20 <led id=\"red_led\" pin=\"18\" />\n\
             \x20 <scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" />\n\
             # services\n",
        ),
    },
    // A deferred device with control lines: the factory stores the raw
    // peripherals at boot and builds the outputs in `init()`, so reset and
    // backlight are not driven before `app::setup`.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"deferred_pins\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" />\n\
             \x20 <gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />\n\
             \x20 <gpio id=\"gpio5\" pin=\"5\" direction=\"output\" />\n\
             \x20 <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n\
             # devices\n\
             \x20 <ili9341 id=\"tft\" bus=\"$spi2\" cs=\"9\" dc=\"$gpio4\" reset=\"$gpio5\" backlight=\"$gpio6\" init=\"deferred\" />\n\
             # services\n",
        ),
    },
    // A manifest-only driver: `sht31` is one KDL file naming the
    // `embedded-sht3x` crate, with no `espforge-drivers` module or feature. The
    // generated project must compile against that external crate alone.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"manifest_driver\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <sht31 id=\"air\" bus=\"$i2c0\" address=\"0x44\" />\n\
             # services\n",
        ),
    },
    // The same manifest-only driver, deferred: the factory struct and its
    // `DeferredInit` impl are the only place the endpoint is named, so this is
    // what proves a manifest can spell a real (generic) bus endpoint.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"manifest_driver_deferred\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <sht31 id=\"air\" bus=\"$i2c0\" address=\"0x44\" init=\"deferred\" />\n\
             # services\n",
        ),
    },
    // An infallible constructor: `fallible #false` makes emission skip the
    // `.map_err(..)?`, and the fixed address is declared but never passed.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"manifest_driver_infallible\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <sht4x id=\"air\" bus=\"$i2c0\" address=\"0x44\" />\n\
             # services\n",
        ),
    },
    // Fixed constructor arguments: the crate's own config rides after the
    // address, and the deferred factory passes the same constants after the
    // endpoint.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"manifest_driver_fixed_args\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <ads111x id=\"adc\" bus=\"$i2c0\" address=\"0x48\" init=\"deferred\" />\n\
             # services\n",
        ),
    },
    // A reference to a temporary and a bare integer are fixed arguments too:
    // `&Configuration::default()` and `20` keep their positions in the call.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"manifest_driver_fixed_ref\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
             # devices\n\
             \x20 <bme680 id=\"air\" bus=\"$i2c0\" address=\"0x76\" />\n\
             # services\n",
        ),
    },
    // The first manifest-only driver on a UART bus: `UartDevice` implements
    // `embedded_io::Read + Write`, so the crate's `MHZ19::new` takes the port
    // directly and its infallible constructor skips the error mapping.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"mhz19b_boot\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n\
             # devices\n\
             \x20 <mhz19b id=\"co2\" bus=\"$uart1\" />\n\
             # services\n",
        ),
    },
    // Deferred: the factory struct's `endpoint` is the generic `UartDevice`
    // type the bus helper returns, so a manifest can spell a real UART handle.
    Case {
        example: "01.Basics/helloworld",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"mhz19b_deferred\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"blocking\" />\n\
             # peripherals\n\
             \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n\
             # devices\n\
             \x20 <mhz19b id=\"co2\" bus=\"$uart1\" init=\"deferred\" />\n\
             # services\n",
        ),
    },
    // Async: the port satisfies `embedded_io_async::Read + Write`, so the
    // driver's `read_co2` and the device's `AsyncMutex` compile on a spawned
    // task. The LED stays because `blink_async`'s app drives it.
    Case {
        example: "01.Basics/blink_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: Some(
            "# espforge\n\
             \x20 <project name=\"mhz19b_async\" />\n\
             \x20 <chip type=\"esp32c3\" />\n\
             \x20 <runtime type=\"embassy\" />\n\
             # peripherals\n\
             \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" baud_rate=\"9600\" />\n\
             # devices\n\
             \x20 <led id=\"red_led\" pin=\"18\" />\n\
             \x20 <mhz19b id=\"co2\" bus=\"$uart1\" />\n\
             # services\n",
        ),
    },
    // Everything below closes a coverage gap: the golden matrix declares a
    // cell for these examples that no case above compiles. The chip is the
    // one the example declares first, except `ws2812_async`, whose only cell is
    // `esp32s3` (the Xtensa target is skipped when its toolchain is absent).
    Case {
        example: "01.Basics/minimal",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "01.Basics/blink_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    // PCNT is esp32c6-only: a chip the rest of the matrix never touches.
    Case {
        example: "02.Digital/pcnt_encoder",
        chip: "esp32c6",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "02.Digital/pcnt_encoder_async",
        chip: "esp32c6",
        runtime: Runtime::Embassy,
        inline: None,
    },
    // Two LEDC timers over one shared controller: the by-value bug Phase B
    // found. The compile gate is what keeps one `Ledc::new` per block.
    Case {
        example: "03.Analog/pwm_fade",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    // Deferred on a blocking bus: the factory path without an executor.
    Case {
        example: "04.Communication/i2c_multi",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "04.Communication/rmt_tx",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "04.Communication/rmt_tx_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "04.Communication/spi_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "04.Communication/spi_multi",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    // The OTA cell: `partitions.csv`, `ctx.ota` and the only `FLASH` move.
    Case {
        example: "05.Networking/ota_update",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    // Deferred on an embassy board: `AsyncDeferredInit` over an `AsyncMutex`.
    Case {
        example: "06.Displays/ssd1306_async",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "06.Displays/ssd1306_wifi",
        chip: "esp32c3",
        runtime: Runtime::Embassy,
        inline: None,
    },
    Case {
        example: "06.Displays/ws2812",
        chip: "esp32c3",
        runtime: Runtime::Blocking,
        inline: None,
    },
    Case {
        example: "06.Displays/ws2812_async",
        chip: "esp32s3",
        runtime: Runtime::Embassy,
        inline: None,
    },
];
