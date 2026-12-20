# espforge-drivers

The target-side Rust driver modules for generated firmware projects. Each driver
wraps either a third-party crate or a small protocol implementation and exposes
the types and methods `app.rs` uses. Drivers build on top of
`espforge-runtime` bus handles and delays.

Most bundled drivers are manifest-only and need no Rust module here. The Rust
modules in this crate are the drivers that need custom code or a wrapper.

## Start with these docs

- `crates/espforge-runtime/README.md` — the buses and runtime types drivers use.
- `docs/002-external-driver-manifest.md` — the manifest format.
- `crates/espforge-drivers-manifest/README.md` — where the bundled manifests live.

## Reading order

1. `src/lib.rs` — the feature list, target gates and re-exports. Note the target
   cfg: many types exist only for ESP targets and only under a feature.
2. `src/ws2812.rs` — start here because the timing table and GRB packing are
   pure Rust and easy to test. The RMT channel wrappers come after the pure
   logic.
3. `src/scd4x.rs` — a self-contained I2C command/read driver with CRC-8 checks.
4. `src/adxl345.rs` — a register-based SPI accelerometer with blocking and async
   variants.
5. `src/ssd1306.rs` — a wrapper around the `ssd1306` crate and
   `embedded-graphics`.
6. `src/ili9341.rs` — a wrapper around the `sky-ili9341` crate.
7. `tests/dst.rs` — deterministic simulation tests over mock buses. The mocks
   record every operation and inject faults at chosen points.

## Features

| Feature | Driver or type |
| --- | --- |
| `ssd1306` | `Ssd1306Display` over I2C. |
| `ssd1306-async` | `AsyncSsd1306Display`; also enables the runtime embassy feature. |
| `ili9341` | `Ili9341Display` over SPI. |
| `scd4x` | SCD40/SCD41 CO2 sensor. |
| `adxl345` | ADXL345 accelerometer. |
| `adxl345-async` | `AsyncAdxl345`. |
| `pwm-led` | Re-exports `PwmChannel` from the runtime. |
| `pcnt` | Re-exports pulse counter and encoder types from the runtime. |
| `ws2812-rmt` | `Ws2812Rmt` over an RMT channel. |
| `ws2812-rmt-async` | `AsyncWs2812Rmt`. |

Some types such as `PwmChannel`, `PulseCounter` and `RotaryEncoder` live in
`espforge-runtime`; this crate re-exports them so manifests can name one driver
crate for every bundled tag.

## How a driver connects to the compiler

Read these together when you follow one driver end to end:

1. `crates/espforge-drivers-manifest/manifests/<tag>.kdl` — the tag, attributes,
   bus, pins and code generation recipe.
2. `crates/espforge-core/src/l1/driver_parse.rs` — how manifests become schema
   elements.
3. `crates/espforge-core/src/l2/devices/recipe.rs` — how a driver element is
   lowered from its recipe.
4. `crates/espforge-core/src/l2/emit/rust.rs` — how the recipe becomes
   constructor and method calls in generated Rust.
5. The driver module in this crate.

## Tests and checks

- `tests/dst.rs` — mock-bus simulation tests.
- Pure timing and protocol pieces have unit tests in their modules.
- `cargo test -p espforge-drivers` runs the host tests.
- The `justfile` target checks compile blocking and embassy builds on RISC-V.

## Adding a driver

- Manifest-only driver with a crates.io dependency: add a manifest to
  `espforge-drivers-manifest/manifests/` and declare the dependency there. No
  Rust module is needed here.
- Rust module driver: add `src/<name>.rs`, gate it behind a feature in
  `Cargo.toml` and `src/lib.rs`, and add a matching manifest with the feature
  name in its `codegen` block.
