# The Journey of `ssd1306_wifi`: A Display and a Radio in One Firmware

This walkthrough follows the same spec → `generated.rs` → `app.rs` path as
`blink`, for an embassy project that uses a Wi-Fi station and an SSD1306 OLED
panel. Both the panel and the radio are async on this runtime.

---

## 1. The Spec

```xml
# espforge
  <project name="ssd1306_wifi" />
  <chip type="esp32c3" />
  <runtime type="embassy" />

# peripherals
  <i2c id="i2c0" sda="6" scl="7" frequency="400kHz" />
  <wifi id="radio" />

# devices
  <ssd1306 id="oled" bus="$i2c0" address="0x3C" size="128x64" />

# services
  <wifi_station id="home" wifi="$radio" ssid="Wokwi-GUEST" auth="open" />
```

Three separate decisions meet here:

- `<runtime type="embassy">` chooses the **scheduler**: `main` is async and
  the generated code uses `esp_rtos`.
- `<wifi id="radio">` is a peripheral, so `${radio}` is a real radio the
  station can start.
- `<ssd1306>` is a **dual-mode** driver. On an embassy project its I2C bus
  resolves **async**: `i2c0` becomes an `AsyncI2cBus`, and the panel uses
  `AsyncSsd1306Display` behind a deferred factory.

---

## 2. `src/generated.rs`

The async bus is built during `Devices::new`, before the executor starts. The
panel constructor itself runs later, when the app awaits `init()`:

```rust
static __I2C0_STORAGE: espforge_runtime::AsyncI2cBusStorage =
    espforge_runtime::AsyncI2cBusStorage::new();

pub struct OledFactory {
    endpoint: espforge_drivers::AsyncI2cEndpoint,
}

impl espforge_runtime::AsyncDeferredInit for OledFactory {
    type Device = espforge_drivers::AsyncSsd1306Display<espforge_drivers::Oled128x64>;

    fn init(
        self,
    ) -> impl core::future::Future<
        Output = Result<Self::Device, espforge_runtime::DeviceError>,
    > {
        async move {
            espforge_drivers::AsyncSsd1306Display::new(
                    self.endpoint,
                    60,
                    espforge_drivers::Oled128x64,
                    espforge_drivers::DisplayRotation::Rotate0,
                )
                .await
                .map_err(|kind| espforge_runtime::DeviceError {
                    device: "oled",
                    kind,
                })
        }
    }
}

static __HOME_STORAGE: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();

pub struct Devices {
    pub oled: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<OledFactory>>,
}

impl Devices {
    pub fn new(
        GPIO6: esp_hal::peripherals::GPIO6<'static>,
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        I2C0: esp_hal::peripherals::I2C0<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        let i2c0_bus: espforge_runtime::AsyncI2cBus = espforge_runtime::AsyncI2cBus::build_in(
                &__I2C0_STORAGE,
                I2C0,
                GPIO6,
                GPIO7,
                espforge_runtime::I2cConfig {
                    frequency: espforge_runtime::Frequency::from_khz(400),
                },
            )
            .expect("I2C bus configuration failed");
        Ok(Self {
            oled: espforge_runtime::AsyncMutex::new(
                espforge_runtime::AsyncDeferred::new(OledFactory { endpoint: i2c0_bus }),
            ),
        })
    }
}

pub struct Services {
    pub home: espforge_runtime::WifiStation,
}

impl Services {
    pub fn new() -> Self {
        let home = espforge_runtime::WifiStation::new(
            espforge_runtime::WifiConfig {
                ssid: "Wokwi-GUEST",
                password: "",
            },
            &__HOME_STORAGE,
        );
        Self { home }
    }
}
```

Things to notice:

1. The generated project has no `PeripheralRegistry` and no `RefCell`. The
   device fields are `AsyncMutex` guards, so they can be held across `.await`.
2. The address `0x3C` becomes decimal `60` in the constructor. `size` and
   `rotation` become mapped Rust values (`Oled128x64`,
   `DisplayRotation::Rotate0`).
3. `Services::new()` builds the station into a local before constructing the
   struct, so a client can call `home.stack()` without borrowing a moved value.
   `auth="open"` produces an empty password.
4. The field types come from the schema and driver manifests, not from
   hard-coded tag checks. A blocking project with the same panel spec would use
   `Ssd1306Display` on a blocking `I2cBus` instead.

---

## 3. `src/lib.rs`

On embassy, `device!` waits for the device's mutex and yields a guard:

```rust
#[macro_export]
macro_rules! device {
    ($ctx:expr, $name:ident) => {
        $ctx.devices.$name.lock().await
    };
}

#[macro_export]
macro_rules! service {
    ($ctx:expr, $name:ident) => {
        & $ctx.services.$name
    };
}
```

The same `device!` spelling works on blocking boards, where it expands to
`&mut $ctx.devices.$name`. `service!` returns a shared reference on both
runtimes. The generated library also exports `signal!`, which creates a
`static` `embassy_sync::signal::Signal` on embassy.

---

## 4. `src/app.rs`

```rust
async fn status(ctx: &'static Context, line: &str) {
    let mut slot = device!(ctx, oled);
    let oled = match slot.init().await {
        Ok(oled) => oled,
        Err(error) => {
            ctx.logger.warn(format_args!("SSD1306 init failed: {error}"));
            return;
        }
    };

    let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    oled.clear();
    Text::new(line, Point::new(0, 10), style)
        .draw(&mut *oled)
        .ok();
    oled.flush().await.ok();
}

pub async fn setup(ctx: &'static Context, _spawner: Spawner) {
    let logger = ctx.logger;
    logger.info("SSD1306 + Wi-Fi example");

    status(ctx, "connecting").await;

    logger.info("Waiting for Wi-Fi connection...");
    service!(ctx, home).wait_connected().await;
    logger.info("Connected");

    status(ctx, "online").await;
}
```

`status` awaits the panel's constructor on the first call, draws a line, and
awaits `flush()`. The mutex guard is dropped before `setup` awaits the station.
`forever` waits one second between loops.

---

## 5. Boot and build

`main` is `#[esp_rtos::main] async fn main(spawner: Spawner)`. It:

1. initialises logging and `esp_hal`, and installs the 72 KiB heap allocator;
2. destructures `Peripherals` to get `GPIO6`, `GPIO7`, `I2C0`, `WIFI`,
   `TIMG0` and `FROM_CPU_INTR0`;
3. builds `Devices::new(GPIO6, GPIO7, I2C0)`, logging any `DeviceError` and
   halting in a one-second delay loop on failure;
4. calls `esp_rtos::start(timg0.timer0, FROM_CPU_INTR0)`;
5. builds `Services::new()` and starts the station with
   `services.home.start(WIFI, &spawner).expect("wifi start failed")`;
6. initialises `CTX` and awaits `app::setup(ctx, spawner)` before looping on
   `app::forever(ctx)`.

```sh
espforge gen --example 06.Displays/ssd1306_wifi --out build
cd build && cargo build --target riscv32imc-unknown-none-elf
```

The generated `Cargo.toml` enables `espforge-runtime` features `embassy` and
`wifi`, and `espforge-drivers` feature `ssd1306-async`. The Wokwi diagram uses
the SSD1306 example's OLED wiring, so the serial monitor shows the boot log and
`Connected` after the station joins.
