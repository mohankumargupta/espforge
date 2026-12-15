That `esp-idf` thought experiment is the best possible litmus test—it immediately exposed **two different kinds of coupling inside `espforge-emit`** that are currently tangled together.

Right now, `espforge-emit` has a central switchboard (`codegen/plan.rs::Source` + `codegen/mod.rs::generate` + `project.rs::layer_overlay`) where `esp-hal`, `Cargo`, `Wokwi`, `partitions`, and overlays all reach into each other's files.

Moving `espforge-emit` to a modular, trait-based composition model would clean it up dramatically—as long as you split along the right two seams and avoid over-engineering a dynamic plugin system.

---

### Seam 1: Orthogonal Output Features (`ArtifactEmitter`s)

Today, Wokwi, OTA partitions, Cargo, and Rust generation are scattered across `plan.rs`, `codegen/mod.rs`, and `project.rs`:
- `plan.rs` hardcodes a closed `enum Source { Rust, Cargo, CargoConfig, EspConfig, Toolchain, Wokwi, Diagram, Partitions }`.
- `project.rs::layer_overlay` knows Wokwi-specific rules (`chip.json`, `chip.wasm`, `[[chip]]` appending, `check_chip_parts`) **and** partition-table runner patching (`with_partition_table`) **and** `Cargo.extra.toml` merging.

Each output feature should be a self-contained **contributor** implementing one small trait (composed statically in Rust, no `linkme` or runtime plugins):

```rust
pub trait ArtifactEmitter {
    /// Emit files/assets/warnings into the project context, or patch earlier artifacts
    /// (or emit fragments into a typed ProjectModel before serialization).
    fn emit(&self, ctx: &EmitInput<'_>, out: &mut ProjectBundle) -> Result<()>;
}
```

Look how cleanly the pieces separate when you bolt them on instead of wiring them through one switchboard:
- **`WokwiEmitter`** (runs only when `opts.is_on("wokwi")`): owns `diagram.json`, `wokwi.toml`, `chip.json`/`chip.wasm`/`chip/`, `{{ ... }}` placeholder rendering, `[[chip]]` appending, and `check_chip_parts`. Today that logic is smeared across `diagram.rs`, `wokwi.rs`, `overlay.rs`, `plan.rs`, and `project.rs`.
- **`PartitionEmitter`** (runs when `<ota />` or `partitions.csv` overlay exists): owns generating `partitions.csv` *and* adding `--partition-table partitions.csv` to the runner config.
- **`CargoEmitter`**: owns `Cargo.toml` generation and `Cargo.extra.toml` merging.
- **`FirmwareEmitter`**: owns `src/generated.rs`, `src/lib.rs`, `src/bin/main.rs`, `build.rs`, `.cargo/*`, `rust-toolchain.toml`.

If someone wants a project without Wokwi—or wants to bolt on a **Probe-rs / Embed.toml** emitter or **Docker/Devcontainer** emitter later—you add one `ArtifactEmitter` implementation instead of touching `Source`, `plan.rs`, `codegen/mod.rs`, and `project.rs`.

---

### Seam 2: The Hardware/SDK Substrate (`SubstrateBackend`)

Even inside `FirmwareEmitter` + `CargoEmitter`, `esp-hal` assumptions are currently leaked across **seven files** (`chip.rs`, `cargo.rs`, `config.rs`, `rust.rs`, `emit/logger.rs`, `emit/device.rs`, `emit/bus.rs`).

A `SubstrateBackend` trait isolates everything that differs between `esp-hal` (`no_std`) and `esp-idf` (`std` + FreeRTOS) into **one swappable module**:

```rust
pub trait SubstrateBackend {
    fn target_triple(&self, chip: &Chip) -> Result<String>;
    fn system_dependencies(&self, ctx: &EmitInput<'_>) -> Vec<Dependency>;
    fn cargo_config(&self, ctx: &EmitInput<'_>) -> Result<String>;
    fn toolchain_toml(&self, chip: &Chip) -> Result<String>;
    fn build_rs(&self, chip: &Chip) -> Result<String>;
    fn main_rs(&self, ctx: &EmitInput<'_>, devices_new: TokenStream, ...) -> Result<String>;
    fn peripheral_type(&self, peripheral_name: &str) -> Type;
    fn extra_files(&self, ctx: &EmitInput<'_>) -> Vec<Artifact>; // e.g. sdkconfig.defaults for esp-idf
}
```

With that trait:
- **`EspHalBackend`** encapsulates `*-none-elf`, `build-std = ["core", "alloc"]`, `-Tlinkall.x`, `#![no_std]`, `esp_rtos::start`, `esp_alloc`, and `esp_hal::peripherals::GPIO18<'static>`.
- **`EspIdfBackend`** encapsulates `*-esp-espidf`, `build-std = ["std", "panic_abort"]`, `embuild::espidf::sysenv::output()`, `sdkconfig.defaults`, `MCU=<chip>`, `link_patches()`, and `esp_idf_hal::gpio::Gpio18`.

---

### The One Hidden Catch: `peripherals.kdl`

There is one place an `espforge-emit` plugin architecture alone **cannot** isolate by itself: **`espforge-schema/src/peripherals.kdl`**.

Right now, `peripherals.kdl` embeds `esp-hal`'s initialization topology directly in its templates:
- `ledc` assumes a two-step `shared_storage` (`LedcControllerStorage`) + `shared_prelude` (`ledc_controller(&__LEDC_STORAGE, LEDC)`) + `LedcTimer::build_in(...)`.
- `pcnt` assumes `pcnt_block(PCNT)` followed by `PcntUnit::U0(pcnt0_bus.unit0)`.

Those shapes are `esp-hal`-specific—`esp-idf-hal` passes `peripherals.ledc.timer0` and `peripherals.pcnt.unit0` directly without building a top-level controller block first.

So to make `SubstrateBackend` genuinely swappable in `espforge-emit`, you have two clean options:
1. **Emit core peripherals (`i2c`, `spi`, `uart`, `ledc`, `pcnt`, `rmt`) inside the `SubstrateBackend` from typed IR (`ResourceKind`)**, while keeping KDL `codegen` templates strictly for **drivers** (`manifests/*.kdl`, which already talk only to `espforge_runtime::*Endpoint` aliases and *are* substrate-independent!).
2. Or make `espforge-runtime` expose identical whole-peripheral constructor signatures on both backends (e.g., `espforge_runtime::PcntUnit::build(unit_peripheral)`), hiding the controller difference inside `espforge-runtime`.

Option 1 is usually cleaner in `espforge-emit` because it keeps `peripherals.kdl` purely declarative (pins, params, slots, chip gates) with zero Rust templates in it at all.

---

### Summary

- **Yes, make `espforge-emit` modular**—not with dynamic plugins, but with **two explicit Rust traits**:
  1. **`ArtifactEmitter`** (`Firmware`, `Cargo`, `Wokwi`, `Partitions`, `Overlay`) to stop features from cross-cutting `plan.rs`, `codegen/mod.rs`, and `project.rs`.
  2. **`SubstrateBackend`** (`EspHal`, `EspIdf`, …) to isolate target triples, `Cargo.toml` runtime crates, `build.rs`, `main.rs`, `sdkconfig.defaults`, and raw peripheral types behind one seam.
- Combined with `espforge-ir` (from the earlier plan), `espforge-emit` turns into a clean pipeline: **`(Board IR, Schema)` $\to$ `instantiate` (substrate-independent drivers + deps) $\to$ `SubstrateBackend` + `ArtifactEmitter`s $\to$ `Artifacts`**.
