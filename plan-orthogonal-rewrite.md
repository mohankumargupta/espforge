# Plan: Orthogonal Rewrite of `espforge-elements` and `espforge-emit`

**Sources:** `research/21-orthogonal.md` (design references), `research/21-overhaul.md`
(crate split and state machines), `research/21-espforgeemit.md` (emitter seams).

**Baseline checked:** workspace `0.9.4`, 10 members, 61 goldens, panic budget 0 in
7 crates.

**Guardrails (`AGENTS.md`):** never bump `version = "0.9.4"`; never edit
`.github/workflows/`. Every gate in this plan runs locally with `cargo` and
`just`.

---

## 1. Feasibility verdict

| Document | Feasible? | Why |
|---|---|---|
| `21-orthogonal.md` | Yes, as guidance only | It names books and crates. It changes no code. Every seam it suggests matches a seam this plan already makes. No action needed beyond reading it once. |
| `21-overhaul.md` Phases 0–3, 5 | Yes | Each item names a real defect or a real coupling that I found in the tree. The work is large but mechanical, and the 61-golden gate proves each step. |
| `21-overhaul.md` Phase 4 (`espforge-ir`) | Yes, with one decision | The crate split is sound, but `chips` has no clean home as written. Section 4, decision D-2 settles it. |
| `21-overhaul.md` Phase 6 (wording) | Yes, last | It changes diagnostic text, so it must land after the structure is stable. |
| `21-espforgeemit.md` Seam 1 (`ArtifactEmitter`) | Yes | `codegen/plan.rs` has a closed `enum Source` with 8 variants, and `project.rs::layer_overlay` mixes Wokwi, partitions and Cargo rules. Both are real. |
| `21-espforgeemit.md` Seam 2 (`SubstrateBackend`) | Partly | The premise ("`peripherals.kdl` embeds `esp-hal`") is false in this tree. P7 is an inventory with a stop rule, not a module. See D-5. |
| Running the three documents as one big rewrite | No | The goldens must stay byte-identical. One big change cannot tell you which step moved a line. |

**Short answer:** the changes are feasible. Do them in nine phases. Each phase
ends green and byte-identical. Two phases (P3 and P4) are the hard ones, and
each has a stop rule.

---

## 2. What I checked in the code

These are the facts the plan is built on. Everything else in the two plans is
design.

| Claim in the docs | Status | Evidence |
|---|---|---|
| `espforge-emit` depends on `espforge-elements` | **True** | `espforge-emit/Cargo.toml`, 110 uses of `espforge_elements::` in emit |
| First half of template filling is in `elements`, second half in `emit` | **True** | `__espforge_*` sentinels in `espforge-schema/src/syntax.rs:24`, `driver.rs:3054`; emit fills them in `codegen/emit/templates.rs`, `device.rs` |
| `Board::driver_dependencies()` lives in `elements` but only `emit` calls it | **True** | defined `espforge-elements/src/model.rs:1424`; called `espforge-emit/src/codegen/cargo.rs:237` |
| `LowerCx::rollback` rewinds only the graph | **True** | `element.rs`: `rollback` calls `self.resources.rollback`, nothing else. `idents`, `gpios`, `warnings`, `providers`, `radios` stay dirty |
| `RuntimeSet` allows `(false, false)` | **True** | `model.rs:65`, two `bool` fields, no check |
| `check_exclusive_driver_modes` reads the runtime, not the bus mode | **True** | `lower.rs`: `else if cx.runtime() == crate::model::Runtime::Embassy` |
| `build.rs` generates `led` but `devices/pin.rs` ignores it | **True** | `build.rs::HAND_WRITTEN` lists `led`; `lib.rs` unit test reads `generated::led::Attrs` |
| `elements` parses `syn` once, to test a keyword | **True** | `element.rs`: `syn::parse_str::<syn::Ident>(&name).is_err()`; `build.rs` already has `is_keyword` |
| `warnings` ride on `Board` | **True** | `model.rs:1265` `pub struct Board { …, pub warnings: Vec<Diagnostic> }` |
| `plan.rs` has one closed `enum Source` | **True** | `codegen/plan.rs:19`, variants `Rust, Cargo, CargoConfig, EspConfig, Toolchain, Wokwi, Diagram, Partitions` |
| `project.rs::layer_overlay` owns Wokwi + partitions + Cargo rules | **True** | `project.rs` (661 lines) |
| `espforge-core` also mutates the board | **True, not in the docs** | `espforge-core/src/drivers.rs::resolve_package_paths(&mut Board, …)` rewrites `driver.dependencies[].path` |
| `peripherals.kdl` embeds `esp_hal` topology | **False as spelled** | zero `esp_hal` in `espforge-schema/src/peripherals.kdl`; every template names `espforge_runtime::*` (`LedcControllerStorage`, `pcnt_block`) |
| `chips` has no clean home | **True** | `espforge-schema/src/chips.rs` (437 lines) parses KDL; `espforge-elements/src/chips.rs` (767 lines) projects it with `esp-metadata-generated`; three consumers outside `elements` (`emit/codegen/wokwi.rs`, `espforge/src/commands/{doctor,new}.rs`, two test files) |

Two counts also matter for the work:

* `boundaries.rs` fixes the member list as `const MEMBERS: [&str; 10]`, and
  `panic_budget.rs` fixes `const BUDGET: [(&str, usize); 7]`. A new crate edits
  both files. That is a test edit, not a CI edit.
* `just gates` runs `check-fast`, `check-target`, `cargo test --workspace`,
  `panic_budget`, `emit_invariants`, then the 61-golden byte compare. `just
  gates-slow` adds `compile_fail` and `generated_projects_compile`.

---

## 3. Where the two documents are wrong or silent

I keep the documents' intent and change these points. Each one is a decision
below.

1. **`21-overhaul.md` puts the instantiate move before typed resources.** That
   order costs a rewrite: the instantiate stage must read `ResourceKind`, not a
   `ResourceParam` bag. **Decision: typed resources first.**
2. **`21-overhaul.md` says `Board` becomes immutable pure data, but
   `espforge-core` mutates it** (`resolve_package_paths`). **Decision D-11:
   resolve in the Cargo emitter, not at manifest load.** Resolving at load would
   write host paths into `.espforge/drivers.lock` (`lock_entry`), and
   `load_composed` takes text with zero `std::fs`.
3. **`21-overhaul.md` lists `chips` in `espforge-ir` "if `ChipMeta` stays in
   schema".** The tree needs the opposite direction. **Decision D-2.**
4. **`21-overhaul.md` says `espforge-emit` must never depend on
   `espforge-elements`.** But emit's unit tests lower a spec to get a board.
   **Decision D-3: allow it as a dev-dependency; the boundary test already
   reads only `[dependencies]`.**
5. **`21-espforgeemit.md` gives a `SubstrateBackend` trait with one
   implementation and a sketch signature that names types that do not exist
   (`EmitInput`, `ProjectBundle`, `Artifact`).** **Decision D-5: a module now,
   a trait when a second backend arrives.**
6. **Neither document says how to keep 61 goldens byte-identical while moving
   fields across crates.** **Decision D-6: one file move per commit, and
   `UPDATE_GOLDENS` is never used in these phases.** A phase that needs a
   golden rewrite has a bug, not a diff.
7. **Neither plan checked `peripherals.kdl` against `esp_hal`.** It has zero
   `esp_hal` strings today; the templates name `espforge_runtime::*`. **Decision
   D-5: inventory first, module only on a finding.**
8. **`Answer` and `Resolved` hold `espforge_schema::OptValue`**
   (`options.rs:41-44`). Moving them into `espforge-ir` while `espforge-schema`
   depends on `espforge-ir` is a cycle. **Decision D-2: `OptValue` moves too,
   and `espforge-schema` re-exports it.**
9. **P3.1 says `Driver::attrs` reuses the `dynamic_attrs` output type.** That
   type borrows (`CoercedValue::Text(&'a str)`), and `Board` is owned. **Decision
   D-9: a separate owned `AttrValue`, with the source span.**
10. **P2 types the catalogue buses.** Their hole names (`{pin:sda}`,
    `{param:frequency}`, `{bind:cs_idle}`, `{bind:cs_polarity}`) are the
    catalogue's vocabulary, and `peripherals/recipe.rs` fills them generically.
    **Decision D-10: type only the single-class parts.**
11. **P3.4 resolves package paths at manifest load.** That breaks the lockfile
    and puts `std::fs` in a pure loader. **Decision D-11.**
12. **Dependency source conflicts have no exit class.** `cargo.rs` turns
    `DRIVER_DEPENDENCY_CONFLICT` into a plain message, and `overlay_error` does
    not match it, so it reports as `Internal` (exit 2). **P0.7 fixes it.**

---

## 4. Decisions

**D-1. Phase order is typed resources → instantiate → IR.** A mechanical move
cannot change bytes. A behavior change cannot be hidden inside a git rename.
Doing the type change first keeps the two visible.

**D-2. `chips` splits by direction of dependency, not by crate count.**

* `espforge-ir::chips` owns the data: `ChipMeta`, `ChipDef`, `PinCaps`,
  `LedcCaps`, `RmtCaps`, `PcntCaps`, `NOT_YET_SUPPORTED`, and the projection
  that asks `esp-metadata-generated` its questions.
* `espforge-schema::chips` keeps `CHIPS_KDL` and `load()`, and returns
  `espforge_ir::chips::ChipMeta`.
* Result: `espforge-ir` has no `kdl`, no `syn`, no `quote`. `espforge-schema`
  depends on `espforge-ir`. The layer becomes
  `ir → schema → {elements, emit, core, cli}`.
* `espforge-ir` also owns `OptValue` (today `espforge_schema::OptValue`),
  because `Answer`/`Resolved` carry it and `espforge-schema` depends on `ir`.
  `espforge-schema` re-exports it, so its readers do not change.
* Cost: `espforge-ir` names `esp-metadata-generated` (already built by both
  today, so no new compile work). Benefit: one home for chip data, and the CLI
  and emit stop reaching into the lowering crate for it.

**D-3. `espforge-elements` is a dev-dependency of `espforge-emit` after P4.**
The boundary test asserts `[dependencies]` only, so the gate stays exact. Trim
it per file: a test that needs a lowered board keeps it; a test that builds a
`Board` literal drops it in P3.

**D-4. `espforge-emit` takes the `Schema` explicitly.**
`generate_from_board(GenerateInput { board, meta, opts, schema, runtime_source, overlay })`.
No hidden global. `espforge-core` already owns the `Session`, so it passes the
same schema it lowered with.

**D-5. `SubstrateBackend` is not a phase; P7 is an inventory first.**
`peripherals.kdl` names only `espforge_runtime::*` today (zero `esp_hal`
strings), so the "catalogue embeds HAL topology" catch is not a file move. P7
writes the inventory (`research/22-substrate-seam.md`): which assumptions a
second backend (`esp-idf`) would have to restate, and where they live now. A
module (`substrate/esp_hal.rs`) is added only if that inventory finds an
`esp-hal` assumption outside the runtime crate. No trait, at any point, before
a working `espforge-runtime` build on `esp-idf`.

**D-6. Golden discipline.** Phase = one branch. Each commit moves one concern.
Run `just gates` before every commit. Never run `UPDATE_GOLDENS=1` in P0–P7. If
a golden differs, the commit is wrong.

**D-7. No new crate beyond `espforge-ir`.** Template instantiation lives inside
`espforge-emit` as `instantiate`. `ripgrep`'s lesson in `21-orthogonal.md` is
the reason.

**D-8. State machines are `enum`s, not generic typestates, where the stages
share data.** `Lowering<Stage>` costs `LowerCx` its `&mut` reuse and gains
little: the pipeline has five stages and one mode flag. Where a machine carries
state across stages (`BusModeState`, `ExclusiveCrateState`, `PinSource`), use an
enum. Where it is only ordering (`SlotRequest`), use a token enum. Do not
introduce phantom types in `lower.rs`; a test that reads a stage out of order is
worth more than a compiler error about it.

**D-9. `AttrValue` is owned; `CoercedValue` is not.**
`dynamic_attrs::CoercedValue<'a>` holds `Text(&'a str)` inside
`ValidatedAttrs<'a>`, so a `Board` that carried it would carry a lifetime.
`espforge-ir` gets its own owned `AttrValue { value: AttrKind,
span: Range<usize> }`, where the span is the attribute's (or the node's, when
defaulted). That span is what keeps a template-filling failure located after it
moves to `espforge-emit`.

**D-10. `ResourceKind` keeps every name the catalogue wrote.**
The catalogue's `i2c`, `spi`, `ledc` and `pcnt` blocks declare their own pin,
param and text names (`{pin:sda}`, `{param:frequency}`, `{bind:cs_idle}`), and
`peripherals/recipe.rs` fills them generically. Typing those buses into fixed
fields moves tag knowledge back into the generic recipe. P2 types only what is
single-class today: UART framing and the RMT binding. The catalogue buses keep
their named maps.

**D-11. Package paths resolve at emission, not at load.**
`load_composed` takes text and stays pure. Resolving `Dependency::path` there
would also write host paths into `.espforge/drivers.lock`
(`drivers.rs::lock_entry`). `Board` keeps relative paths; the Cargo emitter
resolves them against the project directory when it writes `Cargo.toml`, and
reports a path outside it as the same user error it reports today.

**D-12. `build.rs` stays.**
The generated `Attrs` structs make a renamed or removed schema attribute a
compile error in the element that reads it. Replacing them with string lookups
would move that failure to a project's build. P5 therefore does not delete
`build.rs`; it only unifies the dispatch table. P0.2 still removes the dead
`led` entry.

---

## 5. Target architecture

```text
espforge-diagnostics   esp-metadata-generated
        ▲   ▲                  ▲
        │   └──────────┬───────┘
        │              │
   espforge-ir  ◄──────┘    (pure data: Meta, options, Board, ResourceKind,
        ▲                    chips, RESERVED_IDENTS, pool math. No espf/syn/
        │                    quote/kdl/linkme.)
   espforge-schema          (KDL loaders + load-time syn validation +
        ▲                    chips.kdl text. Returns ir::chips types.)
        │
        ├──────────────┬──────────────┬───────────────┐
   espforge-elements  espforge-emit  espforge-core   espforge (CLI)
   (lowering only:    (instantiate →  (discovery,     (flags, prompts,
    Session, core,     emit plan →     fetching,       JSON, exit codes;
    options, attrs,    artifact        pipeline;       reads ir + core)
    devices, buses)    emitters)       no printing)
```

Inside `espforge-emit`:

```text
Board + Schema ──instantiate──► EmitPlan ──ArtifactEmitters──► Generated
                                  │
                     Firmware · Cargo · Wokwi · Partitions · Overlay
                                  │
                        substrate::EspHal (only if P7.1 finds a seam)
```

---

## 6. Phases

Each phase states: goal, work items with file paths, gate, and stop rule.
Effort is relative: S = under a day, M = one to three days, L = a week of
focused work.

---

### Phase 0 — Baseline, hygiene and six fixes

**Goal:** prove the gates are honest, then fix defects that need no new
structure. Effort: **M**. Blast radius: `espforge-elements`, `espforge-emit`
(one typed error) and `espforge-core` (one downcast).

**0.1 Record the baseline.**
Run `just gates` and copy the result into the phase notes: 61/61 goldens, panic
budget 0 for 7 crates, `EMIT_HAL_PATHS` = 2 + 6 + 16. Any later number that
moves is a regression you can see.

**0.2 Remove the dead `led` from the `build.rs` generator.**
*Edit* `espforge-elements/build.rs`: delete `"led"` from `HAND_WRITTEN`.
*Edit* `espforge-elements/src/lib.rs`: the two tests that read
`generated::led::Attrs` become tests of `dynamic_attrs::coerce` on a `<led>`
node, and keep the same assertions (`active_low` default, `pin=`/`gpio=` both
optional). Do not delete the assertions: they guard a real default.

**0.3 Make `rollback` cover the whole context.**
*Edit* `espforge-elements/src/element.rs`.
```rust
pub struct Checkpoint {
    undo: usize,           // ResourceGraph journal
    idents: usize,
    gpios: usize,
    devices: usize,
    services: usize,
    warnings: usize,
    providers: usize,
    radios: Vec<(String, Option<String>)>,
}
```
`checkpoint()` builds one; `rollback(cp)` truncates every vector, restores
`radios` by clone (it is small), and calls `resources.rollback(cp.undo)`.
Add unit tests: a device that claims a pin, warns, then fails leaves no
warning, no id and no radio behind.

**0.4 Drop `syn` from `espforge-elements`.**
*Add* `espforge-elements/src/keywords.rs` with `pub fn is_rust_keyword(&str) -> bool`,
copied from `build.rs::is_keyword` plus the 2024 keywords (`gen`). Because the
`syn` parse rejected `Self` and `_` as identifiers, the list must name those
two as well; the `every_reserved_name_is_refused` test fails without them.
*Edit* `element.rs::checked_ident` to call it. Remove `syn` from
`espforge-elements/Cargo.toml`. `build.rs` stays and still needs
`espforge-schema`; `espforge-schema` keeps `syn` for load-time validation, so
`syn` stays in the workspace and only the direct dependency goes.

**0.5 Fix the ambiguous `pin=` and `gpio=`.**
*Edit* `espforge-elements/src/devices/pin.rs`. Introduce
`enum PinSource { Missing, Pin(u8), Gpio(Ref), Both }`, then report a
diagnostic on `Both` instead of ignoring `gpio=`. Add a test that the message
names both attributes.

**0.6 Fix `check_exclusive_driver_modes`.**
*Edit* `espforge-elements/src/lower.rs`. Read the bus's resolved mode instead of
`cx.runtime()`, by the one rule `Board::bus_mode` uses: move that rule into
`model::bus_mode_of(devices, runtime, bus)`, have both `Board::bus_mode` and a
new `LowerCx::bus_mode` call it. Add a test: an embassy project with a dual-mode
exclusive-crate driver on a bus a blocking-only driver holds lowers with no
conflict, and the existing test moves to two buses in different modes (a mixed
pair on one bus is `E0909`).

**0.7 Give `DRIVER_DEPENDENCY_CONFLICT` the user exit code.**
*Edit* `espforge-emit/src/codegen/cargo.rs`: `board.driver_dependencies()`
returns a `String`, which `anyhow::Error::msg` erases. Wrap it in a typed
`DriverDependencyConflict` error (in `espforge-emit/src/project.rs`, beside
`ChipError`). *Edit* `espforge-core/src/project.rs::overlay_error`: add the
downcast so the conflict is `ProjectError::User` (exit 1) instead of
`Internal` (exit 2). Add a unit test in `project.rs` that the typed error maps
to `User`.

**Gate:** `cargo fmt --all -- --check`; `cargo clippy -p espforge-elements
--all-targets`; `cargo test -p espforge-elements`; `cargo test -p espforge-core`;
`just gates`. Expect 61/61 goldens byte-identical and `syn` gone from the
manifest.

**Stop rule:** if any golden moves, one of 0.4–0.6 changed a diagnostic span.
Fix the span, do not regenerate.

**Phase 0 status (as executed).** 0.2–0.7 are landed; 0.1 is recorded in the
phase notes above. `cargo test -p espforge-elements` 292 passed,
`-p espforge-core` 75 passed, 61/61 goldens byte-identical, panic budget 0,
`emit_invariants` 16 passed. `just gates` cannot pass here: `check-target`
fails in `esp-sync`, `esp-rom-sys`, `esp-println` and `static_cell` with
feature/atomic errors that predate this work and touch no file changed here.
`UPDATE_GOLDENS` was never set.

---

### Phase 1 — Explicit state machines and smaller functions

**Goal:** make the nine implicit machines in `espforge-elements` into named
types. Effort: **L**. Blast radius: `espforge-elements`, plus `emit` where it
reads `RuntimeSet`.

**1.1 `RuntimeSupport` replaces `RuntimeSet`.**
*Edit* `model.rs`, `devices/recipe.rs:675`, `lower.rs`,
`espforge-emit/src/codegen/test_support.rs`,
`espforge-emit/src/codegen/rust.rs` (7 literal sites).
```rust
pub enum RuntimeSupport { BlockingOnly, AsyncOnly, DualMode }
```
Keep the method names (`supports`, `async_only`, `blocking_only`) so call sites
read the same. Add `const DEFAULT: Self = Self::BlockingOnly`.

**1.2 `BusModeState` and `ExclusiveCrateState`.**
*Edit* `lower.rs`. Replace the "guess the mode on conflict" logic in
`Board::bus_mode` with a three-line state type:
```rust
pub enum BusModeState { Unbound, Forced(BusMode), DualOnly, Conflicting }
```
Resolve once after the device pass, store the result, and let both
`check_bus_modes` and `check_exclusive_driver_modes` read it instead of
recomputing. This is what makes 0.6 permanent.

**Phase 1 status (complete).** 1.1–1.6 are landed. `RuntimeSupport` replaced
`RuntimeSet` (the `(false, false)` pair no longer type-checks);
`BusModeState::resolve` replaced the guess in `bus_mode_of`, and
`check_exclusive_driver_modes` now skips a `Conflicting` bus instead of
comparing a mode the bus does not have, so one mixed bus reports `E0909` and
not `E0911`. 1.2's `ExclusiveCrateState` was not added: its body never defines
it, and the existing `first` list already holds the state.
1.3 split `resolve_with` into `seed_explicit`, `fill_defaults`,
`apply_derived`, `propagate_requires`, `filter_compat`, `enforce_groups` and
`check_console` over one `Resolution` struct, and `Resolved` gained
`state: OptionValueState`. The passes do not return early: an early return
would drop the errors a later pass names, and the corpus expects them.
1.4 turned the six `Option<&ParsedNode>` locals into `SingletonSlot` and the
three logger categories into `LogRule`. A refused duplicate keeps the first
element, as before.
1.5 split `lower_recipe` into `resolve_transport`, `resolve_i2c_address`,
`claim_spi_cs`, `resolve_lifecycle`, `claim_aux_pins`, `bind_device`,
`claim_rmt_channel`, `claim_pool_slot`/`claim_pool_pin` and
`lower_composed_parts`, and `PeripheralElement::lower` into
`resolve_peripheral_instance`, `claim_declared_pins`, `coerce_params`/
`param_value` and `allocate_unit_slots`. No API changed: the test helpers still
return `Board`.
1.6 added `LoweredBoard { board, warnings }`; `Board` lost `warnings`, and
`lower`/`into_board` return the pair. `pipeline`, `emit`'s `lower` test and the
lowering test helpers were updated; the three warning tests read
`lowered.warnings` directly.
`cargo test -p espforge-elements` 295 passed, `-p espforge-emit` 127,
`-p espforge-core` 75, 61/61 goldens byte-identical, `emit_invariants` 16,
`panic_budget` 2. `UPDATE_GOLDENS` was never set.

**1.3 Option resolution phases.**
*Edit* `espforge-elements/src/options.rs` (914 lines). Split `resolve_with`
into `seed_explicit`, `fill_defaults`, `apply_derived`, `propagate_requires`,
`filter_compat`, `enforce_groups`, `check_console`, each taking `&mut Resolved`
and returning `Result<(), Vec<Diagnostic>>`. Add
`enum OptionValueState { Unset, Explicit, Defaulted, Derived, Implied,
SuppressedByCompat, SuppressedByGroup }` and record it on each resolved value.
No behavior change: the ordering of the seven passes stays exactly as written
today.

**1.4 Core section singletons.**
*Edit* `core.rs` (624 lines). `enum SingletonSlot<T> { Absent, Present(T), Duplicate }`
for `project`/`chip`/`runtime`/`console`/`ota`/`logger`; `enum LogRule { Inherit,
Filter(LogLevel) }` for the four log categories. The duplicate error wording
stays the same.

**1.5 Decompose the two long lowering functions.**
*Edit* `devices/recipe.rs::lower_recipe` (about 450 lines) into:
`resolve_transport` → `resolve_i2c_address` / `claim_spi_cs` /
`claim_rmt_channel` / `claim_pool_slot` → `claim_aux_pins` → `resolve_lifecycle`
→ `lower_composed_parts`. Target 20–40 lines each.
*Edit* `peripherals/recipe.rs::PeripheralElement::lower` (about 210 lines) into
`resolve_peripheral_instance` → `claim_declared_pins` → `coerce_params` →
`allocate_unit_slots`.

**1.6 Separate warnings from the board.**
*Edit* `model.rs`, `lower.rs`, `element.rs`, and every `Board` literal in
`emit` and `espforge-core`.
```rust
pub struct LoweredBoard { pub board: Board, pub warnings: Vec<Diagnostic> }
```
`Board` loses `warnings`. `lower()` returns `Result<LoweredBoard, Vec<Diagnostic>>`.
Callers: `espforge-core/src/pipeline.rs`, `espforge-core/src/project.rs`,
`emit` tests, `espforge/tests/support/*`.

**Gate:** `just gates`. 61/61 byte-identical.

**Stop rule:** the goldens are sensitive to the order diagnostics are printed
in. If 1.3 or 1.4 changes it, restore the pass order rather than the output.

---

### Phase 2 — Typed framing and binding, not typed buses

**Goal:** delete the one property-bag variant that hides a type, without
regressing the catalogue. Effort: **S**. Blast radius:
`elements/resource.rs`, `emit/codegen/emit/{bus,raw,templates}.rs`.

**2.1 Type the UART framing.**
*Edit* `espforge-elements/src/resource.rs` (674 lines). Delete
`ResourceParam::Framing` and the `"framing"` map key. `Resource` gains
`pub framing: Option<Framing>`; `<uart>` is the only class that sets it, and
every other class leaves it `None`. `Resource::framing()` reads the field, and
emit reads `resource.framing()` exactly as it does today.

**2.2 Type the RMT binding.**
*Edit* `resource.rs`. Replace `ResourceBinding`'s `params` bag with a
`TransportBinding` that keeps the catalogued classes generic and types the
hand-written one:
```rust
pub enum TransportBinding {
    Catalogue(BTreeMap<String, ResourceParam>),   // i2c, spi, ledc, pcnt, uart
    Rmt { channel: u8, direction: RmtDirection, clk_divider: u8,
          idle_level: RmtLevel, carrier: Option<Carrier> },
}
```
`address()`, `spi_config()`, `cs_polarity()`, `channel()`, `direction()`,
`clk_divider()`, `idle_level()` and `carrier()` keep their names and read the
right arm. `<rmt>` is hand-written, so no catalogue block changes.

**2.3 Leave the catalogue buses alone (D-10).**
`i2c`, `spi`, `ledc` and `pcnt` keep their named maps. Their holes
(`{pin:sda}`, `{param:frequency}`, `{bind:cs_idle}`, `{bind:cs_polarity}`) are
what `peripherals.kdl` declares, and a fixed enum cannot express them without
moving tag knowledge into the generic recipe.

**Gate:** `just gates`, 61/61 byte-identical, `class_names_are_compared_in_a_shrinking_number_of_places`
still reports an empty list.

**Stop rule:** if a template hole needs a name that is not in the resource's
maps, that class belongs in the catalogue, not in a new enum variant.

**Phase 2 status (complete).** 2.1–2.3 are landed. `ResourceParam` lost
`Framing`; `Resource::framing` reads a field that only `<uart>` sets.
`ResourceBinding`'s map became `TransportBinding::{Catalogue, Rmt}`, and every
accessor kept its name: the typed arm answers `channel`, `direction`,
`clk_divider`, `idle_level` and `carrier`, and the catalogue arm answers
`number`, `text`, `flag` and `TransportBinding::param`. `slot("channel")` now
answers only for a catalogue binding, because `<rmt>` no longer copies its
channel into the slot map. The catalogue buses kept their named maps (2.3).
Goldens stayed byte-identical.

---

### Phase 3 — One instantiation pass, inside `espforge-emit`

**Goal:** remove `RustType`/`RustPath`/`RustExpr`/`Step`/`FactoryArg` and
dependency merging from `espforge-elements`. Effort: **L**, the biggest phase.
Blast radius: `elements`, `emit`, `core`.

**3.1 Define the pure device data.**
*Edit* `espforge-elements/src/model.rs`. `Driver` keeps only what lowering
knows:
```rust
pub struct Driver {
    pub feature: String,
    pub deps: Vec<String>,
    pub external: bool,
    pub pins: Vec<ClaimedAuxPin>,          // name, pin, direction, level, pull, open_drain, optional
    pub attrs: BTreeMap<String, AttrValue>, // coerced explicit + defaulted values
    pub manifest: Option<String>,
    pub runtimes: RuntimeSupport,
    pub exclusive_crates: Vec<String>,
    pub init: Init,
}
```
`ProtocolService` keeps `tag`, `id`, `network`, `feature`, `heap_bytes`,
`manifest`, and its `attrs`. Delete `ty`, `new`, `args`, `fallible`,
`factory_args`, `steps`, `async_*`, `bus_index`, `config`, `config_fields`,
`extra_args`, `storage`, `dependencies`.
`AttrValue` is the owned coerced value plus its source span (D-9). That is one
coercion path, no lifetime on `Board`, and a template hole that cannot be
filled stays a located diagnostic after the move.

**3.2 Move the helpers into `espforge-emit/src/instantiate/`.**
Move from `espforge-schema/src/syntax.rs` and `espforge-elements`:
`TypeTemplate::fill`, `MappedValue`, `ServiceExprTemplate::fill`,
`RustExpr::splice`, `Step` instantiation, `FactoryArg` pin rebuilding,
`Dependency::{same_source, absorb, use_mode}`, `DRIVER_DEPENDENCY_CONFLICT`.
**Keep in `espforge-schema`:** load-time validation only (`substitute`,
`step_call`, `is_step_receiver`, `uses_placeholder`, `SENTINEL`). A malformed
template must still fail when the schema loads, not when a project builds.

**3.3 One pass fills every placeholder.**
`instantiate(&Board, &Schema) -> Result<EmitPlan, Vec<Diagnostic>>` fills `{size}`,
`{address}`, `{bus_device}`, `{spi_device}`, `{receiver}`, `{pin:..}`,
`{bind:..}` and every `__espforge_*` sentinel. A failure is a `Diagnostic` built
from the `AttrValue` span that produced it; `espforge-core::project::check`
already calls `generate_from_board`, so the same errors reach `check`. After
this phase the string
`__espforge_` appears in exactly two places: the schema's validator and the
instantiator's tests. `espforge-emit/src/codegen/emit/mod.rs` and
`rust.rs:1324` assert that no sentinel survives to output.

**3.4 Stop mutating the board for package paths.**
*Edit* `espforge-core/src/drivers.rs` and `espforge-emit/src/codegen/cargo.rs`.
Delete `resolve_package_paths(&mut Board, …)` (D-11). `GenerateInput` gains
`source_dir: Option<&Path>`, the same input 3.5 already changes. The Cargo
emitter resolves each `Dependency::path` against it and reports a path outside
the sandbox as the user error it reports today. `.espforge/drivers.lock` keeps
the relative path it stores now (`lock_entry`), and `check` gains the
containment check it lacks.

**3.5 Pass the schema to emit.**
*Edit* `espforge-emit/src/lib.rs`:
`generate_from_board(input: GenerateInput<'_>)`. Update the three call sites in
`espforge-core` and the unit tests. `espforge-emit/src/codegen/test_support.rs`
builds pure `Board` fixtures with `attrs` maps instead of
`RustType::parse("espforge_runtime::…")`.

**3.6 Divide `espforge-emit/src/lib.rs` into `lib.rs` (IO) + `pipeline.rs`
(instantiate → emitters).** Do this inside P3, because the input type changes
here anyway.

**Gate:** `just gates` **and** `just gates-slow`. 61/61 byte-identical,
`emit_invariants` 15/15, `panic_budget` 0.

**Stop rule (kill criteria).** If, after 3.2 and 3.3, more than 5 goldens still
differ and the cause is not a single known formatting rule, stop and revert
P3.3 only. Keep 3.1, 3.2, 3.4 and 3.5: they are useful alone, and the
half-instantiated `Driver` can stay one more phase.

**Phase 3 status (in progress).** 3.4 and 3.6 are landed. `GenerateInput`
replaced the six positional arguments and carries `source_dir`;
`resolve_package_paths(&mut Board, …)` is gone, and the Cargo emitter resolves
each dependency's relative `path` against its manifest's directory. A path that
is unreadable or escapes the project is a `PackagePathError`, so the CLI still
reports it as a user error, and `check` now catches the same failure because it
calls the generator. `espforge-emit/src/lib.rs` is the IO side and
`pipeline.rs` holds `generate_from_board`.

The owned half of 3.1 is landed: `espforge-elements/src/model.rs` has
`AttrKind`, `AttrValue { value, span }` (D-9) and `ClaimedAuxPin`, and lowering
fills them. `Driver` carries `attrs`, `exclusive_crates` and
`pins: Vec<ClaimedAuxPin>`; `ProtocolService` carries `attrs` and `manifest`.
`dynamic_attrs::ValidatedAttrs::owned` is the one copy from a borrowed coerced
value to the owned shape, and a composed part's `attrs` hold the values it
reads from the composite, so no `Bindings` lookup is needed later. Goldens
stayed byte-identical.

The instantiation pass is landed as `espforge-emit/src/instantiate/mod.rs`:
`instantiate(&Board, &Schema) -> Result<EmitPlan, Vec<Diagnostic>>` derives each
driver's type (through `TypeTemplate::fill`), constructor, arguments, bus index,
factory arguments and both step lists from `Driver.attrs`, `Driver.pins` and the
schema recipe, and each service's type, constructor, storage, config fields and
arguments from its `attrs`. Two mapped values are resolved where they were:
`{address}` through `recipe.address_map`, and every `arg` slot through its
`map`. A hole it cannot fill is a `Diagnostic` at the span of the `AttrValue`
that produced it, so the move keeps located errors.

The pass now runs on every real board: `GenerateInput` carries `schema` (3.5),
`generate_from_board` instantiates before any emitter reads the board, and
a failure becomes `instantiate::UnfilledHoles`, which `espforge-core` maps to
`ProjectError::Spec` so the diagnostics render like any other spec error.
`same_as_lowered` proved the plan equal to the parsed fields through the 61
goldens and is now deleted with those fields.

The emitters now read the plan: `collect(board, plan)`, `rust::generate(…,
plan)` and `codegen::generate(…, plan, …)` carry it, `emit/device.rs` reads
`DriverPlan` for the type, constructor, arguments, bus index, factory
arguments and both step lists, and `emit/service.rs` reads `ServicePlan` for
the type, constructor, storage, config and arguments. `DriverPlan` gained
`external`, because the `.map_err` shape is emission's decision. The goldens
stayed byte-identical after the switch. `cargo.rs` still reads
`Driver::dependencies`, because dependency merging is part of 3.2.

`ProtocolService` is trimmed: it keeps `id`, `tag`, `network`, `feature`,
`heap_bytes`, `attrs` and `manifest`. The service recipe's Rust rendering
(`ty`, `new`, `storage`, `config`, `config_fields`, `extra_args`) is deleted
from `espforge-elements/src/services/recipe.rs`; lowering keeps its own
checks (non-empty, minimum, window, TLS) and records every value in `attrs`.
The elements tests now check those values, and the rendering is covered by
two new `instantiate` tests (a config client, and a const attribute that
parameterizes the types). The service fixtures build a `ServiceFixture`, a
service plus the plan emission reads. Goldens stayed byte-identical.

`Driver` is trimmed too: it keeps `feature`, `deps`, `pins`, `attrs`,
`runtimes`, `init`, `async_feature`, `external`, `exclusive_crates`,
`dependencies` and `manifest`. The lowered type, constructor, argument list,
bus index, factory arguments and both step lists are gone, together with the
element-side helpers that built them (`slots`, `resolve_steps`, `mapped`,
`type_template`, `rust_path`, `rust_expr`). The unit fixtures now wrap a board
in `FixtureBoard` (board plus plan maps) and state a step or a factory
argument on the plan, so `test_support::plan` and `test_support::parts` are
gone. Goldens stayed byte-identical.
3.2 is landed for the dependencies: `Driver` no longer carries a
`Dependency` list and `Board::driver_dependencies()` is deleted. The plan holds
what lowering knows (`DriverPlan.deps`, `manifest`, `dependencies`, and whether
the device resolves async) and
`espforge-emit/src/instantiate/dependencies.rs::merge` applies
`use_mode`, fills a bundled driver's crate list, merges by package and keeps
the `DRIVER_DEPENDENCY_CONFLICT` message, which `cargo.rs` still wraps in the
typed error 0.7 added. `cargo::manifest`/`manifest_at` take the plan, and
`dependency_origins` is gone: the merge records the first driver's tag and
manifest per package, in board order. The exclusive-crate check reads
`Driver.exclusive_crates` instead of the deleted list. Coverage that lowering
used to carry moved with the code: two `instantiate` tests (the board decides a
per-mode crate's half, with the per-mode probe; a display and a manifest-only
sensor both reach the plan) plus three unit tests in `dependencies.rs`.
`Step` and `FactoryArg` instantiation already lived in the pass; the two types
stay in the model until Phase 4 moves it, and so does `Dependency` with its
`same_source`/`absorb`/`use_mode` methods — only the merge moved, and only
emit calls them now.

---

### Phase 4 — Extract `espforge-ir`

**Goal:** break `espforge-emit → espforge-elements` and
`espforge → espforge-elements` in production code. Effort: **M** (mostly file
moves). Blast radius: every crate.

**4.1 Create the crate.**
`espforge-ir/Cargo.toml` with `[lints] workspace = true` and
`version.workspace = true`. Add it to `[workspace] members` and
`[workspace.dependencies]`. Version stays `0.9.4`.

**4.2 Move the data.** Target inventory, by source:

| From | Lines | Content |
|---|---|---|
| `espforge-elements/src/model.rs` | 1769 | `Meta`, `Console`, `Runtime`, `OtaMeta`, `FlashSize`, `LoggerConfig`, `LogLevel`, `Ident`, `Pin`, `PinUse`, `Owner`, `OwnerKind`, `ClaimedPin`, `Conflict*`, `ResourceGraph`, `ReserveDecl`, `GpioDecl`, `Parity`, `StopBits`, `Framing`, `PinDevice`, `PinDeviceKind`, `PinsDevice`, `Device`, `Service`, `ProtocolService`, `Init`, `CsPolarity`, `BusDevice`, `Driver`, `RmtChannelDevice`, `RmtLevel`, `Carrier`, `Board`, `RuntimeSupport`, `BusMode` |
| `espforge-elements/src/resource.rs` | 674 | `Resource`, `ResourceKind`, `TransportBinding`, `SlotSpec` |
| `espforge-elements/src/pool.rs` | 176 | `SlotSpec` math, `carrier_ticks` |
| `espforge-elements/src/chips.rs` | 767 | `chips` (D-2: data + metadata projection) |
| `espforge-elements/src/services/wifi_station.rs` | 215 | `WifiStationService`, `Password` (data only; the lowering stays) |
| `espforge-elements/src/element.rs` | part | `RESERVED_IDENTS` |
| `espforge-elements/src/options.rs` | part | `ResolvedOptions`, `Resolved`, `Origin`, `Why`, `Answer`, `Answers`, `DerivedInputs` |

`espforge-ir` must name only `espforge-diagnostics` and
`esp-metadata-generated`. Not `espf`, `syn`, `quote`, `proc-macro2`, `kdl`,
`semver`, `linkme`, `anyhow`, `ureq`.

**4.3 Move the chips loader's return type.**
*Edit* `espforge-schema/src/chips.rs`: `load()` returns
`espforge_ir::chips::ChipMeta`. Add `espforge-ir` to the schema manifest.
`CHIPS_KDL` stays in schema.

**4.4 Rewire the workspace.**
* `espforge-elements` → `espforge-ir`, `espforge-schema`, `espf`, diagnostics,
  `linkme`. Remove `esp-metadata-generated` (now behind `ir`).
* `espforge-emit` → `espforge-ir`, schema, diagnostics,
  `esp-metadata-generated`, `syn`, `quote`, `prettyplease`, `toml_edit`.
  Remove `espforge-elements` from `[dependencies]`; add it to
  `[dev-dependencies]` (D-3).
* `espforge` → `espforge-ir` + `espforge-core`. Remove `espforge-elements`;
  keep it as a `[dev-dependencies]` entry for the tests that call `lower` and
  `chips` (four files).
* `espforge-core` → unchanged set plus `espforge-ir`.
* `espforge-runtime` and `espforge-drivers` unchanged: the runtime stays a leaf.

**4.5 Update the two ratchet tests.**
*Edit* `espforge/tests/boundaries.rs`: `MEMBERS: [&str; 11]`; add
`espforge-ir` to the "parser and schema layers" assertion; add a new test that
`espforge-ir` names none of `espf`, `syn`, `quote`, `kdl`, `linkme`, `semver`,
`espforge-elements`, `espforge-schema`.
*Edit* `espforge/tests/panic_budget.rs`: `BUDGET: [(&str, usize); 8]` with
`("espforge-ir", 0)`.

**4.6 Move the `esp_hal` ratchet base.**
`EMIT_HAL_PATHS` and the `espforge-elements` zero-list stay the same; add one
line to the doc comment that `espforge-ir` is covered by the new dependency
test.

**Gate:** `just gates-slow`. 61/61 byte-identical.

**Stop rule:** a circular dependency means D-2 is wrong for one type. Move that
type back into `espforge-schema`, not into `espforge-elements`.

4.1 is landed: `espforge-ir` is the eleventh member, with
`version.workspace = true` and `[lints] workspace = true`, listed in the root
manifest's `[workspace] members` and `[workspace.dependencies]`. The crate is a
doc comment and its two dependencies (`espforge-diagnostics`,
`esp-metadata-generated`) today, so nothing reads it yet; 4.2 moves the data in.
The version stays `0.9.4`. `justfile`'s bump comment now says ten pins instead
of nine, which is a count, not a version.

4.2 and 4.3 are landed (uncommitted with 4.1): the data lives in `espforge-ir`
(`model`, `resource`, `pool::carrier_ticks`, `chips`, `catalogue`, `options`,
`services::wifi_station`, `RESERVED_IDENTS`, `OptValue`); `espforge-elements`
keeps shims and the lowering-side helpers, and `espforge-schema::chips::load()`
returns `espforge_ir::chips::ChipMeta` with `espforge-ir` as a dependency.
Deviations from the table and D-2, all forced by the dependency rule (ir names
only diagnostics and `esp-metadata-generated`):
* `Codegen`, `BindingContract`, `UniqueParam`, `BindingStyle`, `CodegenMode`,
  `CodegenRuntime`, `DeviceValue`, `DeviceValueKind`, `PinDirection` and
  `OptValue` moved into ir and are re-exported by `espforge-schema`, because
  `Resource` (now in ir) holds them. research/21-overhaul wanted codegen
  templates out of ir; D-2's "no cycle" rule wins.
* `syn`-typed fields became text: `PinDevice.runtime: String`,
  `ResourceBinding.endpoint`/`async_endpoint: Option<String>`. Lowering
  validates them with `espforge_schema::{RustPath, RustType}`; emit re-parses
  and reports a bug on failure.
* `Step` and `FactoryArg` (both hold `RustExpr`) moved from the elements model
  into `espforge-emit::instantiate`, not into ir.
* Inherent impls on ir types that need `espforge-schema` became free functions
  in `espforge-elements`: `resource::{declared,i2c,spi}`,
  `devices::pin::pin_device`, `options::{answers_from_node,apply_flag,derived_inputs}`.
  The test-only `require_*` helpers became `#[cfg(test)]` extension traits
  (`ResourceRequire`, `ResourceBindingRequire`). `Lowered for Device` is gone
  (ir has inherent `overlay_attr`); `Lowered for PinDevice` keeps only `id()`.
  `Why::span`/`describe` are now `pub` in ir.
* Chips: ir holds the types, the metadata queries and `project()`; the
  catalogue-parse lookups (`all`, `get`, `defs`, `def`, `caps`, `description`,
  `ledc_caps`, `rmt_caps`, `pcnt_units`, `slot_table`, `CHIPS_KDL`) stay in
  `espforge-schema::chips`, which gains `esp-metadata-generated` as a
  dev-dependency for the moved tests. `MetaPinCaps`/`ChipRmt` are now
  `ChipPins`/`ChipRmt` in ir. `espforge-elements::chips` is a shim over both.
Note for 4.4: the `espforge` CLI calls `chips::defs()` (now in schema), so its
manifest needs `espforge-schema` unless that lookup moves back behind a shim.
Check totals after 4.2: ir 12, schema 134, elements 252 + 2, emit 136,
core 67 + 6 + 2, espforge 56; goldens 61/61 byte-identical.

4.4 to 4.6 are landed too (all of Phase 4, still uncommitted): manifests are
rewired, `espforge-emit` and `espforge` keep `espforge-elements` only as a
dev-dependency, `espforge-ir` re-exports the names `espforge-elements` used to,
and the ratchets are updated: `MEMBERS: [&str; 11]`,
`the_ir_layer_names_no_parser_emitter_or_schema`, `BUDGET: [(&str, usize); 8]`
with `("espforge-ir", 0)`, and the `EMIT_HAL_PATHS` doc line.
Deviation: `espforge` names `espforge-schema` in `[dependencies]`, because the
CLI calls `chips::defs()` (the KDL loader), and `doctor.rs` splits its chip
imports between `espforge_ir::chips` and `espforge_schema::chips`.
`espforge-core` adds `espforge-ir` to its manifest as planned (no code change).
Checks after 4.6: ir 12, schema 134, elements 252 + 2, emit 136,
core 67 + 6 + 2, espforge 56, boundaries 10, invariants 16, panic budget 2,
goldens 61/61 byte-identical.

---

### Phase 5 — One dispatch table

**Goal:** delete the parallel recipe tables and the re-lookup every element
does. Effort: **M**. Blast radius: `espforge-elements`. Keep `build.rs` (D-12).

**5.1 One table.**
*Edit* `schema.rs` (599 lines). Replace `pin_recipes`, `driver_recipes`,
`service_recipes`, `peripheral_recipes` and the linear searches over them plus
`registry::elements()` with one `BTreeMap<String, &'static dyn Element>`.

**5.2 Pass the definition in.**
*Edit* `element.rs`: `Element::lower(&self, node, element_def: &Element, cx)`.
An element stops looking itself up, and the `E1301` "not in session schema"
branch that the re-lookup forces disappears.

**5.3 Leave the attribute framework alone (D-12).**
`build.rs` keeps generating `Attrs` for the eight `HAND_WRITTEN` tags, and
`dynamic_attrs` keeps serving the recipe elements. Two readers of one schema is
a smaller cost than losing the compile-time field check.

**Gate:** `just gates-slow`. `panic_budget` 0 everywhere. Report the line count
of `espforge-elements/src` before and after.

**Stop rule:** if the dispatch change moves a diagnostic order, restore the
source order rather than the golden.

5.1 and 5.2 are landed (uncommitted): `Session` holds one
`BTreeMap<String, Box<dyn Element>>` built from the schema and the registry,
the four `*_recipes` vectors and their accessors are gone, and
`Element::lower` takes the definition the dispatcher passes in, so the
"not in the session schema" `E1301` branch is deleted from all four recipe
interpreters. `lower_section` now ties the session and context lifetimes.
Deviation: the map value is `Box<dyn Element>`, not `&'static dyn Element`,
because a session's recipe interpreters are owned by that session and are not
`'static`; a registered element is boxed through a forwarding
`impl Element for &'static dyn Element`. The registry tests now assert the
door through `session.schema().element(tag)` instead of the deleted accessors.
`espforge-elements/src` line count: 13399 before, 13416 after (+17: the
forwarding impl and its docs cost more than the four tables saved).
Checks: ir 12, schema 134, elements 252 + 2, emit 136, core 67 + 6 + 2,
espforge 56, boundaries 10, invariants 16, panic budget 2, goldens 61/61
byte-identical.

---

### Phase 6 — Delete `enum Source`, keep functions

**Goal:** delete the closed `enum Source` switchboard without a trait object
per file. Effort: **S**. Blast radius: `espforge-emit` only.

**6.1 Plain functions, not traits.**
`codegen::generate` keeps one list of `(path, kind)` in `plan.rs` and builds
each entry with a named function: `firmware`, `manifest`, `cargo_config`,
`esp_config`, `toolchain`, `wokwi`, `diagram`, `partitions`. That deletes the
closed `enum Source` and the match arm per file, and `FilePlan` keeps its
"sorted by output path" test. No `ArtifactEmitter` and no `ProjectLayer`: a
trait over four fixed artefacts adds indirection and does not remove the
ordering rule between them.

**6.2 Split `layer_overlay` into three ordered helpers.**
*Edit* `espforge-emit/src/project.rs`: `layer_cargo_extra`, `layer_partitions`,
`layer_wokwi`, called in that order. Each owns one rule (the `Cargo.extra.toml`
merge, the `--partition-table` runner patch, the `[[chip]]` block and diagram
check). The order must be the order today.

**Gate:** `just gates` + `just gates-slow`, 61/61 byte-identical,
`emit_invariants` 15/15.

**Stop rule:** if a golden differs by file order only, the plan's sort is
missing. Fix the sort, do not touch the functions.

6.1 and 6.2 are landed (uncommitted): `enum Source` is deleted. `plan.rs`
now stores `PlannedFile { out_path, build: FileBuilder }`, where `FileBuilder`
is a plain function pointer `fn(&BuildContext<'_>, &'static str) -> Result<String>`.
`codegen/mod.rs` defines the eight named builders (`firmware`, `manifest`,
`cargo_config`, `esp_config`, `toolchain`, `wokwi`, `diagram`, `partitions`)
and `generate` walks the plan calling `(file.build)(&context, file.out_path)`.
The plan tests compare builders with `std::ptr::fn_addr_eq`; `PlannedFile`
and `FilePlan` no longer derive `PartialEq`/`Eq` (the derive warned about
function-pointer comparison).
`project.rs`: `layer_overlay` keeps the file-replacement loop, then calls
`layer_cargo_extra`, `layer_partitions`, `layer_wokwi` in that order.
Checks: emit 136, core 67 + 6 + 2, espforge 56, boundaries 10, invariants 16,
panic budget 2, goldens 61/61 byte-identical.

---

### Phase 7 — Substrate inventory, no module unless needed

**Goal:** write down what a second backend would need, and move nothing that is
already behind the runtime. Effort: **S**. Blast radius: `research/` only,
unless 7.1 finds an assumption outside `espforge-runtime`.

**7.1 Inventory, with a stop.**
Read `espforge-schema/src/peripherals.kdl` and the `esp_hal` sites the ratchet
counts (`codegen/rust.rs` 16, `codegen/emit/logger.rs` 6,
`codegen/emit/device.rs` 2). Write the result into
`research/22-substrate-seam.md`. The catalogue has zero `esp_hal` strings
today; every template names `espforge_runtime::*` (`LedcControllerStorage`,
`pcnt_block`). **If the inventory finds no `esp-hal` assumption the runtime does
not already own, P7 ends here.** No module, no trait, no golden change.

**7.2 Module only on a finding.**
If 7.1 finds an assumption a second backend must restate, move exactly those
sites into `espforge-emit/src/substrate/esp_hal.rs` behind a plain struct.
Move content, do not rewrite it; the `EMIT_HAL_PATHS` list moves with them, and
the output stays byte-identical.

**7.3 The ADR.**
`research/22-substrate-seam.md` states what `esp-idf` needs (target triple,
`std`, `sdkconfig.defaults`, `embuild`, raw peripheral types) and the trigger
for a `SubstrateBackend` trait: *a working `espforge-runtime` build on
`esp-idf`*. No trait before that trigger.

**Gate:** `just gates`. 61/61 byte-identical, no file moves unless 7.1 found
one.

7.1 found one class of assumption, so 7.2 and 7.3 are landed (uncommitted).
The catalogue, the driver manifests and `espforge-schema` name no `esp_hal`
at all; the runtime owns every bus, pin and device spelling. Outside it,
emission still spells two things the generated file must spell itself: the
handle type (`esp_hal::peripherals::X<'static>`) and the entry point (`init`,
the `Peripherals` split, `#[esp_hal::main]`/`#[esp_rtos::main]`, the embassy
`TimerGroup` start, and the boot-failure wait). Both now live in
`espforge-emit/src/substrate/esp_hal.rs` behind `struct EspHal`, seven
associated functions that return the same token streams the call sites
inlined; nothing was rewritten, so all 61 goldens are byte-identical.
`codegen/rust.rs` and `codegen/emit/device.rs` keep only a module-path `use`
and the test assertions that check the emitted text. The ratchet moved with
the code: `EMIT_HAL_PATHS` is now `substrate/esp_hal.rs` 9,
`substrate/mod.rs` 1, `codegen/rust.rs` 6, `codegen/emit/device.rs` 1,
`codegen/emit/logger.rs` 6 — the last is a log target prefix, not a path.
`research/22-substrate-seam.md` records the inventory and the ADR: no
`SubstrateBackend` trait before a working `espforge-runtime` build on
`esp-idf`; the ADR lists what that backend needs (entry point, raw handles,
`std`, `sdkconfig.defaults`/`embuild`, an Xtensa triple, console and panic).
Checks: ir 12, schema 134, elements 252 + 2, emit 136, core 67 + 6 + 2,
espforge 56 (boundaries 10, invariants 16, panic budget 2, goldens 1 passed /
1 ignored), `cargo fmt --all -- --check` clean.

---

### Phase 8 — Optional: diagnostic wording pass

**Goal:** remove the per-tag `describe()` / `conflict_diagnostic()` string glue
(`devices/mod.rs`, `services/mod.rs`, `peripherals/recipe.rs::describe`,
`element.rs::display`). Effort: **M**. Blast radius: `espforge-elements` and
every snapshot test.

Do this only after P0–P7 are merged, and only as a deliberate pass that updates
the snapshot expectations in the same commit. It is the one phase where a
golden diff is expected, because diagnostic text is user-facing output.

**Gate:** `just gates-slow`, with the changed snapshots reviewed line by line.

**Phase 8 status (complete, uncommitted with 4.1–7.3).** One module now owns the
wording: `espforge-elements/src/wording.rs::attribute_problem(cx, node, tag,
element, invalid, issue)`, with `accepted(element, attr)` naming the values the
definition allows. Deleted: `devices/mod.rs::invalid_element` and `expected`,
`services/mod.rs::invalid_element`, `devices/pin.rs::invalid`,
`peripherals/recipe.rs::describe` and `accepted_values`, the `describe` of
`peripherals/{gpio,uart,rmt,wifi}.rs` and `services/wifi_station.rs`, and
`element.rs::display` (its two shapes are now one `element_name(owner, slug)`).
What an element still states is the tag and one code: a closure `|attr| code`,
so `led`/`button` keep `E0601`/`E0602`, `gpio` keeps `E0502`/`E0503`, `rmt`
keeps its id and frequency codes, and the catalogue keeps `mode` `E0509` and
`resolution`/`timer` `E0525` (`code_of`).

The wording changed where it had drifted:
* a missing attribute is `<tag id=".."> is missing \`attr\`` everywhere (was
  `needs a numeric tx=..`, `needs an id=..`, and `Missing required attribute
  'pin'`);
* a bad value is `attr="v" must be <the definition's values>` (was `has an
  invalid attr="v"`, or a literal `"true" or "false"` for every attribute);
* the title is `invalid <tag>` (was `invalid uart pin`, `invalid gpio
  direction`, `invalid rmt frequency`, `invalid i2c mode`);
* a misspelled attribute is titled `unknown attribute` (was `invalid led` for a
  `<led>`) and a repeated one `duplicate attribute`.

No golden moved: diagnostics are not part of a generated project, so the 61
goldens are byte-identical. The snapshot expectations that did move are three
lines in `espforge-elements/src/lower/tests/peripherals.rs` (two titles and the
`pull_up` label). The codes and the primary spans are unchanged.
Checks: fmt clean, ir 12, schema 134, elements 252 + 2, emit 136, core 67 + 6 +
2, espforge 56 (boundaries 10, invariants 16, panic budget 2, goldens 1 passed /
1 ignored); clippy reports only the warnings that predate this phase.

---

## 7. Verification matrix

| Gate | Command | When | Must hold |
|---|---|---|---|
| Format + host lint | `cargo fmt --all -- --check`; `just check-fast` | every commit | clean, clippy 0 errors |
| Target build | `just check-target` | every commit | `espforge-runtime`, `espforge-drivers` build on `riscv32imc`/`riscv32imac` |
| Workspace tests | `cargo test --workspace` | every commit | all pass |
| Boundaries | `cargo test -p espforge --test boundaries` | P4, after | DAG holds; new `ir` rules pass |
| Panic budget | `cargo test -p espforge --test panic_budget` | every commit | 0 in all member crates, including `espforge-ir` |
| Emit invariants | `cargo test -p espforge --test emit_invariants` | P3, P6 | 15/15 |
| Golden parity | `cargo test -p espforge --test golden_projects -- --ignored` | every commit | 61/61 byte-identical (except P8) |
| Slow gates | `just gates-slow` | P3, P4, P5, P6, P8 | `compile_fail`, `generated_projects_compile` pass |
| One hand check | build one `esp32s3` generated project | phase close | firmware builds |

`just gates` already chains the first five; use `just gates-slow` at the
phases marked above.

---

## 8. Non-goals and guardrails

* **No version bump.** `version = "0.9.4"` stays, in the workspace and in
  `[workspace.dependencies]`.
* **No `.github/workflows/` edits.** The local `just` recipes are the gate.
* **No user-facing syntax change.** `.espf` and `.kdl` files keep their
  spelling.
* **No `espforge-instantiate` crate.** Instantiation is a module of
  `espforge-emit` (D-7).
* **No `quote!` or `esp_hal` in `espforge-elements` or `espforge-ir`.**
  `boundaries.rs` keeps both at zero.
* **No `SubstrateBackend` trait with one implementation** (D-5).
* **No phantom-type pipeline in `lower.rs`** (D-8).
* **No `UPDATE_GOLDENS` in P0–P7** (D-6).
* **No boxing or size changes to `Device`.** The `large_enum_variant` note in
  `model.rs` is a separate change and stays a warning.

---

## 9. Traceability

| Source section | Phase |
|---|---|
| overhaul §1 diagnosis | P0–P3 |
| overhaul §2 crate split | P3, P4 |
| overhaul §3 state machines 1, 2 | P1.1, P1.2, P0.3 |
| overhaul §3 state machine 3 (options) | P1.3 |
| overhaul §3 state machine 4 (bus/exclusive mode) | P1.2, P0.6 |
| overhaul §3 state machine 5 (typed resources) | P2 |
| overhaul §3 state machine 6 (core/pin/lifecycle) | P1.4, P0.5 |
| overhaul §4 Phase 0 | P0 |
| overhaul §4 Phase 1 | P1 |
| overhaul §4 Phase 2 (instantiate) | P3 |
| overhaul §4 Phase 3 (typed resources) | P2 (moved before P3, per D-1) |
| overhaul §4 Phase 4 (`espforge-ir`) | P4 |
| overhaul §4 Phase 5 (build.rs, dispatch) | P5 |
| overhaul §4 Phase 6 (wording) | P8 |
| espforgeemit Seam 1 | P6 |
| espforgeemit Seam 2 | P7 |
| espforgeemit `peripherals.kdl` catch | P7.1, P7.4 |
| orthogonal (references only) | no phase; it is the design rationale for P2, P4, P6 |

---

## 10. Order of work, at a glance

```text
P0  hygiene + 6 fixes                elements, core        S/M   green
P1  state machines                   elements, emit reads  L    green
P2  typed framing + RMT binding      elements, emit        S    green
P3  instantiate in emit              elements, emit, core L    green (stop rule)
P4  espforge-ir                      all members           M    green
P5  one dispatch table               elements              M    green
P6  functions, no `enum Source`      emit only             S    green
P7  substrate inventory + ADR        research only         S    green
P8  wording (optional)               elements + snapshots  M    expected diffs
```

Do them in this order. P0 and P1 need no new crate and fix real defects, so
they are worth shipping even if the rest is postponed. P3 is the phase that
decides whether P4–P6 are cheap or expensive; run its stop rule without
sentiment.
