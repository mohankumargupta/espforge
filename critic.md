*(Note: there is no `plan-overhaul-rewrite.md` in the repository; this review evaluates **`plan-orthogonal-rewrite.md`**—together with its underlying `research/21-overhaul.md` and `research/21-espforgeemit.md`—against the actual codebase.)*

`plan-orthogonal-rewrite.md` has a solid instinct in its early phases (**P0** and **P1** target real, verified bugs and messy functions), but **P2–P7** contain significant factual mismatches with the current tree and introduce several architectural regressions.

---

### 1. Stale Baseline & Contradictions Inside the Plan

Several sections of `plan-orthogonal-rewrite.md` (§1, §2, §6 P7) copy-pasted pre-rewrite audit numbers from `rewrite-solidcraft-principles.md` even though Phases B–H of that earlier plan have already landed in `0.9.4`:

* **Panic budget & `unsafe` counts:** §1 lists `78` production panic sites, `154` `unsafe` blocks, and `154` `clone_unchecked` / `238` `registry.peripherals` occurrences in emitted code. In the actual tree:
  * `espforge-elements/src/resource.rs` already moved `require_*` behind `#[cfg(test)]` and `espforge-elements/src/element.rs` / `espforge-emit/src/codegen/emit/mod.rs` report `E1301` (`codes::INTERNAL`) and `EmitCx::bug(...)`. Production panic sites are already **0**.
  * `espforge-emit/src/codegen/rust.rs` already destructures `esp_hal::peripherals::Peripherals` by value (`Devices::new(#(#handles),*)`); `PeripheralRegistry` and `clone_unchecked` are already **0**.
* **`--format json` and `chips.kdl`:** §1 claims `--format json` does not exist and chips are served only from `chips.rs`. Both already exist in `espforge/src/commands/json.rs` and `espforge-schema/src/chips.kdl` + `espforge-schema/src/chips.rs`.
* **`esp_hal` in `peripherals.kdl`:** Phase 7.1 asks to inspect `peripherals.kdl` for `esp_hal` paths, and `21-espforgeemit.md` worries about `esp_hal` there. In reality, `espforge-schema/src/peripherals.kdl` already spells **only** `espforge_runtime::*` (`LedcControllerStorage`, `pcnt_block`, `Frequency`, `SpiMode`, `output_pin`), with zero `esp_hal` occurrences.

---

### 2. Weaknesses in the Proposed Phases

#### A. Phase 2 (`ResourceKind` & `TransportBinding`) Reintroduces Class Coupling
Phase 2 proposes replacing `Resource`'s `pins`/`params` maps and `ResourceBinding` with:
```rust
pub enum ResourceKind { I2c { .. }, Spi { .. }, Uart { .. }, Rmt { .. }, Pool { .. } }
pub enum TransportBinding { I2c { address: u8 }, Spi { cs: Option<u8> }, Uart, Rmt { channel: u8 }, Pool { slot: u32 } }
```
* **Breaks `peripherals.kdl` genericity:** Today, `espforge-elements/src/peripherals/recipe.rs` and `espforge-emit/src/codegen/emit/templates.rs` handle `i2c`, `spi`, `ledc`, and `pcnt` generically without knowing any tag name. Turning `I2c` and `Spi` into hard-typed `ResourceKind` struct variants forces `peripherals/recipe.rs` to pattern-match `"i2c"` and `"spi"` to construct them, and forces `templates.rs` to translate struct fields back into `{pin:sda}`, `{pin:miso}`, `{bind:cs}`, `{bind:spi_khz}`, `{bind:cs_polarity}`—recreating the exact per-bus coupling `planperipherals.md` eliminated.
* **Lossy IR sketch:** The proposed `TransportBinding` drops `ClaimedPin` (proving `cs` and `rmt` pins were claimed), `spi_khz`, `spi_mode`, `cs_polarity`, `RmtDirection`, `clk_divider`, `idle_level`, `Carrier`, and `Pool`'s `pin`/`params` (`duty` on `pwm_led`). If you only want to eliminate `ResourceParam::Framing` (the one single-class variant), keeping `Uart` and `Rmt` typed while keeping catalogue peripherals (`i2c`, `spi`, `ledc`, `pcnt`) uniform avoids regressing `peripherals/recipe.rs`.

#### B. Phase 3 (`instantiate` in `espforge-emit`) Breaks Spans, `Board` Lifetimes, and `drivers.lock`
Moving `TypeTemplate`, `MappedValue`, `Step`, `FactoryArg`, `ServiceExprTemplate`, and `Dependency` merging out of `espforge-elements` / `espforge-schema` into `espforge-emit` creates four concrete issues:
1. **Loss of located diagnostics & `pipeline::validate` coverage:** Today, `devices/recipe.rs` and `services/recipe.rs` resolve maps, addresses, and expressions during lowering, reporting failures with `node_span(node)` / `attr_val_span` as `Vec<Diagnostic>`. Moving that to `espforge-emit::instantiate` loses attribute spans (since `Board` only keeps spans on `Ident`) and bypasses `espforge_core::pipeline::validate` callers.
   *(Related existing bug worth fixing directly: in `espforge-emit/src/codegen/cargo.rs`, `board.driver_dependencies().map_err(anyhow::Error::msg)?` is not matched by `espforge-core/src/project.rs::overlay_error`, so `DRIVER_DEPENDENCY_CONFLICT` currently surfaces as `ProjectError::Internal` / exit code `2` instead of `User` / exit code `1`.)*
2. **Lifetime mismatch on `Driver::attrs` (P3.1):** The plan says `Driver::attrs: BTreeMap<String, AttrValue>` should *"reuse the `dynamic_attrs` output type"*. However, `dynamic_attrs::CoercedValue<'a>` borrows `&'a str` from `ParsedNode`, whereas `Board` and `Driver` are `'static` owned IR. Reusing it either forces a lifetime `'a` onto `Board` across all crates or requires introducing a separate owned `AttrValue` enum.
3. **`compose` and multi-transport state:** In `devices/recipe.rs`, `Bindings` maps composite attributes (`from="touch_cs"`, `value="deferred"`) onto each composed part's attributes, and multi-transport lowering selects one `DriverRecipe` from `element_recipe.transports` by bus kind. Unless `Driver` explicitly stores which transport was selected and materializes each composed part's own resolved attributes, `espforge-emit::instantiate` would have to re-run transport selection and `Bindings`. Additionally, `Driver::exclusive_crates` still leaks dependency metadata back into `espforge-elements` for `check_exclusive_driver_modes`.
4. **P3.4 (`resolve_package_paths` at manifest load) violates L0 purity and lockfile semantics:**
   * `espforge-schema::load_composed` is pure (takes `(label, text)` strings with zero `std::fs`). Running `canonicalize()` at load time pulls filesystem I/O into `espforge-schema` or breaks `espforge driver add --dry-run` / archive temp extraction (where manifests live in `.tmp-*` before installation).
   * `espforge-core/src/drivers.rs::lock_entry` writes `dependency.path` into `.espforge/drivers.lock`. Mutating `Dependency::path` to an absolute machine path at load time would leak host-specific paths into the lockfile and cause `espforge check` (which intentionally does not run `resolve_package_paths` today) to fail if a local path crate isn't built/present yet.

#### C. Phase 4 (`espforge-ir` + Decision `D-2`) Has a Dependency-Cycle Blind Spot and Low ROI
* **Missed cycle on `OptValue` (and `PinDirection`):** Under `D-2`, `espforge-schema` depends on `espforge-ir` (so `chips::load()` returns `espforge_ir::chips::ChipMeta`). That forbids `espforge-ir` from depending on `espforge-schema`. Yet P4.2 moves `Answers`, `Answer`, and `Resolved` into `espforge-ir`—and `Answer.value` is **`espforge_schema::OptValue`** (`espforge-elements/src/options.rs`). `OptValue` (and `PinDirection` if used on `ClaimedAuxPin`) would also have to move into `espforge-ir` and be re-exported by `espforge-schema`.
* **Questionable payoff vs. `AGENTS.md` constraint #1:** `espforge-elements` already has **0** `quote!` and **0** `esp_hal`. Splitting out an 11th crate (`espforge-ir`) touches every manifest, `boundaries.rs`, and `panic_budget.rs`, while `espforge-emit` would still need `espforge-elements` in `[dev-dependencies]` (`D-3`). The main reason `espforge` CLI depends on `espforge-elements` today is `chips` and `Runtime`/`Console`—which is a thin interface, not a tangled dependency.

#### D. Phase 5 (Retiring `build.rs`) Sacrifices Compile-Time Safety on Hand-Written Elements
* `espforge-elements/build.rs` already stripped all recipe tags; it only generates `Attrs` structs and typed choice enums (`gpio::Direction`, `uart::Parity`, `uart::StopBits`, `rmt_tx::IdleLevel`, `wifi_station::Auth`) into `OUT_DIR` for the remaining 7–8 `HAND_WRITTEN` elements (once dead `"led"` is removed in P0.2).
* Replacing those generated structs with manual `TryFrom<&ValidatedAttrs>` string lookups (`values.number("baud_rate")`, `values.text("parity")`) turns compile-time schema-to-Rust drift checks into runtime `Option`/string mismatches in order to delete ~400 lines of `build.rs`. Keeping `build.rs` for the 7 hand-written elements is actually stronger.

#### E. Phase 6 (`ArtifactEmitter` + `ProjectLayer`) Over-Abstracts Fixed Couplings
* `espforge-emit/src/project.rs` (`layer_overlay`) and `codegen/plan.rs` (`FilePlan`) manage 4 fixed output sets (`Firmware`, `Cargo`, `Wokwi`, `Partitions`) with real cross-cutting interactions:
  * `--partition-table partitions.csv` is patched into `.cargo/config.toml` if `partitions.csv` comes from **either** `<ota />` **or** the user's overlay (unless `.cargo/config.toml` itself was overlaid).
  * `[[chip]]` is appended to `wokwi.toml` (generated **or** overlaid) when `chip.json` + `chip.wasm` exist, and `diagram.json` parts are cross-checked against `chip.json`.
* Putting `ArtifactEmitter` and `ProjectLayer` traits over these 4 fixed types does not eliminate that ordering dependency over `Rendered`—it just spreads ~220 lines of `project.rs` + `plan.rs` logic across five trait objects. Simple internal helper functions (`layer_cargo_extra`, `layer_partitions`, `layer_wokwi`) give the same clarity with less boilerplate.

#### F. Phase 7 (`EspHal` Substrate Module) Solves a Non-Problem Today
* As noted in §1, `peripherals.kdl` already contains zero `esp_hal` strings. The remaining `esp_hal` occurrences in `espforge-emit` are strictly `esp_hal::peripherals::#handle<'static>` in `rust.rs`/`device.rs`, `main()`'s `esp_hal::init` / `TimerGroup` / `esp_rtos::main`, and `esp_hal` log-target strings in `logger.rs`.
* Moving ~20 lines of `quote!` into `substrate/esp_hal.rs` without a second backend (`esp-idf`) only adds indirection with nothing compiling against the seam to validate it.

---

### 3. What *Is* Strong in the Plan (Keep and Do First)

If you want the highest return with minimal churn over the current `0.9.4` codebase:

1. **All of Phase 0 (real defects):**
   * Remove stale `"led"` from `espforge-elements/build.rs::HAND_WRITTEN` and migrate the two `lib.rs` tests to `dynamic_attrs::coerce`.
   * Make `LowerCx::rollback` atomic across `idents`, `gpios`, `warnings`, `providers`, and `radios` (not just `ResourceGraph`)—right now a failed element leaves dirty IDs/warnings/radios in `LowerCx`.
   * Drop `syn` from `espforge-elements/Cargo.toml` by replacing the single `syn::parse_str::<syn::Ident>` call in `element.rs::checked_ident` with a small `is_rust_keyword` helper.
   * Fix `devices/pin.rs` so specifying both `pin="..."` and `gpio="$..."` on `<led>`/`<button>` is diagnosed instead of silently ignoring `gpio`.
   * Fix `check_exclusive_driver_modes` in `lower.rs` to use the bus's resolved `BusMode` instead of `cx.runtime()`.
2. **Selected parts of Phase 1 (explicit state machines & decomposition):**
   * Replace `RuntimeSet { blocking: bool, asynchronous: bool }` with `RuntimeSupport { BlockingOnly, AsyncOnly, DualMode }` (eliminating invalid `(false, false)`).
   * Split `lower_recipe` (~450 lines in `devices/recipe.rs`), `PeripheralElement::lower` (`peripherals/recipe.rs`), and `options::resolve_with` (`options.rs`) into smaller stage helpers, and separate `warnings` out of `Board` into `LoweredBoard`.
3. **Fix the latent `DRIVER_DEPENDENCY_CONFLICT` exit code:**
   * Typed error downcasting in `espforge-core/src/project.rs::overlay_error` (or calling `board.driver_dependencies()` in `project.rs`) so dependency source conflicts report `ProjectError::User` (exit `1`) rather than falling through to `ProjectError::Internal` (exit `2`).
