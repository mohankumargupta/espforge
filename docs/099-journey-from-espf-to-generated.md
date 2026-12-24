Seeing both examples all the way through to the compiled `no_std` Rust makes the boundaries click immediately.

Here is the complete end-to-end journey for **`01.Basics/minimal`** and **`01.Basics/blink`** from your repo, aligned with your `esp-generate/minimal` (`esp-hal ~1.3.0`, `esp-log 0.1.0`) baseline:

```text
  example.espf.txt ──► [Stage 1: parse] ──► RawProject          (pure syntax + spans)
                                                │
  chips.kdl + schema.kdl ──────────────────────►▼
                                        [Stage 2: resolve] ──► ResolvedProject  (pure hardware truth)
                                                                    │
  src/app.rs (copied verbatim) ────────────────────────────────────►▼
                                                            [Stage 3: emit] ──► Cargo.toml + src/{lib,generated,bin/main,app}.rs
```

---

## Journey 1: `examples/01.Basics/minimal`

### Inputs You Own
**`example.espf.txt`:**
```xml
====================
MINIMAL EXAMPLE
====================

# espforge
  <project name="minimal" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals

# devices

# services
```

**`src/app.rs`:**
```rust
use crate::Context;

pub fn setup(ctx: &mut Context) {}
pub fn forever(ctx: &mut Context) {}
```

---

### Stage 1 (`parse::parse`) → `RawProject` *(already built)*
Stage 1 strips the `====` block comment as trivia, verifies the 4 sections exist, and preserves raw strings + byte spans:

```rust
RawProject {
    espforge: RawSection {
        elements: [
            RawElement { name: "project", attributes: [RawAttribute { key: "name", operator: Assign, value: "minimal", .. }], .. },
            RawElement { name: "chip",    attributes: [RawAttribute { key: "type", operator: Assign, value: "esp32c3", .. }], .. },
            RawElement { name: "runtime", attributes: [RawAttribute { key: "type", operator: Assign, value: "blocking", .. }], .. },
        ],
        ..
    },
    peripherals: RawSection { elements: [], .. },
    devices:     RawSection { elements: [], .. },
    services:    RawSection { elements: [], .. },
}
```
Notice: Stage 1 does **not** know if `"esp32c3"` or `"blocking"` is valid.

---

### Stage 2 (`resolve::resolve`) → `ResolvedProject`
Stage 2 checks `schema.kdl` + `chips.kdl`, validates required tags (`project`, `chip`, `runtime`), fills defaults (`console = Uart`), pre-holds `UART0` for the log console, and produces:

```rust
ResolveOutcome {
    project: ResolvedProject {
        config: ProjectConfig {
            name: CrateName("minimal"),
            chip: ChipId::Esp32c3,
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
        },
        chip: &CHIP_ESP32C3,
        gpios: [],
        buses: [],
        devices: [],
        services: [],
        reserves: [],
    },
    warnings: [],
    notes: [],
}
```
Notice: `ResolvedProject` mentions **zero** Rust crates or `esp-hal` symbols.

---

### Stage 3 (`emit::emit`) → Generated `no_std` Crate (`build/`)
Stage 3 takes `&ResolvedProject` and generates a normal Cargo crate matching `esp-generate/minimal`:

**`build/Cargo.toml`:**
```toml
[package]
name = "minimal"
version = "0.1.0"
edition = "2024"
rust-version = "1.100"

[[bin]]
name = "minimal"
path = "./src/bin/main.rs"

[dependencies]
esp-hal = { version = "~1.3.0", features = ["esp32c3", "log-04", "unstable"] }
esp-bootloader-esp-idf = { version = "0.7.0", features = ["esp32c3", "log-04"] }
esp-backtrace = { version = "0.21.0", features = ["esp32c3", "log-04", "panic-handler"] }
esp-log = { version = "0.1.0", features = ["esp32c3", "log-04"] }
log = "0.4.27"
critical-section = "1.2.0"
static_cell = "2.1.1"
```

**`build/.cargo/config.toml`:**
```toml
[target.riscv32imc-unknown-none-elf]
runner = "espflash flash --monitor --chip esp32c3"

[build]
rustflags = ["-C", "force-frame-pointers"]
target = "riscv32imc-unknown-none-elf"

[unstable]
build-std = ["core"]
```

**`build/src/generated.rs`:**
```rust
pub struct Devices {}
impl Devices {
    pub fn new() -> Self { Self {} }
}

pub struct Services {}
impl Services {
    pub fn new() -> Self { Self {} }
}
```

**`build/src/lib.rs`:**
```rust
#![no_std]

pub mod app;
pub mod generated;

pub use generated::{Devices, Services};

pub struct Logger;
impl Logger {
    pub fn info(&self, msg: impl core::fmt::Display) { log::info!("{msg}"); }
    pub fn warn(&self, msg: impl core::fmt::Display) { log::warn!("{msg}"); }
    pub fn error(&self, msg: impl core::fmt::Display) { log::error!("{msg}"); }
}

pub struct Delay(esp_hal::delay::Delay);
impl Delay {
    pub fn delay_ms(&self, ms: u32) { self.0.delay_millis(ms); }
}

pub struct Context {
    pub logger: Logger,
    pub delay: Delay,
    pub devices: Devices,
    pub services: Services,
}

pub static CTX: static_cell::StaticCell<Context> = static_cell::StaticCell::new();
```

**`build/src/bin/main.rs`:**
```rust
#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::main;
use minimal::{CTX, Context, Delay, Devices, Logger, Services, app};

esp_bootloader_esp_idf::esp_app_desc!();

#[main]
fn main() -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    esp_log::init_uart!(peripherals); // Console::Uart from ResolvedProject

    let ctx = CTX.init(Context {
        logger: Logger,
        delay: Delay(esp_hal::delay::Delay::new()),
        devices: Devices::new(),
        services: Services::new(),
    });

    app::setup(ctx);
    loop {
        app::forever(ctx);
    }
}
```
And `build/src/app.rs` is copied verbatim next to it. Notice how **`minimal` needs zero `espforge-runtime` crate** if Stage 3 emits those 10 lines for `Logger`/`Delay` (or Stage 3 can import `espforge_runtime::{Logger, Delay}`—Stage 2 doesn't care!).

---

## Journey 2: `examples/01.Basics/blink`

### Inputs You Own
**`example.espf.txt`:**
```xml
====================
BLINK EXAMPLE
====================

# espforge
  <project name="blink" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals
  <gpio id="gpio2" direction="output" />

# devices
  <led id="red_led" gpio="gpio2" />

# services
```

**`src/app.rs`:**
```rust
use crate::Context;

pub fn setup(ctx: &mut Context) {
    ctx.logger.info("blink example");
}

pub fn forever(ctx: &mut Context) {
    let led = device!(ctx, red_led);
    led.toggle();
    ctx.delay.delay_ms(1000);
}
```

---

### Stage 1 (`parse::parse`) → `RawProject`
Stage 1 parses the two extra elements without validating the `gpio2` name or its direction:
- `peripherals.elements[0]`: `<gpio>` with `id="gpio2"`, `direction="output"`
- `devices.elements[0]`: `<led>` with `id="red_led"`, `gpio="gpio2"`

---

### Stage 2 (`resolve::resolve`) → `ResolvedProject`
Here is everything Stage 2 computes from that AST + `chips.kdl` + `schema.kdl`:
1. Validates `<gpio id="gpio2" direction="output" />`:
   - `gpio2` parses to `Gpio(2)`.
   - `"output"` coerces to `Direction::Output`.
2. Validates `<led id="red_led" gpio="gpio2" />`:
   - Schema checks required attribute `gpio` (satisfied!).
   - Resolves `gpio2` → finds `gpio2` in `# peripherals` → verifies `gpio2.direction` is compatible with `Output` (if `<gpio>` had `direction="input"`, Stage 2 fails here with `E0609`!).
   - Claims `Gpio(2)` in `ResourceGraph` for `red_led` as `GpioUse::Output`:
     - Checks `2 < chip.gpio_count` (`22`) ✅
     - Checks `2` is not in `chip.flash` (`11..=17`) ✅
     - Checks `2` is not in `chip.input_only` ✅
     - Sees `2` IS in `chip.strapping` (`2,8,9`) → emits non-fatal warning **`W0520`**!
3. Produces:

```rust
ResolveOutcome {
    project: ResolvedProject {
        config: ProjectConfig { name: CrateName("blink"), chip: ChipId::Esp32c3, runtime: Blocking, console: Uart, .. },
        chip: &CHIP_ESP32C3,
        gpios: [ResolvedGpio { id: RustIdent("gpio2"), gpio: Gpio(2), direction: Some(Output) }],
        buses: [],
        devices: [
            ResolvedDevice::Led(ResolvedLed {
                id: RustIdent("red_led"),
                gpio: Gpio(2),
                active_low: false,
            }),
        ],
        services: [],
        reserves: [],
    },
    warnings: [
        Diagnostic { code: W0520, message: "GPIO2 is a strapping GPIO on esp32c3", .. },
    ],
    notes: [],
}
```

---

### Stage 3 (`emit::emit`) → Generated `no_std` Crate (`build/`)

Now look at the **only differences** Stage 3 emits compared to `minimal`:

1. **`build/src/lib.rs`** adds the `device!` macro that `app.rs` calls:
   ```rust
   #[macro_export]
   macro_rules! device {
       ($ctx:expr, $name:ident) => {
           &mut $ctx.devices.$name
       };
   }
   ```

2. **`build/src/generated.rs`** declares `Led` (either from `espforge_runtime::Led` or emitted directly) and moves `GPIO2` into `Devices::new`:
   ```rust
   pub struct Led {
       gpio: esp_hal::gpio::Output<'static>,
       active_low: bool,
   }
   impl Led {
       pub fn new(gpio2: esp_hal::peripherals::GPIO2<'static>, active_low: bool) -> Self { ... }
       pub fn toggle(&mut self) { self.gpio.toggle(); }
       // on(), off()...
   }

   pub struct Devices {
       pub red_led: Led,
   }
   impl Devices {
       pub fn new(gpio2: esp_hal::peripherals::GPIO2<'static>) -> Self {
           Self {
               red_led: Led::new(gpio2, false),
           }
       }
   }
   ```

3. **`build/src/bin/main.rs`** destructures `GPIO2` out of `esp_hal::init` and passes it to `Devices::new`:
   ```rust
   let peripherals = esp_hal::init(config);
   esp_log::init_uart!(peripherals);

   let devices = Devices::new(peripherals.GPIO2);
   let ctx = CTX.init(Context {
       logger: Logger,
       delay: Delay(esp_hal::delay::Delay::new()),
       devices,
       services: Services::new(),
   });

   app::setup(ctx);
   loop {
       app::forever(ctx);
   }
   ```

4. **How `src/app.rs` connects:**
   - `let led = device!(ctx, red_led);` expands to `&mut ctx.devices.red_led` (type `&mut Led`).
   - `led.toggle();` toggles `GPIO2`.
   - `ctx.delay.delay_ms(1000);` calls `esp_hal::delay::Delay::delay_millis(1000)`.
   - `cargo build` compiles `build/src/bin/main.rs` → `lib.rs` → `generated.rs` + `app.rs` for `riscv32imc-unknown-none-elf`.

---

## Why This Journey Clarifies the Whole Architecture

1. **Stage 1 (`parse`)** only knows syntax (`<led id="red_led" gpio="gpio2" />`).
2. **Stage 2 (`resolve`)** turns `gpio2` into `Gpio(2)`, checks `esp32c3` silicon rules (`W0520`), and hands Stage 3 a clean `ResolvedDevice::Led { id: "red_led", gpio: Gpio(2), active_low: false }`.
3. **Stage 3 (`emit`)** is purely mechanical Rust formatting—you don't even *need* `espforge-runtime` for `minimal` or `blink` unless you want to factor `Led`/`I2cBus`/`WifiStation` into a shared runtime crate once buses and Wi-Fi enter the picture!
