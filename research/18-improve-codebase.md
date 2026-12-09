# `implement-poteto-principles.md`: Engineering Plan for `espforge`

**Baseline:** `espforge` workspace `0.9.4`  
**Purpose:** Apply Lauren ("poteto") Tan's 7-layer engineering hierarchy to `espforge`—moving correctness guarantees down the stack from prompts and prose into codebase shape, static analysis, property/differential/mutation testing, formal verification, deterministic runtime simulation, and tight agent feedback loops.

---

## 0. Current `espforge` Scorecard

`espforge` already follows several of these principles well, while leaving specific seams where AI agents (and human contributors) can introduce silent drift, broken codegen, or untested runtime paths.

| Layer | Already Strong in `espforge` | Concrete Gaps in `0.9.4` |
|---|---|---|
| **1. Codebase shape** | `ClaimedPin` private constructor (`model.rs`), transactional `ResourceGraph::checkpoint`/`rollback`, per-run `Session` (`schema.rs`), `syn`-checked templates (`syntax.rs`), per-instance `*Storage` in `espforge-runtime`, `SlotState` in `Deferred` | 4 parallel attribute validation paths (`core.rs`, `build.rs`, `dynamic_attrs.rs`, `pin.rs`); deprecated v1 `element` + `device_recipe` kept alongside v2; legacy aliases (`component!`, `async_device!`, stale `# components` comment in `helloworld`); `substitutions.rs` span offset bug; `pin_alias(...).leak()`; `Context` is `!Sync` (`RefCell` in `WifiStation` & `Clock`); duplicated `hex_byte` / `span_of` helpers; mixed landed/aspirational root `.md` plans |
| **2. Static analysis** | `no_static_storage_in_runtime` (`rust.rs`), `every_name_the_generated_code_binds_is_reserved`, `registry.rs` coherence tests, `codes.rs` range/uniqueness tests, `pin_caps` self-consistency tests | No `[workspace.lints]` or `clippy.toml` (`unwrap`/`expect`/`std` leaks unguarded in `runtime`/`drivers`); no `cargo fmt --check` or `cargo deny`; `core.rs` (`KNOWN_ATTRS`, `FlashSize`, `LogLevel`) not contract-tested against `espf.schema.kdl`; no compile-time check enforcing `espforge-emit` never depends on `espforge-runtime`; `https_client`/`wss_client` ignore `self.insecure` |
| **3. Testing** | Unit tests across crates, `golden_projects.rs`, `generated_projects_compile.rs`, `compile_fail.rs`, `offline_generation.rs`, `manifests.rs`, `equiv.rs` AST/TOML/JSON comparator | No `proptest` or fuzzing (`espf` parser/value, `syntax.rs`, `requirement.rs`, `fetch.rs` tar unpacking); no differential `proptest` (`generated::validate` ≡ `dynamic_attrs::validate`); no `cargo-mutants` runs; `testing/justfile` uses retired `examples get` command; `ws2812`/`ws2812_async` lack `diagram.json`; `rmt_tx` hangs in Wokwi |
| **4. Formal methods** | Draft specs in `research/01-statechart.md` and `research/16-drift-driver-manifest.md` | Zero checked-in, runnable Kani proofs, TLA+ models, or Alloy specs; `01-statechart.md` models a retired `manifest.json` drift flow instead of `.espforge/drivers.lock` + cache isolation |
| **5. Runtime** | Typed `DeviceError`, `OtaError`, `WsError`, `NtpError`, `FilteredLogger`, `AtomicU32` config cache on `SpiBus`, `SOURCE_DATE_EPOCH` in `espforge-runtime/build.rs` | Zero Deterministic Simulation Testing (DST) or record/replay harness for `espforge-runtime` services/drivers; `UartDevice::read_line` loops forever without timeout; `HttpsClient`/`WssClient` silently run unverified TLS even when `insecure="false"`; `SpiConfig::packed` lacks overflow assertions |
| **6. Feedback loop** | Pure `generate_from_board`, offline `check`/`gen`/`build`, `annotate-snippets` diagnostics with `Fix` | `.github/workflows/ci.yml` is `workflow_dispatch`-only (nothing runs on push/PR) and skips `clippy`, `compile_fail`, `generated_projects_compile`, and `riscv32imac`; `espforge check` skips `generate_from_board` / `overlay::render` / `Cargo.extra.toml` merge; `golden_projects` breaks on version bumps (`0.9.0` vs `0.9.4`); no `check --format json` or agent evals |
| **7. Agent judgment** | Clear architectural journey docs (`architecture/journey-*.md`) | Rules mixed across `README.md`, `research/*.md`, and root `*.md` plans instead of a slim, tool-enforced `AGENTS.md` reserved strictly for human/agent judgment |

---

## 1. Execution Sequence

Start with **Layer 6 (the CI and local feedback loop)** so every subsequent refactor has fast, automated verification, then harden **Layers 1 → 5 → 7** in dependency order:

1. **Phase A (Layer 6):** Fix CI triggers, baseline golden sync, fast `just` gates, and full in-memory `espforge check`.
2. **Phase B (Layer 1):** Clean codebase shape, unify attribute validation/coercion, retire v1/legacy footguns, fix spans and `Sync`.
3. **Phase C (Layer 2):** Lock boundaries with `clippy`, `fmt`, `cargo-deny`, structural crate checks, and `espforge-runtime` target matrix checks.
4. **Phase D (Layer 3):** Add `proptest`, differential `validate` oracle, mutation testing (`cargo-mutants`), and fix `testing/` + example Wokwi parity.
5. **Phase E (Layer 4):** Check in and CI-gate runnable Kani proofs, TLA+ specs, Alloy 6 models, and runtime `debug_assert!` contracts.
6. **Phase F (Layer 5):** Build host DST + record-and-replay suites for `espforge-runtime` & `espforge-drivers`, fix `insecure` TLS & `UartDevice` timeouts, and automate `esp-emu` / Wokwi smoke runs.
7. **Phase G (Layer 7):** Distill `AGENTS.md` and skills strictly to non-mechanizable judgment, backed by a lightweight agent eval suite.

---

## 2. Detailed Implementation Plan by Layer

### Layer 6 — The Feedback Loop (Do First)

*Make every check fast, hermetic, machine-readable, and automatically gated.*

#### 6.1 Fix `.github/workflows/ci.yml` and Baseline Hygiene
* **Enable automatic CI:** Add `on: [push, pull_request]` alongside `workflow_dispatch` in `.github/workflows/ci.yml`.
* **Cover all RISC-V targets & ignored compile gates:**
  * Run `cargo test --workspace` on every PR.
  * Run `cargo test -p espforge-elements --test manifests`.
  * Run `cargo test -p espforge --test offline_generation`.
  * Run `cargo test -p espforge --test compile_fail -- --ignored` and `generated_projects_compile -- --ignored` (with `CARGO_TARGET_DIR` cached, covering both `riscv32imc-unknown-none-elf` and `riscv32imac-unknown-none-elf` for `esp32c6`/`esp32h2`).
* **Fix golden version drift:** Update `justfile`'s `bump` recipe to fail or automatically run `UPDATE_GOLDENS=1 cargo test -p espforge --test golden_projects`, and re-bless `0.9.4` goldens immediately so `cargo test --workspace` is green at rest (resolving the `0.9.0` vs `0.9.4` failure noted in `plandriverfixes.md` §6).

#### 6.2 Make `espforge check` Honest and Complete
* **Current gap:** `espforge-core/src/project.rs::check` stops before `espforge_emit::generate_from_board`, forcing users and agents to run `gen` + `build` to catch `OverlayError`, `ChipError`, invalid `Cargo.extra.toml` TOML, or `DRIVER_DEPENDENCY_CONFLICT`.
* **Change:** Call `espforge_emit::generate_from_board(...)` in memory inside `project::check` (emitting zero files to disk), and check `board.driver_dependencies()` + `resolve_package_paths` there as well. Update the success line in `espforge/src/commands/check.rs` to reflect that spec, overlays, `Cargo.extra.toml`, and Rust/Cargo codegen were all verified.

#### 6.3 Tiered `justfile` Verification Loop
Add three canonical commands to `justfile` for agents and contributors:
* `just check-fast` (< 5s): `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and host unit tests (`espf`, `espforge-schema`, `espforge-diagnostics`, `espforge-elements`, `espforge-emit`, `espforge-core`).
* `just check-target` (< 30s): `cargo check -p espforge-runtime` and `espforge-drivers` across blocking, `embassy`, `wifi`, `ota`, `rmt`, and all bundled driver features on `riscv32imc-unknown-none-elf` and `riscv32imac-unknown-none-elf`.
* `just check-full`: `check-fast` + `check-target` + `golden_projects`, `generated_projects_compile`, `compile_fail`, `offline_generation`.

#### 6.4 Machine-Readable CLI Output (`--format json`)
* `espforge-diagnostics/src/lib.rs` already models `DiagCode`, `Severity`, `Span`, `Label`, and `Fix` independently of `to_human`.
* Expose `--format json` on `espforge check`, `espforge gen`, and `espforge doctor` (in `espforge/src/commands/`) so agents and editor tooling get exact byte spans, diagnostic codes, and structured `Fix` edits without scraping ANSI terminal output.

---

### Layer 1 — Codebase Shape (The Right Thing Is the Easy Thing)

*Eliminate split truths, legacy patterns that agents copy, and unrepresentable-state loopholes.*

#### 1.1 Unify Attribute Validation & Coercion (Kill the 4-Way Split)
Following `research/16-dynamic-vs-static-attrs.md` and `research/16-drift-driver-manifest.md`:
1. **Validate schema defaults at load time (`espforge-schema/src/lib.rs::parse_attr`):**
   * Enforce that `attr.default` parses cleanly as `Bool`, `U32` (within `range`), `Hex` (`u8`), `Pin` (`u8`), or `Choice` (member of `choices`) when the `.kdl` is loaded—matching `parse_option`. Make invalid defaults unrepresentable in `Schema`.
2. **Make `dynamic_attrs` return `ValidatedAttrs<'a>` (`espforge-elements/src/dynamic_attrs.rs`):**
   * Replace `validate(...) -> Result<(), Issue>` with `coerce(element, node) -> Result<ValidatedAttrs<'a>, Issue<'a>>`.
   * Check duplicate scalar attributes via `node.to_object()` (or key scan), reject empty strings on `PinOrRef` and `Ref`, and populate a typed `BTreeMap<&'a str, Spanned<CoercedValue<'a>>>` containing both explicit and defaulted values.
   * Pass `&ValidatedAttrs<'_>` into `devices/recipe.rs::lower_recipe` and `services/recipe.rs::ServiceRecipeElement::lower`, eliminating `.parse::<u8>().unwrap_or(0)` fallbacks and duplicate string parsing.
3. **Restrict `espforge-elements/build.rs` to hand-written elements only:**
   * Generate `Attrs` structs strictly for the 9 hand-written elements (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `wifi`, `rmt_tx`, `rmt_rx`, `wifi_station`) and remove recipe tags from `build.rs` (deleting `generated::validate`). All recipe-driven elements (`device_recipe`, `service_recipe`, external drivers) go through one `dynamic_attrs::coerce` path.
4. **Route `PinRecipeElement` (`espforge-elements/src/devices/pin.rs`) through `dynamic_attrs::coerce`** so `<led>` and `<button>` share the same attribute validation, duplicate-key checks, and error wording as every other recipe element.

#### 1.2 Retire Deprecated V1 Formats and Legacy Aliases
Agents copy whatever exists in the repo. Clean out obsolete compatibility shims on a scheduled deprecation boundary:
* **Delete `Format::V1` (`espforge-schema/src/lib.rs`, `testing/fixtures/schema-v1/`):** Remove `parse_device_recipe`, `parse_package`, `parse_expose`, `Driver.package`, `Driver.expose`, and `Driver.deps` once all fixtures use v2 `driver` + `dependency`. Keep `BusDevice::emit`'s error mapping keyed on `driver.feature.is_empty()` instead of `driver.package.is_some()`.
* **Remove legacy macro aliases (`espforge-emit/src/codegen/rust.rs`):** Drop `macro_rules! component!` and `macro_rules! async_device!` (leaving `device!`, `service!`, `signal!` as the single canonical surface) after updating any remaining references.
* **Clean stale examples and root docs:**
  * Remove the obsolete `ESPF FILE FORMAT` appendix mentioning `# components` from `espforge-examples/src/examples/01.Basics/helloworld/example.espf.txt`.
  * Archive or remove landed/superseded root planning files (`driverfixes.md`, `drivergaps.md`, `driverglue.md`, `plandriverfixes.md`, `planrmt.md`) into `architecture/history/` or close them out so agents never treat unimplemented proposals in root `.md` files as current behavior.
  * Sync `README.md`'s example table with `espforge-examples`.

#### 1.3 Fix Type & Memory Hygiene Bugs
* **Fix `env:NAME` span corruption (`espf/src/context.rs`, `espforge-core/src/substitutions.rs`):**
  * Add `pub val_len: usize` (or `pub val_span: Range<usize>`) to `TagAttribute` recording the original source slice `[val_offset .. val_offset + orig_len]` separately from the resolved `Cow<'a, str>` string. Update `espf::diag::attr_span` and `espforge_elements::attrs::span_of` to use `val_span`, preventing out-of-bounds/overrunning spans when `substitutions.env` expands `"env:X"` to a longer string.
* **Remove `.leak()` (`espforge-schema/src/driver.rs`):** Replace `allowed.push(pin_alias(pin.name.as_str()).leak())` in `parse_constructor` with `Vec<String>` so repeated manifest loads never leak memory.
* **Deduplicate shared utilities:**
  * Extract one `parse_hex_byte(text: &str) -> Option<u8>` helper in `espforge-schema` (removing the 4 copies in `espforge-schema/src/lib.rs`, `espforge-elements/build.rs`, `dynamic_attrs.rs`, and `devices/recipe.rs`).
  * Extract one `attr_val_span(node, attr)` in `espf/src/diag.rs` (removing identical `span_of` functions in `devices/mod.rs`, `services/mod.rs`, and `services/wifi_station.rs`).
* **Make `Context` genuinely `Sync` (`espforge-runtime`):**
  * Replace `RefCell` in `WifiStation::runner` (`espforge-runtime/src/hw/wifi.rs`) and `Clock::anchor` (`espforge-runtime/src/clock.rs`) with `critical_section::Mutex<RefCell<...>>`, matching `I2cBus`, `SpiBus`, and `OtaStorage`.
* **Box `Driver` inside `Device::Bus` (`espforge-elements/src/model.rs`):** Box `Driver` (or `BusDevice`) to fix the `592` vs `168` byte `large_enum_variant` imbalance noted in `model.rs`.
* **Fix `SpiConfig` bit packing (`espforge-runtime/src/hw/spi.rs`):** Enforce a validated range on `khz` (e.g., `khz < (1 << 28)`) or split `(AtomicU32, AtomicU8)` so `packed(config)` can never alias `NO_CONFIG = u32::MAX`.

#### 1.4 Consolidate Chip Capabilities (`espforge-elements/src/chips.rs`)
* Unify the scattered chip tables (`chips.rs`, `pin_caps.rs`, `codegen/wokwi.rs`, `espforge/src/commands/doctor.rs`) behind one `ChipDef` registry in `espforge-elements/src/chips.rs`, so adding a chip updates one place and compiler exhaustiveness guards `doctor` and `wokwi` automatically.
* Fix `uart_instances("esp32s2")` (2 UARTs, not 3) and `peripherals/spi.rs` `SPI3` support where silicon allows it.

---

### Layer 2 — Static Analysis (Catch Problems Before Anything Runs)

*Turn architectural boundaries, `no_std` safety, and schema-to-code alignment into fast compile-time/lint errors.*

#### 2.1 Workspace `clippy` & `rustfmt` Enforcement
Add `[workspace.lints]` to root `Cargo.toml` and crate-specific `clippy.toml` files:
* **Workspace-wide (`espforge` crates):**
  * `rustfmt` enforced in CI (`cargo fmt --all -- --check`).
  * `clippy::all`, `clippy::dbg_macro = "deny"`, `clippy::todo = "deny"`, `clippy::large_enum_variant = "deny"`.
* **Library crates (`espforge-core`, `espforge-elements`, `espforge-emit`, `espforge-schema`, `espf`, `espforge-diagnostics`):**
  * Deny `clippy::print_stdout`, `clippy::print_stderr`, `clippy::exit` via `clippy.toml` `disallowed-macros` so the library-never-prints/never-exits contract is mechanically enforced (not just a doc comment in `espforge-core/src/lib.rs`).
* **Embedded crates (`espforge-runtime`, `espforge-drivers`):**
  * Deny `clippy::unwrap_used`, `clippy::panic`, `clippy::indexing_slicing` (except inside `#[cfg(test)]`), and disallow `std::*` types via `clippy.toml` `disallowed-types` so bare-metal crates cannot panic unexpectedly or break `no_std`.

#### 2.2 Crate Dependency & Boundary Guards
Add `cargo-deny` (`deny.toml`) and a lightweight `cargo test` / `xtask` boundary check:
* Enforce in `deny.toml` / `xtask`:
  * `espforge-schema` and `espf` never depend on `espforge-elements`, `espforge-emit`, or `espforge-runtime`.
  * `espforge-emit` never depends on `espforge-runtime` (currently only a comment in `espforge-emit/src/lib.rs`).
  * `espforge-elements` contains zero driver crate strings (`ssd1306`, `sht3x`, `bme680`, `ili9341`, etc.)—enforcing the `research/14-gardening-espforge-elements.txt` boundary.
  * `espforge-core` / `espforge-emit` / `espforge-elements` never link `ureq` inside `check`, `gen`, or `build` code paths (`fetch` isolated behind `driver add|update|verify`).

#### 2.3 Structural & Schema-Drift Static Checks
Add compile/unit gates in `espforge-elements` and `espforge-examples`:
* **`core.rs` ↔ `espf.schema.kdl` contract test:** Assert `KNOWN_ATTRS`, `FlashSize`, `LogLevel`, and `INHERIT_CHOICES` in `espforge-elements/src/core.rs` match `espf.schema.kdl` verbatim (`research/16-drift-driver-manifest.md`).
* **`examples` ↔ `check` & `overlay` lint:** Test every directory in `espforge-examples/src/examples/`:
  * `example.espf.txt` passes `project::check` (with all overlay files, `diagram.json` placeholders, and `app/rust/app.rs` verified),
  * No example contains retired terms (`# components`, `component!`),
  * Every example in `espforge-examples` compiles its `app.rs` against the emitted project for every `(chip, runtime)` pair listed in its `example.toml`.
* **Dead code & unused exports:** Run `RUSTFLAGS="-D dead_code -D unused_imports -D unreachable_pub"` in CI on workspace host crates.
* **Lock `hold_runtime_resources` against `main.rs`:** Extend `every_name_the_generated_code_binds_is_reserved` (`espforge-emit/src/codegen/rust.rs`) to also verify that every peripheral moved in `main()` (`UART0`, `USB_DEVICE` when `Console::JtagSerial`, `FLASH` when `ota`, `TIMG0`, `FROM_CPU_INTR0`, `WIFI`) is recorded by `hold_runtime_resources` (`espforge-elements/src/lower.rs`).

---

### Layer 3 — Testing (Behavior on Examples, Property, Differential, Mutation)

*Shift from happy-path unit tests to behavior-checking, randomized properties, differential oracles, and mutation testing.*

#### 3.1 Property-Based Testing (`proptest`) & Fuzzing
Add `proptest` dev-dependencies to `espf`, `espforge-schema`, `espforge-core`, and `espforge-elements`:
* **`espf` (`parser.rs`, `value.rs`, `diag.rs`):**
  * Panic-freedom on arbitrary UTF-8 inputs (`parse_espf`, `to_human`).
  * Span validity invariant: every `Diagnostic::primary`, `Label::span`, and `TagAttribute` span satisfies `start <= end && end <= src.len()` and aligns to valid UTF-8 char boundaries.
  * Value assembly invariant: `assemble` never drops a key silently; mixing `=` and `+=` or scalar and dotted object always yields `Err` with `VALUE_KEY_KIND`.
* **`espforge-schema` (`syntax.rs`, `requirement.rs`):**
  * `substitute` / `TypeTemplate::fill` / `RustExpr::splice` never panic on unbalanced braces, escaped quotes inside string literals, or nested sentinel names, and always produce valid `syn` ASTs when inputs are valid.
  * `requirement::overlap` symmetry (`overlap(a, b) == overlap(b, a)`), reflexivity (`overlap(a, a)` for valid `VersionReq`), and `stricter` bounds (`overlap(stricter(a, b), a) && overlap(stricter(a, b), b)`).
* **`espforge-core::fetch` (`extract_archive`, `payload_hash`):**
  * Property/fuzz tests generating malformed/hostile tar archives (`..` path traversal, absolute paths, symlinks, hardlinks, >`EXTRACT_ENTRIES`, >`EXTRACT_CAP`) and proving `extract_archive` always returns `DRIVER_ARCHIVE_UNSAFE` without touching anything outside `dest`.

#### 3.2 Differential Oracle Tests
* **Validator equivalence (`generated::validate` vs `dynamic_attrs::coerce`):** Until `build.rs` recipe generation is fully retired in Phase B, run a `proptest` oracle generating arbitrary `ParsedNode`s across every schema element and asserting identical `(Ok | Issue::{Missing, Invalid, Unknown})` outcomes (`research/16-drift-driver-manifest.md` §2).
* **v1 vs v2 migration equivalence:** Keep `espforge-elements/tests/manifests.rs` comparing migrated manifests against original recipes for as long as `migrate` is supported.
* **AST/TOML/JSON equivalence (`espforge-emit/src/codegen/equiv.rs`):** Use `same_rust` / `same_toml` / `same_json` for behavioral refactor tests so formatting changes don't mask semantic bugs or create false failures.

#### 3.3 Fix Broken Examples & Integration Harness (`testing/`)
* **Fix `testing/justfile`:** Replace retired `espforge examples get` with `espforge new --example ...` / `espforge gen --example ...`, and expand `testing/test_*.py` beyond `helloworld` to cover `blink`, `button`, `i2c_example`, `spi_example`, `uart_example`, `rmt_tx`, `local-driver`, and `ws2812`.
* **Fix RMT / WS2812 Wokwi gaps (`rmtproblem.md`):**
  * Add `diagram.json` (`wokwi-neopixel` wired to GPIO 8) to `06.Displays/ws2812` and `ws2812_async`.
  * Fix `04.Communication/rmt_tx` and `rmt_tx_async` for Wokwi (either attach a Wokwi custom chip `uartwire` matching `peripherals/rmt-hello/parts/uartwire`, or switch the Wokwi loopback to `<rmt_tx>` → `<rmt_rx>` with a `wokwi-logic-analyzer`).
* **Contract tests for `compile_fail.rs`:** Add explicit `compile_fail` cases for every safety rule (`RefCell` / non-`Send` across `.await`, invalid `device!` IDs, wrong runtime `setup` signature, `init="deferred"` misuse).

#### 3.4 Mutation Testing (`cargo-mutants`)
Run `cargo mutants` in CI (nightly/weekly schedule or per-crate PR check) on pure logic-heavy modules where weak assertions hide:
* `espf/src/value.rs` & `espf/src/parser.rs`
* `espforge-schema/src/requirement.rs` & `espforge-schema/src/driver.rs`
* `espforge-elements/src/options.rs`, `espforge-elements/src/lower.rs`, `espforge-elements/src/rmt.rs`
* `espforge-core/src/drivers.rs` & `espforge-core/src/substitutions.rs`
* Target >85% mutation kill rate on all diagnostic emission branches and lockfile verification paths.

---

### Layer 4 — Formal Methods (Prove Behavior on All Inputs)

*Prove critical invariants over all inputs—especially resource allocation, lockfile trust boundaries, clock/timing math, and attribute coercion.*

Check runnable specs into a top-level `formal/` directory and `#[cfg(kani)]` modules, verified via CI:

#### 4.1 Kani Bounded Model Checking (`#[cfg(kani)]`)
1. **`espforge-elements` (`attrs` & `dynamic_attrs`):**
   * `hex_coercion_has_no_drift`, `ranged_u32_coercion_has_no_drift`, `bool_coercion_has_no_drift` over arbitrary bounded ASCII strings and arbitrary `(low, high)` bounds (`research/16-drift-driver-manifest.md` §3A).
2. **`espforge-runtime/src/clock.rs`:**
   * Prove `UnixTime::as_micros` / `from_micros` roundtrip without panic for all representable timestamps.
   * Prove `Anchor::advance` returns `Err(ClockError::Overflow)` cleanly (never panicking or wrapping silently) for all `u64` readings, including `now_micros < at_micros` and `2036` / `2038` / `2172` era boundaries.
   * Prove `era_for(era_start_unix(e)) == e` for `e in 0..=2`.
3. **`espforge-drivers/src/ws2812.rs` & `espforge-elements/src/rmt.rs`:**
   * Prove `ws2812::timings(clock_hz)` never panics or divides by zero for any `clock_hz: u32`, and always produces ticks in `1..=0x7fff`.
   * Prove `ws2812::encode` never panics or indexes out of bounds for any `pixels.len() <= MAX_PIXELS` and always terminates the slice with `PulseCode::end_marker()`.
   * Prove `rmt::carrier_ticks` never panics or overflows for any `(source_khz: u32, clk_divider: u8, carrier_hz: u32, duty: u8)`.

#### 4.2 TLA+ Specifications (`formal/tla/`)
1. **`ResourceTransactions.tla`** (replacing the draft in `research/01-statechart.md`):
   * Model `ResourceGraph` (`pins`, `peripherals`, `held`, `buses`, `undo` journal), `checkpoint`/`rollback`, `allocate_rmt_channel` (including `esp32` shared TX/RX pool vs `esp32c3` disjoint pools), `check_bus_modes`, and `check_exclusive_driver_modes`.
   * Verify:
     * **Exclusivity:** Two committed owners never hold the same pin, peripheral, or RMT channel.
     * **Direction safety:** `Input` and `Output` never coexist on one pin.
     * **Rollback completeness:** A failed multi-step element (`i2c`, `spi`, `uart`, `rmt_tx`, `ili9341`) leaves `ResourceGraph` state identical to its pre-element checkpoint.
     * **Runtime exclusivity:** No lowered element ever claims a `held` resource (`UART0`, `TIMG0.timer0`, `FROM_CPU_INTR0`, `FLASH`).
2. **`DriverLockCache.tla`:**
   * Model `.espforge/drivers.lock` (`v2`), `$XDG_CACHE_HOME/espforge/drivers/<tag>/<version>/`, and `check`/`gen`/`driver add`/`update`/`remove --prune-cache`.
   * Verify:
     * Offline `check`/`gen` never load a cached manifest outside `cache_root` or unpinned by the active project's lock.
     * `record_merged` preserves cached entries when a spec temporarily omits `<driver />`.
     * Any manifest or payload hash mismatch halts before codegen (`DRIVER_LOCK_STALE`).
3. **`ConfiguredSpiAndDeferred.tla`:**
   * Model `ConfiguredAsyncSpiDevice` tasks contending on `AsyncSpiBus` (`applied` atomic cache + `Mutex` + CS level) and `Deferred`/`AsyncDeferred` (`Pending` → `Ready` | `Failed`).
   * Verify:
     * No task ever observes CS asserted while the bus holds another task's `(khz, mode)`.
     * `Deferred::init()` invokes the underlying `DeferredInit` factory at most once, even across retries after failure.

#### 4.3 Alloy 6 Specification (`formal/alloy/AttrNoDrift.als`)
* Commit the `EspforgeAttrNoDrift` Alloy 6 model from `research/16-drift-driver-manifest.md` §3B and run it in CI to verify `StaticMatchesDynamic` and `LoweringNeverReceivesInvalidDefault` whenever `espforge-schema` or `dynamic_attrs.rs` changes.

#### 4.4 Design-by-Contract (`debug_assert!`)
* Add explicit `debug_assert!` invariants in `espforge-elements/src/bus_emit.rs` (`device_once` runs before every channel move), `espforge-runtime/src/hw/spi.rs` (`khz < (1 << 28)` before packing), and `espforge-runtime/src/deferred.rs` (`SlotState` transitions).

---

### Layer 5 — Runtime (Production Behavior, DST, Record & Replay, Observability)

*Test real firmware execution paths deterministically on the host and in emulation.*

#### 5.1 Deterministic Simulation Testing (DST) for `espforge-runtime` and `espforge-drivers`
Because `espforge-runtime` services and `espforge-drivers` talk over `embedded-hal`, `embedded-hal-async`, `embedded-io`, `embedded-io-async`, and `embassy-time`, build a host DST crate/module (`espforge-runtime/tests/dst.rs` and `espforge-drivers/tests/dst.rs`):
* **Simulated Hardware & Network Environment:**
  * Seeded PRNG driving a deterministic cooperative task executor (polling multiple `Future`s in adversarial interleavings, like the hand-polled test in `deferred.rs`).
  * Simulated virtual clock advancing deterministically across `2036` / `2038` NTP era rollovers (`NtpClient` + `Clock`).
  * Fault-injecting mock `I2c` / `SpiDevice` / `TcpSocket` / `UdpSocket` (simulating I2C NACKs mid-frame, SPI clock reconfiguration races, partial TCP reads, fragmented WebSocket frames, TLS close errors, DNS timeouts, CRC-8 bit flips on `Scd4x`).
* **Record-and-Replay Bus Traces:**
  * Capture real/Wokwi I2C, SPI, and UART byte logs (from `esp-emu` / Wokwi custom chips) as compact JSON/binary traces under `testing/traces/` and replay them in host unit tests against `Scd4x`, `Adxl345`, `AsyncAdxl345`, `Ssd1306Display`, `HttpClient`, `WsClient`, and `NtpClient`.

#### 5.2 Fix Runtime Production Defects
* **Enforce TLS verification posture (`espforge-runtime/src/services/https_client.rs`, `wss_client.rs`):**
  * Currently `HttpsClient` and `WssClient` ignore `self.insecure` and always pass `UnsecureProvider`. Either implement certificate verification via `embedded-tls`'s verifier + trust store when `insecure == false`, or **refuse** `insecure="false"` at lowering (`E0805`) until verification is implemented so firmware never silently skips TLS auth.
* **Bound `UartDevice::read_line` (`espforge-runtime/src/hw/uart.rs`):**
  * Add `read_line_timeout(&self, buf: &mut [u8], timeout_ms: u32)` (or configure a timeout on `<uart>` / `UartConfig`) so a disconnected serial peer returns a recoverable `UartError::Timeout` instead of wedging `forever()`.
* **Keep `ConfiguredSpiDevice` ordering verifiable:**
  * Add a host/mock test (over a mock `SpiBus` + mock `Output` pin) recording an event trace `[Configure(mode, khz), AssertCs, Transfer, DeassertCs]` to permanently pin the Phase 0 SPI glitch invariant.

#### 5.3 Emulation & Headless Wokwi CI Smoke Runs
* Wire `testing/` (`esp-emu` / `pytest-embedded` and optional headless `wokwi-cli`) into a scheduled or manual CI job running compiled `.bin`/`.elf` images for core examples (`helloworld`, `blink`, `button`, `i2c_example`, `spi_example`, `spi_multi`, `rmt_tx`, `ws2812`, `local-driver`) and asserting serial log markers (`Hello World!`, `ADXL345`, `fixture reading 0`).

---

### Layer 7 — Agent Judgment (Only for Things No Tool Above Can Decide)

*Shrink prose rules to zero duplication with the compiler/linters; keep only judgment, taste, and eval-verified workflows.*

#### 7.1 Create a Minimal, Non-Redundant `AGENTS.md`
Do **not** put rules in `AGENTS.md` that Layers 1–6 already enforce (e.g., "don't put `static` in `espforge-runtime`", "remember to add `RESERVED_IDENTS`", "check `no_std`", "format with rustfmt", "use `# devices` not `# components`"). Tools already reject those.

Limit `AGENTS.md` (and any Claude/OpenCode skills) strictly to **judgment calls**:
1. **The `.espf` vs. `src/app.rs` boundary:** Hardware topology, bus wiring, and build config belong in `.espf`; application loops, state machines, and protocol logic belong in `src/app.rs`.
2. **Where a driver belongs:** Use a pure `format_version 2` `.kdl` manifest (`dependency` + `codegen`) first; use `espforge-drivers` glue only for private typestates/builders that `syn`-checked KDL cannot express; never add per-part Rust logic to `espforge-elements`.
3. **Electrical & PCB judgment:** Remind authors/agents to verify external pull-ups on `open_drain` / `1-Wire`, check voltage levels (3.3V), and inspect strapping pin warnings (`W0520`) against the target devkit schematic.
4. **Diagnostic & UX craft:** When adding a new error, write a clear `label` explaining *how to fix it* (remedy) and include a `compile_fail` or lowering test.
5. **Golden diff discipline:** Never run `UPDATE_GOLDENS=1` blindly; inspect semantic changes with `equiv.rs` and commit golden updates separately with a stated reason.

#### 7.2 Add an Agent Eval Suite (Closed Loop on `AGENTS.md` & Docs)
Under `testing/evals/` (run manually or on doc/schema releases), maintain 5–8 reproducible tasks testing whether an agent given only the repo's `docs/` + `AGENTS.md` + `espforge` CLI can:
1. Author a valid multi-device `.espf` + `src/app.rs` (e.g., embassy + Wi-Fi + I2C sensor) that passes `espforge check` and `cargo build` on the first or second turn.
2. Author a valid `format_version 2` external `.kdl` driver manifest for an `embedded-hal 1.0` sensor (passing `espforge driver add --dry-run` + `espforge build`).
3. Diagnose and fix a planted pin conflict, strapping warning, or `DRIVER_LOCK_STALE` error using `--format json` diagnostics.

Prune any rule in `AGENTS.md` or `docs/` that fails an eval or duplicates a compiler error.

---

## 3. Verification Gate Matrix

Every milestone lands only when its layer's automated gates are green:

| Layer | Gate Command / Artifact | Frequency |
|---|---|---|
| **Layer 6 (CI/Loop)** | `just check-fast` + `espforge check --format json` | Every edit (< 5s) |
| **Layer 1 & 2 (Shape/Static)** | `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check`, `cargo test -p espforge-elements --test manifests` | Every PR |
| **Layer 3 (Testing)** | `cargo test --workspace` (incl. `proptest` + differential `validate` oracle), `golden_projects`, `generated_projects_compile`, `compile_fail`, `offline_generation` | Every PR |
| **Layer 3 (Mutation)** | `cargo mutants -p espf -p espforge-schema -p espforge-elements -p espforge-core` | Weekly / pre-release |
| **Layer 4 (Formal)** | `cargo kani -p espforge-elements -p espforge-runtime -p espforge-drivers`, TLC (`formal/tla/*.tla`), Alloy 6 (`formal/alloy/*.als`) | On schema / model / runtime PRs |
| **Layer 5 (Runtime/DST)** | Host DST suites (`espforge-runtime --test dst`), `esp-emu` / Wokwi smoke suite (`testing/justfile`) | Every PR (host DST) / Release (emu) |
| **Layer 7 (Judgment)** | `testing/evals/` agent benchmark + `git diff --exit-code` | Doc / `AGENTS.md` changes & releases |
