`plan-espforge-ir.md` is a solid, well-scoped plan. It aligns closely with `architecture/internal/espforge-ir/philosophical-foundation.md` and `research/24-generalize-espforge-ir.md`, keeps `espforge-ir` as a zero-dependency leaf crate, avoids inventing a new crate or a heavy protocol framework, and breaks the migration into incremental, test-gated phases.

That said, checking the plan against the actual workspace code (`espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, `espforge-core`, `espforge`) turns up **five concrete technical issues**—two structural and three subtle edge cases—that will bite during implementation if not adjusted first.

---

### What Works Well in the Plan

1. **Right phase order.** Putting schema contracts first (Phase 1), then neutral `Value`s and removing IR protocol accessors (Phase 2), then removing source/target facts (Phase 3), then moving platform settings/execution mode (Phase 4) avoids circular dependencies and keeps every phase shippable.
2. **Eliminating hidden rules in `espforge-ir`.** Removing `Binding::{address, spi_config, cs_polarity, channel, direction, clk_divider, idle_level, carrier_ticks}` and `Node::{framing, khz, peripheral}` stops `espforge-ir` from silently encoding protocol defaults and conversions.
3. **Keeping `Direction` and `OptValue` in `espforge-ir` (D-9).** Both are pure shape/value types shared with `espforge-schema` without creating a dependency cycle.
4. **Renaming `Binding.class` → `Binding.capability` and removing `Section` & `Access`.** `Section` is already mostly redundant with `schema.element(&node.tag)` (`peripheral`, `driver`, `service_recipe`, `recipe`) + `node.stage`, and `Access` is not even read in `espforge-emit` today.

---

### Five Issues Found Against the Codebase

#### 1. Moving `<runtime>`, `<console>`, `<ota>`, `<logger>` into `ResolvedOptions` hits `<options defaults="false" />` and `<logger>` presence semantics (Phase 4.2 & D-5)
Look at `espforge-elements/src/options.rs` (`fill_defaults`, `apply_derived`) and how `Meta` is used across `espforge-core` and `espforge-emit`:

* **The `<options defaults="false" />` collision:** In `options.rs`, `fill_defaults` turns every `Kind::Bool` option `false` and leaves every non-bool option unset (`None`) when `<options defaults="false" />` is set. If `ota_rollback` (`Bool`, default `true`) or `ota_flash_size` / `logger_level` / `console` live in `espf.schema.kdl`'s `options` block, then `<options defaults="false" />` will silently disable OTA rollback or leave `console`/`runtime` missing.
* **The `apply_derived` / `--option` collision:** Today `options.rs::apply_derived` refuses user attempts to set `derived=#true` options (`<options embassy="true" />` → `E0306`), and `derived_flag` only computes `bool` values (`embassy`, `wifi`, `ota`). If `runtime`, `console`, `ota_flash_size`, `logger_level`, etc. are ordinary options in `espf.schema.kdl`, users could suddenly set them via `<options console="jtag-serial" />` or `--option logger_level=debug` unless you extend `derived` to non-bool options.
* **No `<logger>` vs. `<logger />`:** In `espforge-emit/src/codegen/{rust.rs, config.rs, cargo.rs}`, **omitting `<logger>`** (`meta.logger == None`) keeps `esp_println::logger::init_logger_from_env()`, whereas **writing `<logger />`** (`meta.logger == Some(default)`) emits `LOG_FILTERS` + `FilteredLogger`. Putting `logger_level` with default `"info"` in `ResolvedOptions` erases that distinction unless there is an explicit `logger` flag (and `logger_level` has no default when `<logger>` is absent).
* **`Overrides::apply_core` and `Summary`:** In `espforge-core/src/answers.rs`, `espforge-core/src/project.rs`, and `espforge/src/commands/answers.rs`, `Overrides` reads/mutates `Runtime` and `Console` before `resolve()`, and `Summary` returns `name`, `chip`, `runtime` for `--format json`.

**Fix for Phase 4.1–4.2:** Keep a lowering/pipeline struct (e.g., `ProjectSettings` / `CoreSettings` in `espforge-elements`, holding `Runtime`, `Console`, `OtaMeta`, `LoggerConfig`) for `core_from_section`, `Overrides::apply_core`, `resolve`, and `Summary`—or resolve them into `ResolvedOptions` in a dedicated pass *after* `fill_defaults`, separate from user-selectable `<options>`. Only the sealed `espforge_ir::Meta` shrinks to `{ name, description, chip }`.

---

#### 2. Moving `RESERVED_IDENTS` to `espforge-emit` splits target-name checking and breaks the Phase 1 pipeline invariant (Phase 3.6 & D-4)
Phase 3.6 proposes:
> "Move `RESERVED_IDENTS` out of the IR... Move the constant and the collision check to `espforge-emit/src/naming.rs`. Remove the check from `espforge-elements/src/element.rs`... Emission validates generated names before printing output and reports a user-facing target-name error with the neutral node id. `espforge-core` maps that error back to the source element..."

Look at what `espforge-elements` actually validates in `element.rs::checked_ident` and across `devices/` / `services/` / `peripherals/`:
* `is_rust_ident(&id.rust_name())` (`E0614` / `E0904` / `E0805` / `E0523`)
* `espforge-elements/src/keywords.rs::is_rust_keyword(&name)` (`Self`, `_`, `gen`, etc.)
* `name.starts_with("__")`
* `duplicate_of`: collides `my-led` and `my_led` within a section (`E0317`), and `__{NAME}_STORAGE` across sections.

Moving *only* `RESERVED_IDENTS` into `espforge-emit` leaves `keywords.rs`, `is_rust_ident`, and `rust_name()` collisions in `espforge-elements`—so `espforge-elements` isn't target-neutral anyway, while you re-introduce spec validation errors into `espforge-emit` (which `plan-seams.md` Phase 1 specifically removed so `pipeline::validate` owns 100% of `.espf` errors with spans!) and force `espforge-core` to reconstruct `E0623`/`E0807`/`E0908` diagnostics via a reverse id-to-span map.

**Fix for Phase 3.6:** Remove `RESERVED_IDENTS` from `espforge-ir`, **but put it in `espforge-elements/src/keywords.rs` (or `element.rs`)**, not `espforge-emit`. Because `espforge-emit` already has `espforge-elements` in `[dev-dependencies]`, `codegen/rust.rs::every_name_the_generated_code_binds_is_reserved` can continue verifying that every binding in `lib.rs` and `MainCtx` is present in `espforge_elements::RESERVED_IDENTS`, and all `.espf` id diagnostics stay inside `espforge-elements` with exact spans. (If a second target language ever arrives later, that is when `espforge-elements` would stop checking Rust identifiers.)

---

#### 3. Phase 1 blurs source attributes (`AttrDef`) with sealed IR contracts (`CapabilityDef`)
Phase 1.1–1.2 proposes building `CapabilityDef` / `AttributeDef` from existing KDL and covering I2C, SPI, UART, RMT, GPIO, slots, and service fields. However, the **source attribute schema** and the **sealed IR attribute schema** differ in several places in `seal.rs`:

| Domain | User `.espf` attribute (`AttrDef`) | Sealed `Node.params` / `Binding.params` key & type |
|---|---|---|
| `<spi>` / `<adxl345>` | `frequency="5000kHz"`, `mode="3"` | `spi_khz: Int`, `spi_mode: Int`, `cs_idle: Enum("High"\|"Low")`, `cs_polarity: Enum("ActiveHigh"\|"ActiveLow")` |
| `<rmt_tx>` | `carrier_hz="38000"`, `duty="50"` | `carrier_high: Int`, `carrier_low: Int` (ticks computed by `carrier_ticks`), `idle_level: Enum("Low"\|"High")`, `direction: Enum("tx"\|"rx")` |
| `<uart>` | `baud_rate="115200"`, `parity="none"`, `stop_bits="1"` | `baud: Int`, `parity: Enum`, `stop_bits: Enum` (note `baud` vs `baud_rate`!) |
| `<led>` / `<button>` | `pin="18"` or `gpio="$gpio18"` | `runtime: Text`, `active_low: Flag` / `pull_up: Flag` (pin moves to `Node.pins["pin"]`) |
| Execution mode (D-6) | `<runtime type="embassy" />` | `exec_mode: Enum("blocking"\|"async")` (never written as an `.espf` node attribute) |

Also note an ordering dependency in Phase 1 vs. Phase 2:
* Phase 1.1 puts `validate_value(capability, name, value)` with `ValueKind::{Int, Text, Flag, Enum, Bytes, List}` in `espforge-schema`, but `espforge_ir::Value` does not get `Enum` or `Bytes` until Phase 2.1.

**Fix for Phase 1:**
* Explicitly separate **source contracts** (already owned by `Element.attrs`, `DriverRecipe`, `PeripheralDecl`, `ServiceRecipe`) from **sealed node/binding contracts** (`CapabilityDef` describing the post-lowering `Node.params` / `Binding.params` keys and value kinds).
* Note that `peripherals.kdl`'s `device { ... }` block (`spi_khz`, `spi_mode`, `cs_idle`, `cs_polarity`, `channel`, `clk_divider`, `idle_level`, `carrier_high`, `carrier_low`, etc.) already models most of the binding contract!
* Either add `Value::Enum` / `Value::Bytes` at the start of Phase 2 before writing `validate_value(&Value)` in `espforge-schema`, or have Phase 1's `validate_value` take/test `CapabilityDef` against `ValueKind` first and wire `&espforge_ir::Value` in Phase 2.1.

---

#### 4. Removing `Section` and `NodeId.rust`: impact on `emit` tests and `overlay.rs`
Two small assumptions in the current codebase need explicit handling in Phase 3 & Phase 6:
* **Placeholder tags in `espforge-emit` tests:** In `espforge-emit/src/codegen/rust.rs` (`a_uart_device_builds_its_port_inside_devices`, `an_infallible_constructor_needs_no_error_mapping`, `a_composite_emits_a_field_per_part`, etc.), `test_support::device(...)` sets `device.tag = "ssd1306"` (or `"ili9341"`, `"hx711"`) so `schema.element(&node.tag)` resolves a `driver`, even when the test is exercising UART or a fake `"demo"` device. Once `Section` is removed, `emit/mod.rs::collect` and `cargo.rs` will rely completely on `schema.element(&node.tag)` (plus `node.tag` checks for `"gpio"`, `"wifi"`, `"wifi_station"`). Make sure `test_support.rs` uses valid schema tags matching the role under test (e.g., `"mhz19b"` for UART in `a_uart_device_...`) or a test `Schema`.
* **`overlay.rs` dashed-id lookup:** `espforge-emit/src/codegen/overlay.rs` has an explicit unit test (`a_device_pin_resolves_under_both_id_spellings`) verifying that `NodeId::new("red-led", "red_led")` resolves both `{{ red-led.pin }}` and `{{ red_led.pin }}`. When `NodeId.rust` is removed in Phase 3.3, `overlay.rs` should match `node.id.as_str() == name || naming::rust_ident(node.id.as_str()) == name` so that contract keeps passing.

---

#### 5. Minor cleanups to add to Phases 2–3
* **`PinLine.level` and `PinLine.pull` casing:** Today `espforge-ir/src/model.rs` stores `"High"` / `"Low"` and `"Up"` / `"Down"` / `"None"` on `PinLine` (set by `espforge-schema/src/driver.rs::Level::word()` / `Pull::word()`, which are PascalCase Rust `espforge_runtime::{Level, Pull}` variant names!). Converting those to lowercase canonical tokens (`"low"`, `"high"`, `"none"`, `"up"`, `"down"`) and mapping them in `emit/device.rs::line_from` finishes removing Rust spellings from `PinLine`.
* **`Written.crate_name` in `espforge-core/src/project.rs`:** When `Meta.crate_name` is removed in Phase 3.5, `espforge-core` (both `project.rs` and `answers.rs` / `espforge-elements/src/core.rs`) calls `crate_name`. Moving `crate_name()` to `espforge-emit::naming` works because `espforge-core` depends on `espforge-emit`, while `espforge-elements/src/core.rs` can drop `crate_name` completely.
* **Missing explicit `Node.tag` vs `Node::class()` note:** `emit/{bus,raw,templates}.rs` call `node.class()`, which is an alias for `&self.tag`. Worth deciding whether `Node::class()` stays as an alias or callers switch to `&node.tag`.

---

### Summary Verdict

The plan is ready to execute once you apply two small amendments:
1. **In Phase 3.6 (D-4):** Move `RESERVED_IDENTS` from `espforge-ir` to `espforge-elements` (not `espforge-emit`) so all `.espf` id validation and spans remain in lowering without adding a reverse-span lookup in `espforge-core`.
2. **In Phase 4.1–4.2 (D-5):** Keep `ProjectSettings` / `CoreSettings` (`Runtime`, `Console`, `OtaMeta`, `LoggerConfig`) for lowering, `Overrides`, and `Summary`, and keep `<logger>`'s presence flag distinct from `<options defaults="false" />` when projecting into `ResolvedOptions`.
3. **In Phase 1.1–1.2:** Explicitly distinguish sealed IR `CapabilityDef` attributes (`spi_khz`, `carrier_high`, `exec_mode`, `baud`) from source `.espf` `AttrDef`s, and align `validate_value` with Phase 2.1's `Value` update.
