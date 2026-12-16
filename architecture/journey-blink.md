# The Journey of `blink`: From `.espf` to a Generated Firmware Project

This document traces the current pipeline for the **`blink`** example
(`example.espf.txt`, `example.toml`, `app/rust/app.rs`, `diagram.json`): how it
is parsed, validated, lowered, and emitted as a standalone Rust firmware crate.

---

## 1. The Inputs

`espforge gen --example blink --out build` starts from an embedded example in
`espforge-examples`. The short name `blink` resolves to `01.Basics/blink`
through `espforge_examples::resolve_name`.

### 1. The Spec: `example.espf.txt`

```xml
====================
BLINK EXAMPLE
====================

# espforge
  <project name="blink" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals

# devices
  <led id="red_led" pin="18" />

# services
```

Four sections are required: `# espforge`, `# peripherals`, `# devices` and
`# services`. A section may be empty, but its header must exist. `# components`
is an unknown-section error (`E0105`). `<led>` is a device whose `pin`
attribute names GPIO18 directly; `gpio="$gpio18"` is the other accepted form
and checks a declared `<gpio>` direction. The element is defined by the schema
in `espforge-schema/src/espf.schema.kdl`:

```kdl
element "led" section="devices" {
    summary "An LED on a GPIO output"
    recipe pin="gpio" direction="output" runtime="espforge_runtime::Led" invalid="E0601"
    attr "id" kind="ident" required=#true
    attr "pin" kind="pin" { ... }
    attr "gpio" kind="ref" to="gpio" { ... }
    attr "active_low" kind="bool" default="false" { ... }
}
```

### 2. The Harness Manifest: `example.toml`

```toml
chips    = ["esp32c3", "esp32s3"]
runtimes = ["blocking"]
```

This declares the chips and runtimes the example is built and tested for.
`espforge new` reads it to preselect the chip; it is not copied into a
generated project or a scaffolded one.

### 3. The Application Logic: `src/app.rs`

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

`device!` is the access macro; on a blocking board it expands to
`&mut $ctx.devices.$name`. The example stores this file as
`app/rust/app.rs`; a scaffolded project stores it as `src/app.rs`, and the
generated project always receives it as `src/app.rs`.

### 4. The Wokwi Overlay: `diagram.json`

```json
{
  "version": 1,
  "author": "espforge",
  "editor": "wokwi",
  "parts": [
    { "type": "{{ board }}", "id": "esp", "top": 0, "left": 0 },
    { "type": "wokwi-led", "id": "led1", "top": -40, "left": 96,
      "attrs": { "color": "red", "gpio": "{{ red_led.pin }}" } }
  ],
  "connections": [
    [ "led1:A", "esp:{{ red_led.pin }}", "green", [] ],
    [ "led1:C", "esp:GND.10", "black", [] ]
  ]
}
```

The example's diagram replaces the generated default diagram. Its placeholders
are resolved by `espforge-emit::codegen::overlay`.

---

## 2. Pipeline Overview

```
[CLI] espforge gen / check / build
  │
  ├──► [1. Source resolution] espforge-core::source & espforge-examples
  │      File, directory discovery, or an embedded example.
  │
  ├──► [2. Validation and lowering] espforge-core::pipeline
  │      ├──► espf::parser               Four sections, nodes, spans.
  │      ├──► substitutions             env:NAME from substitutions.env / process env.
  │      ├──► espforge-elements::core    <project>, <chip>, <runtime>, <console>, <ota>, <logger>.
  │      ├──► espforge-elements::options <options> and --option answers, defaults, derived flags.
  │      ├──► espforge-elements::schema  Session over bundled schema + project drivers.
  │      └──► espforge-elements::lower   Claims pins/resources, lowers <led> into the Board.
  │
  ├──► [3. Instantiation] espforge-emit::instantiate
  │      Fills every schema template once into a typed EmitPlan.
  │
  ├──► [4. Code generation] espforge-emit::codegen
  │      ├──► codegen::plan             Ordered FilePlan of output paths and builders.
  │      ├──► codegen::rust             generated.rs, main.rs, lib.rs, build.rs via quote.
  │      ├──► codegen::cargo            Cargo.toml with toml_edit.
  │      ├──► codegen::config           .cargo/config.toml, .cargo/esp-config.toml, rust-toolchain.toml.
  │      ├──► codegen::diagram/wokwi    data backends for the default Wokwi files.
  │      └──► codegen::overlay          {{ board }}, {{ serialMonitor }}, {{ chip }}, {{ <id>.<pin> }}.
  │
  ├──► [5. Project assembly] espforge-emit::project & pipeline
  │      Layers overlay files, merges Cargo.extra.toml, adds README.txt.
  │
  └──► [6. Writing and compilation] espforge-core::project & espforge-emit::write_all
         Writes build/, copies app.rs and source.espf.txt, prunes stale optional files.
         `espforge build` then runs cargo build in build/.
```

---

## 3. Walkthrough

### Phase 1: Source resolution

- `espforge/src/commands/generate.rs` parses `GenArgs` and calls
  `espforge_core::source::resolve_source`.
- `resolve_source` handles a `FILE`, `--example`, or the single `.espf` /
  `.espf.txt` in the current directory. Two sources at once is a user error.
- For `--example blink`, `espforge_examples::resolve_name` finds
  `01.Basics/blink`; the `Source` contains the spec text, no directory, and
  the example's embedded files. A file-based `Source` reads the spec from disk
  and takes overlays and `src/app.rs` (or `app/rust/app.rs`) from beside it.
- Before validation, `espforge_core::drivers::collect` reads `drivers/*.kdl`
  beside the spec and any `--driver-dir` manifests. `blink` uses no project
  drivers, so the schema is the bundled one.

### Phase 2: Parsing, validation, lowering

`espforge-core/src/pipeline.rs` runs `validate_source` against a `Session`
composed from the bundled schema (`espf.schema.kdl`, `services.schema.kdl`,
`peripherals.kdl`, the bundled driver manifests) plus the project's manifests.

1. **Parser** (`espf/src/parser.rs`): `parse_espf` strips banner comments,
   reads `#` section headers, requires `# espforge`, `# peripherals`,
   `# devices` and `# services`, rejects `# components` as an unknown section,
   and parses every self-closing element with spans. Junk lines and
   structure errors are located diagnostics.
2. **Environment substitutions** (`espforge-core/src/substitutions.rs`):
   before any value is read, `env:NAME` in an attribute is replaced from
   `substitutions.env` beside the spec or from the process environment (the
   environment wins). `blink` uses none.
3. **Core settings** (`espforge-elements/src/core.rs`): `<project name="blink">`,
   `<chip type="esp32c3">` (checked against the chip catalogue in
   `espforge-schema/src/chips.kdl`) and `<runtime type="blocking">` become
   `CoreSettings`; `<console>` defaults to `uart`; there is no `<ota>` or
   `<logger>` in this spec.
4. **Options** (`espforge-elements/src/options.rs`): no `<options>` element
   means the schema defaults apply: `defaults` is true, so `unstable-hal`,
   `alloc` and `wokwi` are on. Derived options follow the spec: `embassy` is
   off (`blocking`), `wifi` is off (no `<wifi>`), `ota` is off (no `<ota />`).
   `probe-rs`, `stack-smashing-protection` and `keep-zig-source` stay off.
   CLI flags override file values and leave `note:` lines.
5. **Lowering** (`espforge-elements/src/lower.rs`): `LowerCx` holds the board,
   resource graph and schema.
   - `hold_runtime_resources` reserves `UART0` for the default UART console.
   - `# peripherals` is empty.
   - `<led id="red_led" pin="18" />` is a device handled by the generic
     `PinRecipeElement` interpreter (`espforge-elements/src/devices/pin.rs`).
     `dynamic_attrs::coerce` validates its attributes against the schema,
     `pin="18"` goes through the chip's pin table (rejecting flash,
     out-of-range and wrong-direction pins, and warning on strapping pins), and
     lowering claims GPIO18 as an output.
   - The lowered node is a `led` device with pin role `pin` = chip GPIO18,
     an owned pin claim, and `active_low = false` from the schema default.
   - `# services` is empty.
   - Lowering errors are collected as diagnostics; a `Board` is returned only
     when the walk succeeds.
6. **Session** carries the schema used for lowering; emission reads the same
   schema, so project drivers and bundled recipes cannot diverge.

### Phase 3: Instantiation

`espforge_core::project::generate_with` calls
`espforge_emit::generate_from_board`. First,
`espforge_emit::instantiate::instantiate` walks the board and the schema and
fills every recipe template once into a typed `EmitPlan` (field types,
constructors, arguments, factory arguments, dependencies). A failure here
means the board and schema disagree, so it is reported as internal error
`E1301`. For `blink`, the pin device has no bus and no driver manifest; the
Rust backend emits it directly from its sealed node.

### Phase 4: Emission

`espforge-emit::codegen::generate` builds the `FilePlan` for the resolved
options and calls one named builder per file:

- `codegen::rust` produces the four Rust files with `quote!` and
  `prettyplease`.
- `codegen::cargo` produces `Cargo.toml` with `toml_edit`.
- `codegen::config` produces `.cargo/config.toml`, `.cargo/esp-config.toml`
  and `rust-toolchain.toml`.
- `codegen::wokwi` and `codegen::diagram` produce the default Wokwi files
  when `wokwi` is on.
- `codegen::partitions` adds `partitions.csv` only when `ota` is on.

#### `src/generated.rs`

`emit::collect` walks the board in provider-before-consumer order and asks
each node's renderer to emit itself. For `blink`, the pin device is rendered
by `emit::pin`, which builds the field from the schema recipe's runtime path
and a `new(pin, active_low)` initializer:

```rust
#![allow(dead_code, unused_variables)]
/// Constructed devices.
pub struct Devices {
    pub red_led: espforge_runtime::Led,
}
impl Devices {
    /// Build every declared device.
    ///
    /// Fallible: a part that does not answer is a named
    /// `DeviceError`, not a panic. The boot site decides whether
    /// to stop there.
    #[allow(non_snake_case)]
    pub fn new(
        GPIO18: esp_hal::peripherals::GPIO18<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        Ok(Self {
            red_led: espforge_runtime::Led::new(GPIO18, false),
        })
    }
}
/// Constructed services.
pub struct Services {}
```

`Devices::new` takes the claimed `Peripherals` handles by value, not a
registry. `main()` destructures them once, so a double claim is a Rust
move error. `Led::new` itself is infallible, so the initializer is wrapped in
`Ok(..)` and `Devices::new` stays fallible for devices that can fail. On an
embassy board, fields are wrapped in `espforge_runtime::AsyncMutex<…>` and
`device!` awaits `.lock()`.

#### `src/lib.rs`

```rust
#![no_std]
pub mod generated;
pub use espforge_runtime::Delay;
pub use espforge_runtime::embedded_hal;
/// Access a device from the `Context`. Usage: `device!(ctx, my_screen)`
#[macro_export]
macro_rules! device {
    ($ctx:expr, $name:ident) => {
        & mut $ctx .devices. $name
    };
}
/// Access a service from the `Context`. Usage: `service!(ctx, wifi)`
#[macro_export]
macro_rules! service {
    ($ctx:expr, $name:ident) => {
        & $ctx .services. $name
    };
}
pub mod app;
pub use generated::{Devices, Services};
/// The whole context the app receives.
pub struct Context {
    pub logger: espforge_runtime::Logger,
    pub delay: espforge_runtime::Delay,
    pub devices: Devices,
    pub services: Services,
}
/// Set by the entry point once wiring is complete.
pub static CTX: static_cell::StaticCell<Context> = static_cell::StaticCell::new();
```

There is no `component!` macro and no `PeripheralRegistry`. The older
blocking `device!` spelling remains `&mut`; the embassy spelling is
`$ctx.devices.$name.lock().await`. A board with no devices gets `&` instead
of `&mut`.

#### `src/bin/main.rs`

```rust
#![no_std]
#![no_main]
use esp_backtrace as _;
use blink::{app, Context, Devices, CTX};
use blink::Services;
#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    esp_println::print!("\x1b[20h");
    esp_bootloader_esp_idf::esp_app_desc!();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let esp_hal::peripherals::Peripherals { GPIO18, .. } = peripherals;
    let logger = espforge_runtime::Logger::new();
    let delay = espforge_runtime::Delay::new();
    let devices = match Devices::new(GPIO18) {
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
```

`main()` is generated from the same `EmitParts` as `generated.rs` and `lib.rs`.

#### `build.rs`

The generated `build.rs` adds the linker script (`-Tlinkall.x`) and installs
the `linker_be_nice` error handler for common missing-symbol hints.

#### `Cargo.toml`

Generated with `toml_edit`; the managed keys are `[package]`, `[[bin]]`,
`[dependencies]` and the `[profile.dev]` / `[profile.release]` tables. For
`blink` the blocking/esp32c3 build has `espforge-runtime`, `static_cell`,
`critical-section`, `log`, `esp-hal` (with `unstable` and `log-04`),
`esp-bootloader-esp-idf`, `esp-println`, `esp-backtrace` and `esp-alloc`.
`esp-alloc` is present because `alloc` is on by default. A project's own
`Cargo.extra.toml` is merged into the generated manifest; the generated keys
stay authoritative and a conflict is restored with a warning naming the key.

#### Configuration files

- `.cargo/config.toml` sets the runner (`espflash flash --monitor --chip
  esp32c3`), the target (`riscv32imc-unknown-none-elf`), the frame-pointer
  flag and `build-std = ["alloc", "core"]`, and includes `esp-config.toml`.
- `.cargo/esp-config.toml` sets `ESP_LOG="info"`.
- `rust-toolchain.toml` pins `stable`, `rust-src` and the target.
- `wokwi.toml` points `elf` and `firmware` at
  `target/riscv32imc-unknown-none-elf/debug/blink`.

A project's own copies of these files beside the `.espf` replace the
generated ones.

#### Overlay

`codegen::overlay` supports a fixed token set: `{{ board }}` (from the chip
catalogue's `wokwi_board`), `{{ serialMonitor }}`, `{{ chip }}` (the custom
chip name from `chip.json`), and `{{ <id>.<pin> }}` for any node's named pin
role. For `blink`, `{{ red_led.pin }}` resolves to `18` because the lowered
node records GPIO18.

### Phase 5: Writing to disk

`espforge_core::project::write_checked` calls
`espforge_emit::write_all`, which prunes stale optional outputs
(`diagram.json`, `partitions.csv`, `wokwi.toml` when this generation does not
produce them) and writes artifacts and assets. It then writes the user's app
logic to `src/app.rs` and the source spec to `.espforge/source.espf.txt`.
The output tree for `blink` is:

```
build/
├── .cargo/{config.toml, esp-config.toml}
├── .espforge/source.espf.txt
├── src/{app.rs, generated.rs, lib.rs, bin/main.rs}
├── build.rs
├── Cargo.toml
├── diagram.json
├── README.txt
├── rust-toolchain.toml
└── wokwi.toml
```

`README.txt` states that the directory is disposable and lists the source of
truth: the `.espf`, `src/app.rs` and the optional overlay files beside the
spec. `partitions.csv` is absent because `<ota />` is not declared. The old
`.espforge/manifest.json` FNV-1a drift manifest no longer exists;
`.espforge/source.espf.txt` is the preserved source, and
`.espforge/drivers.lock` records only fetched/project driver manifests.

### Phase 6: Compilation

`espforge build` runs `cargo build` in `build/`. Cargo compiles
`src/bin/main.rs` for `riscv32imc-unknown-none-elf`, `esp_hal::init` starts the
clocks, `main()` moves `GPIO18` into `Devices::new`, `Context` is handed to
`app::setup`, and `app::forever` toggles the LED through `device!` every
second. `espforge check` runs the same validation and rendering without
writing files; its failure modes match `gen`.

---

## 4. Input to Output Map

| Input | Processing | Generated output |
|---|---|---|
| `<project name="blink" />` | `espf` parser, `elements::core`, `codegen::cargo` | `[package] name = "blink"`; `blink` crate root |
| `<chip type="esp32c3" />` | `elements::core`, chip catalogue, `codegen::config`, `codegen::wokwi` | target `riscv32imc-unknown-none-elf`; board `board-esp32-c3-devkitm-1`; `esp-hal` feature `esp32c3` |
| `<runtime type="blocking" />` | `elements::core`, `elements::options`, `codegen::rust` | `#[esp_hal::main]` entry point; bare `Devices` fields; `device!` returns `&mut` |
| `<led id="red_led" pin="18" />` | `espf.schema.kdl` pin recipe, `elements::devices::pin`, `elements::lower` | claims GPIO18; `pub red_led: espforge_runtime::Led`; `Devices::new(GPIO18)` with `Led::new(GPIO18, false)` |
| `device!(ctx, red_led)` | `codegen::rust` (`lib.rs`) | `&mut ctx.devices.red_led` on blocking, `ctx.devices.red_led.lock().await` on embassy |
| `{{ board }}` | `codegen::overlay` from chip catalogue | `board-esp32-c3-devkitm-1` in `diagram.json` |
| `"esp:{{ red_led.pin }}"` | `codegen::overlay` from lowered board | `"esp:18"` in `diagram.json` |
| absent `<options>` | `elements::options` schema defaults | `unstable-hal`, `alloc`, `wokwi` on; `embassy`, `wifi`, `ota` derived off |
| missing app logic | `espforge-core::source::app_logic` | user error naming `src/app.rs` / `app/rust/app.rs` |
