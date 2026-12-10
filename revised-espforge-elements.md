Buffy’s review is very sharp—especially on the **phase ordering** and the **three missing contracts**. Every measurement Buffy cited against the code checks out, and cutting the premature `bus_emit`/`raw_bus` relocation saves a full pass of golden churn.

There is **one important factual correction** to Buffy’s §6 prioritization before you act on it, though.

---

## Assessment of the Review

### What Buffy nailed (adopt all of it)
1. **Cut Phase 1 and fold `G2.4` into the end:** Moving `bus_emit.rs` (445 lines) and `raw_bus.rs` (297 lines) from `espforge-elements` to `espforge-emit` only to delete them two phases later when `i2c`/`rmt`/`spi`/`uart` move to catalog templates is wasted double work and double golden diffs. Migrating peripherals first (each deleting its own `quote!` blocks) and relocating only the *residue* (`devices/pin.rs`, `services/wifi_station.rs`, `services/mod.rs`, `model.rs` pin/service emission, `element.rs` `EmitCx`/`Lowered`) at the end is strictly cleaner.
2. **Move `<reserve>` up to Phase 1:** It is small, delivers immediate value for `I2S` + `DMA` / `ADC` / `TWAI` users, and forces you to settle how `Context` exposes raw peripherals and validates against `hold_runtime_resources` (e.g., refusing `<reserve peripherals+="UART0" />` when `<console type="uart" />` is active).
3. **Use `LEDC` (`research/12-ledc.md`) as the acceptance test instead of an `MCPWM` fixture:** `LEDC` runs on `esp32c3`, exposes real edge cases (`parse_khz` in `peripherals/mod.rs` currently rejects `50Hz`, plus `'static` `LedcTimerStorage` + channel pools), and ships a feature users actually want.
4. **The three missing contracts:**
   - **Generic diagnostic code family** for user-supplied peripherals (with optional per-tag code overrides for bundled peripherals, matching `<led invalid="E0601" />` defaulting to `COMPONENT_INVALID`, so bundled diagnostics keep `E0504`–`E0532`).
   - **Capability-matching failure modes** (`provides "<cap>"` with 0 providers vs. 2+ providers).
   - **`requires_runtime` version check** in locked peripheral packages (`semver::VersionReq` checked at load against `env!("CARGO_PKG_VERSION")`, keeping `espforge-schema` independent of `espforge-emit`).
5. **Phase 2 kill criterion + concrete manifest home:** Pick `espforge-schema` directly as the home for bundled manifests (consistent with `SERVICES_SCHEMA_KDL`), add a kill criterion to the `Resource` IR rewrite, and require typed accessors with `debug_assert!` on `Resource`.

### Where Buffy’s §6 missed what is already landed in `0.9.4`
Buffy’s §6 recommends doing `11-manifest-only-drivers.md` (the 3 codegen gaps) and `10-brittle.md` §1/§4 *before* starting the rework. **Check the tree—those are already implemented and tested in `0.9.4`:**
- `CtorArg::Bus` at an arbitrary position: landed (`espforge-schema/src/lib.rs`, `devices/recipe.rs`, `lower.rs::a_bus_may_sit_after_another_argument`).
- `{address}` inside a wrapped expression + `map "address"`: landed (`driver.rs` `WRAPPED_HOLES`, `lower.rs::a_mapped_address_reaches_the_constructor_as_an_expression`).
- `then { rebind #true / fallible #false }`: landed (`driver.rs` `parse_step`, `model.rs` `step_statements`, `rust.rs::a_rebinding_step_replaces_the_device_local`).
- `ID_DUPLICATE` across sections, `SPI3` support (`chips::spi_instances`), lockfile `record_merged`, and `val_span` for `env:NAME`: all already landed (`element.rs`, `peripherals/spi.rs`, `project.rs`, `espf/src/context.rs`).

So you do **not** have a backlog of `11-manifest-only-drivers` or `10-brittle` work to do first—you can go straight into the revised Phases 0–6 below.

---

## Updated `rework-espforge-elements.md`

```markdown
# Rework Plan: Decoupling `espforge-elements` and Enabling User-Supplied Peripherals

**Baseline:** `espforge` workspace `0.9.4`, branch `dev`  
**Rules (`AGENTS.md`):** never bump the `espforge` version; never change `.github/workflows/`. Every verification gate is a local `cargo` / `just` command.  
**Sources consolidated:** `aggressive-codebase-gardening.md` (G2.4), `research/19-peripheral-ir.md`, `research/17-apply-solidcraft-principles.md`, `research/16-coupling.md`, `research/14-gardening-espforge-elements.txt`, `research/12-ledc.md`, `research/12-rmt.md`, `research/12-pcnt.md`, `research/07-driver-external-limitations.md`.

---

## 1. Problem Statement

`espforge-elements` (~16.5k lines) mixes three responsibilities that violate SolidCraft’s layer ladder:

1. **Pure IR and `esp_hal` code generation are mixed.**
   `espforge-elements/src/element.rs` defines `Lowered::emit(&self, board: &Board, cx: &mut EmitCx)`, and `espforge-emit/src/codegen/rust.rs` only collects those tokens. Because of that:
   - `espforge-elements/Cargo.toml` pulls in `quote`, `proc-macro2`, and the target crate `espforge-drivers`.
   - `espforge-elements/src` holds 207 `quote!` sites across 9 files and 62 `esp_hal` references across 5 files (`bus_emit.rs`, `raw_bus.rs`, `model.rs`, `devices/{pin,rmt}.rs`, `services/wifi_station.rs`, `schema.rs`, `lower.rs`).
   - `devices/recipe.rs::slots()` calls `model::line_from(...)` and stringifies `quote!` tokens into `RustExpr` during lowering.
2. **Closed enums force cross-cutting churn.**
   Every new silicon block requires variants and `match` arms across `model.rs` (`Bus`, `BusTransport`, `Device`, `OwnerKind`), `lower.rs`, `devices/recipe.rs`, `bus_emit.rs`, `raw_bus.rs`, and `espforge-schema/src/driver.rs`. `peripherals/rmt.rs` is 143 lines, yet `rmt` appears 408 times across 13 files.
3. **Asymmetry between built-in and user-supplied building blocks.**
   - `# devices` gives built-in and user-supplied drivers one path (`driver "<tag>"`, `format_version 2`, `parse_driver`, `DriverElement`, `dynamic_attrs::coerce`, `dependency`, `.espforge/drivers.lock`).
   - `# services` resolves dependencies by capability (`provides "network"` on `<wifi_station>`, `to="network"` on clients).
   - `# peripherals` is closed behind `#[distributed_slice(ELEMENTS)]`, `build.rs`-generated `Attrs`, and closed `Bus`/`BusTransport` enums. Users have neither a declarative `peripheral` manifest nor a conflict-checked `<reserve>` escape hatch.

---

## 2. Design Principles: Synergy Without Collapsing Roles

### 2.1 Strict Layer Separation (SolidCraft Ladder)

```text
  L0  espf, espforge-diagnostics, espforge-schema
      └─ Pure syntax, diagnostics, KDL manifest loading, bundled manifest
         assets, syn AST checks. Zero dependency on elements, emit, runtime,
         or drivers.

  L1  espforge-elements (Pure Semantic IR & Resource Arbitration)
      └─ ResourceGraph, PinCaps/ChipDef, Session, ValidatedAttrs,
         Resource / SlotPool / Device / Service IR.
         ZERO `quote!`, ZERO `proc_macro2`, ZERO `esp_hal::*`, ZERO `espforge-drivers`.

  L2  espforge-core
      └─ Source discovery, env: substitution, pipeline orchestration,
         package fetching (`ureq`/`tar`/`flate2`), `.espforge/drivers.lock`.

  L3  espforge-emit (Backend Adapter)
      └─ Owns ALL `quote!`, `TokenStream`, peripheral/device/service emission,
         Cargo/Wokwi/partition generation, and `esp_hal::*` idioms.
         Never depends on `espforge-runtime`.

  L4  espforge (CLI)
      └─ Flags, terminal rendering, exit codes.

  Target Crates (no_std)
      └─ espforge-runtime (HAL wrappers, endpoints, mutexes, deferred slots)
      └─ espforge-drivers (bundled driver glue only; no host manifest table)
```

### 2.2 Where Drivers and Peripherals Share Synergy

1. **Same-door parity for built-in and user-supplied:**
   Built-in peripherals (`i2c`, `spi`, `uart`, `rmt`, `ledc`) and user-supplied peripherals (`peripheral "<tag>"` in `drivers/*.kdl`) run through the **exact same schema parser, resource engine, and template emitter**.
2. **One manifest foundation (`espforge-schema`):**
   Share `format_version`, `attr`, `pin`, `dependency` (with SemVer `requirement.rs` and per-mode features), and `syn`-validated `codegen` (`type`, `constructor`, `endpoint`, `storage`, `runtime "blocking"|"async"`, `map`, `then`, `fallible`).
3. **One attribute coercion path (`dynamic_attrs::coerce`):**
   Retire `build.rs`-generated `Attrs` for migrated peripherals so every manifest-driven peripheral and driver uses `dynamic_attrs::coerce`.
4. **One package, lockfile, and trust pipeline (`espforge-core`):**
   Extend `espforge driver add|list|update|remove|verify` and `.espforge/drivers.lock` to cover packages containing `driver`, `peripheral`, or both.
5. **Capability-based binding (`provides`):**
   A peripheral declares `provides "<interface>"` (e.g. `"i2c"`, `"spi"`, `"pwm"`, `"can"`), and a driver’s `bus "<interface>"` binds to that capability rather than a hardcoded Rust enum variant.

### 2.3 Where Peripherals and Drivers Must Stay Distinct

Sharing the engine **must not** collapse `# peripherals` and `# devices` in `.espf` (which would recreate the retired `# components` layer):

- **What they arbitrate:** Peripherals claim **on-chip silicon** (`I2C0`, `SPI2`, `RMT`, `LEDC`, `DMA_CH0`), check **chip instance limits** (`chips.rs` / `esp-metadata-generated`), and obey **runtime-held reservations** (`UART0`, `TIMG0.timer0`, `FROM_CPU_INTR0`, `FLASH`, `USB_DEVICE`). Devices claim **bus addresses, chip selects, or pool slots** on a peripheral and drive **bus mode** (`check_bus_modes`).
- **Dual emission lifecycle of peripherals:** An unbound peripheral (`i2c_scanner`, `uart_example`) emits as a public field on `Devices` (`raw_bus` mode); a bound peripheral (`ssd1306` on `$i2c0`) emits as a local / `static` storage cell (`__I2C0_STORAGE`) inside `Devices::new` and hands device endpoints to each bound driver.
- **No control flow in KDL:** KDL must never grow loops, conditionals, or arithmetic. Complex hardware mechanics (`LEDC` `'static` timers, `PCNT` const-generic `Unit<N>` erasure, `I2S` DMA ring buffers, `1-Wire` bit-banging) live in Rust crates (`espforge-runtime` or a user’s `dependency` crate); KDL only declares claims, finite slots, attributes, and `syn`-checked constructors.

---

## 3. Target Architecture & Required Contracts

### 3.1 Pure IR with Typed Accessors (`espforge-elements`)

Replace `Bus` and `BusTransport` enums in `espforge-elements/src/model.rs` with `Resource` and `ResourceBinding`:

```rust
pub struct Resource {
    pub id: Ident,
    pub class: String,
    pub provides: String,
    pub peripheral: Option<String>,
    pub pins: BTreeMap<String, ClaimedPin>,
    pub params: BTreeMap<String, ResourceParam>,
    pub slots: Vec<SlotSpec>,
    pub codegen: ResourceCodegen,
}
```

**Loss-of-exhaustiveness mitigation:**
- Keep `ClaimedPin` private-constructor typed.
- Expose typed accessors on `Resource` (`resource.khz("frequency")`, `resource.pin("sda")`, `resource.flag(...)`) whose missing-key branch fires a `debug_assert!` and returns a generic internal/validation error rather than `.unwrap()`.
- Put the **one** exhaustive validation at the catalog load boundary (`espforge-schema`), refusing any peripheral manifest whose `codegen` placeholders reference undeclared pins or parameters.

For deferred pin construction in `FactoryArg`, replace stringified `line_from` tokens with pure `PinSpec` IR (`name`, `pin`, `optional`, `direction`, `level`, `pull`, `open_drain`), expanded inside `espforge-emit`.

### 3.2 Three Peripheral Engine Shapes

| Shape | Meaning | Today | Future |
|---|---|---|---|
| `singleton` | One silicon instance, fixed/optional pins, params, optional `static` storage, raw-vs-bound endpoint duality | `i2c`, `spi`, `uart` | `twai`, `tsens`, `wdt` |
| `pool` | One silicon block owning $N$ finite slots with capability sets; each bound device allocates one slot + pin | `rmt` | `ledc`, `pcnt`, `adc`, `dma` |
| `hand_written` | Complex lifecycle or zero-handle metadata | `gpio`, `wifi`, `reserve` | (kept explicit) |

### 3.3 Diagnostic Code Contract for Generic & User Peripherals

To avoid adding per-class `DiagCode` constants for every new peripheral while preserving byte-identical diagnostics for migrated built-ins:
1. Allocate **one generic peripheral diagnostic family** in `espforge-diagnostics/src/codes.rs`, registered in `ALL`, using free numbers in the `501..=532` band so `the_slice_only_defines_the_codes_it_can_reach` needs no new range:
   - `PERIPHERAL_NOT_SUPPORTED = "E0522"`
   - `PERIPHERAL_INVALID_ID = "E0523"`
   - `PERIPHERAL_INVALID_FREQUENCY = "E0524"`
   - `PERIPHERAL_INVALID_PARAM = "E0525"`
   - `PERIPHERAL_UNKNOWN_CAPABILITY = "E0526"`
   - `PERIPHERAL_SLOT_UNAVAILABLE = "E0527"`
   - `PERIPHERAL_SLOT_CONFLICT = "E0528"`

   That is 522–528; 529 stays free. `E0520` is **not** usable: `GPIO_STRAPPING` already owns the number as `W0520`, and one number per message is the crate's rule. `E0521` is `UART_INVALID_BAUD`. Do not allocate outside the declared bands: the range test is a hardcoded allowlist, so a new band is a test edit rather than a code edit, and the band is large enough as it stands.
2. Allow bundled `peripheral` declarations to attach optional legacy code overrides (matching `<led invalid="E0601" />` / `<button invalid="E0602" />` defaulting to `COMPONENT_INVALID = "E0615"`), so `<i2c>`, `<spi>`, `<uart>`, and `<rmt>` preserve `E0504`–`E0532` and `E0912`–`E0913` verbatim while every new or user-supplied peripheral uses the generic family with `{class}` / `{id}` interpolation.

### 3.4 Capability Matching (`provides`) Rules & Failure Modes

When a driver declares `bus "<cap>"` (or a multi-transport driver lists `"<cap>"`) and binds via `bus="$<id>"`:
- **Zero providers in the composed `Session`:** If no loaded peripheral declares `provides "<cap>"` (and `<cap>` is not `"none"`), refuse at `Session::compose` / manifest validation time (`SchemaError`) naming the missing capability rather than waiting for `rustc`.
- **Two or more peripheral definitions providing `"<cap>"`:** Legal (e.g., built-in `<i2c>` and a user `<soft_i2c>` both declare `provides "i2c"`). In `.espf`, `bus="$<id>"` always selects one peripheral instance by `id`; `DriverElement` verifies that the referenced instance’s `provides` matches `"<cap>"` (instead of checking `element.tag == recipe.bus`) and formats diagnostics using the instance’s capability/class.
- **Scope of the zero-provider rule:** it applies to the four bus capabilities (`i2c`, `spi`, `uart`, `rmt`) plus any capability a driver manifest names, and it is checked against the *element* set of the composed `Session`, not only catalog-driven entries. Every `# peripherals` tag that a driver can bind to therefore declares `provides` in `espf.schema.kdl`; hand-written `<gpio>`/`<wifi>` declare none, because no driver binds to them (`bus "none"` is the only spelling a pin device uses).
- **Ambiguous busless omitted `bus=`:** Still only valid when one transport is `"none"`.

### 3.5 Runtime-Version Contract for Locked Peripheral Packages

A user-supplied `peripheral` manifest’s `codegen` block names `espforge_runtime::*` constructors and types, which `syn` cannot check for existence against `espforge-runtime`.
- Add an optional `requires_runtime "<semver_req>"` field on `driver` / `peripheral` manifests (e.g. `requires_runtime "^0.9.4"`).
- Validate it in `espforge-schema` (using `semver::VersionReq`, already a dependency) against the runtime version passed in by `espforge-core` / `espforge-elements` (`env!("CARGO_PKG_VERSION")`, matching `espforge-emit::runtime_source::RUNTIME_VERSION` without inverting the L0 $\to$ L3 dependency ladder).
- Fail at `espforge driver add` / `espforge check` with a clear version-mismatch diagnostic instead of an opaque `rustc` error in `build/src/generated.rs`.

---

## 4. Phased Implementation Plan (Each Phase Ends Green)

### Phase 0 — Endpoint Aliases & Move Bundled Manifests to `espforge-schema`
**Goal:** Remove `esp_hal::*` from bundled `.kdl` manifests and decouple `espforge-elements` from `espforge-drivers`.

1. **Add missing endpoint aliases in `espforge-runtime/src/lib.rs`:**
   Export `BlockingI2cEndpoint`, `BlockingSpiEndpoint`, `BlockingUartEndpoint`, and (`#[cfg(feature = "embassy")]`) `AsyncUartEndpoint` alongside `AsyncI2cBus`, `ConfiguredAsyncSpiDevice`, and `BlockingRmt{Tx,Rx}Endpoint`.
2. **Update every manifest that spells `esp_hal`** (`ads111x`, `bme680`, `mhz19b`, `sht31`, `sht4x`, `bh1750`, `ds3231`, `sgp30`) to use `espforge_runtime::*Endpoint` aliases instead of `esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>` and `esp_hal::{Blocking, Async}`.

   Five of those eight are in `DRIVER_MANIFESTS` (`sht31`, `sht4x`, `ads111x`, `bme680`, `mhz19b`). `bh1750`, `ds3231` and `sgp30` are unregistered files in the same directory, as is `nxp74hc595`: nothing in the workspace names them. Updating them is hygiene so the directory has one spelling; they are not bundled drivers and the move carries them unchanged.
3. **Move bundled `.kdl` manifests to `espforge-schema`:**
   - Move `espforge-drivers/manifests/*.kdl` to `espforge-schema/manifests/` and export `DRIVER_MANIFESTS` from `espforge-schema` (matching `SCHEMA_KDL` and `SERVICES_SCHEMA_KDL`).
   - Drop `DRIVERS_SCHEMA_KDL` / `MANIFESTS` from `espforge-drivers/src/lib.rs`, remove `espforge-drivers` from `espforge-elements/Cargo.toml` (`[dependencies]` and `[build-dependencies]`), remove `rerun-if-changed=../espforge-drivers/src/lib.rs` from `espforge-elements/build.rs`, and update `espforge/tests/boundaries.rs`.
4. **Gate:** `just check-full`, `just check-target`, and `cargo test -p espforge --test boundaries`.

---

### Phase 1 — `<reserve>` Raw-Silicon Escape Hatch
**Goal:** Give users an immediate, conflict-checked path for missing peripherals (`I2S + DMA`, `ADC`, `TWAI`, `USB-OTG`, `LP Core`) before starting the IR refactor.

1. **Add `<reserve>` to `# peripherals` (`espf.schema.kdl` + `espforge-elements/src/peripherals/reserve.rs`):**
   ```xml
   # peripherals
     <reserve id="audio" peripherals+="I2S0" peripherals+="DMA_CH0" pins+="14" pins+="15" pins+="22" />
   ```
   - Claims every named peripheral in `ResourceGraph::claim_peripheral` (respecting `hold_runtime_resources` so reserving `UART0` with `console="uart"` or `FLASH` with `<ota />` fails at `check`) and every pin in `ResourceGraph::claim_pin`.
   - **Validate every name before claiming it.** `claim_peripheral` takes any string and refuses only a clash or a runtime-held name, so `peripherals+="I2S1"` on a C3 would pass `check` and die inside `generated.rs`. Lowering resolves each name against the chip's peripheral table (`esp-metadata-generated`, the same source `chips.rs` reads) and reports `PERIPHERAL_NOT_SUPPORTED` with the element's span when it is unknown or absent on this chip. `pins+=` goes through the existing pin-capability check, so `GPIO99` is already a located error.
2. **Define the generated `Reserved` type and its owner (decided, not optional):**
   - `Context` owns the handles, one field per `<reserve>`: `pub audio: ReservedAudio`. `main()` builds the `Reserved*` value by moving each handle out of `registry.peripherals` **after** `Devices::new` has finished borrowing the registry and before the embassy scheduler takes `TIMG0`, so `app.rs` reaches `ctx.audio.i2s0` with no `steal()`.
   - `pub struct ReservedAudio { pub i2s0: esp_hal::peripherals::I2S0<'static>, pub dma_ch0: esp_hal::peripherals::DMA_CH0<'static>, pub gpio14: esp_hal::peripherals::GPIO14<'static>, ... }` in `generated.rs`.
   - Ownership shape: an owned field on Blocking and inside the project's `AsyncMutex` on Embassy, matching how every other context handle is handed out; embassy apps reach the handles with `ctx.audio.lock().await`. An unused field is not an error: the struct is `pub` inside a generated `pub` context, so `dead_code` does not fire, and reserving silicon an app does not use yet is the point of the escape hatch.
   - A held **part** holds the block: the embassy scheduler's `TIMG0.timer0` hold refuses `<reserve peripherals+="TIMG0" />` through a prefix rule, because moving the block would take the scheduler's timer with it.
   - Document clearly that `src/app.rs` *may* name `esp_hal` types on reserved handles (unlike `.kdl` manifests), and add a compile test exercising `<reserve>` with `Cargo.extra.toml` + `app.rs`.
3. **Gate:** `just check-full` + new lowering conflict tests (reserved pin clash, reserved `UART0` clash, unknown peripheral name) + RISC-V compile test.

---

### Phase 2 — `Resource` IR & Generic `SlotPool` (No Behavioural Change)
**Goal:** Replace `Bus` and `BusTransport` enums with generic `Resource`, `SlotPool`, and `ResourceBinding` while retaining the existing hand-written peripheral lowering/emission paths on top of them.

1. **Introduce `Resource`, `ResourceParam`, `SlotSpec`, and `ResourceBinding` in `espforge-elements/src/model.rs`:**
   - Add typed accessors on `Resource` with `debug_assert!` on missing invariants.
   - Replace `Bus` and `BusTransport` match sites in `lower.rs`, `bus_emit.rs`, `raw_bus.rs`, and `devices/recipe.rs`.
2. **Generalize `espforge-elements/src/rmt.rs` into `espforge-elements/src/pool.rs`:**
   - Implement `allocate_slot` over chip capability tables (`SlotTable` in `chips.rs`), preserving `RmtCaps` data and `E0912`/`E0913` diagnostics verbatim.
3. **Kill Criterion:**
   If re-expressing `check_i2c_addresses`, `check_bus_modes`, or `raw_bus` over `Resource` cannot be done cleanly with 2–3 declarative flags (`unique_attr`, `whole_block_mode`, `raw_emit`) without creating a `params["…"].unwrap()` maze, **stop and keep those three hooks class-parameterized** rather than forcing pseudo-genericity.
4. **Gate:** All 58 golden projects byte-identical (`equiv.rs`); `cargo test --workspace` green.

---

### Phase 3 — Peripheral Catalog (`peripherals.kdl`) & Engine
**Goal:** Migrate `i2c`, `rmt`, `spi`, and `uart` into `espforge-schema/src/peripherals.kdl` + one `PeripheralElement` engine, deleting each class’s `quote!` block from `espforge-elements` as it migrates.

1. **Extend `espforge-schema` with `parse_peripheral`:**
   - Parse `peripheral "<tag>"` blocks (`format_version 2`, `provides`, `kind "singleton" | "pool"`, `chip_instances`, `id_pattern`, `peripheral`, `pin`, `attr`, `slots`, `device_attrs`, `codegen`, `dependency`, `requires_runtime`).
   - Support `Hz`-level frequency parsing (`parse_hz` in addition to `parse_khz`, fixing `"50Hz"` for PWM/servos).
   - Enforce contract checks at schema load: every `peripheral` in `peripherals.kdl` matches its `espf.schema.kdl` entry and every `codegen` hole matches a declared pin/attr.
2. **Implement `PeripheralElement` (`espforge-elements/src/peripherals/recipe.rs`) and template emission in `espforge-emit`:**
   Migrate one class at a time, asserting **byte-identical goldens and identical diagnostic wording** after each step:
   1. **`i2c`** — proves `singleton`, `static` `I2cBusStorage`, raw-vs-bound endpoint, `unique_per_bus "address"`, and deletes `peripherals/i2c.rs` + I2C `quote!` in `bus_emit.rs`/`raw_bus.rs`.
   2. **`rmt`** — proves `pool`, capability-matched slots (`tx`/`rx`, shared pool on `esp32`/`esp32s2`), whole-block `BusMode`, `<rmt_tx>`/`<rmt_rx>`, and deletes `peripherals/rmt.rs` + RMT `quote!`.
   3. **`spi`** — proves optional pins (`miso`, `cs`), `build_write_only_in`, per-device `SpiConfig` + `CsPolarity`, and deletes `peripherals/spi.rs` + SPI `quote!`.
   4. **`uart`** — proves explicit `uart="UART1"` vs `id`-derived peripheral, `single_peer` refusal, runtime-held `UART0` check, and deletes `peripherals/uart.rs` + UART `quote!`.
3. **Retire peripheral codegen from `espforge-elements/build.rs`:**
   Remove `i2c`, `spi`, `uart`, `rmt`, `rmt_tx`, `rmt_rx` from `HAND_WRITTEN`, routing them through `dynamic_attrs::coerce`. (`led` is also listed there today, but it is a *device* `recipe` in `espf.schema.kdl:244`, not a peripheral; dropping its stale entry is a separate one-line cleanup and not part of this phase.)

   Each migrated class must leave exactly one implementation behind: `registry.rs::every_schema_element_has_exactly_one_implementation` fails when a tag has both a catalog entry and its `Element` impl, which makes it the per-class checkpoint for this phase.
4. **Kill Criterion:**
   If migrating `spi` or `uart` forces peripheral-specific Rust branches or control flow into `peripherals.kdl`, stop the catalog migration for that class and keep it as a thin hand-written element over `Resource`.

**Phase 3 status (as executed).** `i2c` and `spi` live in the catalogue; `uart` and `rmt` stay hand-written. All 58 goldens stayed byte-identical and the existing `DiagCode`s and messages were preserved throughout.

- **`i2c`** — migrated with no new vocabulary: `singleton`, `peripheral from="id"`, two bidirectional pins, a required `khz` frequency.
- **`spi`** — migrated with three additions, each deliberately general because the next class needs it too, not because SPI is special: `limit="offered"` (report the ids the chip offers, so `<spi>` keeps its old "the id must be spi2" wording instead of taking i2c's "esp32c3 has 1 I2C controller, so use i2c0" sentence), a per-param diagnostic `code` (so `mode="4"` keeps `E0509`, "invalid spi mode", and a label listing `0, 1, 2 or 3`), and a param `default` (an omitted `frequency` falls back to the runtime's 1MHz instead of being required).
- **`uart`** — not migrated. It would need, all for one class: a second naming route (`uart="UART1"` alongside the id, with `E0511`/`E0512` and two different message shapes, one of them naming the accepted spelling), the chip sentence "`UART2` does not exist on esp32c3: it has UART0..UART1" (a per-chip range listing, not the catalogue's noun+count sentence), the `baud_rate=0` refusal, and typed `Framing` (parity and stop bits carried as a struct param). Encoding those would put single-class vocabulary into a pseudo-generic catalogue, which is precisely what the kill criterion forbids. Revisit only if a second class needs the same "peripheral named by an attribute" validation, a non-zero numeric check, or struct-valued params.
- **`rmt`** — not migrated. It needs a chip gate with two different "why" texts under one code (`E0530`: "`<chip>` has no RMT peripheral" vs "espforge has no verified RMT channel table for `<chip>` yet"), a default frequency derived from chip caps (`base_mhz * 1000`), a `SlotSpec::rmt_channels` pool, whole-block mode, and the `<rmt_tx>`/`<rmt_rx>` sub-elements that consume it. Pool and capability vocabulary is Phase 4's subject — `LEDC` needs the same channel-slot pool — so it should be designed once against two real classes rather than forced now against `rmt` alone.

Neither class was left out of the Phase 2 IR: both lower onto `Resource`/`ResourceBinding` like the migrated ones.

**Emission moved with them (step 3).** `i2c` and `spi` now carry `codegen` blocks in `peripherals.kdl`; `espforge-elements/src/templates.rs` fills their `{handle}`/`{pin:..}`/`{param:..}`/`{bind:..}` holes, and `bus_emit.rs`/`raw_bus.rs` contain no I2C- or SPI-specific arm or type helper. Three rules make the templates as small as they are:

- **Constructors are an ordered list.** A template whose holes cannot all be resolved is skipped, so the full-duplex `build_in` spelling is tried first (it names `{pin:miso}`) and the write-only `build_write_only_in` spelling only wins when MISO is absent. There is no branch in KDL.
- **`device` declares what `{bind:..}` may name.** A binding value that a recipe may omit (`spi_khz`, `spi_mode`) names `from="frequency"`/`from="mode"` and falls back to the bus's boot values; `ResourceBinding::spi` therefore always records clock, mode, CS idle level and polarity. Holes are validated at schema load, so a template can only name a declared pin, param or binding value.
- **A raw handle is a template too.** `<spi>` with no `cs` resolves no `{pin:cs}`, so the raw template is skipped and no unused bus is built.

All 58 golden cells stayed byte-identical, so the templates spell exactly the paths the hand-written emitter did, including `esp_hal::..`. That is the one place this phase leaves HAL paths in a `.kdl` file: switching them to runtime aliases is a visible change to every golden, and belongs with Phase 5's `0 / 0` boundary ratchet, not here. The renderer itself lives in `espforge-elements` beside `EmitCx` for the same reason: Phase 5 relocates it with the rest of the emission code, and a compile cycle cannot depend on `espforge-emit` from here. `uart` and `rmt` emission remains hand-written with their lowering.

---

### Phase 4 — Acceptance Test: `LEDC` Through the Generic Engine
**Goal:** Prove the `pool` + catalog abstraction by shipping a real, high-value peripheral (`esp_hal::ledc` from `research/12-ledc.md`), not a throwaway fixture.

1. **Runtime wrapper (`espforge-runtime/src/hw/ledc.rs`):**
   - `LedcTimerStorage` (`static` cell declared in `generated.rs`, respecting `no_static_storage_in_runtime`), `LedcTimer`, and `PwmChannel` implementing `embedded_hal::pwm::SetDutyCycle`.
2. **Chip table (`espforge-elements/src/chips.rs`):**
   - Add `LedcCaps` (4 timers, 6 channels on C2/C3/C5/C6/C61/H2, 8 channels on ESP32/S2/S3/P4, `max_duty_bits`).
3. **Declare `ledc` + `pwm_led` strictly in `.kdl`:**
   - Configure `ledc` in `peripherals.kdl` (4 timers, `50Hz`–`40MHz`, `5bit`–`14bit` resolution, channel slot pool `0..caps.channels`) and `pwm_led.kdl` in `espforge-schema/manifests/` (`bus "ledc"`).
   - Verify **zero** `LEDC`-specific `match` arms are needed in `espforge-elements/src/lower.rs` or `devices/recipe.rs`.
4. **Gate:** `just check-full`, plus a compiled `esp32c3` example driving both a `50Hz` timer and a `24kHz` LED channel on one `LEDC` block.

---

**Phase 4 status (as executed).** `ledc` is a catalogue class, not a Rust element, and `pwm_led` is a bundled manifest. The vocabulary this needed is deliberately generic:

- **`slot` publishes a chip table.** A `pool` block names each finite pool (`slot \"timer\" capability=\"ledc\" table=\"ledc_timers\" unit=#true`, `slot \"channel\" capability=\"pwm\" table=\"ledc_channels\"`); the engine turns the table into a `SlotSpec` and claims the `unit` slot for the element itself (`<ledc>` owns one timer). Diagnostics reuse the generic `E0522`–`E0528` family, so no LEDC-specific code was added.
- **`ids ... any=#true`.** An `<ledc id=\"pwm_leds\">` label is not a hardware instance: the timer comes from the slot pool, so the id rule accepts any label while the chip table still gates the class.
- **`hz` and `bits` parameter kinds.** PWM needs `50Hz` (not a whole kHz) and `8bit`; `kind=\"hz\"` keeps hertz and `kind=\"bits\"` records the bit count.
- **`bus \"ledc\"` is a pooled recipe, not a new match arm.** `PoolBus` names the slot, the pin and the values a device records (`channel`, `pin`, `duty`). `devices/recipe.rs` branches on `recipe.pool` — a data field, never on the word `ledc` — and `transport_attrs` reads the same field. Neither `lower.rs` nor `devices/recipe.rs` contains an LEDC `match` arm; the only occurrences are doc comments and the pinned \"known elements\" test strings.
- **The generated template spells the timer and channel variants.** `esp-hal` gates `Channel6`/`Channel7` per chip, so a runtime that mapped `u8` onto a variant could not compile on `esp32c3`. The template names `timer::Number::Timer{param:timer}` and `channel::Number::Channel{bind:channel}`, both already bounded by the chip's tables; `esp_hal::..` is spelled exactly as in Phase 3 for the same golden-pinning reason.
- **Chip table.** `LedcCaps` is 4 timers everywhere, 6 channels on C2/C3/C6/H2/P4-era parts and 8 on ESP32/S2/S3, with `max_duty_bits` 20 on ESP32 and 14 elsewhere. `esp-metadata` reports no `soc_has_ledc` for `esp32c5`/`esp32c61`, so those are refused like a chip without the block, and `esp32s31` has no verified channel table yet.

`espforge-runtime/src/hw/ledc.rs` owns `LedcTimerStorage`/`LedcTimer`/`PwmChannel`; `PwmChannel` implements `embedded_hal::pwm::SetDutyCycle`. PWM is blocking-only in this phase (an embassy project stores the channel plainly, not in an `AsyncMutex`). The gate is a new `03.Analog/pwm_fade` example: one `esp32c3` project with a `24kHz`/`8bit` LED timer and a `50Hz`/`14bit` servo timer, both on one `LEDC` block; its generated project compiles for `riscv32imc-unknown-none-elf`. All existing goldens stayed byte-identical, and `cargo test --workspace`, the boundary test, the `esp32c3` runtime target check (blocking and embassy), and `just check-fast` pass.

---

### Phase 5 — Relocate Residual Emission to `espforge-emit` (`G2.4` Complete)
**Goal:** Drive `esp_hal` and `quote!` occurrences in `espforge-elements/src` to `0 / 0` in one pass.

1. **Move remaining emission code out of `espforge-elements`:**
   - Replace `line_from` stringification in `devices/recipe.rs::slots()` with pure `PinSpec` IR.
   - Move `Lowered` / `EmitCx` / `EmitParts` / `MainCtx` (`element.rs`), `devices/pin.rs` (`PinDevice` emit), `devices/rmt.rs` (`RmtChannelDevice` emit), `services/wifi_station.rs` (`WifiStationService` emit), and `model.rs` (`BusDevice`/`PinsDevice`/`ProtocolService` emit) into `espforge-emit/src/codegen/`.
   - Clear the two files this list used to miss: `esp_hal` occurs in `lower.rs` (10, all in `#[cfg(test)]` fixtures at `:2697`, `:2699`, `:2901`, `:3409`, `:3489`, plus the name of the test at `:870`) and in `schema.rs` (5, the `sht31`/`mhz19b` manifest assertions at `:361` and `:419`–`:428`). Rewrite those fixtures to the Phase-0 runtime aliases: they assert on spellings this plan deletes, so they move with the migration rather than after it, and Phase 0 is what makes the rewrite possible.
   - Remove `quote` and `proc-macro2` from `espforge-elements/Cargo.toml`.
2. **Tighten `espforge/tests/boundaries.rs` to `0` `esp_hal` and `0` `quote!` in `espforge-elements/src`.**
   - The ratchet is exact, not a ceiling: a stale entry fails as loudly as a grown one, so lower `HAL_PATHS`/`QUOTE_MACROS` as each file shrinks. Only per-file counts make the final `0 / 0` (both lists empty) reachable.
3. **Gate:** `just check-full` + `cargo test -p espforge --test boundaries`, with byte-identical goldens.

**Phase 5 status (as executed).** `espforge-elements/src` now holds no `quote!` and no `esp_hal`, and the crate no longer depends on `quote` or `proc-macro2`. Emission lives in `espforge-emit/src/codegen/emit/` (1,954 lines): `mod.rs` (`EmitCx`, `EmitParts`, `MainCtx`, `collect`), `bus.rs`, `raw.rs`, `templates.rs`, `pin.rs`, `rmt.rs`, `device.rs`, `service.rs` and `logger.rs`.

- **The trait shrank; the walk moved.** `Lowered` keeps `id` and `overlay_attr` only. `espforge-emit`'s `collect` walks `Board` and dispatches to one renderer per device family, so the ordering (station, pin devices, raw buses, raw RMT channels, bus devices, busless devices, protocol services) is emission's business, not the IR's.
- **`line_from` left lowering entirely.** Lowering no longer stringifies a deferred factory's control line: `Step::factory` keeps its pin holes as sentinels, and `device.rs::rebuilt_pins` fills them with the expression the factory builds from the peripheral it stored. A pin that was not claimed is still `None`, resolved during lowering because that is the only place that knows it is absent.
- **The log target tables moved with the emitter.** `LoggerConfig` records levels; which crate prefixes `drivers`/`network`/`hal` own is emission data, so `DRIVER_TARGETS`/`NETWORK_TARGETS`/`HAL_TARGETS`, `filters()` and the `ESP_LOG` spelling now live in `emit/logger.rs`. That is what makes the ratchet's `esp_hal` count reachable at all: the one remaining legitimate spelling of the crate is a log target name.
- **The ratchet is exact at zero.** `HAL_PATHS` and `QUOTE_MACROS` in `espforge/tests/boundaries.rs` are both empty, so any new occurrence fails immediately. The fixtures that used to name `esp_hal` were rewritten to what they actually assert: a GPIO number and level, a `Pull::Up`, and the runtime's own `BlockingI2cEndpoint` alias.
- **One test moved rather than disappeared.** The "two RMT channels build one block before any channel move" test now lives in `espforge-emit`, where the tokens are produced; `espforge-emit` gained `espf` as a dev-dependency to lower the fixture source.

All 59 golden cells stayed byte-identical. `cargo test --workspace`, the boundary test (7/7), `cargo fmt --check` and `just check-fast` pass. `just check-full` still stops at its pre-existing `check-target` failure (the recipe builds `espforge-runtime` for `riscv32imc` with no chip feature, so `static_cell` has no atomic CAS); that step is unchanged by this phase and is not a regression.

---

### Phase 6 — Open `peripheral "<tag>"` to User Packages
**Goal:** Allow users to supply missing peripheral building blocks (`twai`, `pcnt`, `adc`, `soft_i2c`) via `drivers/*.kdl`, `--driver-dir`, or fetched packages.

1. **Compose user-supplied `peripheral` manifests:**
   - Allow `peripheral "<tag>"` inside project `.kdl` manifests loaded by `espforge-core/src/drivers.rs` and `Session::compose` (refusing duplicate tags across bundled + project sources).
   - Enforce `requires_runtime` SemVer compatibility against `RUNTIME_VERSION`.
   - Enforce capability checks (§3.4) and route errors through the generic diagnostic code family (§3.3).
2. **Emit peripheral crate dependencies & lockfile entries:**
   - Collect `Board::peripheral_dependencies()` alongside `Board::driver_dependencies()` in `espforge-emit/src/codegen/cargo.rs` with `DRIVER_DEPENDENCY_CONFLICT` deduplication and `.espforge/drivers.lock` SHA-256 verification.
3. **Acceptance Test:**
   - Add an offline integration fixture under `testing/fixtures/` containing a local `peripheral "fx_can"` manifest + companion Rust crate and a `driver` binding `bus "can"` to it; run `espforge check`, `espforge driver add`, `espforge gen`, and `cargo build` with **zero changes** to `espforge-elements` or `espforge-emit`.

---

## 5. Non-Goals & Guardrails

- **No control flow in KDL:** No `for` loops, arithmetic, or branching expressions inside `.kdl` manifests.
- **Keep `<gpio>` and `<wifi>` hand-written** (`research/19-peripheral-ir.md` §8).
- **Do not modify `AGENTS.md`, `version = "0.9.4"`, or `.github/workflows/`.**
- **Preserve existing diagnostics & goldens:** Bundled peripheral migrations must preserve existing `DiagCode`s and human message wording.

---

## 6. Verification Gate Matrix

| Gate | Command | What It Proves |
|---|---|---|
| **Fast lint & host suite** | `just check-fast` | `rustfmt` clean + `clippy` clean on `espf`, `espforge-schema`, `espforge-elements` |
| **Target compilation** | `cargo check -p espforge-runtime --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 -F esp-println/{esp32c3,auto} [-F embassy]` | Runtime aliases, `<reserve>`, and `LEDC` compile for `no_std` (blocking + embassy) |
| **Boundary enforcement** | `cargo test -p espforge --test boundaries` | Layer ladder intact; `esp_hal` and `quote!` counts in `espforge-elements/src` drop to `0 / 0` |
| **Example & schema invariants** | `cargo test -p espforge --test examples` and `cargo test -p espforge-elements --test manifests` | All 31 embedded examples pass `project::check`; every `.kdl` manifest is registered under its bundled label and the schema still loads |
| **Full workspace suite** | `cargo test --workspace` | All unit, `proptest`, manifest, and example `check` tests pass |
| **Golden & compile gates** | `just check-full` + `cargo test -p espforge --test compile_fail -- --ignored` + `cargo test -p espforge --test offline_generation` | All 58 goldens match & compile on RISC-V; offline lockfile and `compile_fail` guards hold |
```
