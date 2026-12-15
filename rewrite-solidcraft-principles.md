# Rewrite to SolidCraft Principles — Plan

**Supersedes** `research/20-greenfield.md` (whose intended output name was
`rewrite-solidcraft-ground-up.md`). This document replaces it, because that
proposal was written from a stale picture of the tree: roughly a third of the
"ground-up" target it describes already exists, several of its measurements
are wrong, its phase order cannot stay green, and two of its guarantees are
weaker than advertised. Every correction is stated with the evidence.

**Baseline:** workspace `0.9.4`, branch `dev`, audited 2026-12-11.

**Hard constraints** (from `AGENTS.md`, non-negotiable):

1. Never bump the `espforge` version.
2. Never modify `.github/workflows/`.
3. Therefore every gate below runs through `just` and `cargo test` locally, and
   the two CI workflows stay exactly as they are. A gate that only runs on one
   machine is a habit, not a gate — so each gate is either a plain `cargo test`
   (reachable from `just check-full`) or explicitly marked **local-only**.

---

## 1. Baseline audit

Measured, not estimated. `rust` lines exclude `target/` and the vendored
`.esphal/` checkout.

| Crate | src lines | Files | Role today |
|---|---:|---:|---|
| `espf` | 1,509 | — | Winnow ESPF parser, spans, value tree |
| `espforge-diagnostics` | 811 | — | `DiagCode`, snippets, JSON? **no** |
| `espforge-schema` | 10,793 | 6 | `espf.schema.kdl`, `peripherals.kdl`, `peripheral.rs`, `driver.rs`, `syntax.rs`, `requirement.rs` |
| `espforge-elements` | 16,325 | 35 | Pure IR: `Board`, `ResourceGraph`, `Resource`, `SlotSpec`, `BindingContract`, `linkme` registry — **~3.5k of it is `lower/tests/`** |
| `espforge-core` | 3,927 | 9 | source discovery, substitutions, `drivers.rs`, `fetch.rs`, pipeline |
| `espforge-emit` | 7,878 | 25 | Rust Cargo/TOML/KDL backends, `equiv.rs`, `overlay.rs` |
| `espforge-runtime` | 5,890 | 20 | `no_std` HAL seam + services |
| `espforge-drivers` | 942 | — | Bundled `no_std` glue |
| `espforge` (CLI) | 2,162 | — | 10 subcommands + `mod.rs` |
| `espforge-examples` | 2,059 | — | 34 embedded examples |

Other facts the plan is built on:

- **61 golden directories, 823 files**, byte-compared, discovered from each
  example's `example.toml` (`espforge/tests/golden_projects.rs`).
- `espforge-elements` has **zero** `esp_hal` and **zero** `quote!` occurrences,
  enforced *exactly* by `espforge/tests/boundaries.rs` (not a ceiling).
- Panic-class sites in **production** code, as `espforge/tests/panic_budget.rs`
  counts them (test-only files and inline `#[cfg(test)]` excluded): `elements`
  **45**, `emit` **26**, `schema` **5**, `espf` **1**, CLI **1**, `core` **0**,
  `diagnostics` **0** — **78** total.
- `--format json` does not exist anywhere in the CLI (grep: 0 hits).
- Chips are served from `espforge-elements/src/chips.rs` (795 lines:
  `PinCaps`, `RmtCaps`, `LedcCaps`, `ChipDef`, `SlotTable` readers) and read
  by `doctor.rs`, `new.rs`, `espforge-core/src/spec.rs`, `emit/codegen/wokwi.rs`.
- CI targets:   `riscv32imc`, `riscv32imac`, `riscv32imafc` only. **No Xtensa.**
  `esp32s3` compilation is already documented as out of scope in
  `generated_projects_compile.rs`.

**Phase 0 gate baseline (2026-12-11)** — the numbers the new tests ratchet, so
any drift shows up as a failing assertion rather than a stale sentence:

| Measurement | Baseline | Ratcheted by |
|---|---:|---|
| Golden directories / files | 61 / 823 | `golden_projects.rs` (discovery) |
| Embedded examples | 34 | `golden_projects.rs` (discovery) |
| `esp_hal` outside `espforge-runtime` | schema 24, emit 49, elements 0 | `boundaries.rs` |
| Production panic sites (§4) | 78 | `panic_budget.rs` |
| `unsafe` in emitted `generated.rs`/`main.rs` | 154 | `emit_invariants.rs` (inv 1) |
| `clone_unchecked` / `registry.peripherals` in emitted text | 154 / 238 | `emit_invariants.rs` (inv 2) |

### 1.1 What the greenfield doc proposed that is already true

| Greenfield item | Reality |
|---|---|
| `espforge-elements` is pure IR, `espforge-ir` in all but name | Done; `quote!`/`esp_hal` ratchets are at 0/0 |
| `linkme`-registered contracts | Done; `registry.rs` + 8 modules, with a two-doors coherence test |
| `<reserve>` moves peripherals by value, no `unsafe` | Done; asserted at `emit/codegen/rust.rs:930` |
| `Resource` + `SlotSpec` + capability `provides` replace a closed `Bus` enum | Done; `resource.rs`, `pool.rs`, `BindingContract` |
| External building blocks are KDL `format_version 2` with `syn`-checked templates | Done for peripherals: `espforge-schema/src/peripheral.rs` (1,763 lines) parses `peripherals.kdl`; done for drivers in `driver.rs` (4,626) |
| Runtime builders `I2cBus::build_in`, `SpiBus::build_in`, `LedcTimer::build_in`, `PwmChannel::build`, `PcntUnit`, `RmtBlock` | Done; `espforge-runtime/src/hw/*` |
| Tournament-style archetype compile matrix | Prototype exists: `espforge/tests/generated_projects_compile.rs`, ~30 curated cases incl. multi-drop I2C, deferred factories, manifest-only drivers, const-generic slots |
| Negative compile gate | Exists: `espforge/tests/compile_fail.rs`, deliberately no `trybuild` (host can't see `esp_hal`) |
| `xtask layers` | Exists as `espforge/tests/boundaries.rs`, including a shrink-only class-literal ratchet |
| Retire per-tag `E05xx` codes | Mostly moot: the catalogue already carries `diagnostics invalid_id="E0504" …` as **data** per class; only 3 code literals remain in Rust |

Consequence: this is **not** a greenfield rewrite, and the plan must not behave
like one. What remains is four real gaps (§2), one optional consolidation
(§2.5), and one verification restructuring (§2.7).

### 1.2 What the greenfield doc got wrong

| Claim | Correction |
|---|---|
| "59 golden directories" | 61 directories, 823 files |
| Phase 1 = make `espforge-elements` pure | Already pure; re-doing it would burn the phase budget on a no-op |
| Built-ins should become Rust `#[derive(Deserialize)]` contract modules | Rejected — see §3.2. There is no serde deserializer for ESPF, `espf` is a winnow line parser, and it would recreate exactly the two-doors split (`build.rs::Attrs` vs `dynamic_attrs::coerce`) that `research/19` removed |
| Replace goldens with semantic AST assertions, "stronger guarantees" | Half true. Compile gates are stronger; per-file AST assertions are strictly **weaker** than a byte diff (they only catch what you remembered to assert). Plan keeps goldens until a coverage-proved replacement exists (§5) |
| `cargo xtask layers/coverage/target-matrix` from commit 1 | Rejected — `just` is the runner here, `boundaries.rs` already enforces layers, and new `xtask` targets could never be CI-enforced under constraint 2 |
| Zero `unwrap/expect/panic` in L0–L4 as a phase bullet | A 78-site project (production code); needs a ratchet and per-crate targets, §4 |
| DST for `I2cBus`/`SpiBus`/`RmtBlock`/`PcntUnit` | Impossible as stated: `esp-hal` is `[target.'cfg(riscv32|xtensa)'.dependencies]`, invisible to host builds. Only services and trait-generic code are host-testable (§7.2) |
| Phase 1 (runtime) then Phase 4 (emitter), each ending green | Breaks §6.3: the two must land in one atomic change or the repo is red for weeks |

---

## 2. The actual gap list

### 2.1 Gap A — the HAL seam still leaks above the runtime

`esp_hal` appears in exactly these places outside `espforge-runtime`:

| Location | What it spells | Fix |
|---|---|---|
| `espforge-schema/src/peripherals.kdl` | `esp_hal::time::Rate::from_khz/from_hz`, `esp_hal::spi::Mode::_N`, `esp_hal::gpio::Output::new`, `gpio::Level`, `gpio::OutputConfig`, `esp_hal::ledc::timer::Number::TimerN`, `esp_hal::pcnt::Pcnt::new` | Runtime aliases; templates name only `espforge_runtime::*` |
| `espforge-schema/src/driver.rs` ~3205–3217 | `esp_hal::gpio::Output::new(unsafe { …clone_unchecked() }, esp_hal::gpio::Level::{} , esp_hal::gpio::OutputConfig::default())` and the `Input`/`Bidirectional`/`OpenDrainPin` variants | Runtime constructors taking an owned pin |
| `espforge-emit/src/codegen/emit/{bus.rs:40,46, templates.rs:83, pin.rs:24}` | `unsafe { registry.peripherals.X.clone_unchecked() }` | Phase B ownership change |
| `espforge-emit/src/codegen/emit/{logger.rs, device.rs, rust.rs}` | `esp_hal::…` idioms for timer group, uart framing, rmt | Runtime aliases |

The whole catalogue path funnels through **one function**, `templates.rs::registered()`:

```rust
/// `unsafe { registry.peripherals.GPIO6.clone_unchecked() }`.
fn registered(name: &str) -> String {
    format!("unsafe {{ registry.peripherals.{name}.clone_unchecked() }}")
}
```

used for both `{peripheral}` and every `{pin:…}` hole. That is why Gap A and
Gap B are one change with one choke point, not two projects.

### 2.2 Gap B — ownership is still `unsafe` clone

`main()` builds `PeripheralRegistry::new(peripherals)` (emitted at
`codegen/rust.rs:176–180`, instantiated at `:522` and `:566`) and hands
`&mut PeripheralRegistry` to `Devices::new` / `Services::new`. Every element
then clones its peripheral out of that reference with `clone_unchecked`, and
`ResourceGraph` is the only thing preventing a double clone.

### 2.3 Gap C — 78 panic-class sites in `L0`–`L4`

Production sites only (`espforge/tests/panic_budget.rs` is the counter; test
code and `test_support.rs` are excluded). Concentrated in `espforge-elements`
(45), then `emit` (26), `schema` (5); `core` is already at 0 — its 49 grep hits
were all inline unit tests. Phase B added two `emit` sites (the `shared_*`
template renders), so the table now reads 80 and `emit` 28; Phase C removes
them with the rest.
The `Resource::require_pin` / `require_number` family is the paradigm case: it
`debug_assert!`s and then `panic!`s under the comment "a missing one is an
internal bug, not a user error". That is a true statement and still not a
design: emission already has the vocabulary to say "this template is not
available" (`render()` returns `Option`), so the panic can become a structured
`EmitError::Internal` that `check` reports instead of aborting the process.
Phases C and D closed this: the accessors return `Option`, and the residual
"should not happen" cases are `E1301` (`codes::INTERNAL`), recorded once and
reported by `generate` instead of aborting it.

### 2.4 Gap D — no machine-readable output

`espforge check|gen|doctor|catalog` print terminal text. Editors, CI and agents
must scrape. The CLI is 2,162 lines, so this is contained, but it touches every
command module and should not be interleaved with the panic sweep.

### 2.5 Gap E (optional) — chip facts have four readers, one writer

`chips.rs` is the source; `wokwi.rs`, `doctor.rs`, `new.rs`,
`espforge-core/src/spec.rs` read it. A `chips.kdl` catalogue would make "add a
chip" one data block, cross-checked against `esp-metadata-generated` at test
time (already a dependency of `elements` and `emit`). Real value, low risk,
**gated** behind Phase E's entry criteria (§6.6) because it buys maintainability,
not correctness. **Landed as Phase H:** `espforge-schema/src/chips.kdl` is now
the one writer and `chips.rs` projects it.

### 2.6 What is explicitly *not* a gap

- `espf` parsing and spans: 1,509 lines, one panic site, `proptest` already in
  dev-deps. Leave it alone.
- `espforge-elements` architecture: leave the shape; only its panic sites and
  its `require_*` accessors change.
- Crate renames (`espforge-elements` → `espforge-ir`): rejected. It is a
  published crate; renaming under constraint 1 leaves `espforge-elements 0.9.4`
  orphaned on crates.io for a purely cosmetic win.
- Legacy `E05xx` renumbering: rejected. The codes are catalogue data and the
  diagnostics corpus pins the wording; a renumbering migration is user-visible
  churn with no behavioural gain. New codes get family prefixes (§3.5).

---

## 3. Target architecture

### 3.1 Layers, enforced by tests (no `xtask`)

```text
L0  espf · espforge-diagnostics · espforge-schema
    syntax, spans, KDL loaders, syn-checked templates, SemVer
L1  espforge-elements        pure IR + arbitration: no quote!, no esp_hal, no I/O
L2  espforge-core            discovery, env: substitution, driver fetch, pipeline
L3  espforge-emit            every TokenStream, every esp_hal construction
L4  espforge                 clap CLI, cliclack, exit codes
Target leaves                espforge-runtime · espforge-drivers (no_std, never
                             depended on by L0–L4)
```

Rules stay where they already live — `espforge/tests/boundaries.rs`:

1. Dependency-DAG assertions per member (already present).
2. `esp_hal` / `quote!` counts in `espforge-elements/src` must stay **exactly 0**
   (already present, exact not ceiling).
3. Bus-class string comparison is shrink-only (already present, currently empty).
4. **New**: `esp_hal` occurrences in `espforge-schema/src` and
   `espforge-emit/src` become an exact declared table, driven down to the
   Phase A target of `emit` = {the declared construction sites in
   `codegen/rust.rs`}, `schema` = {}.
5. **New**: network crates only in `espforge-core::fetch` (already asserted).

### 3.2 One validation path, KDL as the single door

Built-in peripherals stay **KDL catalogue entries** (`peripherals.kdl`), not Rust
`Params` modules. Rationale, stated so it is not re-litigated:

- `peripheral.rs` already parses `format_version 2`, `provides`, `kind`,
  `slot`, `binding`, `codegen`, per-class `diagnostics`, and `syn`-validates
  every template. A user package and a built-in entry go through the same
  parser, resolver, arbiter and emitter — the "same door" property that
  `research/19-rework-espforge-elements.md` §2.2 requires.
- Rust `Params` modules would need `serde` over an ESPF value tree that has no
  serde deserializer (`serde` is not a dependency of `espf` or
  `espforge-schema`), i.e. a new crate to rebuild attribute coercion that
  `dynamic_attrs::coerce` already does.
- The hand-written survivors stay hand-written for the reasons already recorded
  in `peripherals.kdl`'s header: `uart` (dual naming + `E0511`/`E0512` +
  framing), `rmt` (two-text gate + caps-derived default + channel pool),
  `gpio` (declaration, emits nothing), `wifi` (radio/heap/rtos startup),
  `reserve` (raw escape hatch). Each is a super::Element in `elements::peripherals`.

What changes is the **content** of the templates: `esp_hal::…` → `espforge_runtime::…`
(Gap A), and `{hole}` values that name a registry field become plain locals
(Gap B).

### 3.3 Runtime as the only HAL seam

Add to `espforge-runtime` (all `pub`, all `no_std`, no `esp_hal` in their
signatures):

```rust
// src/hw/config.rs (new)
pub use esp_hal::time::Rate as Frequency;   // `Frequency::from_khz(400)`
pub use esp_hal::spi::Mode as SpiMode;      // `SpiMode::_0`..`SpiMode::_3`
pub use esp_hal::gpio::{Level, Pull, OutputConfig};
pub fn output_pin(pin: impl OutputPin, level: Level) -> Output<'static>;
pub fn input_pin(pin: impl InputPin, pull: Pull) -> Input<'static>;

// src/hw/ledc.rs
pub use esp_hal::ledc::timer::Number as LedcTimerId;
pub use esp_hal::ledc::channel::Number as LedcChannelId;

// src/hw/pcnt.rs
pub fn pcnt_block(PCNT<'static>) -> esp_hal::pcnt::Pcnt<'static>;
```

The names are **re-exports and free functions**, not new types: the goal of
this phase is that no generated text and no `.kdl` entry spells `esp_hal`, not
that the runtime grows a parallel model of the HAL. Two constraints forced the
re-export shape:

- `OutputPin`/`InputPin` are type aliases a manifest's `type` string already
  names, and a type alias cannot carry an inherent `new`; the constructors are
  therefore `espforge_runtime::output_pin`/`input_pin`.
- `ledc::channel::Number`'s `Channel6`/`Channel7` are gated on the chip's
  channel count (six-channel parts lack them), so a runtime `enum` mapping digits
to variants cannot compile on every chip. The alias keeps the variant name and
lets the existing slot tables decide which digits are emitted.

`peripherals.kdl` then reads like:

```kdl
constructor #"let {handle}: espforge_runtime::I2cBus = espforge_runtime::I2cBus::build_in(&{storage}, {peripheral}, {pin:sda}, {pin:scl}, espforge_runtime::I2cConfig { frequency: espforge_runtime::Frequency::from_khz({param:frequency}) }).expect("…");"#
```

with `{peripheral}` = the moved local (`I2C0`), never a field expression.

**Acceptance:** `grep -c esp_hal espforge-schema/src` = 0 for `.rs`, 0 in
`*.kdl`; the two `Registered`-style helpers in `emit` no longer wrap clones.

### 3.4 Ownership by value

Landed shape of the emitted `main()` + `generated.rs` (see Phase B for why
`Devices::new` takes the claimed handles instead of the whole `Peripherals`):

```rust
// main.rs
let peripherals = esp_hal::init(esp_hal::Config::default());
let esp_hal::peripherals::Peripherals { GPIO7, GPIO8, GPIO9, LEDC, SPI2, TIMG0, FROM_CPU_INTR0, .. } = peripherals;
// … logger, timer group, rtos …
let devices = Devices::new(GPIO7, GPIO8, GPIO9, SPI2)?;
```

```rust
// generated.rs
impl Devices {
    #[allow(non_snake_case)]
    pub fn new(
        GPIO7: esp_hal::peripherals::GPIO7<'static>,
        GPIO8: esp_hal::peripherals::GPIO8<'static>,
        GPIO9: esp_hal::peripherals::GPIO9<'static>,
        SPI2: esp_hal::peripherals::SPI2<'static>,
    ) -> Result<Self, espforge_runtime::DeviceError> {
        static __SPI2_STORAGE: espforge_runtime::SpiBusStorage = …;
        let spi2_bus = espforge_runtime::SpiBus::build_in(&__SPI2_STORAGE, SPI2, GPIO8, GPIO7, cfg)
            .expect("…");
        let tft = TftFactory { sclk: SPI2, mosi: GPIO7, cs: GPIO9, /* … */ };  // deferred: raw values
        Self { tft, /* … */ }
    }
}
```

Design decisions, with their reasons:

- **No `PeripheralRegistry`, no `take()` method.** Rust has no safe field
  projection over a heterogeneous struct, so a `take()` would need a macro over
  40 names or `unsafe`. Destructuring expresses "these values are moved here,
  exactly once" in the language. The claim set is collected **at render time**
  (the same pass that emits `{peripheral}`/`{pin:…}`), so the destructuring
  line and the bodies that name those locals cannot drift apart.
- **No `Option<GPIO4>` wrappers.** They would change `esp-hal`'s own types and
  infect every runtime constructor signature.
- **Deferred factories hold `esp_hal::peripherals::GPIO4<'static>` directly** —
  the same type the registry held, so `DeferredInit` impls keep their shape.
- **`ResourceGraph` stays.** It is what produces good diagnostics ("<led> and
  <i2c> both use GPIO6"), with spans. The compiler is the *second* line of
  defence, not the first: check-time errors must stay check-time errors.
- **What the compiler now catches**: any emitter bug that would move one
  peripheral twice is `error[E0382]: use of moved value`, and `Devices::new`
  cannot compile against a `Peripherals` that lacks a field it names.

### 3.5 Diagnostics and machine output

- Keep the existing per-tag codes and the diagnostics corpus.
- New codes only in family-prefixed ranges, declared in
  `espforge-diagnostics/src/codes.rs` (macro-generated `codes::ALL`):
  `E01xx` syntax, `E02xx` project/core, `E03xx` options/attrs,
  `E05xx` peripherals/chips, `E07xx` conflicts, `E08xx` services/TLS,
  `E09xx` devices, `E12xx` substitutions, **`E13xx` internal (new)**.
- `E1301` (`codes::INTERNAL`, "espforge bug: <what>; please report") is the
  one internal-bug code. Emission records what the catalogue and the lowered
  board disagreed about, names the class or element, and `generate` refuses to
  print. It carries no source span yet — the lowered board drops them — so the
  message names the part instead. This is how Gap C removes panics without
  inventing user errors for internal bugs.
- `--format json` on `check`, `gen`, `doctor`, `catalog`; schema versioned:

```json
{
  "schema": 1,
  "command": "check",
  "ok": false,
  "project": { "name": "blink", "chip": "esp32c3", "runtime": "blocking" },
  "diagnostics": [
    {
      "code": "E0701",
      "severity": "error",
      "message": "pin conflict",
      "labels": [
        { "span": { "start": 84, "end": 86 }, "message": "<led id=\"red\"> and <i2c id=\"bus\"> both use GPIO6" }
      ],
      "suggestion": { "title": "move the LED", "edits": [] }
    }
  ],
  "warnings": []
}
```

Spans are byte offsets into the source text. The landed shape (Phase G) differs
from the sketch in four places, each because the model already said so:

- `suggestions` is a list, not one `suggestion`: `Diagnostic::fixes` is a list,
  and a singular field would silently drop every fix after the first. `help`
  and `suggestions` are always present (`null` / `[]`), so a consumer reads a
  key without a `has` check.
- `warnings` carries the `note:` / `warning:` lines the human renderer prints.
  A warning with a span is a diagnostic with `"severity": "warning"`, so it
  stays in `diagnostics`; the two keys do not overlap.
- `files` is emitted by `gen` and `build`, not by `check`: `check` writes
  nothing, so a file list would be a prediction rather than an observation.
- `catalog` is `examples`: the CLI has no `catalog` subcommand, and the
  embedded-example listing is the catalogue it meant.

The envelope is built in `espforge/src/commands/json.rs` and printed by the one
exit-code policy in `failure.rs`, so a JSON run cannot leak a `❌` line into
stdout.

---

## 4. Panic budget

A ratchet, not a big-bang `deny`. `just`/`cargo test`-reachable, exact.

New test `espforge/tests/panic_budget.rs`:

1. For each of `espf`, `espforge-diagnostics`, `espforge-schema`,
   `espforge-elements`, `espforge-core`, `espforge-emit`, `espforge/src`:
   walk `*.rs`, truncate at the first standalone `#[cfg(test)]`, count lines
   matching `unwrap()` / `.expect(` / `panic!(`, `unreachable!`, `todo!`,
   `unimplemented!`.
2. Compare against a checked-in table. A count **above** the table fails, and so
   does a count **below** (stale entry → lower it in the same commit), exactly
   like the existing `HAL_PATHS` ratchet.
3. A companion assertion fails if any new `pub fn` in those crates returns a
   `!`-bearing path or calls `expect` in its body (cheap AST-free heuristic:
   the function's text slice).

Baseline table at commit 1:

| Crate | Sites at start | Target | Phase |
|---|---:|---:|---|
| `espf` | 1 | 0 | C |
| `espforge-diagnostics` | 0 | 0 | — |
| `espforge-schema` | 5 | 0 | C |
| `espforge-emit` | 26 | 0 | C |
| `espforge-core` | 0 | 0 | — |
| `espforge/src` | 1 | 0 | C |
| `espforge-elements` | 45 | 0 | D |

78 sites total at the start; **Phase C took every crate but
`espforge-elements` to 0, and Phase D took that one**, so the live table is
zero for `L0`–`L4`. The count is production-only: files under a `tests/`
directory and `test_support.rs` are test-only by convention here (`#[cfg(test)]
mod tests;`), and every other file is truncated at its first standalone
`#[cfg(test)]`. `assert!`/`debug_assert!` are not counted — they are the
invariants the plan keeps. `espforge-core` reaching zero is real, not a
rounding: its 49 matches all live in inline unit tests, below line 265 of
`project.rs` and its siblings.

Counting is token-level (`proc-macro2`), not line-level: a `quote! { … }` body
is target code that becomes the generated project's `generated.rs` or
`build.rs`, so an `expect` there aborts firmware, not the host, and the walk
skips those groups. Counting tokens also cannot be fooled by a doc comment or a
string literal that mentions `unwrap()`. Phase C reached zero under this rule
with no golden diff at all.

The per-function half of item 3 in Phase 0 ("no `pub fn` body calls `expect`")
is subsumed for every crate now that the aggregate is zero: no function can
hide a site, and the check would only restate the table. The `-> !` half landed
in Phase 0 and stays: it is the one shape a token count cannot see.

Rules for the sweep:

- Replace with `Result<_, Diagnostic>` + `E13xx` where the caller is a user path.
- Replace with `Option` + "template unavailable" where emission already has that
  vocabulary (`templates.rs::render`).
- Where a panic is genuinely unreachable, keep it but *prove* it: prefer
  `unreachable!`→`debug_assert!` + a typed default only when a test pins the
  invariant; otherwise restructure so the state cannot exist (`Resource` accessors
  return `Option`, and lowering validates presence at construction time).
- No `#[allow]`, no `#![deny]` sneaking in as a substitute for either fix.

`Resource::require_pin`/`require_number`/`require_peripheral` become
`Option`-returning `pin()`/`number()`/`peripheral()`; the 15 production call
sites (`emit/codegen/emit/bus.rs` 6, `emit/codegen/emit/raw.rs` 4,
`emit/codegen/emit/templates.rs` 1, `elements/devices/recipe.rs` 3,
`elements/peripherals/recipe.rs` 1) handle `None` as "this template does not
apply", and the 24 test call sites are free to keep using helpers. This single
change removes the largest block of sites without touching IR semantics.

---

## 5. Verification stack

Six gates, mapped to what exists. Nothing here requires editing CI.

| # | Gate | Command | Proves | Time | CI |
|---|---|---|---|---|---|
| 1 | Lint + host fast | `just check-fast` | fmt, clippy on `espf`/`schema`/`elements` | ~40 s | yes (via `cargo test` only; clippy is local) |
| 2 | Target compile | `just check-target` | runtime + drivers on riscv32imc/imac | ~60 s | yes |
| 3 | Host suite | `cargo test --workspace` | unit, corpus, CLI transcripts, goldens (byte only) | 2–4 min | **yes** |
| 4 | Boundary + ratchets | `cargo test -p espforge --test boundaries` | layer DAG, `esp_hal`/`quote!` = 0, class literals | ~5 s | yes |
| 5 | Generated compile | `cargo test -p espforge --test golden_projects -- --ignored` | the 61 generated projects build on riscv | 10–20 min | **yes** (dedicated job) |
| 6 | Negative + archetypes | `cargo test -p espforge --test compile_fail -- --ignored` and `--test generated_projects_compile -- --ignored` | #![deny] illegal app shapes; ~30 capability archetypes | 4–12 min | no (add to `just gates-slow`) |
| 7 | Panic budget | `cargo test -p espforge --test panic_budget` | ≤ baseline, and stale entries fail | ~2 s | yes |
| 8 | Emit invariants | `cargo test -p espforge --test emit_invariants` | the properties goldens were really guarding (§5.2) | ~5 s | yes |
| 9 | Xtensa | manual: `cargo check` a generated `esp32s3` project via the esp toolchain | the non-default-instance half of the matrix | ~5 min | **local-only, run at every phase close** |

New `just` recipes (allowed; `justfile` is not CI):

```make
# Every gate CI can run, in the CI order.
gates: check-fast check-target
    cargo test --workspace
    cargo test -p espforge --test panic_budget
    cargo test -p espforge --test emit_invariants
    cargo test -p espforge --test golden_projects -- --ignored

# Gates CI cannot run: xtensa + negative/archetype compile.
gates-slow: gates
    cargo test -p espforge --test compile_fail -- --ignored
    cargo test -p espforge --test generated_projects_compile -- --ignored
    @echo "then: check one esp32s3 generated project by hand"
```

### 5.1 Golden lifecycle (this is the part the greenfield doc got backwards)

Goldens are **the oracle until Phase F** (deferred, §5.3). They are cheap (byte
compare, no cargo), they catch everything, and they are auto-updatable:

```sh
UPDATE_GOLDENS=1 cargo test -p espforge --test golden_projects
git diff --stat -- espforge/tests/golden   # review every line that moved
```

Every phase that changes emitted text **must** ship its golden diff in the same
commit, and that diff must be explainable line by line. A phase that cannot
explain its golden diff has changed more than it intended.

### 5.2 `emit_invariants.rs` — the assertion suite, built alongside

Parse emitted Rust with `syn::parse_file`, `Cargo.toml` with `toml_edit`,
`diagram.json` with `serde_json`. Assert structure, not text:

1. `unsafe` token count in `generated.rs` and `main.rs` is **0** (after Phase B).
2. No `clone_unchecked`, no `registry.peripherals` anywhere in emitted text.
3. Exactly one `static __<ID>_STORAGE` per bound resource; none duplicated.
4. `Home` (station) is constructed before each `Client` that names it.
5. Every deferred factory field appears in its `DeferredInit::init` body.
6. Embassy devices are `AsyncMutex`; blocking devices are `RefCell`/CS-backed.
7. `Cargo.extra.toml` merge preserves user keys and restores managed keys.
8. Every `# devices` element has a corresponding `Self { … }` field.
9. `diagram.json` part count equals claimed pin count for `wokwi` boards.
10. `partitions.csv` present iff `<ota>`; offsets monotonic.
11. `espforge-runtime` features in `Cargo.toml` = exactly the union lowering
    recorded (`runtime_feature()` per resource/service).
12. `device!` macro arity/types match the device's `Send`-ness.
13. No `esp_hal` path outside `main()`'s `init`/`TimerGroup`/`esp_rtos::start`.
14. Every `{hole}`-derived constructor call in the catalogue parsed cleanly
    (`syn::parse_str::<Expr>` on each emitted call, not just the whole file).
15. Diagnostics → exit code mapping is total (corpus test already exists; extend
    to JSON).

Implemented as one table in `espforge/tests/support/invariants.rs`: fourteen
per-golden checks plus the catalogue-wide exit-class check (15).
`emit_invariants.rs` runs each as its own test; `golden_coverage.rs` runs the
same table again, so a coverage claim can never rest on an invariant that is
there but broken.

### 5.3 Golden retirement (Phase F) — coverage-proved, not vibes

Delete `tests/golden/` only when **all** hold:

1. `emit_invariants.rs` green: every invariant above.
2. A new `golden_coverage.rs` (written in Phase E) proves each of the 61 slugs is
   covered by at least one archetype case **and** at least one invariant, failing
   otherwise. This is the mechanism that makes deletion safe: coverage is
   asserted, not assumed.
3. Gates 5 and 6 have been green on `dev` for one full release cycle *with the
   invariants also running*.
4. `equiv.rs` (behavioural compare, 216 lines) is extended to cover the four
   device shapes (boot/deferred × blocking/embassy).

If (2) cannot reach 61/61 without hand-written cases for each, that is the signal
that the goldens were doing real work and the gate is not ready — keep them.

**Evaluated at `701071a` (Phase E), 2026-12-11 — not eligible.** (1), (2) and (4)
hold; (3) cannot hold yet: the invariants landed in `701071a`, after `v0.9.4`
(2026-11-29) and before the `v0.9.5` tag, so no tagged release has ever carried
them. Gates 5 and 6 were measured green on `dev` at `701071a`
(`golden_projects -- --ignored`, 224 s; `generated_projects_compile --
--ignored`, 156 s, 45 cases compiled and the one `esp32s3` case skipped by
name): that is the first sample of the soak, not the soak.

A **release cycle** here is two consecutive tags, both shipped with the
invariants in the tree. The first such cycle is `v0.9.5` → the tag after it:
`v0.9.5` ships the suite, the next tag closes the cycle. Phase F becomes
available after that tag, with `just gates-slow` green at both ends.

---

## 6. Phases

Each phase is one atomic landing with a green gate, a golden diff, and a
rollback (revert the commit; no phase depends on a half-applied predecessor).
Estimates are agent sessions in this repo's own vocabulary (its history lands
phases per session), not calendar weeks.

### Phase 0 — Instrument, no product change (1 session)

1. `just gates` / `just gates-slow` recipes.
2. `espforge/tests/panic_budget.rs` with the §4 baseline table.
3. `espforge/tests/emit_invariants.rs`: invariants 1–2 as shrink-only counts
   (154 `unsafe`, 154 `clone_unchecked`, 238 `registry.peripherals` — Phase B
   takes all three to 0); invariants 3–7 exact: unique `STORAGE` per resource,
   station-before-client, every factory field read, deferred-device wrapping,
   and manifest/runtime-feature agreement.
4. `UPDATE_GOLDENS` procedure documented in a `justfile` comment, plus a
   `just goldens` recipe.
5. The four counts recorded in §1 ("Phase 0 gate baseline") and in the two new
   tests, so drift is a failing assertion rather than a stale sentence.

**Gates:** 1–5 all green, no diff except new test files and `justfile`.
**Rollback:** revert.

### Phase A — Close the HAL seam (landed: the naming half)

1. `espforge-runtime/src/hw/config.rs` (+ glob export from `hw`): `Frequency`,
   `SpiMode`, `Level`, `Pull`, `OutputConfig`, `output_pin`, `input_pin`;
   `Blocking`/`Async` and the UART framing names are re-exported beside them.
2. `LedcTimerId`, `LedcChannelId` aliases in `hw/ledc.rs`; `pcnt_block` in
   `hw/pcnt.rs`; `Rmt`, `TxChannelCreator`, `RxChannelCreator` re-exported from
   `hw/rmt.rs`.
3. The four catalogue `codegen` blocks (`i2c`, `spi`, `ledc`, `pcnt`) and
   `driver.rs`'s four pin templates now name `espforge_runtime::*` only.
4. `emit/codegen/emit/{bus,device,raw}.rs` and one assertion in `rust.rs`
   (`UartDevice<espforge_runtime::Blocking>`): UART framing, RMT setup and pin
   construction moved to runtime names. `rust.rs`'s `init`/`TimerGroup` entry
   stays — that is `main()`'s, explicitly allowed.
5. `boundaries.rs::the_schema_names_no_hal_and_the_emitter_moves_toward_none`:
   `schema` is an exact zero; `emit` is a shrink-only table
   (`device.rs` 2 GPIO type spellings, `logger.rs` 6 log-target strings,
   `rust.rs` 17 `main()` sites).

**Gates:** 1–5, with the golden diff at 35 `generated.rs` files and zero
`main.rs`. Gate 5 (the 61-project compile) is what proves the new runtime names
resolve on the target.
**Exit test:** `grep -rn esp_hal espforge-schema/src` → 0, and the `emit` count
never grows past the table above.
**Deferred to Phase B:** owned-pin newtypes (`OutputPin::new(pin, level)`) and
`I2cConfig{frequency_hz: u32}`. Both change public value shapes that generated
code constructs; Phase B rewrites those call sites anyway (peripherals arrive by
value), so doing them now would mean regenerating every golden twice for no
behavioural gain. The naming seam is what makes that move mechanical.
**Rollback:** revert; no data migrations.

### Phase B — Ownership by value, one atomic change (landed)

The spike answered the first question: `esp-hal` 1.2.2's `Peripherals` is
`#[non_exhaustive]` but its fields are `pub`, so `let Peripherals { GPIO4, .. } = p`
compiles from another crate. Plan B (field-by-field moves) was not needed.

The landing differs from the first sketch in one place, forced by `esp-rtos`
and the services: `main()` must keep `TIMG0`/`FROM_CPU_INTR0` (scheduler),
`WIFI` (radio start), `FLASH` (OTA) and every `<reserve>` handle. A
`Peripherals` moved wholesale into `Devices::new` would be gone before those
moves. So:

- `main()` destructures `Peripherals` **once**, into the union of the device
  claims and the boot handles above.
- `Devices::new` takes the device claims as **parameters** (one per claimed
  field, `GPIO18: esp_hal::peripherals::GPIO18<'static>`), and `main()` passes
  the destructured locals. Signature and call site are generated from the same
  list, so they cannot disagree.
- Claims are collected **at render time** — `{peripheral}`/`{pin:…}` holes and
  the driver recipes' `GPIO<n>` slots — not re-derived from `ResourceGraph`.
  That is what keeps the destructuring line and the emitted bodies in sync.

What landed:

1. `emit/templates.rs`: `registered()` deleted; the holes render the local's
   identifier and record it in the claim set (`fill` now takes `FnMut`).
2. `emit/{bus,pin,raw,device}.rs`: same substitution. `device.rs` also claims
   the `driver.pins` a boot-time recipe names, because `pin_template` now emits
   bare `GPIO<n>`.
3. `emit/rust.rs`: `PeripheralRegistry` deleted; `Devices::new` takes the
   claimed handles; `main()` emits the destructuring line (or
   `let _peripherals = esp_hal::init(..)` for a project that moves nothing);
   `FLASH`, `TIMG0`, `FROM_CPU_INTR0`, `WIFI` and reserve handles are bare
   locals; `lib.rs` re-exports `{Devices, Services}` only.
4. `espforge-schema/src/driver.rs`: `pin_template` moved to owned pins.
5. **A soundness bug the gate found.** `pwm_fade`'s two `<ledc>` timers each
   called `Ledc::new(LEDC)` on a clone: two controllers over one block, hidden
   by `clone_unchecked`. By-value ownership turns it into `E0382`. Fixed with a
   class-generic codegen seam: `shared_storage` and `shared_prelude` templates
   (`peripheral.rs`), rendered once per project and deduplicated by rendered
   text. LEDC now has one `LedcControllerStorage` and one
   `ledc_controller(&storage, LEDC)`; each timer borrows the `&'static Ledc`,
   and `LedcTimerStorage` holds only its timer.
6. `espforge-runtime/src/hw/ledc.rs`: `LedcControllerStorage`,
   `ledc_controller()`, `LedcTimer::build_in(storage, ledc, number, config)`.
   This is the one non-additive runtime change in the phase; the only in-tree
   consumers are generated projects, which are regenerated.

**Diff:** 199 files, +1260/−1440 (183 of them golden files: 61 cells ×
`generated.rs`, `main.rs`, `lib.rs`). Every `registry.peripherals.` and every
`unsafe { … }` is gone from the goldens; invariants 1–2 now assert 0. LED, I2C,
SPI, UART, RMT, PCNT, PWM and every deferred factory compile from their
`Peripherals` parameters.
**Gates:** 1–7 green, including the 61-project riscv compile gate (248 s).
Gate 9 (`esp32s3`/xtensa) not run: no Xtensa toolchain installed.
**Panic budget:** `espforge-emit` 26 → 28. The two new sites are the
`shared_*` renders, which are internal-bug panics until Phase C's `E13xx`;
they are recorded in `panic_budget.rs`, not silently absorbed.
**Rollback:** revert the single commit; goldens revert with it.

### Phase C — Panic sweep, non-IR crates (landed)

`espf` (1), `schema` (5), `emit` (28 by the old line count) and the CLI (1) are
all **0**; `espforge-elements` (45) is everything left for Phase D. The ratchet
is exact, so each fix lowered the table in the same change.

Three rules decided the shape:

1. **The count is token-level, not line-level.** A `quote! { … }` body is
   target code: `.expect("UART configuration failed")` aborts the generated
   firmware, not `espforge`. `panic_budget.rs` parses each file with
   `proc-macro2` and skips `quote!` groups, which also stops comments and
   string literals that mention `unwrap()` from counting. That is why Phase C
   reached zero with **no golden diff**: not one emitted byte changed.
2. **Where emission already has "this spelling does not apply" (`Option`), a
   filled template that does not parse is that answer.** `templates::render`
   returns `None` instead of panicking; every template is `syn`-checked at
   load, so the fallback never hides a malformed catalogue in practice.
3. **Everything else is an emitter bug, reported once.** `EmitCx::bug` records
   what the catalogue and the lowered board disagreed about, the emitting call
   skips that part and keeps walking, and `generate` turns a non-empty list into
   one `E1301` (`codes::INTERNAL`) error naming the parts and asking for a
   report. `wokwi::board` returns `Option` and its two callers an `anyhow`
   error. The embedded schema's load failure is `debug_assert!` plus an empty
   `Schema::default()`: `espforge-elements`' build script parses the same
   composed catalogue, so it cannot fail in a shipped binary.

Per crate: `espf`'s `.`-split always has a segment, and the empty slice is now a
`VALUE_KEY_KIND` diagnostic. `schema` looks the attribute up once (`let Some(declared) =
…`), makes a multi-transport driver's first recipe a `let … else { return }`,
and returns `None` from the `(None, None)` runtime arm — all four sites were
already pre-checked. The CLI returns `ExitCode::FAILURE` on a closed stdout.

**Gates:** 1–4 and 7 green (`cargo test --workspace`; `panic_budget`
0/0/0/45/0/0/0; `fmt`; `clippy` with pre-existing warnings only). Golden diff:
**none**, so gate 5 was not rerun — it would compile the same bytes Phase B
already compiled. Gate 9 still unrun (no Xtensa toolchain).
**Rollback:** per-crate revert; the ratchet table moves with it.

### Phase D — Panic sweep, `espforge-elements` (landed)

`espforge-elements` 45 → 0; the ratchet table is zero for every crate. The
diagnostics corpus is byte-identical and no emitted byte changed, so the
promised follow-up corpus session was not needed.

Four rules decided the shape:

1. **The accessors are `Option`.** `Resource::{require_peripheral, require_pin,
   require_number, missing}` and
   `ResourceBinding::{require_pin, require_slot, missing}` are gone; `khz()`,
   `channel()` and `clk_divider()` return `Option` too. The 24 test call sites
   keep the `require_*` spelling through a `#[cfg(test)] impl` at the **end**
   of `resource.rs`, so a broken fixture still aborts loudly while production
   cannot; the position matters because the ratchet truncates a file at its
   first standalone `#[cfg(test)]`, and a test block in the middle would hide
   the production code below it.
2. **An emitter reads one group of values and skips the part.** `bus.rs`'s
   UART builder and RMT endpoint, `raw.rs`'s UART field and `templates.rs`'s
   `{peripheral}` hole now take `(peripheral, pin, …)` as tuples: a missing
   value is one `cx.bug(…)` plus a `return`, never a panic. For the template
   hole `None` already meant "this spelling does not apply".
3. **Internal disagreement is `E1301`.** New `LowerCx::internal` records
   "espforge bug: <what>" at a span. It replaces the element-side `expect`s on
   lookups the session is supposed to guarantee: the element and recipe in
   `pin.rs`, `devices/recipe.rs`, `services/recipe.rs` and `rmt.rs`; the
   `peripheral` block and slot tables in `peripherals/recipe.rs`; the
   `wifi_station` interface; and the "the schema already checked this" values
   (an unmapped I2C address, an unmapped `arg` value, unparsable endpoint
   types and attribute literals, an unknown chip instance table, an SPI/RMT
   bus that records no clock).
4. **Where a check already existed, the fallback is the check.** `core.rs`'s
   `type_span()` falls back to the node span instead of `expect`ing the
   attribute; `accepted_values` returns `Option` and the wording falls back to
   `a valid value` (what `devices/mod.rs` already emitted); `kind_of`,
   `recipe_of`, `schema_element`, `decl_of` and `chip_instances` return
   `Option`; `PinDevice::new` returns `Option<Self>`, and its two in-tree test
   call sites say which invariant they expect. The bundled schema follows
   Phase C's `espforge-schema` rule: `debug_assert!` plus `Schema::default()`.

**Gates:** 1–4 and 7 green (`cargo test --workspace`, 32 suites with the
goldens byte-identical; `panic_budget` 0/0/0/0/0/0/0; `fmt`; `clippy` with
pre-existing warnings only). Golden diff: **none**, so gate 5 was not rerun —
it would compile the same bytes. Gate 9 still unrun (no Xtensa toolchain).
**Rollback:** per-area revert; the ratchet number moves with it.

### Phase E — Invariants + coverage matrix, goldens still on (landed)

`golden_coverage.rs` reports **61/61 cells**, each covered by a declared
archetype case and by at least one invariant, with all four artefact classes
(rust, cargo, wokwi/diagram, partitions) asserted on all 61. No emitted byte
changed: the golden diff is **none**.

The checks moved into `espforge/tests/support/invariants.rs` as one table
(`Class`, `Invariant`, `Verdict`): fourteen per-golden checks plus the
catalogue-wide exit-class check as invariant 15. `emit_invariants.rs` is the
runner — one test per invariant — and `golden_coverage.rs` re-runs the same
table, because a coverage count is worthless on top of a violated check.
`support/goldens.rs` is the shared directory walk, so the two suites cannot
disagree about which cells exist.

Four checks needed a shape decisions rather than a transcription:

1. **8 (fields vs construction)** is the only invariant whose exact form had to
   follow Phase B's landing: `Devices`/`Services` are compared field for field
   with the `Self { … }` literal, including the shorthand `Self { home }`, and
   an empty struct is allowed to have no `impl` at all. A `-> Self {` in the
   function signature is skipped so the literal is not mistaken for the body.
2. **9 (diagram pins)** does *not* count parts. An example's own `diagram.json`
   carries a custom chip and pull-up resistors, so parts ≠ pins (4 vs 2 in
   `i2c_example`). The real property is asserted instead: every `esp:<n>` the
   diagram wires is a pin `Devices::new` claims, and the board part is the one
   the chip registry names.
3. **13 (`esp_hal` paths)** encodes Phase B's landing shape: `esp_hal::peripherals::*`
   in the `Devices::new` claim parameters, and `main()`'s six allowed
   spellings (`init`, `Config::default`, `peripherals::`,
   `delay::Delay::new`, `timer::timg::TimerGroup`, `main`). Nothing else may
   name the HAL.
4. **11 (runtime features)** derives the needed set from the emitted API
   (`WifiStation` ⇒ `wifi`, `espforge_runtime::Rmt` ⇒ `rmt`, an async `main` ⇒
   `embassy`, …) rather than from the lowering that wrote the manifest, so it
   is not circular.

`support/archetypes.rs` is the shared matrix: the 31 existing cases plus 15
that close the gaps, all `inline: None` (34 declared cells over
`esp32c3`/`esp32c6`/`esp32s3`). Coverage is defined as: a golden cell is covered
when its example+runtime pair is compiled by a declared case **and** some case
compiles its chip. That reaches 61/61 without thirty extra Xtensa builds; the
four device shapes (boot/deferred × blocking/embassy) are asserted separately
and are all present in the goldens and in the compiled matrix.
`generated_projects_compile.rs` now skips a cell whose target is not installed
and names it, so an esp32s3 cell can live in the matrix on a RISC-V-only machine
instead of failing on a missing toolchain (the esp32c6 cells compile: that
target is `riscv32imac`).

`equiv.rs` needed no change. It is a semantic comparator (Rust token streams,
TOML/JSON values), not a shape matrix; "extend it to the four device shapes" is
satisfied by asserting those four shapes on the artefacts the comparator reads
(§5.3(4)), which `golden_coverage.rs` now does.

**Gates:** 1–4 and 7 green (`cargo test --workspace`, 33 suites; invariants
16 tests; coverage 5 tests; `fmt`; `clippy` with pre-existing warnings only).
Gate 5 was not rerun — no emitted byte changed, so it would compile the same
trees Phase B already compiled. Gate 6 ran green on both halves: the
negative suite (`compile_fail`, 2 cases) and the archetype compile (45 of the 46
cases compiled; the one `esp32s3` case was skipped and named, no Xtensa
toolchain). Gate 9 still unrun.
**Rollback:** revert; the test files and the two dev-dependencies are the whole
diff.

### Phase F — Retire the goldens (decision gate: deferred, keep them)

**Decision at `701071a`: keep the goldens.** Three of §5.3's four conditions
hold today — every invariant green (1), `golden_coverage.rs` at 61/61 (2), and
the four device shapes asserted on the artefacts the comparator reads (4, see
Phase E). Condition 3 is a soak, and a soak cannot be short-circuited: the
invariants arrived in `701071a`, after `v0.9.4` and before the `0.9.5` tag, so
they have never shipped inside a release. Gates 5 and 6 were re-measured green
at `701071a` (`golden_projects -- --ignored`: 61 trees byte-identical, 224 s;
`generated_projects_compile -- --ignored`: 156 s, 45 cases compiled, the one
`esp32s3` case skipped by name). That is the first sample of the cycle, and the
plan counts cycles, not samples.

Re-open this phase after the tag that follows `v0.9.5`, once one full cycle has
run with the suite green at both ends. Then: delete `espforge/tests/golden/`
(823 files over 61 trees), drop `golden_projects.rs` and the `just goldens` /
`UPDATE_GOLDENS` procedure, and let `golden_coverage.rs` plus the archetype
compile carry the gate — the coverage test already fails when a cell loses its
archetype case or its invariant. Update §5.1, §9 and `CHANGELOG.md` in that same
commit. What this phase must *not* do is delete the goldens while condition 3
is unmet: the point of §5.3 is that retirement is evidence, not tidiness.

**Gate:** no diff, no test change. The decision itself is the deliverable.
**Rollback:** none needed — nothing was removed.

### Phase G — Machine output (landed)

`--format json` on `check`, `gen`, `doctor` and `examples` — and on `build`,
because `build` flattens `gen`'s flags and a flag that parses but does nothing
would be worse than one that works. One envelope per command, `schema: 1`,
built in `espforge/src/commands/json.rs` and printed by `failure::exit_code`.
The failure policy changed shape to make that safe: a failure is *reported*,
not *printed*, where it happens (`Failure::User(String)` and
`Failure::Diagnostics(..)` instead of a `❌` at the throw site), so the same
value renders as a snippet or an envelope and a JSON run never mixes a `❌`
line into stdout.

Four shape decisions are recorded in §3.5: `suggestions` plural, `warnings` =
the note lines, `files` on `gen`/`build` only, `catalog` meaning `examples`.
The project identity (`name`, `chip`, `runtime`) is the settings validation
actually used, not a re-parse of the source: `espforge-core` grew `Summary`,
`WrittenFile` and `CheckReport` for it, and `Written` now carries every written
file with the SHA-256 of the bytes it wrote rather than a re-read of the
directory.

**Gates:** 1–4 and 7 green (`cargo test --workspace`; the two new suites are 13
tests: `json_output.rs` runs the real binary for `check` pass/fail, `gen` (each
digest recomputed from disk and the listed set compared with a walk of the
output), `examples`, `doctor` (the envelope's `ok` against the exit code) and
`build`'s early failure, which needs no cargo; `json_schema.rs` validates every
envelope against the checked-in `tests/fixtures/json/schema-1.json`). No emitted
byte changed, so gate 5 was not rerun. Gate 9 still unrun.
**Rollback:** revert; the flags, `commands/json.rs`, the failure rewrite and the
two test files are the whole diff.

### Phase H — Chip catalogue as data (value-gated, 2–3 sessions)

Entry criteria (all): Phases B–D landed, `chips.rs` unchanged since Phase B, and
`esp-metadata-generated` cross-check test proves the current tables.

1. `espforge-schema/src/chips.kdl`: `chip "esp32c6" { target; arch; wokwi_board;
   usb_serial_jtag; pins { total, flash, strapping, input_only }; blocks { i2c
   count, spi instances, uart count, ledc timers/channels/max_duty_bits, pcnt
   units, rmt tx/rx, has(gpio, wifi, …) } }`.
2. Loader + `ChipDef` projection so `chips.rs`'s public functions keep their
   signatures (`caps`, `rmt_caps`, `slot_table`, `has_peripheral`, …) and every
   existing caller compiles unchanged.
3. Test: every `chips.kdl` entry agrees with `esp-metadata-generated` for
   targets/instances that crate knows; disagreements fail.
4. Delete the hand-written tables from `chips.rs` (795 → ~150 lines of
   projection), keep `NOT_YET_SUPPORTED`.

**Gates:** 1–5. **Skip criterion:** if the cross-check disagrees on more than
two chips, keep `chips.rs` and record why — data that is wrong is worse than
data that is scattered.

**Landed.** The catalogue is `espforge-schema/src/chips.kdl`: `format_version 2`
once, one `chip` block per part.

```kdl
chip "esp32c3" {
    description "RISC-V single-core, Wi-Fi 4 + BLE 5"
    wokwi_board "board-esp32-c3-devkitm-1"
    pins total=22 flash="11,12,13,14,15,16,17" strapping="2,8,9"
    ledc timers=4 channels=6 max_duty_bits=14
    rmt tx="0,1" rx="2,3" base_mhz=80
}
```

Pin lists are comma-separated and an absent list is an empty one. An absent
`ledc`/`rmt`/`pcnt` block is the old `None` arm written down per block, not per
`match` arm: `esp32c5`, `esp32c61`, `esp32s31` and `esp32p4` each have at least
one table nobody has verified, and the file says which. `target`, `arch`,
`usb_serial_jtag`, the controller counts and block presence are deliberately
absent, though the sketch listed them: `esp-metadata` answers each of them, so
writing them down would be the second copy this phase exists to remove.

The loader is `espforge-schema/src/chips.rs` (`CHIPS_KDL`, `load`, `all`,
`get`), parsed once in a `LazyLock` under the Phase C/D rule for bundled data:
`debug_assert!` plus an empty catalogue in a release build.
`espforge-elements/build.rs` loads it too, so a malformed block fails the build
instead of reaching a binary. The projection in `espforge-elements/src/chips.rs`
builds `ChipDef` once, borrowed from the catalogue's static data; `defs`, `def`,
`caps`, `rmt_caps`, `ledc_caps`, `slot_table`, `has_peripheral` and the instance
counters keep their signatures, so no caller changed. `ChipDef` gained `ledc`
and `pcnt_units`, which deleted the two hand-written `match` arms, and the pin
table (≈170 lines) became a 40-line projection. `NOT_YET_SUPPORTED` stays.

**The gate's verdict.** Run against the pre-existing Rust table, the cross-check
compared all eleven chips with `esp-metadata` and found exactly one
disagreement: `esp32p4.ledc_channels` (table 8 — `esp-metadata` has
`soc_has_ledc` but no `ledc_channel_count` for that part). The check therefore
skips a fact `esp-metadata` does not report and fails on every fact it does; no
chip is exempted by name. One chip is under the two-chip skip criterion, so the
catalogue was extracted.

**Deviation from the sketch:** pins stay in `chips.kdl` rather than being read
from `Chip::pins()`, which 0.5.3 *does* expose at run time (the old comment said
it did not). Reading them at run time means filtering `limitations` into owned
`Vec<u8>`s, which either changes `PinCaps`' public shape (`&'static` slices,
`Copy`) or leaks; the cross-check gives the same guarantee at test time, so this
is a checked copy, not a second source of truth: all four `pins` fields are
compared (with `flash` as the union of esp-metadata's `spi_*`/`octal_*` bus
restrictions), and they agree on all eleven parts. `the_documented_pin_counts_match`
was deleted (it was a third copy of the counts) and replaced by
`every_metadata_chip_has_a_catalogue_block` and `every_pcnt_count_has_a_block`.

**Gates:** 1–4 and 7 green (`cargo test --workspace`; the `chips` suites are 23
tests in `elements` and 3 in `schema`, the cross-check among them; `fmt`;
`clippy` on both crates with pre-existing warnings only). Golden diff: **none** —
the projection serves the same bytes — so gate 5 was not rerun. Gate 9 still
unrun.

**Rollback:** revert; `chips.kdl`, `espforge-schema/src/chips.rs`, the
projection in `espforge-elements/src/chips.rs` and the build-script load are the
whole diff.

### Phase I — Deferred, entry-criteria-gated (2–4 sessions each, not required)

| Item | Entry criteria | Why deferred |
|---|---|---|
| `peripheral "<tag>"` in **user** packages (`drivers/*.kdl`) | Phase B+C green; a local fixture package exists in `testing/fixtures/` | The parser exists; the trust boundary (`drivers.lock`, dependency SemVer) must be extended to peripherals, which is a security surface |
| DST of services (`HttpClient`, `WsClient`, `NtpClient`, `Clock`, `Deferred`, `FilteredLogger`) over virtual clocks + `embedded-hal-mock` | Phase C green | Only services and trait-generic code are host-testable (§1.2); 7 files already have inline tests — start there, not with a new harness |
| `espforge-ir` rename | never | Constraint 1 makes it a publish-surface problem for a cosmetic win |

---

## 7. Compat and migration

The rewrite changes generated text, so it changes users' `src/generated.rs`,
`main.rs` and `Cargo.toml`. Because the version cannot move (constraint 1):

1. `espforge gen --out X` over an existing project must be safe: `Cargo.extra.toml`
   and `src/app.rs` are user-owned and already preserved by the emitter.
2. Add `espforge check --compat <dir>` (Phase G): regenerates in memory, reports
   which managed files differ, never writes. This is the upgrade story: users run
   it, read the diff, run `gen`.
3. `CHANGELOG.md` gets one section per phase, marked "regenerate required" only
   where emitted text changed (Phases A, B; not C, D, E).
4. No public `.espf` syntax changes in this plan. If Phase I's external
   peripherals land, syntax is additive only.
5. `espforge-runtime` API changes are additive in Phase A (re-exports and two
   free functions; no field changes), so a hand-written app keeps compiling.
   Phase B changes one signature: `LedcTimer::build_in` now takes the shared
   `&'static Ledc` instead of the raw `LEDC`, and `LedcTimerStorage` holds only
   its timer. That is a breaking change for hand-written PWM code; the only
   in-tree consumers are generated projects, which are regenerated. If it
   matters outside, keep a deprecated `build_in` that takes `LEDC` and builds a
   private controller for one release.

---

## 8. Risk register

| Risk | Likelihood | Impact | Signal | Mitigation |
|---|---|---|---|---|
| `esp_hal::Peripherals` cannot be destructured | Low (reserve already moves a field) | High — reworks Phase B | 30-min spike fails | Plan B: field-by-field moves at construction sites |
| Deferred factory pins are `!Send`/`!Sync` in a `static` on embassy | Medium | Medium | `esp32s3` deferred case fails gate 5/9 | Wrap in the runtime's existing `CriticalSectionRawMutex` wrapper; cover with invariant 5 |
| Panic sweep changes a diagnostic label | Medium | Medium | corpus test in gate 3 | Phase D rule: no label edits; corpus is the referee |
| Golden diff becomes unreviewable (823 files) | Medium | Medium | `git diff --stat` > ~400 files in the phase | Split by artefact class; review `main.rs`/`generated.rs` first, `Cargo.toml` last |
| Invariant suite cannot cover 61/61 → goldens can't be retired | Medium | Low | `golden_coverage.rs` output | Keep goldens; Phase F is optional by design |
| Phase A runtime API churn breaks hand-written app code | Medium | Medium | user reports; `--compat` output | Deprecated compat fns (§7.5) |
| Xtensa never verified because it is local-only | High | Medium | an `esp32s3` user hits it | Gate 9 at every phase close, recorded as a line in the phase commit message |
| Chip catalogue (Phase H) disagrees with `esp-metadata-generated` | Medium | Low | cross-check test | Skip criterion; keep the Rust table. Landed: one metadata gap (`esp32p4` LEDC), no bad number |
| Scope creep back into "rewrite `espf`/`schema`/`elements`" | Medium | High | a phase diff touching >50% of a crate it did not target | Phase diffs are auditable by crate; §2.6 lists what is out of bounds |

---

## 9. Definition of done

- [ ] `just gates` green; `just gates-slow` green; one `esp32s3` project checked
      by hand (gate 9).
- [ ] `grep -rn esp_hal espforge-schema/src` → 0 (`.rs` and `.kdl`).
- [ ] `grep -rn clone_unchecked espforge-emit espforge-schema` → 0; emitted
      `generated.rs`/`main.rs` contain zero `unsafe`.
- [x] `panic_budget` table all zeros for `L0`–`L4` (Phase D).
- [ ] `boundaries.rs` enforces the new `esp_hal` tables in `schema`/`emit`.
- [x] `emit_invariants.rs` 15/15; `golden_coverage.rs` 61/61 (Phase E; if Phase
      F is executed, the golden directory is gone and the coverage test stands
      alone).
- [ ] Phase F (goldens retired): **deferred at `701071a`** — §5.3(1), (2) and
      (4) hold, (3) is a release-cycle soak the suite has not yet shipped in.
      Re-check after the tag following `v0.9.5`.
- [x] `check`, `gen`, `build`, `doctor`, `examples` accept `--format json` with
      a schema pinned by `espforge/tests/fixtures/json/schema-1.json` (Phase G;
      the plan's `catalog` is the CLI's `examples`).
- [ ] `espforge check --compat` exists and the CHANGELOG documents per-phase
      regeneration.
- [ ] `AGENTS.md` constraints intact: no version bump, no workflow edit.
- [ ] This file's Baseline table updated with the post-rewrite counts, and every
      phase's golden diff summarised in `CHANGELOG.md`.

---

## 10. Effort model

| Phase | Sessions | Cumulative | Long pole |
|---|---:|---:|---|
| 0 | 1 | 1 | — |
| A | 2–3 | 4 | runtime config surface |
| B | 3–4 | 8 | one atomic 61-golden change |
| C | 3 | 11 | `core` 49 sites |
| D | 4–6 | 17 | `elements` 45 sites + corpus |
| E | 2–3 | 20 | coverage proof |
| F | 1 | 21 | decision |
| G | 2 | 23 | JSON schema |
| H | 2–3 | 26 | data cross-check |
| I | — | — | gated, not scheduled |

The concerns that are *not* in the estimate, and were the greenfield doc's blind
spot: gate 5 (compiling 61 projects) is on the critical path for every phase that
changes emitted text — roughly 15 minutes per iteration, 5–10 iterations per
phase. Budget the wall-clock, not the diff size.

---

## 11. Open questions (decide before the phase that owns them)

1. **Phase A/B (resolved):** `I2cConfig` keeps `frequency: Frequency` (a
   `Rate` alias), and pins stay owned values passed to the free functions
   `output_pin`/`input_pin`. A `u32`-Hz newtype and `OutputPin::new` would
   change public value shapes for no behavioural gain, and Phase B's goldens
   already prove the owned-pin shape works. Revisit only if a user-facing
   mistake shows up that the type system could have caught.
2. **Phase B (resolved):** no `{pin:…}` needs a second move. SPI `cs` is
   claimed once per bus and rendered once, into `ConfiguredSpiDevice::new`;
   `spi_example` and `ili9341` both compile from a single `GPIO9` parameter.
   The 61-project gate is the evidence: a second move would be `E0382`.
3. **Phase C:** does `espforge-core` returning `anyhow::Error` count as panic
   freedom? Recommendation: yes for `fetch`/`pipeline`, no for lowering paths,
   which must return `Diagnostic` (§3.5).
4. **Phase G:** `--format json` global flag or per-command? Recommendation:
   per-command with a shared `Output` type, so `espforge --help` stays readable.
5. **Phase H (answered):** `doctor` needs no fact the catalogue cannot express.
   It reads the toolchain and target environment, and the chip rows it prints are
   `defs()` plus `NOT_YET_SUPPORTED`; reset reasons and flash size belong to the
   user's `<board>`, not to the silicon table.
