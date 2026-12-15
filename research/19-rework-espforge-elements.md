

```markdown
# Rework Plan: Decoupling `espforge-elements` and Enabling User-Supplied Peripherals

**Baseline:** `espforge` workspace `0.9.4`, branch `dev`  
**Rules (`AGENTS.md`):** never bump the `espforge` version; never change `.github/workflows/`. Every verification gate is a local `cargo` / `just` command.  
**Sources consolidated:** `aggressive-codebase-gardening.md` (G2.4), `research/19-peripheral-ir.md`, `research/17-apply-solidcraft-principles.md`, `research/16-coupling.md`, `research/14-gardening-espforge-elements.txt`, `research/12-*.md`, `research/07-driver-external-limitations.md`.

---

## 1. Problem Statement

Today, `espforge-elements` is ~16.5k lines and carries three tightly coupled responsibilities that violate SolidCraft’s layer ladder:

1. **Pure IR and `esp_hal` code generation are mixed.**
   Although `espforge-emit` exists to generate firmware files, `espforge-elements` defines `Lowered::emit(&self, board: &Board, cx: &mut EmitCx)` (`espforge-elements/src/element.rs`). `espforge-emit/src/codegen/rust.rs` only collects those tokens. As a result:
   - `espforge-elements/Cargo.toml` pulls in `quote`, `proc-macro2`, and the target crate `espforge-drivers`.
   - `espforge-elements/src` contains 207 `quote!` sites across 9 files and 62 `esp_hal` references across 5 files (`bus_emit.rs`, `raw_bus.rs`, `model.rs`, `devices/{pin,rmt}.rs`, `services/wifi_station.rs`, `schema.rs`, `lower.rs`).
   - `devices/recipe.rs::slots()` builds `quote!` tokens via `model::line_from(...)` and stringifies them back into `RustExpr` during lowering.
2. **Closed enums force cross-cutting churn.**
   Every new silicon block (`rmt`, `ledc`, `pcnt`, `twai`, `adc`) requires adding variants and `match` arms across `model.rs` (`Bus`, `BusTransport`, `Device`, `OwnerKind`), `lower.rs`, `devices/recipe.rs`, `bus_emit.rs`, `raw_bus.rs`, and `espforge-schema/src/driver.rs`. `peripherals/rmt.rs` is 143 lines, yet `rmt` touches 13 files (408 occurrences).
3. **Asymmetry between built-in and user-supplied building blocks.**
   - `# devices` already gives built-in and user-supplied drivers the **same door**: `driver "<tag>"` (`format_version 2`), `parse_driver`, `DriverElement`, `dynamic_attrs::coerce`, `dependency`, and `.espforge/drivers.lock`.
   - `# services` already resolves dependencies by **interface capability** (`provides "network"` on `<wifi_station>`, `to="network"` on clients).
   - `# peripherals` has **neither**: it is closed behind `#[distributed_slice(ELEMENTS)]`, `build.rs`-generated `Attrs`, and closed `Bus`/`BusTransport` enums. Users cannot provide a missing peripheral (`TWAI`, `LEDC`, `PCNT`, `ADC`, `I2S`) without editing `espforge` itself.

---

## 2. Design Principles: Synergy Without Collapsing Roles

### 2.1 Strict Layer Separation (SolidCraft Ladder)

```text
  L0  espf, espforge-diagnostics, espforge-schema
      └─ Pure syntax, diagnostics, KDL manifest loading, syn AST checks.
         Zero dependency on elements, emit, runtime, or drivers.

  L1  espforge-elements (Pure Semantic IR & Resource Arbitration)
      └─ ResourceGraph, PinCaps/ChipDef, Session, ValidatedAttrs,
         Resource / SlotPool / Device / Service IR.
         ZERO `quote!`, ZERO `proc_macro2`, ZERO `esp_hal::*`, ZERO `espforge-drivers`.

  L2  espforge-core
      └─ Source discovery, env: substitution, pipeline orchestration,
         package fetching (`ureq`/`tar`/`flate2`), `.espforge/drivers.lock`.

  L3  espforge-emit (Backend Adapter)
      └─ Owns ALL `quote!`, `TokenStream`, `bus_emit`, `raw_bus`, `EmitCx`,
         Cargo/Wokwi/partition generation, and `esp_hal::*` construction idioms.
         Never depends on `espforge-runtime`.

  L4  espforge (CLI)
      └─ Flags, terminal rendering, exit codes.

  Target Crates (no_std)
      └─ espforge-runtime (HAL wrappers, endpoints, mutexes, deferred slots)
      └─ espforge-drivers (bundled driver glue; no longer owns host `.kdl` loading)
```

### 2.2 Where Drivers and Peripherals Share Synergy

1. **Same-door parity for built-in and user-supplied:**
   Built-in peripherals (`i2c`, `spi`, `uart`, `rmt`) and user-supplied peripherals (`peripheral "<tag>"` in `drivers/*.kdl`) must run through the **exact same schema parser, resource engine, and emitter**.
2. **One manifest foundation (`espforge-schema`):**
   Share `format_version`, `attr`, `pin`, `dependency` (with SemVer `requirement.rs` and per-mode features), and `syn`-validated `codegen` (`type`, `constructor`, `endpoint`, `storage`, `runtime "blocking"|"async"`, `map`, `then`, `fallible`).
3. **One attribute coercion path (`dynamic_attrs::coerce`):**
   Retire `build.rs`-generated `Attrs` for migrated peripherals so every manifest-driven peripheral and driver uses `dynamic_attrs::coerce`.
4. **One package, lockfile, and trust boundary (`espforge-core`):**
   Extend `espforge driver add|list|update|remove|verify` and `.espforge/drivers.lock` to cover building-block packages containing `driver`, `peripheral`, or both.
5. **Capability-based binding (`provides`):**
   Generalize `# services`’s `provides "network"` to buses and peripherals: a peripheral declares `provides "<interface>"` (e.g. `"i2c"`, `"spi"`, `"can"`, `"pwm"`), and a driver’s `bus "<interface>"` binds to that capability rather than a hardcoded Rust enum variant.

### 2.3 Where Peripherals and Drivers Must Stay Distinct

Sharing the underlying engine **must not** collapse `# peripherals` and `# devices` in the `.espf` language (which would recreate the retired `# components` layer):

- **What they arbitrate:** Peripherals claim **on-chip silicon** (`I2C0`, `SPI2`, `RMT`, future `DMA_CH0`), check **chip instance limits** (`chips.rs` / `esp-metadata-generated`), and obey **runtime-held reservations** (`UART0`, `TIMG0.timer0`, `FROM_CPU_INTR0`, `FLASH`, `USB_DEVICE`). Devices claim **bus addresses, chip selects, or pool slots** on top of a peripheral and decide **bus mode** (`check_bus_modes`).
- **Dual emission lifecycle of peripherals:** An unbound peripheral (`i2c_scanner`, `uart_example`) emits as a public field on `Devices` (`raw_bus` mode); a bound peripheral (`ssd1306` on `$i2c0`) emits as a local / `static` storage cell (`__I2C0_STORAGE`) inside `Devices::new` and hands device endpoints to each bound driver.
- **No control flow in KDL:** KDL must never grow loops, conditionals, or arithmetic. Complex hardware mechanics (`LEDC` `'static` timers, `PCNT` const-generic `Unit<N>` erasure, `I2S` DMA ring buffers, `1-Wire` bit-banging) belong in Rust building-block crates (`espforge-runtime` or a user’s `dependency` crate); KDL only declares claims, slots, attributes, and `syn`-checked constructors.

---

## 3. Target Architecture Details

### 3.1 Pure IR in `espforge-elements`

Replace `Bus` and `BusTransport` enums in `espforge-elements/src/model.rs` with generic capability records:

```rust
pub struct Resource {
    /// User id (`i2c0`, `rmt0`, `can0`).
    pub id: Ident,
    /// Manifest tag (`i2c`, `spi`, `uart`, `rmt`, `twai`, ...).
    pub class: String,
    /// Capability interface exposed to devices (`"i2c"`, `"spi"`, `"rmt"`, `"can"`).
    pub provides: String,
    /// Silicon block claimed in `ResourceGraph` (`"I2C0"`, `"SPI2"`, `"RMT"`).
    pub peripheral: Option<String>,
    /// Claimed pins keyed by role (`"sda"`, `"scl"`, `"tx"`, `"rx"`, ...).
    pub pins: BTreeMap<String, ClaimedPin>,
    /// Validated parameters (frequencies in kHz/Hz, mode, baud, parity, stop_bits, etc.).
    pub params: BTreeMap<String, ResourceParam>,
    /// Finite slot pool (RMT channels, LEDC timers/channels, PCNT units).
    pub slots: Vec<SlotSpec>,
    /// Declarative codegen/emission recipe selected for the resolved mode.
    pub codegen: ResourceCodegen,
}

pub struct SlotSpec {
    pub index: u8,
    pub capabilities: Vec<String>, // e.g. ["tx"] or ["tx", "rx"]
}
```

And for deferred pin construction in `FactoryArg`:

```rust
/// Pure pin configuration data (replaces pre-stringified `line_from` tokens).
pub struct PinSpec {
    pub name: String,
    pub pin: u8,
    pub optional: bool,
    pub direction: Direction,
    pub level: Option<&'static str>,
    pub pull: Option<&'static str>,
    pub open_drain: bool,
}
```

`espforge-elements` emits **zero** `TokenStream`s. Instead, `Board` carries pure IR values (`Meta`, `ResourceGraph`, `Vec<Resource>`, `Vec<Device>`, `Vec<Service>`, `Vec<Diagnostic>`), and `espforge-emit` walks `Board` to produce Rust ASTs.

### 3.2 Three Peripheral Engine Shapes

Every peripheral maps to one of three shapes in `espforge-elements`:

| Shape | Meaning | Today | Future |
|---|---|---|---|
| `singleton` | One silicon instance, fixed/optional pins, params, optional `static` storage, raw-vs-bound endpoint dual mode | `i2c`, `spi`, `uart` | `twai`, `tsens`, `wdt` |
| `pool` | One silicon block owning $N$ finite slots with capability sets; each bound device allocates one slot + pin | `rmt` | `ledc`, `pcnt`, `adc`, `dma` |
| `hand_written` | Complex lifecycle or zero-handle metadata | `gpio`, `wifi` | (kept explicit) |

Generic engine mechanics written **once**:
- Silicon peripheral claiming (`claim_peripheral` + `hold_runtime_resources`).
- Chip instance gating via named chip facts (`chips::fact("i2c_instances")`, `chips::fact("has_rmt")`, etc.).
- Generic `SlotPool` allocator (generalizes `espforge-elements/src/rmt.rs::allocate_rmt_channel`, supporting explicit slot requests, lowest-free auto-allocation, shared vs. disjoint capability pools, and transactional `ResourceGraph::rollback`).
- Per-device arbitration rules declared as data on the peripheral/interface (`unique_attr "address"` for I2C address collisions, `exclusive_peer` for UART, `whole_block_mode` for RMT vs. per-device mode).

### 3.3 `espforge-runtime` Endpoint & Pin Aliases (Zero `esp_hal` in Manifests)

Standardize stable aliases in `espforge-runtime/src/lib.rs` so neither `.kdl` manifests nor `espforge-elements` ever spell `esp_hal::*`:
- Pins: `OutputPin`, `InputPin`, `OpenDrainPin`, `Bidirectional` (already present).
- Blocking endpoints: `BlockingI2cEndpoint` (`CriticalSectionDevice<'static, I2c<'static, Blocking>>`), `BlockingSpiEndpoint` (`ConfiguredSpiDevice`), `BlockingUartEndpoint` (`UartDevice<Blocking>`), `BlockingRmtTxEndpoint`, `BlockingRmtRxEndpoint`.
- Async endpoints (`#[cfg(feature = "embassy")]`): `AsyncI2cEndpoint`, `AsyncSpiEndpoint`, `AsyncUartEndpoint`, `AsyncRmtTxEndpoint`, `AsyncRmtRxEndpoint`.

### 3.4 Declarative `peripheral "<tag>"` Manifest Format

Reuses `espforge-schema/src/driver.rs`’s `codegen`, `dependency`, `pin`, and `attr` blocks:

```kdl
// Illustrative: built-in and user-supplied peripherals use the same schema.
peripheral "i2c" {
    format_version 2
    summary "I2C bus controller"
    provides "i2c"
    kind "singleton"

    chip_instances "i2c"             // reads chips::i2c_instances(chip)
    id_pattern "i2c{n}"              // derives I2C0..I2CN
    peripheral "I2C{n}"

    pin "sda" use="bidirectional" required=#true
    pin "scl" use="bidirectional" required=#true

    attr "id" kind="ident" required=#true
    attr "sda" kind="pin" required=#true
    attr "scl" kind="pin" required=#true
    attr "frequency" kind="freq" default="100kHz"

    // How devices bind to this peripheral:
    device_attrs {
        attr "address" kind="hex" required=#true
        unique_per_bus "address"
    }

    codegen {
        runtime "blocking" {
            type "espforge_runtime::I2cBus"
            storage "espforge_runtime::I2cBusStorage"
            constructor "espforge_runtime::I2cBus::build_in({storage}, {peripheral}, {sda}, {scl}, espforge_runtime::I2cConfig {{ frequency: {frequency} }})"
            endpoint "espforge_runtime::BlockingI2cEndpoint"
            endpoint_expr "espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice::new({bus}.cs_cell())"
        }
        runtime "async" {
            type "espforge_runtime::AsyncI2cBus"
            storage "espforge_runtime::AsyncI2cBusStorage"
            constructor "espforge_runtime::AsyncI2cBus::build_in({storage}, {peripheral}, {sda}, {scl}, espforge_runtime::I2cConfig {{ frequency: {frequency} }})"
            endpoint "espforge_runtime::AsyncI2cEndpoint"
            endpoint_expr "{bus}"
        }
    }

    example "minimal" #"<i2c id="i2c0" sda="6" scl="7" />"#
}
```

User-supplied peripherals add `dependency "<crate>" { version / path / git }` inside the same block, using the exact same `Dependency` resolver and `drivers.lock` verification.

---

## 4. Phased Implementation Plan (Each Phase Ends Green)

### Phase 0 — Manifest Crate Decoupling & Runtime Endpoint Aliases
**Goal:** Break the host-to-target crate dependency (`espforge-elements` $\to$ `espforge-drivers`) and purge raw `esp_hal::*` paths from `.kdl` manifests.

1. **Expose missing endpoint aliases in `espforge-runtime/src/lib.rs`:**
   Add `BlockingI2cEndpoint`, `BlockingSpiEndpoint`, `BlockingUartEndpoint`, and `AsyncUartEndpoint` (joining `OpenDrainPin`, `OutputPin`, `InputPin`, `BlockingRmtTxEndpoint`, etc.).
2. **Update the 8 bundled manifests** (`sgp30`, `ds3231`, `bh1750`, `sht4x`, `sht31`, `mhz19b`, `bme680`, `ads111x`) to use `espforge_runtime::BlockingI2cEndpoint` / `BlockingUartEndpoint` / `AsyncUartEndpoint` instead of `esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>` and `esp_hal::Blocking`/`Async`.
3. **Move bundled `.kdl` manifests out of `espforge-drivers`:**
   - Place bundled driver manifests in a host-only crate (or `espforge-schema/manifests/` embedded in `espforge-schema`), leaving `espforge-drivers` strictly as a `no_std` target driver crate.
   - Remove `espforge-drivers` from `espforge-elements/Cargo.toml` (`[dependencies]` and `[build-dependencies]`) and add that rule to `espforge/tests/boundaries.rs`.
4. **Gate:** `just check-full`, `just check-target`, and `cargo test -p espforge --test boundaries`.

---

### Phase 1 — Move All Code Emission Out of `espforge-elements` (`G2.4`)
**Goal:** `espforge-elements` becomes 100% pure IR (`Board` + `ResourceGraph`); `espforge-emit` owns every `quote!` and `TokenStream`.

1. **Eliminate `line_from` stringification in `espforge-elements/src/devices/recipe.rs`:**
   - Replace pre-rendered pin strings in `DeviceArg::pin`, `Driver::args`, and `FactoryArg::Pin` with structured `PinArg { name, pin, optional, spec: PinSpec }` and `StepPlaceholder` IR, so `slots()` never calls `quote!` or constructs `esp_hal::gpio::Output::new` text.
2. **Move emission modules into `espforge-emit`:**
   - Move `Lowered` trait, `EmitCx`, `EmitParts`, `MainCtx`, `bus_emit.rs`, `raw_bus.rs`, and the `emit()` implementations from `model.rs`, `devices/{pin,rmt}.rs`, and `services/wifi_station.rs` into `espforge-emit/src/codegen/`.
   - Remove `quote` and `proc-macro2` from `espforge-elements/Cargo.toml`.
3. **Update `espforge/tests/boundaries.rs`:**
   - Tighten the shrink-only ratchet (`esp_hal` hits and `quote!` hits in `espforge-elements/src`) from `62` / `207` down to **`0` / `0`**.
4. **Gate:** `just check-full` with **zero** diff in the 58 golden projects (`equiv.rs` / byte comparison).

---

### Phase 2 — Collapse `Bus` / `BusTransport` into `Resource` + `SlotPool` IR
**Goal:** Replace closed peripheral/transport enums with generic IR structures while keeping all current behaviour identical.

1. **Introduce `Resource`, `ResourceParam`, `SlotSpec`, and `ResourceBinding` in `espforge-elements/src/model.rs`:**
   - Convert `Board` to hold `resources` (`ResourceGraph` + `Vec<Resource>`).
   - Replace `BusDevice`’s `BusTransport` enum with a generic `ResourceBinding { resource: BusId, class: String, slot: Option<u8>, pin: Option<ClaimedPin>, attrs: BTreeMap<String, BindingValue> }`.
2. **Generalize `espforge-elements/src/rmt.rs` into `espforge-elements/src/pool.rs`:**
   - Replace RMT-specific `allocate_rmt_channel` with `allocate_slot(cx, pool_id, capabilities, requested, owner, span)` backed by `chips::SlotTable` (where `RmtCaps` becomes one instance of `SlotTable`).
3. **Update `espforge-elements/src/lower.rs` and `espforge-emit`:**
   - `check_i2c_addresses`, `check_bus_modes`, and `raw_bus`/`bus_emit` operate over `Resource` + `ResourceBinding` metadata instead of matching `Bus::I2c` / `Bus::Rmt`.
4. **Gate:** All 58 golden projects byte-identical; `cargo test --workspace` green; 31 examples pass `check`.

---

### Phase 3 — Generic `peripheral` Engine & Bundled `peripherals.kdl`
**Goal:** Replace `peripherals/{i2c,spi,uart,rmt}.rs` and peripheral `build.rs` generation with a data-driven `peripheral` catalog + single engine.

1. **Add `parse_peripheral` to `espforge-schema`:**
   - Support `peripheral "<tag>"` in `espforge-schema` (reusing `driver.rs`’s `syn`-validated `codegen`, `pin`, `attr`, and `dependency` parsers).
   - Add `provides "<interface>"`, `kind "singleton" | "pool"`, `chip_instances`, `id_pattern`, `slots`, and `device_attrs` rules.
   - Enforce contract checks at schema load: every `peripheral` param names a declared `attr`, every `codegen` template parses cleanly via `syn`, and `espf.schema.kdl` / `peripherals.kdl` stay 1-to-1.
2. **Build `PeripheralElement` (`espforge-elements/src/peripherals/recipe.rs`):**
   - Lower `singleton` and `pool` peripherals through `dynamic_attrs::coerce` + `ResourceGraph` claims + `SlotPool` allocation.
   - Migrate incrementally, verifying goldens and exact diagnostic wording at every step:
     1. **`i2c`** (proves `singleton` + `static` storage + I2C address uniqueness).
     2. **`rmt`** (proves `pool` + capability slots + `<rmt_tx>`/`<rmt_rx>` + `ws2812_rmt`).
     3. **`spi`** (proves optional pins `miso`/`cs` + `build_write_only_in` + per-device `SpiConfig`).
     4. **`uart`** (proves explicit `uart="UART1"` vs `id`-derived peripheral + `single_peer` + runtime-held `UART0` check).
3. **Slim down `espforge-elements/build.rs`:**
   - Remove `i2c`, `spi`, `uart`, `rmt`, `rmt_tx`, `rmt_rx`, `led` from `HAND_WRITTEN`, leaving only `gpio`, `wifi`, and `wifi_station` (or remove `build.rs` completely if `gpio`/`wifi`/`wifi_station` read `dynamic_attrs::coerce` cleanly).
4. **Kill Criterion:**
   If migrating `spi` or `uart` forces peripheral-specific Rust branches or control-flow hacks into `PeripheralElement` or `peripherals.kdl`, stop the migration there and keep those specific peripherals hand-written on top of the generic `Resource` IR.

---

### Phase 4 — Open `peripheral "<tag>"` to User Packages
**Goal:** Let users supply missing peripheral building blocks (`TWAI`, `LEDC`, `PCNT`, `MCPWM`, `ADC`) without modifying `espforge`.

1. **Compose user-supplied `peripheral` manifests:**
   - `espforge-core/src/drivers.rs` (`collect`) and `Session::compose` (`espforge-elements/src/schema.rs`) already load `drivers/*.kdl`, `--driver-dir`, and cache entries. Allow `peripheral "<tag>"` nodes in those same manifests (refusing duplicate tags across bundled + project sources).
2. **Capability resolution in `DriverElement` (`devices/recipe.rs`):**
   - Allow `driver "<tag>"`’s `bus "<interface>"` to match any loaded peripheral declaring `provides "<interface>"` (not just the built-in 4 tags).
   - Emit `Board::peripheral_dependencies()` alongside `Board::driver_dependencies()` in `espforge-emit/src/codegen/cargo.rs`, sharing SemVer conflict detection (`DRIVER_DEPENDENCY_CONFLICT`) and `.espforge/drivers.lock` SHA-256 verification.
3. **Acceptance Test:**
   - Build a local fixture package (e.g. `testing/fixtures/peripherals/twai.kdl` + companion crate, or `mcpwm`) that declares a new `# peripherals` tag and a `# devices` tag binding to it, and verify `espforge check` + `espforge gen` + `cargo build` succeed with **zero edits** to `espforge-elements` or `espforge-emit`.
   - Confirm `<gpio>` and `<wifi>` stay hand-written (`research/19-peripheral-ir.md` §8).

---

### Phase 5 — Raw Silicon Escape Hatch (`<reserve>`)
**Goal:** Give users an immediate, conflict-checked escape hatch for complex silicon blocks (`I2S` + DMA, `USB-OTG`, `LP Core`, custom `esp-hal` code in `src/app.rs` + `Cargo.extra.toml`).

1. **Add `<reserve>` in `# peripherals` (`espf.schema.kdl`):**
   ```xml
   # peripherals
     <reserve id="audio" peripherals+="I2S0" peripherals+="DMA_CH0" pins+="14" pins+="15" pins+="22" />
   ```
   - Claims every listed peripheral and pin inside `ResourceGraph` so no `<i2c>`, `<led>`, or `<wifi>` can collide with them.
2. **Expose reserved handles safely:**
   - Emit `pub audio: ReservedAudio` (holding the moved `esp_hal::peripherals::I2S0<'static>`, `DMA_CH0<'static>`, `GPIO14<'static>`, etc.) onto `Context` (or `Devices`), while keeping `PeripheralRegistry` private to `main()`.
   - Users write normal `esp-hal` setup inside `src/app.rs` without `unsafe { Peripherals::steal() }` and without risking double-use of pins.

---

## 5. Non-Goals & Guardrails

- **No control flow in KDL:** Never add `for` loops, arithmetic expressions, or conditionals inside `.kdl` manifests (`research/19-peripheral-ir.md` §4). Complex timing, DMA buffers, and lifetime wrappers stay in Rust crates.
- **Keep `<gpio>` and `<wifi>` hand-written:** `<gpio>` is an unallocated declaration; `<wifi>` is tightly coupled to `esp-radio` + `esp_rtos` startup in `main()`.
- **Do not touch `AGENTS.md`, `version = "0.9.4"`, or `.github/workflows/`.**
- **Prevent diagnostic regressions:** Every migrated built-in peripheral (`i2c`, `spi`, `uart`, `rmt`) must keep its existing `DiagCode` family (`E0504..E0532`, `E0701..E0709`, `E0912..E0913`) and existing human error wording.

---

## 6. Verification Gate Matrix

Every phase must pass all applicable gates before starting the next:

| Gate | Command | What It Proves |
|---|---|---|
| **Fast lint & host suite** | `just check-fast` | `rustfmt` clean + `clippy` on `espf`, `espforge-schema`, `espforge-elements` |
| **Target compilation** | `cargo check -p espforge-runtime --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 -F esp-println/{esp32c3,auto} [-F embassy]` | Runtime aliases & `no_std` target builds pass (blocking + embassy) |
| **Boundary enforcement** | `cargo test -p espforge --test boundaries` | Layer ladder intact; `esp_hal`/`quote!` counts in `espforge-elements/src` drop to `0` |
| **Full workspace suite** | `cargo test --workspace` | All unit, property (`proptest`), manifest, and example check tests pass |
| **Example & schema lint** | `cargo test -p espforge --test examples` and `-p espforge-elements --test manifests` | All 31 embedded examples pass `project::check` & schema invariants hold |
| **Golden & compile gates** | `just check-full` + `cargo test -p espforge --test compile_fail -- --ignored` + `cargo test -p espforge --test offline_generation` | 58 golden projects unchanged & compile on RISC-V; guard errors stay enforced |
```
