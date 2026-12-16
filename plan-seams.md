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

---

# Part II — Review, Diagnosis, and Amendments

Added 2026-12-15. Part I above is `research/23-seams-restructure.md` unchanged.
Where Part II conflicts with Part I, Part II wins. Every conflicting work item is
restated in Section 4 with the corrected instruction. Supporting detail for
Section 2 and Section 3 is also recorded in
`research/23-ir-emission-relation.md`.

## 1. Review of the plan against the workspace

### 1.1 What matches the baseline

These facts from Part I were checked against the repository and are correct:

- Workspace has 11 members; version is `0.9.5`.
- 34 examples in `espforge-examples`.
- 61 golden directories and 823 golden files under `espforge/tests/golden/`.
- `espforge-schema/src/manifests.rs` registers 16 manifests.
- Four manifest files are not registered:
  `bh1750.kdl`, `ds3231.kdl`, `nxp74hc595.kdl`, `sgp30.kdl`.
- `E0808` (`SERVICE_TLS_UNVERIFIED`) exists in
  `espforge-diagnostics/src/codes.rs`.
- `espforge-runtime` and `espforge-drivers` tests compile on the host
  (`cargo test -q -p espforge-runtime -p espforge-drivers --no-run` succeeds).
- The four legacy RMT tags are still hand-written across
  `espforge-elements/src/peripherals/rmt.rs`, `devices/rmt.rs`,
  `espforge-emit/src/codegen/emit/rmt.rs`, and `emit/bus.rs::rmt_endpoint`.
- `RmtCaps` has `tx_channels`, `rx_channels`, and `base_mhz`.
  `SLOT_TABLES` has only `ledc_timers`, `ledc_channels`, `pcnt_units`.
- `default_from` is named in the plan but does not exist in the schema parser or
  attribute resolution yet.

### 1.2 Stale or wrong statements in Part I

1. **`build.rs` + `attrs.rs` size.**
   `espforge-elements/build.rs` is 507 lines and
   `espforge-elements/src/attrs.rs` is 695 lines. The total is **1,202 lines**,
   not "~980" and not "~492 + ~490". Update the Phase 5 goal text.

2. **WS2812 diagrams already exist.**
   Both `espforge-examples/src/examples/06.Displays/ws2812/diagram.json` and
   `ws2812_async/diagram.json` exist. They use `wokwi-led-strip` on GPIO 8.
   Phase 8.4 says "Add `diagram.json` (`wokwi-neopixel` on GPIO 8)". That is
   wrong twice: the file exists, and the part is `wokwi-led-strip`.
   Decide one of:
   - keep `wokwi-led-strip` and only verify the pin-consistency invariant, or
   - replace the part with `wokwi-neopixel` on purpose and check that the
     `emit_invariants` diagram assertion still passes.

3. **`testing/justfile` already has a broken recipe.**
   `testing/justfile` defines `blink_test` with `test_blink.py`. That file does
   not exist; only `testing/test_esphal.py` exists. Phase 8.4 must first fix or
   remove the broken recipe, then add the new pytest scripts. This is more than
   a rename.

4. **Orphan manifests are not necessarily waiting to be registered.**
   The four orphan files are manifest-only entries for external crates.
   Registering them in `manifests.rs` requires manifest tests and
   `generated_projects_compile` coverage, which may need those external crates
   in the offline test environment. Moving them to
   `testing/fixtures/manifests/` is the cheaper option. Part I leaves both
   options open; this file recommends moving them to fixtures (Section 4,
   Phase 6).

5. **Phase 2 goal wording is wrong.**
   "Breaking the `espforge-schema -> espforge-ir` inversion" does not match the
   target DAG. In the target DAG, `espforge-schema` still depends on
   `espforge-ir` for shared primitive types. The thing to break is schema
   dependence on lowering and emission graph types (`Board`, `Node`, `Resource`,
   `Device`, `Service`) and IR ownership of catalog/chip data. Reword the goal in
   Phase 2.

6. **`PinDirection` moves twice in Part I.**
   Phase 2 moves `catalogue.rs` (which currently holds `PinDirection`) from
   `espforge-ir` to `espforge-schema`. Phase 3 then says "unify shared value
   enums in `espforge-ir`" and delete duplicates "re-exporting from
   `espforge-ir`". That moves it back and cannot be done for schema-owned
   types: if `espforge-ir` re-exported `schema::PinDirection`, IR would depend on
   schema, which is a cycle. Section 2 explains why `PinDirection` is not the
   same concept as `ir::Direction` and must stay in schema.

7. **Phase 3 moves helpers to crates that cannot hold them.**
   `Ident::rust_name()` is called by `espforge-elements` for duplicate and
   keyword validation (`element.rs`, `devices/rmt.rs`, `devices/recipe.rs`),
   and `Ident::type_name()` / `rust_name()` are called by `espforge-emit`.
   `carrier_ticks()` is called by `espforge-elements` for validation
   (`devices/rmt.rs`, `devices/recipe.rs`) and by `espforge-emit` (`emit/bus.rs`).
   `Meta::crate_name()` is called by `espforge-core` (`project.rs`) and
   `espforge-emit` (`cargo.rs`, `wokwi.rs`, `pipeline.rs`).
   `espforge-elements` cannot depend on `espforge-emit` or `espforge-runtime`.
   Moving these into emit/runtime creates a missing dependency or a second
   formula. Section 2 and 3 give the correct owners.

8. **Phase 3 deletes `LoweredBoard` and loses `warnings`.**
   `LoweredBoard` is currently in `espforge-ir/src/model.rs` and holds
   `warnings: Vec<Diagnostic>`. `espforge-core/src/pipeline.rs` reads
   `lowered.warnings`. Deleting it without a new result wrapper moves a
   lowering-pass output nowhere. The result type must move to
   `espforge-elements` (Section 3.4).

9. **Phase 4 assumes schema features that do not exist yet.**
   - `default_from` has no parser or resolution path.
   - `SLOT_TABLES` has no RMT tables. RMT needs direction-specific channel tables
     (`tx` and `rx`), and on `esp32`/`esp32s2` the same channel number appears in
     both lists, so the pool must claim channel numbers once, not
     `(number, direction)` pairs.
   - `chip_gate "rmt"` needs the two "why" paths: chip has no RMT silicon, and
     chip has RMT silicon but no verified channel table. Both must be tested.
   Complete these under Phase 4 work item 2 (Section 4).

10. **Device-as-provider has no pin model yet.**
    The plan's `Node.pins` and `Binding.pins` use `PinLine`, but the 6-primitive
    sketch does not define a pin target. A device provider such as `MCP23017`
    exposes pins that are not chip GPIO numbers. `Pin(u8)` cannot represent
    them. Either define `PinLine` to point at a chip pin or a provider node pin
    in Phase 3, or mark the expander binding support as deferred and only
    register the provider. Do not claim expander support before this exists.

11. **Phase 8.3 `clippy.toml` cannot be scoped outside tests.**
    `clippy.toml` configuration and `disallowed_*` lints apply to all code that
    is checked, including test code. To allow panics or print macros only in
    tests, use crate/module attributes such as `#![cfg_attr(test, allow(...))]`
    or per-test-module `#[allow(...)]`. Part I's wording "outside `#[cfg(test)]`"
    is not implementable with `clippy.toml` alone.

12. **Phase 8.3 cost is larger than described.**
    Current baseline: `cargo clippy -q --workspace --all-targets` reports
    65 warnings, including 9 `large_enum_variant`. There are also about 15
    production `expect` / `panic!` sites in `espforge-runtime` and
    `espforge-drivers`. Phase 4 handles only `large_enum_variant`. Phase 8 must
    budget for the remaining warnings and panic sites. Do not silently weaken
    the panic budget assertion; either remove the panics or list explicit,
    reviewed exceptions.

13. **Phase 2 strips `provides` from `Resource`, but the sealed graph needs it.**
    It is correct to strip the schema cache from the old `Resource` type.
    The sealed `Node.provides` (from the 6-primitive model) is a resolved fact
    computed by lowering from the schema. Keep `provides` on `Node`; emit uses
    it for topological order and matching. The catalog declaration stays in the
    schema.

### 1.3 Checks performed and limits

Performed during the review:

- `cargo clippy -q --workspace --all-targets`: 65 warnings, including 9
  `large_enum_variant`.
- `cargo test -q -p espforge-runtime -p espforge-drivers --no-run`: succeeded.
- `just check-fast`: passed with exit code 0 (with clippy warnings).
- `git status --short`: clean before this review.

Not performed:

- Full workspace test run.
- RISC-V target compile gates (`just check-target`).
- `cargo test -p espforge --test golden_projects -- --ignored`.
- `compile_fail -- --ignored` and `generated_projects_compile -- --ignored`.

These must be run at the phase gates.

### 1.4 Risk order

Part I is doable in principle, but not as written. Risk order:

1. **Phase 3 and Phase 4**: data model, sealed names/values, RMT migration, and
   provider pin targets. Main design work.
2. **Phase 7 and Phase 8**: binary-level network boundary, external peripherals,
   clippy cleanup, test harness.
3. **Phases 0, 1, 2, 5, 6**: mostly mechanical or local changes.

---

## 2. The central flaw: one type for two stages

### 2.1 Diagnosis

Part I describes `espforge-ir` as "pure post-lowering data". The code does not
match that description. It mixes **source facts** (used for checking and
diagnostics) with **resolved facts** (used for emission), and then recomputes the
resolved facts at the end.

Evidence from the current code:

1. **Source spans are in the IR.**
   `Ident` carries `span: Range<usize>` and `GpioDecl` carries
   `span: Range<usize>` (`espforge-ir/src/model.rs`). The doc comments say the
   spans exist for pin-conflict diagnostics. Emission never reads them. These
   are source positions, not post-lowering data.

2. **Naming is a conversion rule, not a method on a source token.**
   `Ident::rust_name()` and `Ident::type_name()` turn a written id (`red-led`)
   into a Rust name (`red_led`, `RedLed`). The same rule is needed in three
   places:
   - Lowering checks duplicates and Rust keywords with `id.rust_name()`
     (`espforge-elements/src/element.rs`, `devices/rmt.rs`,
     `devices/recipe.rs`).
   - Emission builds every identifier with `id.rust_name()`
     (`espforge-emit/src/codegen/emit/*.rs`).
   - Emission has a second PascalCase rule in
     `espforge-emit/src/codegen/emit/device.rs::factory_name`.

   The rule has no home because it runs at a stage boundary. It is not data in
   either stage.

3. **Derived hardware values are computed twice across host and target.**
   `carrier_ticks()` lives in `espforge-ir/src/pool.rs` because both sides need
   the formula:
   - Lowering validates with it (`devices/rmt.rs`, `devices/recipe.rs`).
   - Emission derives the same ticks again (`emit/bus.rs`) and prints
     `with_carrier_high` / `with_carrier_low`.

   Phase 4 then asks to move the formula into `espforge-runtime::hw::rmt`. That
   would add a third copy. The conflict comes from storing unresolved parameters
   (`khz`, carrier `hz`, `duty`) in the graph and deriving ticks late.
   `clk_divider` is already resolved in lowering; the ticks are not.

4. **`PinDirection` is not one concept.**
   There are three similar-looking types:
   - `schema::PinDirection` (in `espforge-ir/src/catalogue.rs` today) is a
     **catalog contract**: what a manifest template requires from a pin,
     including `OpenDrain`.
   - `ir::Direction` is a **resolved drive mode** (`Input`, `Output`,
     `Bidirectional`).
   - `ir::PinUse` is a **conflict claim** (`Input`, `Output`, `Bidirectional`,
     `Unspecified`).

   The conversion is duplicated after lowering: `direction()` exists in both
   `espforge-elements/src/devices/recipe.rs` and
   `espforge-emit/src/instantiate/mod.rs`, plus `pool_pin_direction` in
   `devices/recipe.rs`. Unifying them in the IR, as Phase 3 asks, would drag the
   catalog contract into the sealed graph and lose the stage distinction.

5. **Warnings are a pass result, not graph data.**
   `LoweredBoard { board, warnings }` is in `espforge-ir/src/model.rs`. Its
   warning type is `Diagnostic`, so the IR depends on `espforge-diagnostics`.
   Phase 3 deletes `LoweredBoard` but gives the result wrapper no new home. A
   lowering result is not IR; it belongs to `espforge-elements`.

6. **The sealed graph also uses open `params` for cross-cutting facts.**
   Part I's `Node.params: BTreeMap<String, Value>` is good for
   peripheral-specific settings. It becomes a problem when cross-cutting facts
   exist only as raw inputs, so every later stage must re-derive them. Different
   stages then need the same rule: names, carrier ticks, pin modes, package
   names.

### 2.2 Why a helpers crate does not fix this

A shared `espforge-common` / `espforge-helpers` crate gives the rules a
location, but keeps the re-derivation:

- Lowering needs naming to validate and emit needs naming to print.
- Lowering needs `carrier_ticks` to validate and emission/runtime needs it to
  set hardware.
- Lowering needs pin contracts and emission needs pin modes.

A helpers crate also creates a second "shared" leaf next to `espforge-ir`. If
`espforge-ir` depends on it, `espforge-ir` is no longer zero-dependency. A
helpers crate can be a permanent home for pure helpers only, but it is not a fix
for ownership conflicts or duplicated derivation.

### 2.3 Home table for the homeless items

| Item | Today | Why it has no home | Owner after Solution A |
|---|---|---|---|
| `Ident::rust_name()` | `espforge-ir/src/model.rs` | Conversion policy used by lowering checks and emission | One naming step in `espforge-elements` while sealing; sealed id stores the validated Rust name |
| `Ident::type_name()` | `espforge-ir/src/model.rs` | PascalCase rendering used by emit | One helper in `espforge-emit` used on the sealed Rust name; delete duplicate `factory_name` |
| `Meta::crate_name()` | `espforge-ir/src/model.rs` | Package-name slug policy used by core and emit | Resolve once when sealing/lowering and store as a plain string in the plan/meta |
| `carrier_ticks()` | `espforge-ir/src/pool.rs` | Derived hardware fact needed by host validation and emitted code | Formula in `espforge-schema` (chip/peripheral capability); lowering resolves numbers into the plan; runtime gets numbers |
| `Board::*_features()`, `max_service_heap()`, `driver_deps()` | `espforge-ir/src/model.rs` | Cargo/feature facts derived from board + schema, used by emit | Private functions in `espforge-emit` |
| `warnings` | `LoweredBoard` in IR | Lowering pass output that carries `Diagnostic` | `Lowered { board, warnings }` in `espforge-elements` |
| `PinDirection` | `espforge-ir/src/catalogue.rs` (moves to schema in Phase 2) | Catalog contract, not resolved state | `espforge-schema` (catalog contract); conversion in lowering |
| `Direction` / `PinUse` | `espforge-ir/src/model.rs` | Resolved drive mode vs lowering conflict claim | Sealed pin mode in graph; claim type private to lowering |
| `ClaimedPin` / `ResourceGraph` | `espforge-ir` | Proof token and transaction state for lowering | `espforge-elements` (already planned) |

---

## 3. Two solutions and the chosen one

### 3.1 Solution A — Seal the resolved facts into the graph

Treat the pipeline as two data stages:

1. **Source/spec stage** (parser, schema, lowering):
   raw ids with spans, catalog contracts such as `PinDirection`, unresolved
   options, diagnostics and warnings.
2. **Sealed hardware plan** (`espforge-ir::Board`):
   pure values with no spans, no diagnostics, no schema types.

Changes:

- Replace `Ident` on graph nodes with a sealed id containing the raw text and a
  validated Rust name computed once by lowering. No `span`.
- Compute naming once in lowering, when sealing the graph. Delete
  `Ident::rust_name()`, `Ident::type_name()`, and `Meta::crate_name()` as
  formatting methods from the sealed model. Keep one PascalCase helper in emit
  for the sealed Rust name and delete the duplicate `factory_name`.
- Keep `schema::PinDirection` as the catalog contract. Store the resolved pin
  mode (direction plus open drain) in the sealed graph. Delete the converters
  from `espforge-emit/src/instantiate/mod.rs`; lowering owns conversion.
- Resolve derived hardware values in lowering and store them on the node or
  binding: clock divider, carrier high/low ticks. Use the numbers directly in
  emission and runtime. Keep `carrier_ticks()` in schema/chip capability code
  where lowering can call it; it is not IR and not runtime.
- Keep the `warnings` result wrapper in `espforge-elements` (for example
  `Lowered { board, warnings }`). The sealed `Board` has no `Diagnostic`, and
  `espforge-ir` has no diagnostics dependency.
- Do not unify the three pin types. Keep the contract, mode, and claim types
  separate and named for their role.

Pros:

- Each rule runs once. Validation and emission consume the same resolved value,
  so they cannot disagree.
- No new crate. `espforge-ir` stays a zero-dependency pure-data leaf because
  resolved names, modes, and numbers are still plain data.
- Emission becomes a renderer: no renaming, no unit conversion, no re-check.
- All homeless items get a clear owner.

Cons:

- Storing Rust names in the plan makes the plan Rust-specific. This fits the
  project today (`espforge` emits Rust for `esp-hal` only). If a second backend
  arrives, store a neutral resolved id plus a backend spelling step.
- Spans are no longer available after lowering. Lowering must produce all
  location-carrying diagnostics before it seals the plan. Emission warnings
  (overlay and Cargo merge) are strings with paths, not `.espf` spans, so they
  are unaffected. If overlay source text must match the original id, keep the
  raw spelling next to the Rust name; this is display/matching data, not a
  diagnostic span.

### 3.2 Solution B — Keep a neutral graph and add an emission-plan step

Keep `Board` as a neutral hardware graph (pins, providers, bindings, raw params
and ids). Add a resolution step before codegen, either inside `espforge-emit`
or in a new host crate, that builds an `EmitPlan` with resolved Rust names, pin
modes, and derived values. `EmitPlan` goes to codegen.

Changes:

- Define `EmitPlan` (see `research/23-plan-terminology.md`) with resolved names
  and fields.
- Put naming and tick derivation in that resolution step, or in a small base
  crate that both lowering and the resolution step can call.
- Keep `Board` free of spans and diagnostics so the IR stays pure data.

Pros:

- `Board` stays backend-neutral and smaller.
- Can put all validation that needs resolved values into one place if lowering
  does not own it.

Cons:

- The rules still have two callers unless lowering calls the same resolver. If
  lowering calls the resolver, the resolver is effectively a new stage between
  lowering and emission, with its own data model and error path.
- Spans must be kept somewhere for resolution errors (for example a side table),
  which adds a second id-to-span map.
- If the resolver lives in `espforge-emit`, `project::check` must call emission
  again to catch spec errors. That contradicts Phase 1's goal.
- Adds a crate or a large new module for facts that are simple to compute in
  lowering.

### 3.3 Chosen solution: Solution A

Reasons:

1. It removes the duplication instead of giving it a home. Carrier ticks, names,
   and pin modes are computed once and used by both the checker and the emitter.
2. It keeps the plan's own property: `espforge-ir` is zero-dependency pure data.
   Resolved names and numbers add no dependency. `Diagnostic` leaves the IR.
3. Emit does no semantic work, which matches Phase 1 (all user errors come from
   `pipeline::validate` with `.espf` spans).
4. It keeps the existing two pipeline stages. Solution B needs a third stage or
   puts validation back into emission.
5. The Rust-specific name in the plan is acceptable: this tool generates Rust
   only. A future backend can add a rendering step without changing the hardware
   facts.

Rule for Phase 3 and Phase 4: if a value can be computed from source data,
compute it during lowering and store the result in the plan. Do not add a
helper crate for a rule that two stages need.

### 3.4 Exact data-model rules for Phase 3

1. **Ids.**
   - Source stage keeps an id with `raw` text and `span`.
   - Sealed graph stores raw display text (needed for overlay matching and
     messages) and the validated Rust field name. For example a sealed
     `NodeId { raw: String, rust: String }` or equivalent. No span.
   - Collision and keyword checks run once, in lowering, on `rust`.
   - A single PascalCase helper in emit turns `rust` into type/factory names.
     Remove `factory_name` or make it call that helper.

2. **Pin lines.**
   - A sealed `PinLine` has a pin target and a resolved mode.
   - Pin target is either a chip GPIO (`Pin(u8)`) or a provider pin
     (`node` + role). This is required for future expanders; if Phase 3 does
     not implement provider pins, say so and mark expander binding as deferred.
   - Resolved mode is direction (input/output/bidirectional) plus `open_drain`.
   - `PinUse` remains a lowering conflict type; it is not needed in emission.
   - Catalog contract `PinDirection` stays in `espforge-schema`.

3. **Resolved values.**
   - `Value::Int(u64)` (already planned) can hold resolved numeric facts.
   - Lowering resolves clock divider and carrier high/low ticks and stores them
     on the node or binding. For RMT, store resolved `carrier_high` and
     `carrier_low` values; do not pass `carrier_hz` or `duty` to emission or
     runtime.
   - `carrier_ticks()` formula lives in `espforge-schema` next to the chip RMT
     data (`RmtCaps`), or in a pure schema helper. Lowering calls it for
     validation and resolution.

4. **Project envelope.**
   - Resolve the package/crate name once and store it in the sealed plan or in
     the project object handed to emission. `espforge-core/src/project.rs`,
     `espforge-emit/src/codegen/cargo.rs`, `pipeline.rs`, and `wokwi.rs` read the
     stored string.

5. **Warnings and diagnostics.**
   - `Lowered { board, warnings }` lives in `espforge-elements`. `lower()` returns
     `Result<Lowered, Vec<Diagnostic>>`.
   - `espforge-ir` has no `Diagnostic`, no `espforge-diagnostics` dependency, and
     no `Range<usize>` source spans on its types.

6. **Cargo/feature helpers.**
   - `Board::*_features()`, `Board::max_service_heap()`, and
     `Board::driver_deps()` become private helpers in `espforge-emit`.

7. **Boundary assertions.**
   - `espforge/tests/boundaries.rs`: `espforge-ir` has zero `[dependencies]`.
   - Add a test or lint that `espforge-ir` does not mention `Diagnostic` and
     does not contain `Range<usize>` spans.
   - `panic_budget.rs` keeps `0` for `espforge-ir`.

---

## 4. Phase-by-phase amendments

Read each phase with Part II Section 3. Where a work item is restated here, the
restated version replaces the Part I item.

### Phase 0 — Unshackle Verification

Part I items are sound. Add these details:

- Preserve the test target name `golden_projects` and the `#[ignore]` test name
  because `.github/workflows/ci.yml` runs
  `cargo test -p espforge --test golden_projects -- --ignored`.
- Check all test support modules for golden-directory reads, not only
  `support/goldens.rs`: `support/invariants.rs`, `support/archetypes.rs`, and
  `golden_coverage.rs` must not read disk goldens after the change.
- `justfile`: remove only the `goldens` recipe. Keep `check-fast`, `gates`,
  `gates-slow`, `check-full` working. Do not touch `.github/workflows/`.
- Add to the exit gate: `cargo test -p espforge --test golden_projects`
  (default, non-ignored) passes.
- No version bump; `git diff --exit-code -- .github/ AGENTS.md` stays empty.

### Phase 1 — Seal Upstream Validation

Part I items are sound. Add:

- `instantiate/dependencies.rs::merge` is only the Cargo table merge. It must
  not return a user-facing conflict diagnostic after this phase.
- `requires_runtime` is checked against the tool/workspace version while
  workspace crates stay at `0.9.5`. Add a failing test for an unsatisfied
  requirement and a passing test for a satisfied one.
- Keep `E0808` lowering fail-closed behavior unchanged.
- The exit gate should confirm `project::check` no longer needs
  `generate_from_board` for spec or dependency errors. If it still calls it,
  state the remaining reason.

### Phase 2 — Re-Center `espforge-schema`

Amended goal:

> Make `espforge-schema` own all catalog definitions, chip tables, and codegen
> templates. It may depend on `espforge-ir` for shared primitive types, but it
> must never import lowering or emission graph types (`Board`, `Node`,
> `Resource`, `Device`, `Service`) and must not hold source-span/diagnostic
> pass state.

Amended items:

1. Move `catalogue.rs` to schema, including the catalog contract
   `PinDirection`. Do not move `PinDirection` back to IR in Phase 3.
2. Move chip knowledge to schema as planned. After the move there is one
   `SLOT_TABLES` definition. Delete the duplicate in
   `espforge-schema/src/peripheral.rs`. Note `espforge-schema/src/chips.rs`
   currently imports/re-exports `espforge_ir::chips`; update its tests that
   compare `crate::SLOT_TABLES` with `IR_SLOT_TABLES` to use the single
   definition.
3. Strip schema caches from the old `Resource`, `ResourceBinding`, and `Driver`
   structs as planned. Keep resolved `provides` on the new sealed `Node`; it is
   computed by lowering from schema and is not a schema cache.
4. When deleting duplicate schema enums, apply this rule:
   - Enums owned by IR (used by the sealed graph): schema may re-export them
     because schema depends on IR.
   - Enums owned by schema (catalog contracts such as `PinDirection`, and
     contract vocabulary such as `RmtBusDirection` / `RmtBusIdle`): schema keeps
     them. IR must not re-export or depend on them.
   - Do not "re-export from `espforge-ir`" any schema-owned catalog type.
5. Exit gate adds: `espforge-schema` imports no `Board`, `Node`, `Resource`,
   `Device`, `Service`, and shared IR primitives are imported only from
   `espforge-ir`.

### Phase 3 — Bed Down the 6-Primitive `espforge-ir`

Replace items 1 and 3 of Part I with the following.

**Amended item 1 — Define the sealed plan under Solution A:**

- Shared IR enums: `OptValue`, `CsPolarity`, `BusMode`, `Runtime`, `Console`,
  `FlashSize`, `LogLevel`, `Framing`, `Parity`, `StopBits`, `Init`, `Section`,
  `InitStage`, `Access`, and resolved `Direction`/pin mode.
- Do not move `PinDirection` into IR. Delete duplicate schema value enums only
  where IR owns them (see Phase 2 rule).
- `Value` with `Int(u64)`, `Text(String)`, `Flag(bool)`, `Framing(Framing)`.
- `Node`, `Binding`, `PinLine`, `SlotAlloc`, `Board { meta, options, reserves, nodes }`.
- Sealed ids: raw text plus validated Rust name, no span.
- Sealed `PinLine`: pin target (chip pin or provider pin, or explicitly deferred)
  plus mode (direction + open drain).
- Lowering resolves names, package name, pin modes, and derived hardware values
  (clock divider, carrier high/low ticks) before sealing.
- Resolved derived values use typed fields or resolved `Value` entries; raw
  inputs such as `carrier_hz`/`duty` are not handed to emission/runtime for
  recomputation.
- Source spans and `Diagnostic` are not in the sealed plan.

**Amended item 2 — Move lowering machinery to elements:**

As Part I, plus:

- Keep `Lowered { board, warnings }` in `espforge-elements` as the lowering
  result. `lower()` returns `Result<Lowered, Vec<Diagnostic>>`.
- Move only the source id/span types needed by lowering into elements or the
  parser layer. Do not expose spans on sealed `Board` types.
- Keep `PinUse` private to lowering (conflict claim). The sealed graph carries
  the resolved pin mode instead.

**Amended item 3 — Helper ownership (replaces Part I item 3):**

| Helper | New owner | Rule |
|---|---|---|
| `Ident::rust_name()` | `espforge-elements` naming step while sealing | Computes and validates the Rust name once; stored on the sealed id |
| `Ident::type_name()` / `factory_name()` | one helper in `espforge-emit` | Converts the sealed Rust name to PascalCase for generated type/factory names |
| `Meta::crate_name()` | resolution before/while sealing (core/lowering) | Store the resolved package name as a plain string; emit reads it |
| `Board::*_features()`, `max_service_heap()`, `driver_deps()` | private helpers in `espforge-emit` | Emit-only derivation from sealed board + schema |
| `carrier_ticks()` | `espforge-schema` chip/peripheral capability code | Lowering calls it to validate and resolve carrier ticks; runtime receives resolved numbers |
| `carrier` runtime setup | keep existing `TxChannelConfig` carrier methods | No new `RmtTxChannel::with_carrier` that repeats the formula |

**Amended item 4 — Zero dependencies:**

As Part I. Remove `espforge-diagnostics` and `esp-metadata-generated` from
`espforge-ir/Cargo.toml`; update `boundaries.rs` to assert zero
`[dependencies]`, no `Diagnostic` references, and no source spans;
`panic_budget.rs` stays `0`.

**Amended item 5 — Exit gate:**

- `cargo test --workspace` passes.
- `boundaries`, `panic_budget`, `emit_invariants`, and
  `golden_projects -- --ignored` pass.
- No lowering behavior moves into emission as a fallback. If emission finds a
  missing resolved value, that is an internal bug (`E1301`).

### Phase 4 — Topological Lowering/Emission and RMT Migration

**Amended item 1 — Topological sort, pools, providers:**

- Sort `board.nodes` provider-before-consumer inside each `InitStage`.
- Generalize `SlotPool` for per-resource pools and future chip-global pools
  (DMA).
- Device-as-provider: decide the pin target in Phase 3. If `PinLine` supports
  provider pins, add the provider registration and binding path. If not, only
  register devices that `provides` and explicitly mark expander binding as
  deferred. Do not claim `MCP23017` / `TCA9548A` binding support in the exit gate
  until a provider pin can be targeted.

**Amended item 2 — RMT migration prerequisites and fixes:**

The RMT work needs all of these before deleting the hand-written code:

1. **`default_from` support** in `espforge-schema` (`PeripheralDecl` parsing,
   validation, and attribute default resolution) and in lowering. For RMT,
   `default_from="rmt_base_khz"` derives the default frequency from chip data:
   `RmtCaps.base_mhz * 1000` through `espforge_schema::chips::rmt_caps`.
2. **RMT slot tables.** Add RMT channel tables to `SLOT_TABLES` and
   `slot_table(chip, table)`: one for `tx` channels and one for `rx` channels,
   taken from `RmtCaps`. The existing `espforge-schema/src/peripheral.rs`
   duplicate table list is deleted in Phase 2; Phase 4 extends the single list
   in schema chips.
3. **Shared channel claim rule.** On `esp32`/`esp32s2` the same channel numbers
   appear in both `tx_channels` and `rx_channels`. A claim is on the channel
   number itself, never on `(number, direction)`. Add tests for one TX and one
   RX claim colliding on those chips and for disjoint pools on chips where the
   lists differ.
4. **Chip gate and its two "why" texts.** `chip_gate "rmt"` must report two
   cases under the existing diagnostic code (see `E0530` in the earlier RMT
   work):
   - the chip has no RMT peripheral;
   - the chip has RMT but espforge has no verified channel table.
   Test both paths and both texts for every supported chip.
5. **Carrier ticks resolved in lowering.** Remove the Part I line "Move
   `carrier_ticks` / carrier setup into `espforge-runtime::hw::rmt`
   (`RmtTxChannel::with_carrier(...)`)". Instead:
   - `carrier_ticks()` stays in schema capability code.
   - Lowering validates and resolves `carrier_high` and `carrier_low`.
   - Emission prints the resolved numbers using existing
     `TxChannelConfig::with_carrier_high` / `with_carrier_low` (or a runtime
     constructor that accepts numbers). Runtime never takes `carrier_hz`/`duty`
     and never recomputes ticks.
6. **Generic carrier codegen.** Remove `emit/bus.rs::rmt_endpoint` and
   `emit/rmt.rs`. The KDL bus/slot codegen must emit the RMT channel config from
   the resolved data, without RMT-specific branches. Verify the emitted Rust is
   semantically identical for `rmt_tx`, `rmt_tx_async`, `ws2812`, and
   `ws2812_async`.

**Amended item 3 — Unify emission on `board.nodes`:**

As Part I. Remove `DriverDevice` vs `PinDevice` duplication using one node
renderer or a minimal `Pin` recipe. Overlay matching uses the sealed raw/rust
id pair.

**Amended item 4 — `large_enum_variant`:**

Current baseline has 9 such warnings. State the concrete fixes (box the large
variant payloads or split the enum) before flipping `"warn"` to `"deny"`. Do not
flip the lint to deny while warnings remain.

**Amended item 5 — Exit gate:**

As Part I, plus:

- RMT chip-gate tests cover both failure texts.
- Tests prove carrier ticks are resolved in lowering and that no runtime code
  computes them.
- `golden_projects -- --ignored` compiles the RMT examples listed in Part I.

### Phase 5 — Delete `build.rs` and `attrs.rs`

Amended goal:

> Delete **1,202 lines** (`espforge-elements/build.rs` 507 lines +
> `espforge-elements/src/attrs.rs` 695 lines) of compile-time `Attrs`
> generation and consolidate all attribute parsing and diagnostic wording onto
> one path.

Amended notes:

- Phase 4 removes the legacy RMT tags from the hand-written set. After that,
  the remaining hand-written tags are `gpio`, `uart`, `wifi`, `wifi_station`.
  Confirm the `HAND_WRITTEN` list in `build.rs` shrinks as Phase 4 lands.
- Move build-time tests (`chips::load`, `load_all` sanity) into schema unit
  tests before deleting `build.rs`.
- Remove `espforge-schema` from `espforge-elements` `[build-dependencies]`.

### Phase 6 — Runtime, Overlays, Manifests

Amended item 4 (orphan manifests):

> Move `bh1750.kdl`, `ds3231.kdl`, `nxp74hc595.kdl`, and `sgp30.kdl` to
> `testing/fixtures/manifests/`. Registering them requires manifest tests and
> `generated_projects_compile` coverage for external crates; that expands the
> offline test surface for little gain. If any of them is needed as a real
> bundled driver, register it in a separate item with its own tests and
> compile coverage.

Amended note for item 3 (overlay):

- Overlay matching in `espforge-emit/src/codegen/overlay.rs` currently matches
  either raw id or `rust_name()`. After Solution A, the sealed id keeps raw and
  rust spellings, so match both without recomputing a name. Test a dashed id
  such as `red-led`.

Other Phase 6 items (Context `Sync`, TLS fail-closed with `E0808`, async UART
timeout, emit dev-dependencies) are unchanged. Host tests for runtime/drivers
already compile; target compile gates remain in the exit gate.

### Phase 7 — Extract `espforge-pkg` and External Peripherals

Amended item 1 and item 3 for the network boundary:

- Extract `espforge-pkg` as planned, keep offline lockfile verification in
  `espforge-core`, and add `espforge-pkg` to `boundaries.rs` `MEMBERS` and
  `panic_budget.rs`.
- **Correct the exit gate claim.** A crate-level boundary test cannot prove
  that `gen`/`check`/`build` subcommands never depend on `ureq`/`tar`/`flate2`
  if the single `espforge` CLI binary links `espforge-pkg` (for driver
  add/update). The binary will still contain those crates.
- Choose one of these honest options and state it in the doc:
  1. **Narrow the guarantee (recommended):** `boundaries` proves
     `espforge-core` and every crate used by the compiler pipeline have no
     `ureq`/`tar`/`flate2`. Add a test or review rule that only
     `espforge/src/commands/driver.rs` calls `espforge-pkg`. The exit gate says
     "pipeline crates have no network/archive dependencies", not "the CLI
     binary never links them".
     **Chosen:** option 1. `boundaries` enforces the crate-level guarantee and
     scans `espforge/src` so only `commands/driver.rs` names `espforge_pkg`;
     the `espforge` binary still links `espforge-pkg` for driver commands.
  2. **Split the binary:** put online driver commands in a separate binary
     target (for example `espforge-pkg` or `espforge-driver`) so the main
     `espforge` binary does not link `espforge-pkg`. Do not change CI/release
     workflows; check how release packaging names the binary first.
- External `peripheral "<tag>"` packages: composed in `Session::compose` and
  tracked in `.espforge/drivers.lock`. Schema load must validate codegen
  templates and `requires_runtime` at load time (Phase 1 work). Add the offline
  fixture and `generated_projects_compile` coverage as planned.

### Phase 8 — DST, proptest, Clippy, Harness

Amended item 3 (clippy):

- `clippy.toml` cannot exclude test code. Use `clippy.toml` for the forbidden
  API lists (`std` heap/IO types, `print_stdout`/`print_stderr`/`exit`,
  `expect`/`panic!`), and add `#![cfg_attr(test, allow(...))]` or
  module-level `#[allow(...)]` in test modules to permit test-only panics and
  prints. State this explicitly.
- Baseline cleanup is 65 clippy warnings (including 9 `large_enum_variant`),
  not a small cleanup. About 15 production `expect`/`panic!` sites exist in
  `espforge-runtime` and `espforge-drivers`. Either replace them with error
  returns or keep a reviewed allow list with a reason per site. Do not lower the
  `panic_budget.rs` assertion to make the gate pass.
- After cleanup, `cargo clippy --workspace --all-targets -- -D warnings` and
  `just check-fast` must pass with zero warnings. `just check-fast` currently
  passes with 65 warnings.

Amended item 4 (testing and Wokwi):

- The WS2812 diagrams already exist with `wokwi-led-strip` on GPIO 8. Do not
  say "add `wokwi-neopixel`" as if the file is missing. Decide whether to keep
  `wokwi-led-strip` or replace the part; verify the pin-consistency invariant
  either way.
- `testing/justfile::blink_test` refers to missing `test_blink.py`; only
  `testing/test_esphal.py` exists. Fix the recipe and add the new scripts for
  `button`, `i2c_example`, `spi_example`, `uart_example`, `local-driver`, and
  `pcnt_encoder` (or explicitly mark which ones are not ready). Do not leave a
  recipe pointing to a missing file.

Resolutions (Phase 8):

- Clippy: each host library crate has `clippy.toml` plus crate-level
  `cfg_attr(not(test), deny(...))`; runtime and drivers add the `std`
  heap/IO and panic lints. Tests permit test-only panics and prints through
  `cfg_attr(test, allow(...))` in `lib.rs` and file-level `#![allow(...)]`
  in integration tests. Production panic sites in runtime were converted to
  error returns; `panic_budget.rs` was not lowered.
- Wokwi: both WS2812 examples keep `wokwi-led-strip` on GPIO 8; invariant 9
  verifies every diagram pin is a claimed peripheral. No diagram replacement
  is needed.
- Harness: `testing/test_blink.py` and pytest scripts for `button`,
  `i2c_example`, `spi_example`, `uart_example`, `local-driver`, and
  `pcnt_encoder` exist, with recipes in `testing/justfile`; the local-driver
  recipe stages the fixture into scratch space before generation.

Final gate stays as Part I, with `git diff --exit-code -- .github/ AGENTS.md`
empty and workspace version still `0.9.5`.

---

## 5. Revised execution order notes

The phase order stays the same, with two design gates added:

- **Before Phase 3 starts:** agree the Solution A data rules in Section 3.4
  (sealed id, pin target/mode, resolved values, `Lowered` result wrapper). This
  prevents moving types back and forth between `schema`, `ir`, and `emit`.
- **Before Phase 4's RMT work:** confirm `default_from`, RMT slot tables, both
  chip-gate texts, and carrier-tick resolution exist. Confirm the pin target
  decision for device-as-provider, or mark expander binding as deferred.
- **Before Phase 7's exit gate:** choose option 1 or 2 for the network boundary
  wording. Do not claim a binary-level guarantee that the chosen structure does
  not provide.
- **Before Phase 8's clippy gate:** budget the 65 existing warnings and ~15
  production panic sites; use test-gated allow attributes rather than expecting
  `clippy.toml` to exclude tests.

Guardrails for every phase: never bump the workspace version, never modify
`.github/workflows/`, and never rely on a changed CI file for a gate.
