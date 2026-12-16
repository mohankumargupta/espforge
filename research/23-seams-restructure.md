Here is the updated, aggressive plan, ready to overwrite your current plan at the repository root.

It incorporates the **6-primitive, zero-dependency `espforge-ir` graph** from the last answer, deletes the entire `build.rs` + `attrs.rs` dual attribute pipeline (~980 lines), collapses `Device`/`Service`/`Resource` into one topologically sorted capability graph, isolates `espforge-pkg`, and preserves the two `AGENTS.md` guardrails.
# Implementation Plan: First-Principles Restructure of `espforge`

**Baseline:** workspace `0.9.5` (11 members, 34 examples, 16 registered + 4 unregistered manifests)  
**Guardrails (`AGENTS.md`):**
1. Never bump the `espforge` workspace version (`0.9.5`).
2. Never modify `.github/workflows/` (`ci.yml` and `release.yml` stay byte-identical).

**Core mandate:** Byte-identical static golden files (`espforge/tests/golden/`) are retired as a gate. Load-bearing crates (`espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, `espforge-core`) are restructured from first principles around true domain seams, guarded by live semantic AST/TOML/JSON invariants, RISC-V target compilation, negative `compile_fail` suites, `proptest`, and host Deterministic Simulation Testing (DST).

---

## 0. First-Principles Target Architecture

### Why `0.9.5` needs a structural reset
1. **`espforge-ir` sits at the wrong layer and mixes 5 roles:** `espforge-schema` depends on `espforge-ir` (`catalogue.rs`, `chips.rs`), forcing `esp-metadata-generated` and `espforge-diagnostics` into `espforge-ir`, while `ResourceGraph`/`Undo`/`Conflict` live in `espforge-ir` solely to keep `ClaimedPin` private across `elements -> emit`.
2. **Semantic checking leaks into `espforge-emit`:** `instantiate` still raises `UnfilledHoles` (`ServiceExprTemplate` isn't `syn`-checked at load) and `DRIVER_DEPENDENCY_CONFLICT`, forcing `project::check` to run `generate_from_board` for spec validation.
3. **Hardcoded category tiers prevent composable hardware:** `Board` splits `Resource`, `Device::{Pin, Bus, Pins, Rmt}`, and `Service::{WifiStation, Protocol}`, while `emit::collect` hardcodes their emission order. An I²C expander (`MCP23017`) or mux (`TCA9548A`) cannot act as a provider for other devices.
4. **Dual attribute frameworks for 4 leftover tags:** `espforge-elements/build.rs` (~492 lines) + `attrs.rs` (~490 lines) exist only for `gpio`, `uart`, `wifi`, `wifi_station` (plus legacy `rmt`/`rmt_tx`/`rmt_rx`), duplicating `dynamic_attrs::coerce`.
5. **Orchestration coupled to HTTP/tar fetching:** `espforge-core` drags `ureq`, `flate2`, and `tar` into every `check`/`gen`/`build` caller.

### The 6-Primitive `espforge-ir` Model
`espforge-ir` becomes a **zero-dependency** pure data crate (`std`-only) modeling a **Static Hardware Topology & Capability Graph** (not an SSA/MLIR dialect):

1. **`Meta`, `ReserveDecl`, `ResolvedOptions`** — project envelope (`chip`, `runtime`, `console`, `ota`, `logger`, `<reserve>` raw silicon handles, and read-only `BTreeMap<String, OptValue>`).
2. **`Node` (Unified Hardware/Software Entity)** — every lowered `# peripherals`, `# devices`, and `# services` element is one `Node`:
   * `id: Ident`, `tag: String`, `section: Section`
   * `stage: InitStage` (`Hardware` in `Devices::new` vs `Software` in `Services::new` + post-scheduler startup)
   * `provides: Vec<String>` (`"i2c"`, `"spi"`, `"network"`, future `"gpio"`, `"can"`, etc.)
   * `bindings: Vec<Binding>` (empty for standalone `<led>`/`<hx711>`/`<i2c0>`)
   * `pins: BTreeMap<String, PinLine>` (pins directly owned by this node: `sda`, `scl`, `pin`, `dc`, `reset`, `sck`, `dout`)
   * `params: BTreeMap<String, Value>` (`Int(u64)` for 8/32/64-bit values like 1-Wire ROMs, `Text(String)`, `Bool(bool)`, `Framing(Framing)`)
   * `mode: BusMode` (`Blocking | Async`), `init: Init` (`Boot | Deferred`), `access: Access` (`InternalLocal | DeviceField | ServiceField`)
3. **`Binding` (Consumer $\to$ Provider Edge)** — `provider: NodeId`, `slots: BTreeMap<String, u8>`, `pins: BTreeMap<String, PinLine>`, `params: BTreeMap<String, Value>`.
4. **`Board` (Topologically Sorted Graph)** — `nodes: Vec<Node>` sorted strictly `Provider -> Consumer` inside each `InitStage`.
5. **Lowering Arbitration (Private to `espforge-elements`)** — `ResourceGraph`, `Undo`, `Conflict`, `HeldResource`, `SlotPool`, and unforgeable `ClaimedPin` stay strictly inside `espforge-elements` during lowering and unwrap to plain `ir::Pin(u8)` when sealing `Board`.
6. **Codegen & Silicon Catalog (`espforge-schema`)** — `Codegen`, `BindingContract`, `ChipDef`, `esp-metadata-generated`, `Dependency`, `SemVer`, and `syn` template validation live solely in `espforge-schema`.

### Target Workspace DAG

```text
               espf                  espforge-diagnostics
          (ESPF syntax)               (DiagCode, render)
                ▲                             ▲
                │                             │
                │                      espforge-schema
                │              (KDL, chips.kdl + esp-metadata,
                │               catalogue, Dependency, syn)
                │                             ▲
                │                             │
                │         espforge-ir         │
                │    (ZERO dependencies:      │
                │     Board, Node, Binding,   │
                │     Meta, Pin, Value,       │
                │     OptValue, enums)        │
                │        ▲           ▲        │
                └────────┼───────────┼────────┘
                         │           │
           espforge-elements       espforge-emit
       (ResourceGraph, LowerCx,   (Instantiate + Codegen over
        SlotPool, dynamic_attrs,   Board + Schema: quote!,
        topological sort -> Board) cargo, wokwi, overlays)
                ▲                       ▲
                └───────────┬───────────┘
                            │
                      espforge-core             espforge-pkg
                  (source, env:, lock         (ureq, tar, flate2,
                   verify, pipeline)          driver add/update/cache)
                            ▲                       ▲
                            └───────────┬───────────┘
                                        │
                                    espforge (CLI)

  Target leaves (no_std, never depended on by host crates):
    espforge-runtime · espforge-drivers
```

---

## Phase 0 — Unshackle Verification (Retire Static Goldens, Keep CI Green)

**Goal:** Delete 823 brittle static golden files while preserving `.github/workflows/ci.yml`'s `golden_projects` test target and keeping full RISC-V compile coverage.

### Work items
1. **Retarget `espforge/tests/emit_invariants.rs` to live generation:**
   * Replace `tests/golden/` directory reads in `espforge/tests/support/goldens.rs` with live in-memory generation (`pipeline::validate` + `espforge_emit::generate_from_board`) over all 34 examples in `espforge_examples::list()`.
   * Keep all 15 structural assertions (`syn::parse_file`, `toml_edit`, `serde_json`, zero `unsafe`, zero `clone_unchecked`, unique `__*_STORAGE`, `station` before `client`, deferred factory completeness, `AsyncMutex` wrapping, `partitions.csv` iff `<ota>`, `espforge-runtime` feature parity, `diagram.json` pin consistency).
2. **Repurpose `espforge/tests/golden_projects.rs` (preserving CI compatibility):**
   * `.github/workflows/ci.yml` runs `cargo test -p espforge --test golden_projects -- --ignored` and cannot be edited (`AGENTS.md` #2).
   * Rewrite `golden_projects.rs` so:
     * Default test: generates every `(example, chip, runtime)` cell from `espforge_examples` in memory and validates Rust/TOML/JSON syntax (zero disk golden files).
     * `#[ignore]` test: writes and compiles the generated example projects for RISC-V using `CARGO_TARGET_DIR = target/golden-check`.
3. **Delete static goldens and coverage scaffolding:**
   * Delete `espforge/tests/golden/` (61 directories / 823 files) and `espforge/tests/golden_coverage.rs`.
   * Remove `goldens` (`UPDATE_GOLDENS=1`) from `justfile`.
4. **Exit Gate:**
   * `cargo test --workspace` passes.
   * `cargo test -p espforge --test golden_projects -- --ignored` passes.
   * `git diff --exit-code -- .github/ AGENTS.md` is empty.

---

## Phase 1 — Seal Upstream Validation (`espforge-schema` & `espforge-elements`)

**Goal:** Eliminate spec/manifest/dependency errors from `espforge-emit` so `pipeline::validate` catches 100% of user semantic errors with exact `.espf` spans.

### Work items
1. **Validate `ServiceExprTemplate` and `service_recipe` generics at schema load:**
   * In `espforge-schema/src/lib.rs::parse_service_recipe`, run `ServiceExprTemplate::parse` (`syn`) on every `field.expr` (`as="..."`) and validate `generic(&ty, default_const)` / `generic_path(&new, default_const)` / `literal(default, kind)` during schema load.
2. **Move `DRIVER_DEPENDENCY_CONFLICT` checking into `espforge-elements/src/lower.rs`:**
   * Add `check_driver_dependencies` right beside `check_exclusive_driver_modes`, checking `Dependency::same_source` across all lowered devices (accounting for resolved `BusMode`) and reporting conflicts as a located `Diagnostic` (`codes::DEVICE_DRIVER_DEPENDENCY_CONFLICT`) pointing at the conflicting `.espf` element.
   * Keep `espforge-emit/src/instantiate/dependencies.rs::merge` solely for building the merged `Cargo.toml` dependency table (`absorb`, `use_mode`).
3. **Add `requires_runtime` SemVer validation to manifests:**
   * Support optional `requires_runtime "<semver_req>"` on `driver` and `peripheral` manifests in `espforge-schema`, validated against `env!("CARGO_PKG_VERSION")` at load time.
4. **Remove `UnfilledHoles` as a user error from `espforge-emit`:**
   * Collapse template lookup failures inside `espforge-emit/src/instantiate/mod.rs` to `E1301` internal bug (`EmitCx::bug`), removing `UnfilledHoles` from `espforge-core/src/project.rs::overlay_error`.
5. **Exit Gate:**
   * `cargo test --workspace` and `just check-fast` pass; new lowering test confirms `DRIVER_DEPENDENCY_CONFLICT` produces a located `Diagnostic` from `pipeline::validate`.

---

## Phase 2 — Re-Center `espforge-schema` (All Catalog, Silicon & Template Data)

**Goal:** Make `espforge-schema` self-contained for all catalog definitions, chip tables, and codegen templates, breaking the `espforge-schema -> espforge-ir` inversion for schema/chip types.

### Work items
1. **Move `catalogue.rs` back into `espforge-schema`:**
   * Move `espforge-ir/src/catalogue.rs` (`Codegen`, `CodegenRuntime`, `CodegenMode`, `DeviceValue`, `DeviceValueKind`, `BindingContract`, `BindingStyle`, `UniqueParam`) to `espforge-schema/src/catalogue.rs`.
2. **Consolidate all chip knowledge into `espforge-schema/src/chips.rs`:**
   * Move `espforge-ir/src/chips.rs` (`PinCaps`, `RmtCaps`, `LedcCaps`, `NOT_YET_SUPPORTED`, `has_*`, `*_instances`, `SLOT_TABLES`, `check_chip`) into `espforge-schema/src/chips.rs`.
   * Collapse `ChipMeta` + `ChipDef` + `project()` into a single `ChipDef` parsed from `chips.kdl` (borrowing `&'static` slices or returning `&'static ChipDef`).
   * Delete duplicate `SLOT_TABLES` in `espforge-schema/src/peripheral.rs`; use `crate::chips::SLOT_TABLES`.
   * Move `display_name()` to `espforge/src/commands/doctor.rs`.
   * Point `espforge`, `espforge-core`, `espforge-elements`, and `espforge-emit/src/codegen/{chip,wokwi}.rs` at `espforge_schema::chips`.
3. **Remove schema caching from `espforge-ir` structs:**
   * Strip `codegen`, `binding`, `runtime_feature`, `provides` from `Resource`; strip `endpoint`/`async_endpoint` from `ResourceBinding`; strip `feature`/`deps`/`async_feature`/`external` from `Driver`.
   * Update `espforge-emit` (`instantiate`, `emit/{bus,raw,device}.rs`, `cargo.rs`) to read those directly from `&Schema`.
4. **Exit Gate:**
   * `cargo test --workspace` and `boundaries.rs` pass; `espforge-schema` never imports `Board`, `Resource`, `Device`, or `Service`.

---

## Phase 3 — Bed Down the 6-Primitive `espforge-ir` (Zero-Dependency Leaf)

**Goal:** Replace the legacy `Resource` / `Device` / `Service` split with the 6-primitive topological `Node` + `Binding` IR, move lowering's arbiter back to `espforge-elements`, and strip `espforge-ir` to zero dependencies.

### Work items
1. **Define the unified `Node` / `Binding` / `Value` IR in `espforge-ir`:**
   * Unify shared value enums in `espforge-ir`: `OptValue`, `PinDirection`, `CsPolarity`, `BusMode`, `Runtime`, `Console`, `FlashSize`, `LogLevel`, `Framing`, `Parity`, `StopBits`, `Init`, `Section`, `InitStage` (`Hardware | Software`), `Access` (`InternalLocal | DeviceField | ServiceField`).
   * Delete duplicate enums in `espforge-schema` (`schema::Direction`, `schema::CsPolarity`, `schema::RmtBusDirection`, `schema::RmtBusIdle`) and re-export from `espforge-ir`.
   * Define `Value` (`Int(u64)`, `Text(String)`, `Flag(bool)`, `Framing(Framing)`) — widening integers to `u64` for future 64-bit IDs (1-Wire ROMs).
   * Define `Node`, `Binding`, `PinLine`, `SlotAlloc`, and `Board { meta, options, reserves, nodes }` (replacing `BusDevice`, `PinsDevice`, `PinDevice`, `RmtChannelDevice`, `ProtocolService`, `WifiStationService`, `Resource`, `LoweredBoard`).
2. **Move lowering's machinery back into `espforge-elements`:**
   * Move `ResourceGraph`, `Undo`, `Conflict`, `ConflictKind`, `PeripheralClaim`, `PeripheralClash`, `HeldResource`, `HeldClash`, `PeripheralRefusal`, `Owner`, `OwnerKind`, `PinUse`, and unforgeable `ClaimedPin` into `espforge-elements/src/graph.rs`.
   * When `LowerCx::into_board` seals `Board`, unwrap internal `ClaimedPin`s into `espforge_ir::Pin(u8)`.
   * Move `Answers`, `Answer`, `Origin`, `DerivedInputs`, `Why`, `OptionValueState`, and `Resolved` into `espforge-elements/src/options.rs`; simplify `espforge_ir::ResolvedOptions` to a pure read-only `BTreeMap<String, OptValue>`.
3. **Move formatting & Cargo helpers out of `espforge-ir`:**
   * Move `Meta::crate_name()`, `Ident::rust_name()`, `Ident::type_name()` (unifying with `factory_name()`), `Board::*_features()`, `Board::max_service_heap()`, `Board::driver_deps()`, and `carrier_ticks()` out of `espforge-ir` into `espforge-emit` / `espforge-runtime`.
4. **Strip `espforge-ir/Cargo.toml` to zero `[dependencies]`:**
   * Remove `espforge-diagnostics` and `esp-metadata-generated` from `espforge-ir/Cargo.toml`.
   * Update `espforge/tests/boundaries.rs` to assert `espforge-ir` has zero `[dependencies]`, and `panic_budget.rs` keeps `0`.
5. **Exit Gate:**
   * `cargo test --workspace`, `boundaries`, `panic_budget`, `emit_invariants`, and `golden_projects -- --ignored` all pass.

---

## Phase 4 — Topological Graph Lowering/Emission & `rmt` Migration

**Goal:** Eliminate the last legacy peripheral/device special cases (`rmt`, `rmt_tx`, `rmt_rx`), replace category-based emission loops with a single topological walk over `board.nodes`, and support global cross-peripheral pools (DMA) + device-as-provider nodes.

### Work items
1. **Topologically sort `board.nodes` in `espforge-elements::lower`:**
   * Compute provider-before-consumer order inside `InitStage::Hardware` and `InitStage::Software` (handling cycles cleanly as `Diagnostic`s).
   * Generalize `SlotPool` (`espforge-elements/src/pool.rs`) to support both per-resource pools (`ledc`, `pcnt`, `rmt`) and chip-global pools (preparing for `DMA_CH0..`).
   * Allow `# devices` elements with `provides` to register as providers in `LowerCx`, unblocking future expanders (`MCP23017`, `TCA9548A`).
2. **Migrate `rmt`, `rmt_tx`, `rmt_rx` into KDL:**
   * Move `carrier_ticks` / carrier setup into `espforge-runtime::hw::rmt` (`RmtTxChannel::with_carrier(...)`).
   * Add `peripheral "rmt"` to `espforge-schema/src/peripherals.kdl` (`exclusive #true`, `chip_gate "rmt"`, `runtime_feature "rmt"`, capability-tagged `slot "channel"` for `tx` and `rx`, `default_from="rmt_base_khz"`).
   * Add `espforge-schema/manifests/rmt_tx.kdl` and `rmt_rx.kdl` as bundled `bus "rmt"` manifests.
   * Delete `espforge-elements/src/peripherals/rmt.rs`, `espforge-elements/src/devices/rmt.rs`, and `espforge-emit/src/codegen/emit/rmt.rs` + `emit/bus.rs::rmt_endpoint`.
3. **Unify `espforge-emit::collect` onto `board.nodes`:**
   * Walk `board.nodes` in topological order rather than separate loops for `WifiStation`, `Pin`, `RawBus`, `Rmt`, `Bus`, `Pins`, `Protocol`.
   * Remove `DriverDevice` vs `PinDevice` duplication in `emit` (`espforge_runtime::Led` and `Button` emit through the same node renderer or minimal `Pin` recipe).
4. **Eliminate `large_enum_variant` warnings:**
   * Upgrade `large_enum_variant` in root `Cargo.toml` from `"warn"` to `"deny"`.
5. **Exit Gate:**
   * `cargo clippy --workspace --all-targets` reports 0 `large_enum_variant` issues.
   * `golden_projects -- --ignored` compiles `rmt_tx`, `rmt_tx_async`, `ws2812`, `ws2812_async`, `pcnt_encoder*`, `pwm_fade`, `spi_multi`, `i2c_multi`, and `ota_update`.

---

## Phase 5 — Delete `build.rs` & `attrs.rs` (One Attribute Path + Unified Diagnostics)

**Goal:** Delete ~980 lines of compile-time `Attrs` generation and consolidate 100% of attribute parsing and diagnostic wording onto one path.

### Work items
1. **Migrate the final 4 hand-written elements (`gpio`, `uart`, `wifi`, `wifi_station`) off `generated::Attrs`:**
   * Read `dynamic_attrs::coerce(definition, node)` directly in `peripherals/{gpio,uart,wifi}.rs` and `services/wifi_station.rs` via small typed `TryFrom<&ValidatedAttrs<'_>>` extractors (retaining compile-time enums like `Parity`, `StopBits`, `Auth`).
   * Add schema-contract unit tests in each module (matching `core.rs::the_core_vocabulary_is_the_schema`) so any attribute/choice drift in `espf.schema.kdl` fails `cargo test` immediately.
2. **Delete `espforge-elements/build.rs` and `espforge-elements/src/attrs.rs`:**
   * Move `Span`, `Spanned`, `Ref`, `PinOrRef`, `Issue`, `unknown_attr`, `key_span_of` directly into `dynamic_attrs.rs` (and move the `chips::load` / `load_all` build-time sanity tests into `espforge-schema` unit tests).
   * Remove `espforge-schema` from `espforge-elements`' `[build-dependencies]`.
3. **Unify diagnostic helpers and wording:**
   * Delete redundant per-section `span_of` / `invalid_id` wrappers in `devices/mod.rs` and `services/mod.rs` in favor of `wording.rs` + `espf::diag::attr_val_span`.
   * Consolidate legacy `COMPONENT_*` codes in `espforge-diagnostics/src/codes.rs` cleanly where no longer referenced.
4. **Exit Gate:**
   * `espforge-elements/build.rs` and `attrs.rs` are gone; `cargo test --workspace` and `emit_invariants` pass.

---

## Phase 6 — Harden `espforge-runtime`, Overlays, and Manifest Hygiene

**Goal:** Fix remaining runtime concurrency/TLS/UART defects and remove manifest/overlay asymmetry.

### Work items
1. **Make `Context` genuinely `Sync` (`espforge-runtime`):**
   * Replace `RefCell` in `WifiStation::runner` (`hw/wifi.rs`) and `Clock::anchor` (`clock.rs`) with `critical_section::Mutex<RefCell<...>>`, matching `I2cBus`, `SpiBus`, and `OtaStorage`.
2. **Fix TLS fail-closed posture & async UART timeouts (`espforge-runtime`):**
   * Wire `HttpsClient` / `WssClient` so `insecure` cannot be silently ignored (keep lowering fail-closed `E0808` until certificate verification is wired, and reflect it cleanly in `services/{https,wss}_client.rs`).
   * Add `read_line_timeout(&self, buf: &mut [u8], timeout_ms: u32)` to `UartDevice<Async>` using `embassy_time::with_timeout`.
3. **Generalize `overlay.rs` across all `board.nodes`:**
   * Update `espforge-emit/src/codegen/overlay.rs` so `{{ <id>.<pin_role> }}` resolves any pin on any `Node` (`led.pin`, `hx711.sck`, `ili9341.dc`, `i2c0.sda`, `spi2.mosi`, `uart1.tx`).
4. **Eliminate orphaned manifests in `espforge-schema/manifests/`:**
   * Audit `bh1750.kdl`, `ds3231.kdl`, `nxp74hc595.kdl`, `sgp30.kdl`: either register them in `manifests.rs` with manifest tests and `generated_projects_compile` coverage, or move them to `testing/fixtures/manifests/`.
5. **Clean `espforge-emit` dev-dependencies:**
   * Rewrite `espforge-emit` unit tests that only need IR fixtures to construct `espforge_ir::Board` directly, moving full pipeline tests to `espforge-core` / `espforge/tests/`.
6. **Exit Gate:**
   * `just check-target` (blocking + embassy on `riscv32imc` and `riscv32imac`) and `compile_fail -- --ignored` pass.

---

## Phase 7 — Extract `espforge-pkg` & Open External `peripheral "<tag>"` Packages

**Goal:** Isolate network/archive package management from the build pipeline and allow external packages to supply new peripherals.

### Work items
1. **Extract `espforge-pkg` workspace crate:**
   * Move `espforge-core/src/fetch.rs` and mutating driver lifecycle functions (`add`, `add_spec`, `update`, `remove`, `verify_cache`, `install_cache`) into `espforge-pkg`.
   * Keep offline lockfile verification (`read_lock`, `verify`, `record_merged`, `collect`, `sha256_hex` using only `serde_json` + `sha2`) in `espforge-core/src/drivers.rs`.
   * Remove `ureq`, `flate2`, and `tar` from `espforge-core/Cargo.toml`.
   * Rewire `espforge/src/commands/driver.rs` to call `espforge_pkg`, and register `espforge-pkg` in `boundaries.rs` and `panic_budget.rs` (`0` panics).
2. **Open `peripheral "<tag>"` in external manifests:**
   * Allow `drivers/*.kdl`, `--driver-dir`, and `espforge-pkg` packages to declare `peripheral "<tag>"` (with `summary`, `attr`, `example`, `dependency`, `codegen`, `requires_runtime`), composed in `Session::compose` and tracked in `.espforge/drivers.lock`.
   * Add an offline integration fixture in `testing/fixtures/` (custom peripheral `.kdl` + companion crate + driver binding `bus "<cap>"`) verified by `generated_projects_compile`.
3. **Exit Gate:**
   * `boundaries` proves `check`, `gen`, `build` never depend on `ureq`/`tar`/`flate2`; `offline_generation` and `generated_projects_compile -- --ignored` pass.

---

## Phase 8 — Host DST, Expanded `proptest`, Strict Clippy & Test Harness

**Goal:** Lock down runtime behavior, parser/unpacker invariants, and zero-warning clippy discipline.

### Work items
1. **Deterministic Simulation Testing (DST) for `espforge-runtime` & `espforge-drivers`:**
   * Add `espforge-runtime/tests/dst.rs` testing `HttpClientStorage`, `ws_proto`/`WsClient`, `Clock` (across `2036`/`2038` NTP rollovers), `Deferred`/`AsyncDeferred`, and `FilteredLogger` under deterministic cooperative future polling and fault injection.
   * Add `espforge-drivers/tests/dst.rs` testing `Scd4x`, `Adxl345`, `AsyncAdxl345`, and `Ws2812` over mock `embedded-hal` buses (including SPI `[Configure, AssertCs, Transfer, DeassertCs]` ordering assertions).
2. **Expand `proptest` suites:**
   * `espforge-schema`: arbitrary-input properties for `chips::load`, `parse_peripheral`, and `parse_driver`.
   * `espforge-core` / `espforge-pkg`: arbitrary-input properties for `substitutions::Table::parse` / `resolve` and hostile tar archives in `extract_archive`.
3. **Per-crate `clippy.toml` & zero-warning baseline:**
   * Add `clippy.toml` in `espforge-runtime` and `espforge-drivers` disallowing `std` heap/IO types and panics outside `#[cfg(test)]`.
   * Add `clippy.toml` in host library crates disallowing `print_stdout`, `print_stderr`, `exit`.
   * Burn workspace clippy warnings to `0` and enforce `cargo clippy --workspace --all-targets -- -D warnings` in `just check-fast`.
4. **Fix `testing/` & Wokwi example parity:**
   * Add `diagram.json` (`wokwi-neopixel` on GPIO 8) to `06.Displays/ws2812` and `ws2812_async`.
   * Expand `testing/justfile` and pytest scripts to cover `blink`, `button`, `i2c_example`, `spi_example`, `uart_example`, `local-driver`, and `pcnt_encoder`.
5. **Final Gate (`just gates-slow`):**
   * `cargo fmt --all -- --check`
   * `cargo clippy --workspace --all-targets -- -D warnings`
   * `cargo test --workspace` (unit, `proptest`, `boundaries`, `panic_budget`, `emit_invariants`, `examples`, `json_output`, `json_schema`, `dst`)
   * `cargo test -p espforge --test golden_projects -- --ignored`
   * `cargo test -p espforge --test compile_fail -- --ignored`
   * `cargo test -p espforge --test generated_projects_compile -- --ignored`
   * `git diff --exit-code -- .github/ AGENTS.md` is empty and workspace version remains `0.9.5`.

---

## Execution Order

```text
Phase 0 (Retire Static Goldens, Keep CI Target)
   │
   ▼
Phase 1 (Seal Upstream Checking: Service syn + Dep Conflicts + SemVer)
   │
   ▼
Phase 2 (Re-Center espforge-schema: Move catalogue + chips + Schema Ownership)
   │
   ▼
Phase 3 (Pure Zero-Dep 6-Primitive espforge-ir: Node/Binding DAG, Arbiter -> elements)
   │
   ▼
Phase 4 (Topological Graph Lowering/Emit + Migrate rmt/rmt_tx/rmt_rx)
   │
   ├──► Phase 5 (Delete build.rs + attrs.rs, Unify Wording/Codes)
   │
   ├──► Phase 6 (Runtime Sync/TLS/UART, Overlay Pin Expansion, Manifest Hygiene)
   │
   └──► Phase 7 (Extract espforge-pkg, Open External Peripheral Packages)
           │
           ▼
        Phase 8 (DST, Expanded proptest, Clippy -D warnings, Testing Harness)
```
