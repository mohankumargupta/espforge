
# Overhaul Plan: `espforge-elements`, `espforge-ir`, and `espforge-emit`

**Baseline:** workspace `0.9.4`, branch `dev`  
**Guardrails (`AGENTS.md`):** Never bump the `espforge` version (`0.9.4`); never edit `.github/workflows/`. Every gate runs locally via `cargo` and `just`.

---

## 1. Diagnosis: Why `espforge-elements` Reads Poorly Today

`espforge-elements` (~16k lines across 35 files) is unpleasant to read and maintain because it carries the scar tissue of a half-finished migration from hand-written Rust elements to a data-driven schema interpreter, while staying pinned to byte-identical legacy goldens and diagnostic strings:

1. **Four abstraction levels inside single functions.**
   `devices/recipe.rs::lower_recipe` (~450 lines), `peripherals/recipe.rs::PeripheralElement::lower` (~210 lines), `services/recipe.rs::ServiceRecipeElement::lower`, `core.rs::core_from_section`, and `options.rs::resolve_with` interleave ESPF string parsing, hardware/domain validation, transactional `ResourceGraph` claiming, and Rust `syn` template instantiation (`TypeTemplate`, `ServiceExprTemplate`, `Step`, `FactoryArg`).
2. **Half-split template instantiation across two crates.**
   `espforge-elements` performs the *first half* of template instantiation (resolving `map` entries, `{address}`, and `{delay}` into `RustType`/`RustExpr`, leaving `__espforge_bus_device` and `__espforge_receiver` sentinels inside `Driver`), while `espforge-emit` performs the *second half* (`templates.rs`, `device.rs::constructor_args`, `device.rs::rebuilt_pins`, `device.rs::step_statements`). `Board::driver_dependencies()` also lives in `elements/src/model.rs` even though only `emit/src/codegen/cargo.rs` calls it.
3. **Three unrelated responsibilities in one crate.**
   `espforge-elements` currently owns: (a) project/option/chip configuration (`core.rs`, `options.rs`, `chips.rs`, `schema.rs`), (b) two attribute frameworks (`build.rs` + `attrs.rs` vs `dynamic_attrs.rs`), and (c) hardware resource arbitration + lowering (`element.rs`, `model.rs`, `resource.rs`, `lower.rs`). Both `espforge-emit` and `espforge` CLI depend on `espforge-elements` just to read IR structs and `chips`.
4. **Stringly-typed property bags instead of clean domain types.**
   `Resource` and `ResourceBinding` (`resource.rs`) replaced closed enums with `BTreeMap<String, ResourceParam>` bags—yet immediately grew `ResourceParam::Framing(Framing)`, typed getters (`address()`, `spi_config()`, `carrier()`), and `bundled_codegen()` reaching into the global `OnceLock<Schema>` singleton.
5. **Dual mechanisms and dead scaffolding.**
   - `build.rs` generates `OUT_DIR/element_attrs.rs` for 8 `HAND_WRITTEN` tags—including `"led"`, which `devices/pin.rs` already ignores in favor of `dynamic_attrs::coerce`—while `reserve.rs` parses attributes manually without `build.rs`.
   - `registry.rs` uses `linkme` (`ELEMENTS`) for 8 elements while `Session` (`schema.rs`) keeps 4 separate recipe `Vec`s (`pin_recipes`, `driver_recipes`, `service_recipes`, `peripheral_recipes`) and linear-searches all 5 collections. Recipe elements store `tag: String` and re-lookup themselves in `cx.schema()` on every `lower()` call.
6. **Leaky transactions & implicit state machines.**
   `LowerCx` (`element.rs`) is a 12-field mutable bag where `rollback()` rewinds `ResourceGraph` but leaves `idents`, `gpios`, `radios`, `providers`, and `warnings` dirty. Meanwhile, nine separate state machines (pipeline gates, option passes, `RuntimeSet`, bus/exclusive mode resolution, radio binding, slot pools, `# espforge` singletons, device lifecycle, attribute coercion) exist implicitly across flags, loops, and `Option`s.

---

## 2. Target Architecture

### 2.1 Crate Split: `espforge-ir` + `espforge-elements` + Two-Stage `espforge-emit`

Split the pure IR into `espforge-ir`, keep lowering in `espforge-elements`, and move **all** template instantiation and Cargo dependency merging into an internal `instantiate` stage inside `espforge-emit` (not a separate instantiation crate, because `espforge-emit` is the sole consumer and already owns `emit/templates.rs`).

```text
                espforge-diagnostics        espforge-schema
                         ▲                         ▲
                         │                         │
                    espforge-ir  ◄─────────────────┘ (only if ChipMeta stays in schema;
                     ▲       ▲                        zero esfp/syn/quote/kdl/linkme in IR)
                     │       │
        ┌────────────┘       └────────────────────┐
        │                                         │
espforge-elements                           espforge-emit
(pure lowering:                             (two internal stages:
 ParsedNode + Schema -> LoweredBoard)        1. instantiate(&Board, &Schema) -> EmitPlan
                                             2. codegen(&EmitPlan) -> Artifacts)
```

### 2.2 Strict Crate Responsibilities

| Crate | Owns | Must NOT Contain / Depend On |
|---|---|---|
| **`espforge-schema`** | KDL loaders (`espf.schema.kdl`, `services.schema.kdl`, `peripherals.kdl`, `chips.kdl`, `manifests/*.kdl`), load-time `syn` template validation (`substitute`, `step_call`), `Dependency` / `Codegen` / `BindingContract` definitions | Instantiation helpers (`TypeTemplate::fill`, `RustExpr::splice`, `ServiceExprTemplate::fill`), lowering logic, emission |
| **`espforge-ir`** | Pure hardware/project IR: `Meta`, `ResolvedOptions`, `Board`, `LoweredBoard { board, warnings }`, `ResourceGraph`, `ClaimedPin`, `Pin`, `PinUse`, `Resource`, `ResourceKind`, `TransportBinding`, `Device`, `Service`, `ChipDef` (`chips`), `RESERVED_IDENTS` | `espf`, `syn`, `quote`, `proc-macro2`, `kdl`, `semver`, `linkme`, `Codegen` templates, `Dependency` merging, `LowerCx` |
| **`espforge-elements`** | `Session`, `core` reader, `options` resolver, `dynamic_attrs::coerce`, typestate `Lowering<Stage>`, transactional `LowerCx`, peripheral/device/service lowering | `syn`, `RustType`/`RustPath`/`RustExpr`, `TypeTemplate`, `Step`, `FactoryArg`, `Dependency` merging, `build.rs` `OUT_DIR` codegen, `quote!` |
| **`espforge-emit`** | **Stage 1 (`instantiate`):** `Dependency` resolution/merging, `TypeTemplate`/`MappedValue`/`Step`/`FactoryArg`/`ServiceExprTemplate` single-pass instantiation, peripheral template rendering.<br>**Stage 2 (`codegen`):** `quote!`, `prettyplease`, `toml_edit`, overlays, Wokwi, partitions. | `espforge-elements`, `espforge-runtime`, `espf` (production) |
| **`espforge-core`** | Source discovery, `env:` substitution, manifest path resolution, driver fetch & `.espforge/drivers.lock`, pipeline orchestration | Printing to stdout/stderr, process exit |
| **`espforge`** (CLI) | Flags, `cliclack` prompts, `--format json` / human rendering, exit codes | Direct dependency on `espforge-elements` (reads `espforge-ir` + `espforge-core` only) |

---

## 3. Explicit State Machines to Introduce

Every implicit state machine currently scattered across `espforge-elements` becomes an explicit Rust `enum` or typestate:

1. **Lowering Pipeline Typestate (`lower.rs`):**
   `Lowering<InitStage>` $\to$ `Lowering<PeripheralsStage>` $\to$ `Lowering<DevicesStage>` $\to$ `Lowering<ModeCheckStage>` $\to$ `Lowering<ServicesStage>` $\to$ `Result<LoweredBoard, Vec<Diagnostic>>`. Eliminates ad-hoc `if cx.has_errors()` gates and enforces section ordering at compile time.
2. **Full-Context Transactional Journal & Graph State (`element.rs`, `model.rs`):**
   Opaque `Checkpoint` token recording `ResourceGraph` undo offset **plus** `idents_len`, `gpios_len`, `warnings_len`, `providers_len`, and `radios` snapshot—so rolling back a failed element leaves zero phantom warnings, IDs, or bound radios. Explicit `PinState { Free, DeclaredGpio, Claimed }`, `PeripheralState { Free, HeldByRuntime, ClaimedByElement }`, and `RadioState { Available, Bound { station } }`.
3. **Option Resolution State Machine (`options.rs`):**
   Explicit `OptionValueState { Unset, Explicit, Defaulted, Derived, Implied, SuppressedByCompat, SuppressedByGroup }` and explicit `ResolverPhase` steps instead of mutating `Resolved` in place across 7 untracked loops.
4. **Bus & Exclusive Crate Mode Resolution (`model.rs`, `lower.rs`):**
   - Replace `RuntimeSet { blocking: bool, asynchronous: bool }` (which allows invalid `(false, false)`) with `RuntimeSupport { BlockingOnly, AsyncOnly, DualMode }`.
   - Replace `Board::bus_mode` guessing on conflict with `BusModeState { Unbound, ForcedBlocking, ForcedAsync, DualOnly, Conflicting }` + `ExclusiveCrateState { Unused, Locked { mode, owner }, Conflicting }`.
   - Pass resolved `BusMode` into `ExclusiveCrateState` (fixing the bug where `check_exclusive_driver_modes` checked `cx.runtime()` instead of the bus's resolved mode).
5. **Typed Core Resources & Bindings (`resource.rs`):**
   Replace `ResourceParam::Framing` and stringly keys for core buses with `ResourceKind::{I2c, Spi, Uart, Rmt, Pool}` and `TransportBinding::{I2c, Spi, Uart, Rmt, Pool}`, keeping dynamic `BTreeMap` values strictly for data-driven/external `Pool` or user-defined peripherals.
6. **Core Section & Device Lifecycle States (`core.rs`, `devices/`):**
   - `SingletonSlot<T> { Absent, Present(T), Duplicate }` and `LogRule { Inherit, Filter(LogLevel) }` in `core.rs`.
   - `PinSource { Missing, PinNumber(u8), GpioRef(Ref), AmbiguousBoth }` in `devices/pin.rs` (stops `pin="..."` from silently ignoring `gpio="$..."`).
   - `DeviceLifecycle { BootSync, DeferredSync, DeferredAsync { awaits } }`.

---

## 4. Phased Execution Plan (Each Phase Ends Green)

Every phase keeps `version = "0.9.4"` and `.github/workflows/*` untouched, and passes the local gate suite (`just gates` + `cargo test -p espforge --test golden_projects -- --ignored`).

---

### Phase 0 — Hygiene, Soundness Fixes & Drop `syn` from `espforge-elements`
**Goal:** Fix real transactional/mode bugs and remove dead code without changing crate boundaries yet.

1. **Remove dead `"led"` from `espforge-elements/build.rs::HAND_WRITTEN`:**
   Update the `lib.rs` unit test that exercised `generated::led::Attrs` to test `dynamic_attrs::coerce` (or a hand-written element like `gpio`).
2. **Drop `syn` from `espforge-elements/Cargo.toml`:**
   Replace `syn::parse_str::<syn::Ident>(&name).is_err()` in `element.rs::checked_ident` with a pure `is_rust_keyword(&str)` helper.
3. **Make `LowerCx::rollback` atomic across all lowering state:**
   Promote `Checkpoint` from `usize` to a snapshot struct covering `ResourceGraph`, `idents`, `gpios`, `warnings`, `providers`, and `radios`. Add unit tests proving a failing element leaves zero stray `warnings`, `idents`, or `radios`.
4. **Fix `PinRecipeElement` (`devices/pin.rs`) ambiguous `pin` + `gpio`:**
   If both `pin="..."` and `gpio="$..."` are written on one `<led>`/`<button>`, report a diagnostic instead of silently ignoring `gpio`.
5. **Fix `check_exclusive_driver_modes` (`lower.rs`):**
   Compute each bus device's effective mode using the bus's resolved mode rather than assuming `cx.runtime() == Embassy` always yields `"async"`.
6. **Gate:** `just gates` + `golden_projects -- --ignored` green; **zero golden diffs**.

---

### Phase 1 — Make All State Machines Explicit & Decompose Monoliths
**Goal:** Replace 450-line multi-level functions and implicit booleans/tuples with explicit Rust state machines inside `espforge-elements`.

1. **Introduce `Lowering<Stage>` typestate pipeline (`lower.rs`)** and explicit `PinState`, `PeripheralState`, `RadioState`, `SlotRequest` (`pool.rs`).
2. **Replace `RuntimeSet` with `RuntimeSupport` and add `BusModeState` / `ExclusiveCrateState`** (`model.rs`, `lower.rs`).
3. **Refactor `options.rs::resolve_with`** around `OptionValueState` and small per-phase helpers (`seed_explicit`, `fill_defaults`, `apply_derived`, `propagate_requires`, `filter_compat`, `enforce_groups`, `check_console`).
4. **Refactor `core.rs::core_from_section`** around `SingletonSlot<T>` and `LogRule`.
5. **Decompose `devices/recipe.rs::lower_recipe` and `peripherals/recipe.rs::PeripheralElement::lower`** into focused stage functions (~20–40 lines each):
   - `devices/recipe.rs`: `resolve_transport()` $\to$ `resolve_i2c_address()` / `claim_spi_cs()` / `claim_rmt_channel()` / `claim_pool_slot()` $\to$ `claim_aux_pins()` $\to$ `resolve_lifecycle()` $\to$ `lower_composed_parts()`.
   - `peripherals/recipe.rs`: `resolve_peripheral_instance()` $\to$ `claim_declared_pins()` $\to$ `coerce_params()` $\to$ `allocate_unit_slots()`.
6. **Separate `warnings` from `Board`:**
   Return `LoweredBoard { pub board: Board, pub warnings: Vec<Diagnostic> }` from `lower()`, removing `Diagnostic` from `Board`.
7. **Gate:** `just gates` + `golden_projects -- --ignored` green; **zero golden diffs**.

---

### Phase 2 — Move All Template Instantiation & Cargo Dependency Merging to `espforge-emit`
**Goal:** Remove `RustType`, `RustPath`, `RustExpr`, `TypeTemplate`, `Step`, `FactoryArg`, `Codegen`, and `Dependency` merging from `espforge-elements`, uniting all instantiation inside `espforge-emit`.

1. **Purify `Board` / `Device` / `Service` / `Resource` IR:**
   - Replace `Driver`'s `ty`, `new`, `args`, `factory_args`, `steps`, `async_*`, `dependencies`, and `ProtocolService`'s `ty`, `new`, `storage`, `config`, `config_fields`, `extra_args` with pure lowered data:
     - `tag: String`, `id: Ident`, `init: Init`, `pins: Vec<ClaimedAuxPin>` (`Pin`, `Direction`, `open_drain`, `level`, `pull`, `optional`), `attrs: BTreeMap<String, AttrValue>` (coerced explicit + defaulted values), `manifest: Option<String>`, `runtimes: RuntimeSupport`, `exclusive_crates: Vec<String>`.
   - Remove `Resource::codegen`, `Resource::bundled_codegen`, `Resource::bundled_binding`, and `Board::driver_dependencies()`.
2. **Move `resolve_package_paths` out of `Board` (`espforge-core/src/drivers.rs`):**
   Resolve relative `Dependency::path` entries on `Schema` (or into a `ManifestDeps` / resolved `Schema` copy passed to `espforge-emit`) before `check`/`generate`, rather than mutating `Board` instances.
3. **Move instantiation helpers out of `espforge-schema/src/syntax.rs` into `espforge-emit::instantiate`:**
   - Keep load-time `syn` validation (`substitute`, `step_call`, `is_step_receiver`, `uses_placeholder`) inside `espforge-schema`.
   - Move `TypeTemplate`, `MappedValue`, `ServiceExprTemplate`, `RustExpr::splice`, `Step` instantiation, `FactoryArg` pin rebuilding, and `Dependency` merging (`same_source`, `absorb`, `use_mode`, `DRIVER_DEPENDENCY_CONFLICT`) into `espforge-emit/src/instantiate/`.
4. **Structure `espforge-emit` as `instantiate` $\to$ `codegen`:**
   - `espforge-emit::instantiate(&board, &schema) -> Result<EmitPlan, EmitError>` fills **every** placeholder (`{size}`, `{address}`, `{bus_device}`, `{spi_device}`, `{receiver}`, `{pin:..}`, `{bind:..}`) in a single pass—eliminating half-spliced `__espforge_*` sentinels crossing crates.
   - `espforge-emit::codegen(&plan)` renders `EmitPlan` with `quote!`, `prettyplease`, and `toml_edit`.
   - Update `espforge-emit::generate_from_board` (accepting `&Schema` alongside `&Board` or via a `GenerateInput` struct) and update `espforge-emit/src/codegen/test_support.rs` to build pure `Board` fixtures without `RustPath::parse`.
5. **Gate:** `just gates` + `golden_projects -- --ignored` green (61/61 goldens byte-identical); `panic_budget` stays 0.

---

### Phase 3 — Replace Property Bags With Typed `ResourceKind` & `TransportBinding`
**Goal:** Eliminate `ResourceParam::Framing` and stringly `"spi_khz"`/`"cs_idle"` keys for core peripherals while keeping generic `Pool` support for `ledc`, `pcnt`, and external peripherals.

1. **Replace `Resource.pins`/`params` + `ResourceParam` in `resource.rs`:**
   ```rust
   pub enum ResourceKind {
       I2c { sda: ClaimedPin, scl: ClaimedPin, khz: u32 },
       Spi { sclk: ClaimedPin, mosi: ClaimedPin, miso: Option<ClaimedPin>, cs: Option<ClaimedPin>, khz: u32, mode: u8 },
       Uart { tx: ClaimedPin, rx: ClaimedPin, baud: u32, framing: Framing },
       Rmt { khz: u32, slots: Vec<SlotSpec> },
       Pool { params: BTreeMap<String, u32>, pins: BTreeMap<String, ClaimedPin>, slots: Vec<SlotSpec>, runtime_feature: Option<String> },
   }
   ```
   (And similarly `TransportBinding::{I2c, Spi, Uart, Rmt, Pool}` replacing `ResourceBinding::params`.)
2. **Keep `check_bus_gpio_declarations` and `check_unique_binding_params` generic** via small pure accessors (`Resource::claimed_pins() -> impl Iterator<Item = &ClaimedPin>`, `TransportBinding::unique_param("address")`).
3. **Update `espforge-emit` (`bus.rs`, `raw.rs`, `templates.rs`)** to read typed fields directly on core buses and `BTreeMap` values only for `Pool` / catalogue-driven buses, removing `Option`/`E1301` workarounds for fields the Rust type system now guarantees.
4. **Gate:** `just gates` + `golden_projects -- --ignored` green; **zero golden diffs**.

---

### Phase 4 — Extract `espforge-ir` Crate (Break `espforge-emit` $\to$ `espforge-elements`)
**Goal:** Make `espforge-elements` (lowering) and `espforge-emit` (codegen) independent siblings over a pure, minimal `espforge-ir` crate.

1. **Create `espforge-ir` workspace member (`Cargo.toml` matching workspace metadata & `[lints] workspace = true`):**
   - Move: `Meta`, `Console`, `Runtime`, `OtaMeta`, `FlashSize`, `LoggerConfig`, `LogLevel`, `ResolvedOptions`, `Board`, `LoweredBoard`, `ResourceGraph`, `ClaimedPin`, `Pin`, `PinUse`, `Direction`, `Owner`, `OwnerKind`, `Resource`, `ResourceKind`, `TransportBinding`, `SlotSpec`, `ReserveDecl`, `GpioDecl`, `Device`, `PinDevice`, `BusDevice`, `PinsDevice`, `RmtChannelDevice`, `Service`, `WifiStationService`, `ProtocolService`, `RuntimeSupport`, `Init`, `CsPolarity`, `Framing`, `Parity`, `StopBits`, `BusMode`, `ChipDef`/`chips`, `RESERVED_IDENTS`.
   - Keep `espforge-ir` free of `espf`, `syn`, `quote`, `proc-macro2`, `kdl`, `semver`, `linkme`, `anyhow`, `ureq`, and `espforge-elements`.
   - *(Note on `chips.kdl`: either keep `espforge-schema::chips` as a tiny dependency without `syn` or split `espforge_schema::chips` data so `espforge-ir` stays fast to compile and strictly data-only.)*
2. **Rewire workspace `Cargo.toml` dependencies:**
   - `espforge-elements` $\to$ `espforge-ir` (+ `espforge-schema`, `espf`, `espforge-diagnostics`, `linkme`).
   - `espforge-emit` $\to$ `espforge-ir` (+ `espforge-schema`, `espforge-diagnostics`, `esp-metadata-generated`, `syn`, `quote`, `prettyplease`, `toml_edit`) — **remove `espforge-elements`!**
   - `espforge` CLI $\to$ `espforge-ir` + `espforge-core` — **remove `espforge-elements`!**
   - `espforge-core` $\to$ `espforge-ir`, `espforge-elements`, `espforge-emit`, `espforge-schema`, `espf`, `espforge-diagnostics`.
3. **Update `espforge/tests/boundaries.rs` and `espforge/tests/panic_budget.rs`:**
   - Assert `espforge-emit` never depends on `espforge-elements` or `espf`.
   - Assert `espforge` CLI never depends on `espforge-elements`.
   - Assert `espforge-ir` never depends on `espf`, `syn`, `quote`, `linkme`, or `espforge-elements`, and keeps 0 production panic sites.
4. **Gate:** `just gates-slow` green; all 61 goldens byte-identical.

---

### Phase 5 — Retire `build.rs` Codegen & Unify Element Dispatch (`espforge-elements`)
**Goal:** Eliminate the dual `build.rs` + `dynamic_attrs` attribute framework and the dual `linkme` + `Session` element lookup.

1. **Retire `espforge-elements/build.rs` and `OUT_DIR/element_attrs.rs`:**
   - Move the build-script sanity checks (`load_all` on bundled KDL + `chips::load`) into `espforge-schema` unit tests (`cargo test -p espforge-schema`).
   - Convert the 7 remaining `HAND_WRITTEN` elements (`gpio`, `rmt`, `rmt_tx`, `rmt_rx`, `uart`, `wifi`, `wifi_station`) to read `dynamic_attrs::coerce(schema_element, node)` via small typed `TryFrom<&ValidatedAttrs<'_>>` extractors in each module (retaining compile-time enums like `uart::Parity`, `gpio::Direction`, `wifi_station::Auth`).
   - Delete `espforge-elements/build.rs` and `espforge-elements/src/attrs.rs` (moving `PinOrRef`, `Ref`, `Span`, `Spanned`, `Issue`, `unknown_attr`, `key_span_of` directly into `dynamic_attrs.rs`).
2. **Unify `Element` dispatch in `Session` (`schema.rs`):**
   - Pass `element_def: &'s espforge_schema::Element` directly into `Element::lower(&self, node, element_def, cx)` (eliminating every `cx.schema().element(tag)` re-lookup and its `E1301` "not in session schema" dead branch).
   - Unify `Session`'s 4 recipe `Vec`s (`pin_recipes`, `driver_recipes`, `service_recipes`, `peripheral_recipes`) into one dispatch table (`RecipeKind` or `BTreeMap<String, Box<dyn Element>>`) alongside `registry::elements()`.
3. **Gate:** `just gates-slow` green; `panic_budget` = 0 across all host crates; `espforge-elements` line count drops from ~16k to ~5–6k clean lowering lines.

---

### Phase 6 (Optional / Follow-Up) — Standardize Diagnostic Wording
**Goal:** Remove the remaining ~300 lines of per-tag `describe()` / `conflict_diagnostic()` string-matching glue (`devices/mod.rs`, `services/mod.rs`, `peripherals/recipe.rs::describe`, `element.rs::display(owner, slug)`).

- Intentionally decoupled from Phases 0–5 because unifying error strings changes `espforge` CLI diagnostic snapshot tests.
- Land only as a deliberate diagnostic-cleanup pass with updated snapshot expectations.

---

## 5. Verification Matrix & Invariants

| Gate | Command | Must Hold After Every Phase |
|---|---|---|
| **Fast lint & host** | `just check-fast` | `rustfmt` clean; `clippy` 0 errors |
| **Target compilation** | `just check-target` | `espforge-runtime` + `espforge-drivers` build on `riscv32` |
| **Workspace tests** | `cargo test --workspace` | All unit, `proptest`, manifest, and example `check` tests pass |
| **Boundaries** | `cargo test -p espforge --test boundaries` | Layer DAG intact; `espforge-ir` & `espforge-emit` exclusions enforced |
| **Panic budget** | `cargo test -p espforge --test panic_budget` | 0 production panic sites across `L0`–`L4` (including `espforge-ir`) |
| **Emit invariants** | `cargo test -p espforge --test emit_invariants` | 15/15 structural assertions pass; 0 `unsafe` in emitted code |
| **Golden parity** | `cargo test -p espforge --test golden_projects -- --ignored` | All 61 goldens byte-identical and compile on `riscv32` |
| **Negative / Archetypes** | `just gates-slow` | `compile_fail` + `generated_projects_compile` pass (run at Phase 2, 4, 5 close) |

---

## 6. Non-Goals & Guardrails

- **Do not create a separate `espforge-instantiate` crate** — template instantiation lives inside `espforge-emit` (`instantiate` $\to$ `codegen`).
- **Do not move `espforge-elements` `quote!` or `esp_hal` back in** — `boundaries.rs` keeps `espforge-elements` and `espforge-ir` at 0 `quote!` / 0 `esp_hal`.
- **Do not change `.espf` or `.kdl` user-facing syntax.**
- **Do not bump `version = "0.9.4"` or touch `.github/workflows/` (`AGENTS.md`).**
