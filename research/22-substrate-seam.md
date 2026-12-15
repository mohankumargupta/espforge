# 22 — The substrate seam

**Status:** Phase 7 of `plan-orthogonal-rewrite.md` is done. One finding, one
moved file, one ADR. No trait is written yet.

**Question:** if `espforge` grew a second silicon backend, what would have to
change? Answer it by counting what the emitter still asks of `esp-hal`.

## 7.1 Inventory

### The catalogue is clean

`espforge-schema/src/peripherals.kdl` holds zero `esp_hal` strings. Every
`codegen` template names `espforge_runtime::*`: `I2cBus::build_in`,
`LedcControllerStorage`, `ledc_controller`, `pcnt_block`, `SpiBus::build_in`,
`output_pin`, `ConfiguredSpiDevice`, `Frequency`, `SpiMode`, `Level`,
`CsPolarity`. A pin is built by a runtime function, never by a HAL constructor.
The same holds for the driver manifests and for every other file under
`espforge-schema/src` (the `SCHEMA_HAL_PATHS` ratchet is empty).

So a peripheral, a bus, a pin and a device are already backend-neutral: the
runtime owns their spelling. A HAL upgrade touches `espforge-runtime`.

### What is left, site by site

The emitter's ratchet counted 24 occurrences before this phase, in three files.
Each one is a place a generated project spells the HAL itself:

| File | Count | What it is | Owner |
|---|---|---|---|
| `codegen/rust.rs` | 16 | `main()`'s entry point and the claim types | the generated project |
| `codegen/emit/logger.rs` | 6 | `esp_hal` as a `log` target prefix | the user's filter |
| `codegen/emit/device.rs` | 2 | `esp_hal::peripherals::GPIO<n><'static>` | a deferred factory field |

Split by kind instead of by file, there are three classes:

1. **The handle type.** `Devices::new`'s claim parameters, a `<reserve>`
   field, and the raw peripheral a deferred factory stores are all
   `esp_hal::peripherals::X<'static>`. Eight occurrences: `rust.rs` (2),
   `device.rs` (2), and the test assertions that check the emitted text.
   A second backend cannot re-export this through the runtime, because the
   *generated* file has to name it in a `pub fn new(..)` signature.
2. **The entry point.** `esp_hal::init(esp_hal::Config::default())`, the one
   `let esp_hal::peripherals::Peripherals { .. } = peripherals;` split,
   `#[esp_hal::main]` (blocking) or `#[esp_rtos::main]` (embassy),
   `use esp_hal::timer::timg::TimerGroup;` plus `TimerGroup::new` and
   `esp_rtos::start`, and the `esp_hal::delay::Delay::new().delay_millis(1_000)`
   wait in the two boot-failure arms. Eight sites, all in `rust.rs`. `main()`
   is generated, so the runtime cannot own it.
3. **The log target prefixes.** `HAL_TARGETS` names `esp_hal`, `esp_rtos`,
   `esp_bootloader_esp_idf`, `esp_println`, `esp_alloc`, `esp_backtrace`,
   `esp_hal_ota`, `esp_storage`. These are module paths in *log output*: the
   user filters them with `<logger>`, and they are the same strings whether or
   not emission names the HAL. Not an assumption to move; a different backend
   would add its own prefixes.

Classes 1 and 2 are `esp-hal` assumptions the runtime does not own, so the
stop rule does not apply: **7.2 runs.**

## 7.2 The module

`espforge-emit/src/substrate/esp_hal.rs` holds both classes behind one plain
struct, `EspHal`, with seven associated functions:

| Function | Replaces |
|---|---|
| `peripheral(&Ident)` | the handle type, in `rust.rs` and `device.rs` |
| `init(&Ident)` | `let <name> = esp_hal::init(esp_hal::Config::default());` |
| `split(&[Ident])` | the `Peripherals { .. }` destructuring line |
| `main_attribute(Runtime)` | `#[esp_hal::main]` / `#[esp_rtos::main]` |
| `scheduler_import()` | `use esp_hal::timer::timg::TimerGroup;` |
| `scheduler_start()` | `TimerGroup::new` + `esp_rtos::start` |
| `halt()` | the one-second boot-failure wait |

The content moved; it was not rewritten. Every function returns the same token
stream the call site used to inline, so all 61 goldens are byte-identical.

The ratchet moved with it. `EMIT_HAL_PATHS` in
`espforge/tests/boundaries.rs` now reads: `substrate/esp_hal.rs` 9,
`substrate/mod.rs` 1, `codegen/rust.rs` 6, `codegen/emit/device.rs` 1,
`codegen/emit/logger.rs` 6. The `rust.rs` and `device.rs` counts are a `use`
path and the test assertions that check the emitted text; nothing there builds
a path any more.

## 7.3 The ADR: what an `esp-idf` backend needs

Decided: **no `SubstrateBackend` trait until `espforge-runtime` builds on
`esp-idf`.** One implementation is not a seam. `EspHal` is a plain struct with
associated functions, which is enough to keep the spellings in one place and
cheap to turn into a trait later.

What `esp-idf` would need, from the same inventory:

* **Entry point.** `app_main`, not `#[esp_hal::main]`. The scheduler start becomes
  an ESP-IDF task or `esp_timer` call; there is no embassy `TimerGroup` handoff
  on the `main()` path.
* **Peripheral handles.** `esp-idf-sys` raw handles (`*mut i2c_master_bus_t`,
  `gpio_num_t`) instead of `esp_hal::peripherals::GPIO<n><'static>`. The claim
  parameter type changes, and the by-value "moved once" argument becomes a
  raw handle plus a claim registry: `E0382` no longer proves anything, so the
  runtime has to refuse a double claim itself.
* **`std`.** ESP-IDF ships a heap and an RTOS, so `#![no_std]` /
  `#![no_main]` and the `esp-alloc` prelude drop out of `main()`.
* **Build inputs.** `sdkconfig.defaults`, `embuild` (`build.rs`) and the
  `IDF_PATH` / `MCU` environment replace the `esp-hal` chip feature flags and
  `.cargo/esp-config.toml`. `Cargo.toml` gains `esp-idf-sys` and loses
  `esp-hal`.
* **Target.** An Xtensa triple (`xtensa-esp32s3-none-elf`) as well as the
  RISC-V ones, so `.cargo/config.toml` and `rust-toolchain.toml` differ.
* **Console and panic.** `println!` through stdout rather than `esp_println`;
  the panic handler is ESP-IDF's.

**Trigger:** a working `espforge-runtime` build on `esp-idf`. At that point
`EspHal` gains a sibling (`substrate/esp_idf.rs`), and only then do the two get
a common trait, with the real differences above as its shape. Until then a
trait would be a guess with one implementation behind it.
