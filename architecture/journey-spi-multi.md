# The Journey of `spi_multi`: Two Parts, Two Configs, One Controller

This walkthrough covers the blocking SPI device tier: an ILI9341 panel and an
ADXL345 accelerometer share `SPI2` while asking for different clocks and modes.

---

## 1. The Spec

```xml
# espforge
  <project name="spi_multi" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals
  <spi id="spi2" sclk="8" mosi="7" miso="6" mode="0" frequency="40000kHz" />
  <gpio id="gpio4" pin="4" direction="output" />
  <gpio id="gpio5" pin="5" direction="output" />
  <gpio id="gpio3" pin="3" direction="output" />

# devices
  <ili9341 id="tft" bus="$spi2" cs="9" dc="$gpio4" reset="$gpio5"
           backlight="$gpio3" rotation="90" />
  <adxl345 id="accel" bus="$spi2" cs="10" mode="3" frequency="5000kHz" />

# services
```

The bus is declared at the panel's speed, but that is only its initial
configuration. Both device manifests declare their own mode and frequency, so
each part owns a configuration, and lowering refuses a device config the bus
cannot carry (more than 80 MHz, or a mode outside `0..=3`).

---

## 2. `src/generated.rs`

`Devices::new` takes the claimed handles by value. It builds one `SpiBus` and
two device endpoints:

```rust
static __SPI2_STORAGE: espforge_runtime::SpiBusStorage =
    espforge_runtime::SpiBusStorage::new();

pub struct Devices {
    pub tft: espforge_drivers::Ili9341Display,
    pub accel: espforge_drivers::Adxl345,
}

impl Devices {
    #[allow(non_snake_case)]
    pub fn new(
        GPIO10: esp_hal::peripherals::GPIO10<'static>,
        GPIO3: esp_hal::peripherals::GPIO3<'static>,
        GPIO4: esp_hal::peripherals::GPIO4<'static>,
        GPIO5: esp_hal::peripherals::GPIO5<'static>,
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        GPIO9: esp_hal::peripherals::GPIO9<'static>,
        SPI2: esp_hal::peripherals::SPI2<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let spi2_bus: espforge_runtime::SpiBus = espforge_runtime::SpiBus::build_in(
                &__SPI2_STORAGE,
                SPI2,
                GPIO8,
                GPIO7,
                GPIO6,
                espforge_runtime::SpiConfig {
                    frequency: espforge_runtime::Frequency::from_khz(40000),
                    mode: espforge_runtime::SpiMode::_0,
                },
            )
            .expect("SPI bus configuration failed");
        Ok(Self {
            tft: espforge_drivers::Ili9341Display::new(
                    espforge_runtime::ConfiguredSpiDevice::new(
                        spi2_bus,
                        espforge_runtime::output_pin(
                            GPIO9,
                            espforge_runtime::Level::High,
                        ),
                        espforge_runtime::Delay::new(),
                        espforge_runtime::SpiConfig {
                            frequency: espforge_runtime::Frequency::from_khz(40000),
                            mode: espforge_runtime::SpiMode::_0,
                        },
                        espforge_runtime::CsPolarity::ActiveLow,
                    ),
                    espforge_runtime::output_pin(GPIO4, espforge_runtime::Level::Low),
                    espforge_runtime::output_pin(GPIO5, espforge_runtime::Level::High),
                    Some(
                        espforge_runtime::output_pin(
                            GPIO3,
                            espforge_runtime::Level::High,
                        ),
                    ),
                    espforge_drivers::Orientation::Landscape,
                    espforge_drivers::ColorOrder::Bgr,
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "tft",
                    kind,
                })?,
            accel: espforge_drivers::Adxl345::new(
                    espforge_runtime::ConfiguredSpiDevice::new(
                        spi2_bus,
                        espforge_runtime::output_pin(
                            GPIO10,
                            espforge_runtime::Level::High,
                        ),
                        espforge_runtime::Delay::new(),
                        espforge_runtime::SpiConfig {
                            frequency: espforge_runtime::Frequency::from_khz(5000),
                            mode: espforge_runtime::SpiMode::_3,
                        },
                        espforge_runtime::CsPolarity::ActiveLow,
                    ),
                )
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "accel",
                    kind,
                })?,
        })
    }
}
```

Things to notice:

1. `ConfiguredSpiDevice` replaces `embedded-hal-bus`'s `RefCellDevice` for
   devices. It owns the CS line, so it can assert it **after** applying the
   part's `SpiConfig` and release it in the opposite direction.
2. The bus remembers the last configuration as a packed `(kHz, mode)` atomic.
   A transaction whose config matches does no extra bus work; alternating
   parts do one `apply_config` each.
3. `CsPolarity::ActiveLow` is the default. A driver manifest can set
   `cs_polarity "active-high"` in its SPI `bus` block; no bundled part does.
4. Both parts are built inside `Devices::new` after the one bus. Each
   constructor error maps to a `DeviceError` naming `tft` or `accel`.

---

## 3. `src/app.rs`

```rust
pub fn setup(ctx: &mut Context) {
    let logger = ctx.logger;
    logger.info("SPI multi-device example");

    let tft = device!(ctx, tft);
    Rectangle::new(Point::zero(), Size::new(320, 240))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(0, 0, 20)))
        .draw(tft)
        .ok();

    match device!(ctx, accel).read() {
        Ok(reading) => {
            let (x, y, z) = reading.milli_g();
            logger.info(format_args!("ADXL345 {x} {y} {z} mg"));
            let style = MonoTextStyle::new(&FONT_9X18_BOLD, Rgb565::YELLOW);
            Text::new("ADXL345 online", Point::new(20, 40), style)
                .draw(tft)
                .ok();
        }
        Err(error) => {
            logger.warn(format_args!("ADXL345 read failed: {error:?}"));
        }
    }
}
```

On blocking, `device!` expands to `&mut $ctx.devices.$name`. `forever` reads
the sensor, draws a line on the panel, and delays 200 ms.

---

## 4. Boot and build

`main` destructures `Peripherals` and moves the claimed GPIO and SPI handles
into `Devices::new`. A constructor failure is logged as a named `DeviceError`
and halts in a one-second delay loop.

```sh
espforge gen --example 04.Communication/spi_multi --out build
cd build && cargo build --target riscv32imc-unknown-none-elf
```

The Wokwi diagram wires the shared SCLK/MOSI/MISO, CS9 for the panel, CS10
for the sensor, and the panel's DC/reset/backlight pins.

---

## 5. The async counterpart

`04.Communication/spi_async` is the async end of the same tier: one ADXL345 on
an `AsyncSpiBus`, with `ConfiguredAsyncSpiDevice` applying its own mode and
clock before CS. `spi_multi` remains blocking on purpose, so the blocking
`ConfiguredSpiDevice` path stays covered.
