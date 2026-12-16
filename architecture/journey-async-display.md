# The Journey of `ssd1306_async`: An Async Panel on a Deferred Bus

This walkthrough follows a project whose panel is built **after** boot and
whose transfers **await** the bus. It follows the same spec → `generated.rs` →
`app.rs` path as `blink`, with the device tier doing the work.

---

## 1. The Spec

```xml
# espforge
  <project name="ssd1306_async" />
  <chip type="esp32c3" />
  <runtime type="embassy" />

# peripherals
  <i2c id="i2c0" sda="6" scl="7" frequency="400kHz" />

# devices
  <ssd1306 id="oled" bus="$i2c0" address="0x3C" size="128x64" />

# services
```

Three decisions meet here:

- `<runtime type="embassy">` chooses the scheduler.
- `<ssd1306>` is a **dual-mode** driver. Its manifest declares a blocking type
  and a `runtime "async"` block; on an embassy project the bus resolves async
  and the async block is the one emitted.
- An async device is always **deferred**: `Devices::new` is synchronous and
  runs before the executor, so the constructor is stored as a factory and the
  app awaits `init()`.

`espforge check` accepts this project. `espforge gen` writes it with the
`espforge-runtime` feature `embassy` and the `espforge-drivers` feature
`ssd1306-async`.

---

## 2. `src/generated.rs`

The bus is built before the executor starts; the panel is not:

```rust
static __I2C0_STORAGE: espforge_runtime::AsyncI2cBusStorage =
    espforge_runtime::AsyncI2cBusStorage::new();

/// Built during `Devices::new`, initialised after boot.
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

pub struct Devices {
    pub oled: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<OledFactory>>,
}

impl Devices {
    #[allow(non_snake_case)]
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
```

Things to notice:

1. The bus uses `AsyncI2cBusStorage` and `AsyncI2cBus`, not the blocking
   `I2cBusStorage` and `I2cBus`.
2. `Devices::new` takes the claimed `Peripherals` handles by value. `main()`
   destructures `Peripherals` first, so a double claim is a Rust move error.
3. The factory holds only the `AsyncI2cEndpoint` and the constants the
   constructor needs: address `0x3C` becomes decimal `60`, size and rotation.
   No bus traffic happens in `Devices::new`.
4. The field is an `AsyncMutex` wrapping `AsyncDeferred<OledFactory>`. Its
   guard may be held across `.await`, so the app can await `init()` and
   `flush()` while holding the same guard.

---

## 3. `src/lib.rs`

The same `device!` macro is used on both runtimes. On embassy it awaits the
device's mutex:

```rust
#[macro_export]
macro_rules! device {
    ($ctx:expr, $name:ident) => {
        $ctx.devices.$name.lock().await
    };
}
```

There is no separate `async_device!` macro. A blocking board expands
`device!` to `&mut $ctx.devices.$name`. An embassy project also gets a
`signal!` macro for a cross-task `embassy_sync::signal::Signal`.

---

## 4. `src/app.rs`

```rust
pub async fn setup(ctx: &'static Context, _spawner: embassy_executor::Spawner) {
    let logger = ctx.logger;
    logger.info("async SSD1306 example");

    let mut slot = device!(ctx, oled);
    let oled = match slot.init().await {
        Ok(oled) => oled,
        Err(error) => {
            logger.error(format_args!("SSD1306 init failed: {error}"));
            return;
        }
    };

    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    Circle::new(Point::new(4, 4), 24)
        .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
        .draw(oled)
        .ok();
    Text::new("ESPFORGE ASYNC", Point::new(36, 20), text_style)
        .draw(oled)
        .ok();

    if let Err(()) = oled.flush().await {
        logger.warn("SSD1306 flush failed");
    }
}
```

`init()` runs the constructor and its I2C probe the first time it is awaited;
a later call returns the same device. The guard lives across both `.await`
points, which is safe because it is an `AsyncMutex` guard rather than a
`RefCell` borrow.

---

## 5. Boot and build

`main` destructures `Peripherals`, builds `Devices::new(GPIO6, GPIO7, I2C0)`,
starts `esp_rtos` with `TimerGroup::new(TIMG0).timer0` and `FROM_CPU_INTR0`,
then calls `app::setup(ctx, spawner).await` and loops on `app::forever(ctx)`.
If `Devices::new` returns a `DeviceError`, it logs the error and halts in a
one-second delay loop.

```sh
espforge gen --example 06.Displays/ssd1306_async --out build
cd build && cargo build --target riscv32imc-unknown-none-elf
```

---

## 6. Compile gate

`espforge/tests/compile_fail.rs` generates real embassy projects, replaces
one app file, and asserts the unified `device!` guard compiles. Two ignored
tests cover the async shapes:

- `a_device_guard_may_be_held_across_await` holds a guard in a spawned task
  across a timer await.
- `device_works_on_an_async_panel` uses `device!` and `slot.init().await` on
  `ssd1306_async`.

They run in the release gate:

```sh
cargo test -p espforge --test compile_fail -- --ignored
```
