# Plan: Adding a Peripheral Without Touching the Rust

**Status:** recommended course of action. Supersedes `simplify-adding-peripherals.md`
as the working plan; that document stays as the analysis record. **S-1, S0, S1, S3, S2'
and S5 are run and green** (results at the end of their §2 sections). S5 is the
acceptance test the plan existed for and it needed no `espforge-elements` logic edit;
S4 and S6 stay deferred.
**Baseline:** workspace `0.9.4`, branch `dev`.
**Guardrails (`AGENTS.md`):** the `espforge` version is never bumped; `.github/workflows/`
is never edited. Every gate below runs locally through `just`/`cargo`.

---

## 0. The Honest Goal

The original goal — adding a peripheral with **zero edits to schema, elements, emit or
`build.rs` Rust** — cannot be met as written, and chasing it is what makes the old plan
twice as large as the problem. Three things are irreducibly manual:

| Hand-kept data | Why it cannot be derived |
|---|---|
| `include_str!` entry in `espforge-schema/src/manifests.rs` (`DRIVER_MANIFESTS`) | `include_str!` takes a literal path; there is no runtime file list in a `no_std` host crate. |
| `element "<tag>"` block in `espforge-schema/src/espf.schema.kdl` | It is the vocabulary the parser accepts. Data, but still a Rust-side file. |
| One chip-table row in `espforge-elements/src/chips.rs` | `soc_has_pcnt` says the block *exists*, not how many units it has. `ledc_caps`/`rmt_caps` already refuse a chip whose numbers nobody verified, because a guessed table compiles and fails on hardware. |

So the goal becomes:

> **Adding a peripheral that fits an existing binding shape is one element block, one
> `peripheral` block, one chip-table row and one `include_str!` line — no logic edits in
> `lower.rs`, `driver.rs`, `peripheral.rs`, `peripherals/recipe.rs`, `devices/recipe.rs`,
> or `cargo.rs`. A peripheral with a genuinely new binding shape costs one arm in
> `BusBinding`, declared once and covered by tests.**

That is testable, and it is what `pcnt` needs. Measured against it, the plan shrinks from
seven phases to five work phases plus a spike, and `pcnt` is green in about two weeks.

Two supporting claims, stated honestly so the doc cannot be read as more than it is:

- **`BindingStyle` relabels a switch, it does not delete one.** `i2c`/`spi`/`uart`/`ledc`/`rmt`
  each keep their arm. The win is that the arm lives in one place, is keyed by capability
  rather than by string-compare scattered over five files, and is the *only* place a new
  bus shape has to be taught.
- **`check_*` helpers in `lower.rs` become structural, not peripheral-shaped.** That removes
  the tag literals; it does not remove the checks.

---

## 1. Corrected Diagnosis (numbers verified against `0.9.4`)

The original plan's structural reading is right. Its magnitudes are not, and they inflate
the first phase.

- `espforge-elements/src/lower.rs` is **3,883 lines**, with `#[cfg(test)]` starting at
  line 419. That is **~418 lines of lowering logic and ~3,465 lines of tests** (160 of
  them). The plan said ~335 + ~1,185, which understates the test extraction by roughly 3×.
  Extraction is still worth doing, but it is a phase of its own with real risk of dropping
  coverage in the move — not a tidy-up inside S0.
- The `driver.rs` circularity is real, but its root cause is narrower than "two-stage
  schema resolution". Peripherals are already parsed into `schema.peripherals` during
  `parse_into` (`espforge-schema/src/lib.rs:1258`) and `bundled_sources()` already lists
  `peripherals.kdl` before `DRIVER_MANIFESTS`. The only thing that loses the registry is
  `load_composed`'s per-source temp schema, which copies `sections` and nothing else
  (`lib.rs:1156-1158`). Fixing that is one line; teaching `driver.rs` to *look up*
  `provides` instead of string-matching is a small refactor. A `PendingDriver` +
  `resolve_all` second pass is not required and should not be built.
- The seven hardcoded seams are accurately identified: `parse_slot`'s
  `matches!(table, "ledc_timers" | "ledc_channels")` (`peripheral.rs:787`), `chip_slots`'s
  panicking `match` (`peripherals/recipe.rs:294`), `owner_kind`'s `provides` match
  (`:331`), `pooled_binding`'s unconditional `values.pin_or_ref(&pool.pin)` and hardcoded
  `Direction::Output`/`PinUse::Output` (`devices/recipe.rs:1014`, `:1042`, `:1053`),
  `(kind == "ledc").then(PoolBus::ledc)` (`driver.rs:1129`), `board.uses_rmt()`
  (`cargo.rs:497`), and the three `class()`/`provides` comparisons in `lower.rs`
  (`:102`, `:139`, `:186`).
- The plan's ordering is wrong in one place and missing one phase: `S4` (rmt migration,
  ~18–20 files) gates nothing for `pcnt` and carries the worst risk/reward in the
  document, while nothing verifies that `esp-hal`'s PCNT API even has the shape the
  templates assume.

---

## 2. Phase Order

```
S-1  esp-hal pcnt spike        DONE      (green; fixed S5's chip row and golden chip)
S0   test extraction + ratchet DONE      (160 tests moved; lower.rs 3,883 → 420 lines)
S1   chip tables + decl fields DONE      (slot tables + catalogue fields on data)
S3   class-blind lowering      DONE      (lower.rs + devices/recipe.rs class-free)
S2'  capability lookup         DONE      (one `binding_for` lookup; driver.rs class-free)
S5   pcnt acceptance test      DONE      (blocking + embassy goldens; no logic edit)
---  deferred: S4 (rmt), S6 (user peripherals)
```

`S-1 → S0` is strict: the spike may change what S1 has to express.
`S1 → S3` is strict: S3 reads `BindingContract` off `Resource`, which S1 puts there.
`S3` and `S2'` are independent and may be done in either order.
`S2' → S5` is strict: `driver "rotary_encoder"` cannot declare `bus "pcnt"` while
`driver.rs` still rejects unknown kinds.

Run `just check-full` at the end of every phase. It is `check-fast` (fmt + clippy on
`espf`/`espforge-schema`/`espforge-elements`), `check-target` (both riscv32 triples),
`cargo test --workspace`, and the ignored golden compile. Goldens must stay
byte-identical in every phase but S5.

---

### S-1 — Spike `esp_hal::pcnt` by hand (~1 day)

Write a throwaway `esp32c6` binary outside the workspace tree that builds one PCNT unit
blocking and one under embassy. Answer exactly these, in a note appended to the
implementation PR:

1. **Shape:** does `Pcnt::new(peripheral)` hand back units as `unit0()`…`unit3()`, or does
   each `Unit` need its own constructor? Is the unit type nameable as
   `Unit<'static, N>` with a const parameter (needed for a `PcntUnit::U0(..)` enum), or is
   it erased behind a trait object?
2. **`Send`:** is `Unit<'static, N>: Send`? Embassy projects share a peripheral across
   tasks, so a `!Send` unit forces storage through `static_cell`, which conflicts with the
   runtime's "no hidden statics" rule and changes the `codegen` templates.
3. **Input pins:** how does a unit acquire an input — `Input::new`, `peripheral_input()`,
   or a `pin.peripheral_input()` borrow? Does the pin move, and can two channels of one
   unit take two pins (the `rotary_encoder` case)?
4. **Counts are hardware truth, not `soc_has_pcnt`.** Record the real unit counts for
   `esp32` and for the `c5`/`c6`/`s2`/`s3`/`h2` family from the reference manual, and mark every
   other chip `None`. This table is the row S5 adds to `chips.rs`; do not guess it from
   `esp-metadata`.
5. **Async:** is there anything to await, or is PCNT poll-only? If poll-only, the `async`
   codegen block may be the same template with `awaits #false`, which the plan must say
   outright rather than implying an async PCNT API.

**Template-substitution risk is already retired:** `ledc`'s
`esp_hal::ledc::timer::Number::Timer{param:timer}` proves a hole can sit inside an
identifier, so `unit{bind:unit}` needs no new mechanism.

**Kill criterion:** if `Unit` is not nameable in an enum, or is `!Send` without storage,
stop and re-scope S1/S5 before writing schema fields — the whole `pcnt` declaration shape
depends on this answer.

**Result (spike run 2026-12-10):** green. `.esphal/pcnt-spike` (gitignored, not a workspace
member) type-checks against `esp-hal 1.2.2` for `esp32c6` with `cargo check --target
riscv32imac-unknown-none-elf`. All five answers are compiled, not just read:

1. **Shape.** `Pcnt::new(PCNT)` returns a struct whose `unit0`…`unit3` are public fields
   (`unit4`…`unit7` additional under `#[cfg(esp32)]`). `Unit<'d, const NUM: usize>` is
   nameable, so `enum PcntUnit { U0(Unit<'static, 0>), … }` compiles. `Unit::new` is
   `pub(super)`: a unit can only come from `Pcnt`.
2. **`Send`.** esp-hal has `unsafe impl<const NUM: usize> Send for Unit<'_, NUM>`, while
   `Channel` is deliberately `!Send`. The wrappers that own a unit *and* its `Input` pins
   also satisfy `Send`, so embassy tasks can hold them without `static_cell`.
3. **Input pins.** `Input::new(pin, config)` then `pin.peripheral_input()`. The `Input` must
   be stored beside the unit: the signal borrows it and dropping it releases the pad.
   `PeripheralInput` is `Clone`, so two channels of one unit take two pins — the
   `rotary_encoder` shape. `set_ctrl_signal`/`set_edge_signal` are setup-time only.
4. **Counts** (esp-idf v5.5 `components/soc/<chip>/include/soc/soc_caps.h`): `esp32` 8
   units; `esp32c5`, `esp32c6`, `esp32h2`, `esp32s2`, `esp32s3` 4 each; `esp32c2`,
   **`esp32c3`** and `esp32c61` have no PCNT at all; `esp32p4` has the block but
   `pcnt_driver_supported` is off; `esp32s31` has it but stays unverified. The chip most
   goldens use cannot host the acceptance test.
5. **Async.** There is nothing to await: `esp_hal::pcnt` exposes no future, and `value()` /
   `counter.get()` are plain register reads. The `async` template is the blocking one with
   no `await`.

Two findings the plan did not predict:

- **Dropping `Pcnt` after moving a unit out is safe.** Every `Unit`/`Channel`/`Counter`
  carries a refcounted `GenericPeripheralGuard`, so the peripheral clock stays enabled.
- **No registry seam.** `PeripheralRegistry.peripherals` *is* `esp_hal::peripherals::
  Peripherals`, so `registry.peripherals.PCNT` needs no per-peripheral code.

The kill criterion did not trigger. Consequences, applied in S5 below: the golden chip is
`esp32s3` or `esp32c6` (negative case `esp32c3`); the chip row is fixed by the numbers
above; and because esp-hal gates the module on `pcnt_driver_supported`, the runtime `pcnt`
feature must be emitted only where the table is `Some` — a `p4` project is refused by the
chip gate before any feature is enabled.

---

### S0 — Extract `lower.rs` tests, then ratchet — DONE

Sequenced as two commits so a coverage loss is visible.

1. **Move tests out, change nothing else.** Split the 160 tests into
   `espforge-elements/tests/lowering_peripherals.rs`, `lowering_devices.rs` and
   `lowering_services.rs` (buses+reserve+gpio+wifi / devices+compose+multi-transport /
   services). Keep in `lower.rs` only the pipeline invariants that are about ordering and
   rollback, not about a tag. `lower.rs` should end near its 418 lines of logic.
   *Gate: `cargo test --workspace` green, test count unchanged, no golden diff.*
2. **Stop pinning the catalogue text.** `an_unknown_element_names_what_is_known` and
   `an_unknown_device_names_the_recipe_elements` currently assert an exact comma-joined
   list of all 18 devices and 8 peripherals, so every new peripheral breaks them. The
   list is already computable — `Session::known_tags(section)` (`espforge-elements/src/schema.rs:224`)
   and the free `known_tags` helper (`lower.rs:410`) — and `lower_src_with` already builds a
   `Session::bundled()`, so assert against `Session::bundled().known_tags(section)` or against
   membership of `<led>`, `<ssd1306>` with `.contains()`.
3. **Extend `espforge/tests/boundaries.rs`.** Its existing ratchets are exact-match over
   `espforge-elements/src` only, and `counts()` hardcodes that base path — generalize the
   helper to take a base path. Add a ratchet on class literals in `lower.rs`,
   `peripherals/recipe.rs`, `devices/recipe.rs`, `espforge-schema/src/driver.rs`,
   `espforge-schema/src/peripheral.rs` and `espforge-emit/src/codegen/cargo.rs`.

   Do **not** count `"i2c"` occurrences; a string ratchet is defeated by
   `const CLASS_I2C: &str = "i2c";`. Count comparisons instead: assert zero matches of
   `(class|provides|kind)\(\)\s*[!=]=\s*"` and of `==\s*"(i2c|spi|uart|rmt|ledc|pwm)"`
   outside a small, named allowlist that S1–S3 must empty. Writing the allowlist is what
   makes the ratchet a plan rather than a wish.

**Gate:** `just check-full`; zero golden changes.

**Result (run 2026-12-10):** green, with two corrections and one deviation.

1. **The tests stayed in the crate.** They live in `espforge-elements/src/lower/tests/`
   as `peripherals.rs` (80), `services.rs` (31), `devices.rs` (45) and `invariants.rs` (4),
   with the fixtures in `support.rs`. The plan said `espforge-elements/tests/lowering_*.rs`,
   but `lower_src_with` is a test helper and the fixtures are `const` KDL sources; as an
   integration test the suite would only see the public API, forcing either a wider public
   surface or a duplicated fixture module for a move that is supposed to change nothing.
   Nested modules keep `use super::*`, so every helper and every private path is reachable
   exactly as before, and the split is still by section. `lower.rs` went from 3,883 lines
   to **420** (the 418 of logic plus `#[cfg(test)] mod tests;`).
2. **Five assertions pinned the catalogue, not two.** Besides the peripherals and devices
   lists, `button_is_not_a_peripheral`, `an_unknown_device_tag_names_the_displays` and
   `an_unknown_service_tag_names_the_services` pinned their own section's text. All five now
   call `assert_known_list`, which rebuilds the expectation from
   `Session::bundled().known_tags(section)` and still pins the wording and the order.
3. **The ratchet counts comparisons, and the real inventory is 3 / 2 / 3.** The plan guessed
   one **string comparison** form; `recipe.bus != "rmt"` (`devices/recipe.rs:489`) and
   `ctx.bus.kind != "spi"` (`driver.rs:2822`) have no `class()`/`kind()` call on the left, so
   they would have slipped through. The declared list is now
   `lower.rs` 3, `devices/recipe.rs` 2, `driver.rs` 3, and zero for `peripherals/recipe.rs`,
   `peripheral.rs` and `cargo.rs`. `counts()` takes a base path, and the class ratchet reads
   an explicit file list with `#[cfg(test)]` code stripped, so a fixture cannot hide a tag.

**Gate detail:** `check-fast` clean, `cargo test --workspace` 277 + 127 + 98 + 15 + 2 green
(the 160 moved tests all present), golden compile green, zero golden diffs, version still
`0.9.4`, workflows untouched. `check-target` fails on `riscv32imc` inside `static_cell
2.1.1` (`portable-atomic` has no CAS on that target), and it fails identically at `HEAD`
with this change stashed: pre-existing, not caused by S0, and it blocks `just check-full`
until fixed separately. The golden projects compile because they pin `static_cell` with the
single-core assumption; `espforge-runtime`'s own `cargo check` does not.

---

### S1 — Uniform chip tables and the missing `PeripheralDecl` fields (~2 days)

1. **`chips.rs` gains a table registry.** Keep `has_peripheral` as the presence gate — it
   already lowercases and prefixes `soc_has_`, so `has_peripheral(chip, "PCNT")` works
   today. Add `pub fn slot_table(chip: &str, table: &str) -> Option<Vec<u8>>` and
   `pub const SLOT_TABLES: &[&str]`, following the `ledc_caps`/`rmt_caps` convention:
   every chip is an explicit arm, unknown or unverified is `None`, never a fallback.
   `"ledc_timers"`/`"ledc_channels"` move behind it; `"pcnt_units"` joins the list in S5 as
   data only.
2. **`peripheral.rs` stops hardcoding table names.** `parse_slot` (`:787`) validates
   against an exported `SLOT_TABLES` constant instead of the inline `matches!`. Own the
   constant in `espforge-schema` and assert it against `chips.rs` in a contract test:
   `boundaries.rs` already forbids `espforge-schema` from depending on
   `espforge-elements`, so the constant must flow the other way.
3. **`PeripheralDecl` gains exactly four fields**, all optional so existing blocks parse
   unchanged:
   - `exclusive: bool` — **required, no default heuristic.** `ledc` says `exclusive #false`;
     `i2c`, `spi`, and later `pcnt` say `#true`. The heuristic in the old plan ("default
     false for pool when a `unit=#true` slot exists") encodes a coincidence, not a rule.
   - `chip_gate: Option<String>` — the `soc_has_*` symbol **without** its prefix; reject an
     input that already carries `soc_has_` rather than stripping it silently.
   - `runtime_feature: Option<String>`.
   - `binding: BindingContract`.
   Not added: `requires_runtime` (nothing consumes it until a third-party peripheral
   exists — it is dormant surface), and `dependencies` (only user-peripheral packages need
   it; it belongs in S6).
4. **`BindingContract` stays small.** Only what `codegen { device }` already cannot say:
   `style: BindingStyle` (`Address`, `SpiConfig`, `Pool`, `Rmt`, `None`),
   `unique_param: Option<UniqueParam>` (a struct with `name`, `code`, `noun`, not a
   positional triple), `single_peer`, `match_project_runtime`, `whole_block_mode`.

   The binding attributes are deliberately **not** duplicated here:
   `codegen { device { slot "channel" param "duty" pin "pin" } }` already declares them
   (`Codegen::device`, `peripheral.rs`), and a second list would be two sources of truth
   for one fact. **`boot_async_ok` does not go here either** — it is a property of a
   codegen template ("can this bus be built before the executor starts"), so it belongs
   on `CodegenRuntime` where the template lives.

   `PoolBus` (`espforge-schema/src/lib.rs:494`) gains `pin: Option<String>` and
   `pin_direction: PinDirection`. Its `pin`/`slot`/`values` are populated from the
   `codegen { device }` block rather than from `PoolBus::ledc()`; a `pin` entry gains an
   optional `direction=` prop defaulting to `output`, so `ledc` compiles and its goldens
   do not move.
5. **`raw_type`/`raw` become `Option`** and must be both-`Some` or both-`None`
   (`peripheral.rs:217-219`, enforcement at `:961-975`); `emit/raw.rs` skips the unbound
   field when absent. `pcnt` and `ledc` take this path.
6. **`cargo.rs` collects features.** Replace `board.uses_rmt()` (`:497`) with
   `Board::runtime_features()` collecting `resource.runtime_feature`. Keep the existing
   `"rmt"` behaviour by setting `runtime_feature "rmt"` wherever rmt is still lowered by
   hand, so this phase changes no golden.
7. **`peripherals/recipe.rs` uses the fields.** `if decl.exclusive` replaces
   `if decl.kind != PeripheralKind::Pool`; `decl.chip_gate` replaces the direct
   `chips::has_ledc(cx.chip())` call; `chips::slot_table` replaces `chip_slots`'s match and
   its `panic!`. `owner_kind`'s `provides` match (`:331`) stays until S3 — it is a naming
   concern, not a capability one.

**Gate:** `just check-full`; 59 goldens byte-identical; `ledc` tests pass with no
`"ledc_timers"`/`"ledc_channels"` literal left outside `chips.rs`.

**Result — DONE.**

1. `chips::SLOT_TABLES` + `chips::slot_table(chip, table) -> Option<Vec<u8>>`; the
   numbers still come from `ledc_caps`, so every chip is one explicit arm and an
   unverified chip (`esp32s31`) is `None`, never a fallback.
2. `espforge_schema::SLOT_TABLES` is the parser's copy; `parse_slot` validates against it
   and lists it in the error. **Deviation:** the contract test is
   `chips::the_slot_tables_match_the_schema`, not a `boundaries.rs` test — `espforge`
   would need a new `espforge-schema` dev-dependency, while `espforge-elements` already
   depends on the schema, so the test sits beside the implementation it checks and the
   crate ladder gains no edge.
3. `PeripheralDecl` gained `exclusive`, `chip_gate`, `runtime_feature` and `binding`.
   `exclusive` is required, not defaulted; `chip_gate "soc_has_ledc"` is refused with the
   prefix intact. The three bundled blocks declare `exclusive #true` (i2c, spi) and
   `#false` (ledc), and `ledc` names `chip_gate "ledc"`.
4. `BindingContract`/`BindingStyle`/`UniqueParam` are in place and reach the IR:
   `Resource::declared` copies the contract, `Resource::binding()` reads it. `style` and
   `unique_param` are populated by the catalogue (i2c address/`E0708`, spi `spi_config`,
   ledc `pool`). `single_peer`, `match_project_runtime` and `whole_block_mode` parse and
   default false, because their only users (`uart`, `rmt`) stay hand-written until S4:
   they are written data, not dormant API. `PoolBus` gained `pin: Option<String>` and
   `pin_direction`; `codegen { device { pin "pin" direction="input" } }` parses into
   `DeviceValue::direction`. **Deferred to S3:** sourcing `PoolBus`'s pin, slot and values
   from `codegen { device }` — that is the `pooled_binding` rewrite in S3 item 5, and
   doing it in S1 would have moved device lowering before its consumers exist.
5. `CodegenRuntime::raw_type`/`raw` are `Option` and are declared together or not at all.
   `ledc` omits them: an unbound `<ledc>` was exposing a `LedcTimer` handle for a block
   that is a bucket of slots, exactly like `<rmt>`. No golden had an unbound `<ledc>`, so
   no generated file moved.
6. `Board::uses_rmt` is gone; `Board::runtime_features()` collects `Resource`
   `runtime_feature` (deduplicated), and `cargo.rs` appends that list where the single
   `"rmt"` push used to be. `<rmt>` sets the feature on its resource, so the generated
   `Cargo.toml` is byte-identical.
7. `peripherals/recipe.rs` reads `decl.exclusive`, `decl.chip_gate` (through
   `chips::has_peripheral`) and `chips::slot_table`; the local `chip_slots` and its
   `panic!` are gone.

**Checks:** `cargo fmt --all --check` clean; clippy on `espf`/`espforge-schema`/
`espforge-elements` clean apart from the same style warnings `HEAD` already had (none in
new code); `cargo test --workspace` all green (279 `espforge-elements`, 104 schema unit
tests with six new catalogue tests, plus the rest); the ignored golden compile passed in
208 s with **zero golden diffs**; version still `0.9.4`; workflows untouched;
`Cargo.lock` unchanged. `check-target` still fails on `riscv32imc` in `static_cell` — the
pre-existing failure proven at `HEAD` during S0, untouched here.

The only remaining `"ledc_timers"`/`"ledc_channels"` literals are the two declarations
that must exist (`chips::SLOT_TABLES` with its `match`, and the schema's copy), plus
tests: no consumer switches on a table name any more.

---

### S3 — Class-blind lowering (~2–3 days)

This is the phase that actually buys `pcnt`, because `pooled_binding` is the function that
would otherwise refuse a pulse counter.

1. **`lower.rs` — merge the two GPIO checks.** `check_spi_cs_gpio_declarations` exists only
   because `check_bus_gpio_declarations` skips `cs` and skips `class() == "rmt"`
   (`lower.rs:102`, `:139`). `<rmt>` has no pins of its own (its channels claim them), so
   with the `rmt` skip removed `resource.pins()` is empty for it anyway; and with `cs`
   checked there is nothing left for the spi-specific function to add. One loop over
   `resource.pins()` on every resource replaces both, preserving the exact
   `"<gpio id=…> and <spi id=…> both use GPIO…"` wording.
2. **`lower.rs` — `check_i2c_addresses` becomes `check_unique_binding_params`.** Group
   `Device::Bus` entries by `(bus, param, value)`, take the parameter name, code and noun
   from the bus `Resource`'s `BindingContract::unique_param`. `i2c` keeps `E0708` and its
   current message character-for-character.
3. **`hold_runtime_resources`** keeps `UART0`/`FLASH`/`TIMG0.timer0`/`FROM_CPU_INTR0`, and
   additionally holds `USB_DEVICE` under `Console::JtagSerial` — a pre-existing hole that
   `<reserve peripherals+="USB_DEVICE" />` can currently collide with.
4. **`devices/recipe.rs` — dispatch on `BindingContract::style`, not `kind.as_str()`.**
   `"single_peer"`/`"match_project_runtime"` checks fall out of the contract.
   `recipe.bus != "rmt"` becomes `!bindings[budget].boot_async_ok` or its equivalent on
   `CodegenRuntime`.
5. **`pooled_binding` (`:977`) loses its assumptions.** It must:
   - take `pin: Option<&str>` — `if let Some(attr) = pool.pin.as_deref()` around the
     `pin_or_ref`/`claim_pin` block, instead of returning `Missing` when a pool publishes
     no pin (`:1014`);
   - take the pin's direction from `PoolBus::pin_direction` rather than hardcoding
     `Direction::Output`/`PinUse::Output` (`:1042`, `:1053`), so an input-only counter is
     expressible;
   - when there is no pin, allocate only the slot and let the driver's ordinary
     `pin "pin_a" direction="input"` declarations claim their pins through the normal path.
   This is the single most important edit in the plan: without it, `pcnt` needs new code
   the moment it is declared.
6. **`Resource` carries the contract.** Whatever shape `Resource` uses for slots today
   (`SlotSpec { name, capability, table, slots, unit }`) already reaches `pooled_binding`;
   add the contract beside it so `lower.rs` and `devices/recipe.rs` never look a tag up.

**Gate:** `just check-full`; the boundaries allowlist from S0 for `lower.rs` and
`devices/recipe.rs` is empty; goldens byte-identical.

**Kill criterion:** if any *existing* peripheral needs a new `check_*` function during this
phase, the abstraction is wrong — stop and fix the contract rather than adding a fourth
special case.

**Result — DONE.**

1. **The two GPIO checks are one.** `check_spi_cs_gpio_declarations` is gone;
   `check_bus_gpio_declarations` walks `resource.pins()` on every resource, so an SPI
   chip select written on the `<spi>` block is checked like any other bus line, and the
   `<rmt>` skip is unnecessary because an RMT resource owns no pins. The
   `"<gpio id=…> and <spi id=…> both use GPIO…"` wording is unchanged (pinned by
   `spi_cs_and_a_gpio_on_one_pin_are_a_conflict`).
2. **`check_i2c_addresses` is `check_unique_binding_params`.** It reads
   `Resource::binding().unique_param` (name, `DiagCode`, noun) and groups bus devices by
   `(bus, param, value)`; the label is `"<a> and <b> both use address 0x3C on <i2c
   id=\"i2c0\">"` and the summary is the noun lower-cased plus `conflict`, so `i2c` keeps
   `E0708` and its text character-for-character. No class literal remains in the file.
3. **`USB_DEVICE` is held under `Console::JtagSerial`**, with a new test
   (`the_jtag_console_holds_the_usb_peripheral`) asserting the held list. `uart` and `FLASH`
   waits are untouched.
4. **`devices/recipe.rs` dispatches on `BindingContract::style`.** The bus's contract is
   cloned off the lowered resource once (`contract`), the cs-claim condition is
   `style == SpiConfig`, the uart single-peer and runtime checks are gated by
   `single_peer`/`match_project_runtime`, and the transport construction matches
   `Address`/`SpiConfig`/`None`/`Rmt`/`Pool`. The hand-written `<uart>` and `<rmt>`
   constructors in `resource.rs` now declare their own contract (`single_peer` +
   `match_project_runtime`; `style Rmt`), and the hand-written `<i2c>`/`<spi>` constructors
   read theirs from the catalogue, exactly as they already read `codegen`.
   **Deviation:** `recipe.bus != "rmt"` became `contract.style != BindingStyle::Rmt` rather
   than `!CodegenRuntime::boot_async_ok`. RMT's codegen still lives in Rust until S4, so
   there is no `codegen` block to hang `boot_async_ok` on; the contract's style carries the
   same fact ("the whole block is switched to async at boot") and moves onto
   `CodegenRuntime` with the rest of `rmt` in S4.
5. **`pooled_binding` lost its assumptions.** `pool.pin` is `Option`; the pin block runs only
   when the pool publishes one, contributes `None` otherwise, and takes both the direction
   check and the claim from `PoolBus::pin_direction`
   (`Input`/`Output`/`Bidirectional`/`OpenDrain` → `Direction` + `PinUse`).
   `ResourceBinding::pool` takes `Option<ClaimedPin>`, so a pool with no wire (`pcnt`) still
   allocates its slot while its driver's ordinary `pin ".." direction="input"` arguments
   claim the lines. Pointer and standard equality are unchanged.
6. **`Resource` already carried the contract** from S1, so nothing had to be added for `lower.rs`
   or `devices/recipe.rs` to stop looking a tag up.

**Boundaries:** `lower.rs` and `devices/recipe.rs` are now zero in `CLASS_LITERALS`; the
only declared comparisons left are the manifest parser's three in `espforge-schema/src/driver.rs`,
which S2' replaces with the single capability lookup.

**Checks:** `cargo fmt --all --check` clean; clippy on `espf`/`espforge-schema`/`espforge-elements`
exit 0 (same pre-existing warnings, none in new code); `cargo test --workspace` green
(`espforge-elements` 280, schema 104, boundaries included); the ignored golden compile passed
in 214 s with **zero golden diffs**; version still `0.9.4`; workflows and `Cargo.lock`
untouched. `check-target` is unchanged: it still fails inside `static_cell` on
`riscv32imc`, the pre-existing failure proven at `HEAD` in S0.

**Remaining class words in `devices/recipe.rs`:** `transport_attrs` still matches
`recipe.bus` (manifest data) to list a transport's attributes; S2' deletes that function
when the attribute list comes from `BusBinding`. It compares no class to a literal, so the
ratchet does not see it, and it changes no lower.

---

### S2' — Capability lookup instead of kind matching (~2 days)

Deliberately narrow. No `PendingDriver`, no second resolution pass.

1. **One line in `load_composed`:** `one.peripherals = schema.peripherals.clone();`
   (`lib.rs:1156-1158`). The bundled sources already parse `peripherals.kdl` before
   `DRIVER_MANIFESTS`, and `parse_into` already fills `schema.peripherals` (`:1258`), so
   after this the registry is visible while driver fragments parse.
2. **One resolver in `driver.rs`:** `fn binding_for(schema: &Schema, kind: &str) ->
   Option<BusBinding>` — look up `provides == kind` in `schema.peripherals`; fall back to a
   single explicit `HAND_WRITTEN_BINDINGS` table holding `uart` and `rmt` (both still
   `element`-declared, both removed in the deferred S4).
3. **Replace the scattered matches** in `parse_transport` (`:582`), `add_union_bus_attrs`
   (`:676`), `add_bus_attrs` (`:822`), `parse_bus` (`:1081`) and `parse_constructor`
   (`:2708`) with `match binding_for(..)` on `BusBinding`. In particular delete
   `(kind == "ledc").then(PoolBus::ledc)` (`:1129`) — `PoolBus` is built from the
   peripheral's `codegen { device }` block, so the pool slot is described once.
   `BusBinding` is the one place a new shape is taught; its match is exhaustive, so a new
   variant is a compile error rather than a silent fallthrough.
4. **Error for an unknown capability stays a schema error at the same span**, with wording
   that names the capability, since `PERIPHERAL_UNKNOWN_CAPABILITY` does not exist today
   and inventing a `DiagCode` moves golden diagnostics.

**Gate:** `just check-full`; goldens byte-identical; the boundaries allowlist for
`driver.rs` holds only the two hand-written kinds.

**Result — DONE.**

1. **`load_composed` has the registry while a fragment parses.** It clones
   `schema.peripherals` into the per-source temp schema before `parse_into`. The clone is
   a lookup copy, so after parsing the inherited prefix is drained
   (`one.peripherals.drain(..inherited)`) before `extend`: without that, every earlier
   catalogue block would be appended a second time.
   **Deviation:** the plan's one line was not sufficient by itself; the drain is the other
   half, and both are in `lib.rs` beside each other.
2. **`binding_for(schema, kind)` is the only resolver.** It maps a catalogue peripheral's
   `BindingStyle` to a new private `BusBinding` (`Busless`/`Handle`/`Address`/`SpiConfig`/
   `Pool`/`Rmt`), falls back to `HAND_WRITTEN_BINDINGS` (`uart`, `rmt`) and treats `none`
   as the keyword it is. **Deviation:** the key is the peripheral **tag**, not `provides`:
   lowering compares a `bus="$id"` reference against `Resource::class()`, which is the
   element tag, and `ledc` provides `pwm` while every device still writes `bus "ledc"`.
   Matching `provides` would have rejected every existing `bus "ledc"` manifest.
3. **Every scattered match is gone.** `parse_transport`, `parse_bus`, both attr builders
   and `parse_constructor` dispatch on `BusBinding`; `BusDecl` carries the resolved
   `binding`, so no consumer re-parses the class word. `if kind == "rmt"` is
   `bus.binding == BusBinding::Rmt`, `ctx.bus.kind != "spi"` is
   `ctx.bus.binding != BusBinding::SpiConfig`, and `(kind == "ledc").then(PoolBus::ledc)`
   is deleted: `pool_of` rebuilds the `PoolBus` from the catalogue's
   `codegen { device }` block. To tell a slot from a pin from a recorded value,
   `DeviceValue` gained `kind: DeviceValueKind`; `ledc` reconstructs to exactly the old
   `PoolBus` (slot `channel`, pin `pin`, values `duty`), so no golden moved.
4. **Pool attributes still describe themselves.** Both attr builders now push the pool's
   own pin (when it publishes one), its slot and its values instead of three literals.
   The value attribute keeps the PWM spelling it had (`U32`, default `0`, range
   `0..=100`) because the catalogue does not carry a per-value range yet; `pcnt` declares
   no device values, so it never sees one.
5. **Unknown capability wording names the capability** (`\`<kind>\` is not a bus
   capability`) at the same spans. It stays a schema error; no `DiagCode` was invented, so
   no diagnostic golden moved.
6. **Bare `load_all` call sites that parse a driver now read the catalogue first**, exactly
   as a real composition does: the `driver.rs` test helper and both
   `espforge-core/src/drivers.rs` manifest readers include `PERIPHERALS_SCHEMA_KDL` before
   the manifest. `espforge-elements`' build script and `Session::bundled()` already did.

**Boundaries:** `CLASS_LITERALS` is now empty. The only class words left in `driver.rs` are
`HAND_WRITTEN_BINDINGS`' two names, and the ratchet counts comparisons, so the table is
visible and shrinking rather than hidden.

**Checks:** `cargo fmt --all --check` clean; clippy on `espf`/`espforge-schema`/
`espforge-elements` exit 0, and `espforge-core` too after its three-line change (same
pre-existing warnings, none in new code); `cargo test --workspace` green (schema 104,
boundaries included); the ignored golden compile passed in 218 s with **zero golden
diffs**; version still `0.9.4`; workflows untouched. `check-target` still fails on
`riscv32imc` inside `static_cell`, the pre-existing failure proven at `HEAD` during S0.

---

### S5 — `pcnt` acceptance test (~3 days)

Only data and runtime, per the honest goal.

1. **Runtime** (`espforge-runtime`, behind a `pcnt` feature):
   `hw/pcnt.rs` with `PcntUnit` — an enum over `Unit<'static, N>` for `N` in `0..=3`, plus
   `4..=7` under `cfg(esp32)` — and `PulseCounter`/`RotaryEncoder` owning their `Unit` and
   the `Input` pins fed to its channels. S-1 proved both wrappers are `Send`, so no
   `static_cell` is needed; `Channel` is `!Send` and stays borrowed from the unit during
   setup, never stored.
2. **Chip table:** one `"pcnt_units"` arm in `chips.rs`: `esp32` → 8; `esp32c5`,
   `esp32c6`, `esp32h2`, `esp32s2`, `esp32s3` → 4 (esp-idf `SOC_PCNT_UNITS_PER_GROUP`);
   `None` for every other chip — `esp32p4` (block present, `pcnt_driver_supported` off),
   `esp32s31` (unverified), and `esp32c2`/`esp32c3`/`esp32c61` (no PCNT at all).
3. **KDL, no logic:**
   - `espf.schema.kdl`: `element "pcnt" section="peripherals"`.
   - `peripherals.kdl`: `peripheral "pcnt"` with `exclusive #true`, `chip_gate "pcnt"`,
     `runtime_feature "pcnt"`, `slot "unit" capability="pcnt" table="pcnt_units"`,
     **no `raw_type`/`raw`**, `binding { style "pool"; whole_block_mode #true; }`, and
     `codegen { device { slot "unit" } }` — the slot is described once, in the place
     `devices/recipe.rs` already reads it.
   - `manifests/pulse_counter.kdl`: `bus "pcnt"`, one `pin "pin" direction="input"`.
   - `manifests/rotary_encoder.kdl`: `bus "pcnt"`, `pin "pin_a" direction="input"`,
     `pin "pin_b" direction="input"` — the case that proves S3's pin-direction fix.
   - Two `include_str!` lines in `manifests.rs`.
4. **Golden:** one `esp32s3` or `esp32c6` project pair (blocking + embassy), generated
   through the normal path, so the emitted Rust is pinned like every other project. The
   negative case is `esp32c3`: it is already a golden chip and has no PCNT, so the refusal
   (naming the chip, not an internal panic) needs no new chip plumbing.
5. **Definition of done:** `git diff --stat` for the phase touches only
   `chips.rs` (data row), `espf.schema.kdl`, `peripherals.kdl`, two manifests,
   `manifests.rs` (two `include_str!` lines), `espforge-runtime`, goldens, and the new
   example. Any `espforge-elements` logic diff is a failure of S1/S3 — fix it there, do not
   land `pcnt` around it.

**Gate:** `just check-full`; new goldens compile on riscv;
`cargo check -p espforge-runtime --target riscv32imc-unknown-none-elf` still passes with
the `pcnt` feature off (a non-PCNT chip must not link `esp_hal::pcnt`).

**Result — DONE.** No `espforge-elements` lowering logic changed and no `BusBinding` arm
was needed: the pooled shape `ledc` proved carried a counter as well. The one-file-per-fact
rule held — the unit slot is declared once in `codegen { device { slot "unit" } }`.

1. **`chips.rs` gained one row.** `pcnt_units(chip)` is the whole table: `esp32` 8, the
   `c5`/`c6`/`h2`/`s2`/`s3` family 4, everything else `None` (`c2`/`c3`/`c61` have no
   block, `p4` has it with the driver off, `s31` is unverified). `slot_table` dispatches
   `"pcnt_units"` to it, and both `SLOT_TABLES` lists (crate and schema) name it — the
   contract test compares them, so a name added to one place cannot go missing from the
   other.
2. **`<pcnt>` is data.** `espf.schema.kdl` has the vocabulary block; `peripherals.kdl`
   has `exclusive #true`, `chip_gate "pcnt"`, `runtime_feature "pcnt"`,
   `ids "pcnt" fixed="pcnt0"`, `slot "unit" table="pcnt_units"`, no
   `raw_type`/`raw`, `binding { style "pool"; whole_block_mode #true }` and
   `codegen { device { slot "unit" } }`. The chip gate is what refuses `esp32c3` with
   "esp32c3 has no PCNT peripheral"; the block is claimed once, and each device allocates
   a unit from the pool exactly like a PWM channel.
3. **The unit is erased at the runtime edge.** `espforge-runtime/src/hw/pcnt.rs` behind a
   `pcnt` feature: `PcntUnit` over `Unit<'static, N>`, plus `PulseCounter` (channel 0,
   rising edges) and `RotaryEncoder` (both channels, `steps()` = `count() / 4`). Both
   own their `Input` pins, both are `Send`, and neither needs `static_cell`. PCNT is
   poll-only, so the async template is the blocking one with `awaits #false` — the exact
   prediction S-1 made.
4. **Two manifests, no logic.** `pulse_counter` and `rotary_encoder` declare `bus "pcnt"`
   and ordinary `pin ".." direction="input"` arguments, so the encoder's two pins are
   claimed by the generic pin path — the case S3's `pool.pin: Option` fix was for.
5. **Two goldens.** `02.Digital.pcnt_encoder.esp32c6.blocking` and
   `02.Digital.pcnt_encoder_async.esp32c6.embassy`. The pair is two example directories,
   not one, because an embassy app's `setup`/`forever` are `async fn` (the existing
   `blink`/`blink_async` convention); one `app.rs` cannot carry both signatures.

**Deviations and findings.**

- **A manifest must name a crate.** `driver.rs` refuses a driver with neither
  `codegen { feature }` nor a `dependency` ("`<tag>` names no crate"), because a bundled
  driver's implementation otherwise has no provenance. The types therefore live in
  `espforge-runtime` but the manifests name `espforge_drivers::PulseCounter` /
  `RotaryEncoder`, and `espforge-drivers` re-exports them behind its own `pcnt` feature —
  the same shape `pwm-led` already used for `PwmChannel`.
- **An embassy device declares its endpoint type.** A bus device on embassy is always
  deferred (`async_bus || init == deferred`), and the factory stores
  `endpoint "espforge_runtime::PcntUnit"`; without it generation panics with "deferred
  device has no `endpoint`". The blocking block names the same type so the two templates
  stay identical.
- **`U0..U7` are declared unconditionally.** `#[cfg(esp32)]` is esp-hal's build-script cfg
  and does not cross crates, so the runtime cannot gate variants on the chip. A unit the
  chip does not have can never be *constructed*: the slot table stops at 4 and the
  generated template spells only the allocated unit.
- **Three hardcoded element counts moved.** `espforge-schema`'s core vocabulary went
  25 → 26 (9 peripherals, not 8), and `espforge-elements`' composition test counted
  "+14 drivers" from memory; it now asserts `core + DRIVER_MANIFESTS.len()`, so the next
  driver does not break it.

**Checks:** `cargo fmt --all --check` clean; clippy on `espf`, `espforge-schema`,
`espforge-elements`, `espforge-runtime` and `espforge-drivers` exit 0 (same pre-existing
warnings, none in the new module); `cargo test --workspace` green (`espforge-elements`
284 with the three new PCNT tests, schema 104); every declared golden regenerated and
**the 59 existing trees are byte-identical**, while the two new PCNT projects were
written and then compiled by the ignored gate (**61 cells compile**). Version still
`0.9.4`; workflows and `Cargo.lock` untouched. `check-target` is unchanged: the
pre-existing `riscv32imc`/`static_cell` failure is the only thing `just check-full`
still cannot clear, and it reproduces at `HEAD`.

---

## 3. Deferred, With Reasons

**S4 — migrate `rmt` into `peripherals.kdl`.** ~18–20 files across five crates, wants
two-text chip gates, a caps-derived default frequency, capability-tagged channel slots and
carrier-tick helpers moved into the runtime, and its reward is a cleaner `HAND_WRITTEN_BINDINGS`
table in `driver.rs`. It gates nothing for `pcnt` and risks byte-level golden drift on four
projects. Do it after S5 lands, as its own plan, when `twai` or `i2s` makes the old path
actually hurt.

**S6 — user-supplied `peripheral "<tag>"` packages.** Needs `Session::compose` changes, a
composed-manifest tier, `.espforge/drivers.lock` coverage, a fixture crate and an offline
test. It is a distribution feature, not a coupling one, and nothing in S-1…S5 depends on
it. Defer until someone asks for `twai` from a package.

**`adc`/`tsens`.** They need analog-channel binding shapes (`Attenuation`, per-channel
calibration). That is exactly the "genuinely new shape costs one `BusBinding` arm" case;
handle it when it arrives, with the data from a spike like S-1.

---

## 4. Invariants to Keep Green

| Invariant | Where it is enforced |
|---|---|
| Goldens byte-identical except where a phase intends a change (61 after S5) | `cargo test -p espforge --test golden_projects -- --ignored` |
| `espforge-elements` holds no `esp_hal` path and no `quote!` | `boundaries.rs` exact-match ratchets |
| `i2c` address conflict keeps `E0708` and its wording | `lower.rs` test, unchanged message |
| A chip whose table nobody verified is refused, not guessed | `chips.rs` `None` arms (`esp32s31` for LEDC today) |
| `espforge-runtime` has no hidden statics | i2c/spi storage templates; `PcntUnit` owns its unit |
| Version stays `0.9.4`; workflows untouched | `AGENTS.md` |

---

## 5. What Would Make Me Stop

- S-1 finds `Unit` unnameable in an enum or unusable without `static_cell` → the `pcnt`
  declaration cannot be data; re-plan before S1, not after.
- S0's test move loses tests or forces a golden change → the tests are not redundant with
  goldens; keep them in place and revisit.
- S3 needs a fourth `check_*` for an existing peripheral → the contract is under-modelled;
  stop and redesign `BindingContract` rather than accumulating special cases.
- S2' forces a new `DiagCode` to report an unknown capability → diagnostics drift is
  user-visible; reuse the existing schema-error path.
- S5 touches any logic file → S1/S3 are incomplete; finish them first.
