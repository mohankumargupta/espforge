# `19-peripheral-ir.md`: a generic peripheral layer for `espforge-elements`

**Baseline:** `espforge` workspace `0.9.4`  
**Status:** recommendation for discussion, nothing here is landed.  
**Scope:** `# peripherals` — how a hardware block is declared, lowered and emitted.
Not in scope: devices (`recipe.rs` is already manifest-driven), services, wifi/GPIO
(they stay hand-written; see §8).

---

## 0. The complaint, measured

`espforge-elements` is 16.5k lines and feels RMT-shaped. The individual peripheral
elements are **not** the problem:

| File | Lines |
|---|---|
| `peripherals/uart.rs` | 163 |
| `peripherals/spi.rs` | 144 |
| `peripherals/rmt.rs` | 143 |
| `peripherals/i2c.rs` | 129 |
| `peripherals/gpio.rs` | 83 |
| `peripherals/wifi.rs` | 73 |
| `rmt.rs` (channel allocator) | 123 |

That is 858 lines for five blocks plus the shared RMT allocator. The weight is in
the machinery each block forces you to touch:

| File | Lines | Grows with every new peripheral? |
|---|---|---|
| `lower.rs` | 3,780 | yes — 18 `Bus::` sites |
| `model.rs` | 2,711 | yes — `Bus` enum (`model.rs:526`), `Device` enum (`:938`) |
| `bus_emit.rs` | 445 | yes — one constructor arm per class |
| `raw_bus.rs` | 297 | yes — one arm per class |
| `devices/recipe.rs` | 1,539 | yes — 9 `Bus::` sites match on the class |
| `espforge-emit/src/codegen/rust.rs` | 1,805 | yes — 9 `Bus::` + 23 `Device::` sites |

`rmt` alone appears **408 times across 13 files**. `Bus::` is referenced 56 times
across 11 files; `Device::` 91 times across 10.

So the real statement is not "there is an `rmt.rs`". It is:

> **`Bus` and `Device` are closed enums, so a peripheral is a new variant plus
> arms in six files plus a `OwnerKind` plus refusal cases plus five diagnostic
> codes.** The element file is the cheap part.

That is the coupling to remove, and it is independent of whether the answer is
KDL.

---

## 1. What a peripheral element is, split into data and mechanics

`peripherals/i2c.rs` decomposes cleanly:

| Piece | Today | Nature |
|---|---|---|
| attrs, kinds, defaults, choices, help, examples | `espf.schema.kdl:140` + `build.rs`-generated `Attrs` | **already data** |
| id rule (`i2c0..i2c2`, `spi2..spiN`) | `match id.raw` | data (allowed list / pattern) |
| instance count vs chip | `chips::i2c_instances`, `spi_instances`, `uart_instances` | data, via a closed set of chip facts |
| frequency parse/default | `peripherals::parse_khz`, schema default | data (`kind="freq"` already exists) |
| peripheral claim (`I2C1`) | `cx.claim_peripheral` | data (derived name) |
| pin claims (`sda`,`scl`,`tx`,`rx`,`sclk`,`mosi`,`miso`,`cs`) | 6 near-identical `claim_bus_pin` calls | data (role → pin, plus a `PinUse`) |
| the IR result `Bus::I2c { .. }` | enum variant | **not data** — the blocker |
| `describe()` — 25–40 lines of wording | hand-written `Issue` match | data with interpolation |
| emission | `quote!` blocks in `bus_emit.rs` / `raw_bus.rs` | data with interpolation |

Roughly 90% of each element is **declaration wearing a Rust costume**. Two things
are genuinely mechanics:

1. **The claim graph** — pin/peripheral conflicts, `Owner`, checkpoint/rollback,
   and the ordering rule that a `<rmt_tx>` needs a lowered `<rmt>`. Already
   written once (`element.rs::LowerCx`, `ResourceGraph`), and it should stay.
2. **The IR shape** — which is where the closed enums live.

RMT adds a third thing, but it is generic too once named: **a slot pool**. Look at
`rmt.rs::allocate_rmt_channel`: allowed slots for a capability, honour an explicit
request, else lowest free, claim by slot id, roll back if a later step fails. Only
`RmtCaps` (a per-chip fact) and `RMT.channel{n}` (a name) are peripheral-specific.

---

## 2. The finding that changes the plan

§G2.4 of `aggressive-codebase-gardening.md` says "`espforge-emit` owns every
`TokenStream`". **That is not the design today.**
`espforge-elements/src/element.rs` defines `Lowered::emit(&self, board, cx: &
mut EmitCx)`, exported from the crate and called from
`espforge-emit/src/codegen/rust.rs:207-239`; that file's own doc says it "has no
arm per element". Elements emit their own Rust, on purpose.

So G2.4's goal ("elements is pure IR, no `esp_hal` strings") is right, but its
stated mechanism (move 207 `quote!` sites into `espforge-emit`) is not the only
way and probably not the cheapest. The alternative:

> **The strings move to data, not to another crate.** A peripheral's
> construction becomes a validated codegen template in a catalog; the element
> becomes a generic reader of that catalog. `espforge-elements` ends with no
> `esp_hal` and no `quote!` for peripherals, and `espforge-emit` does not grow.

This matters because it makes the KDL question and the G2.4 question the same
question, answered once.

---

## 3. Recommended shape: three layers, engine before format

### 3.1 IR: a resource, not a variant

Replace the `Bus` enum with one record whose class is data:

```rust
pub struct Resource {
    /// `i2c0`, `rmt0` — the user's id.
    pub id: Ident,
    /// The catalog tag (`i2c`, `spi`, `uart`, `rmt`, …). Not an enum.
    pub class: String,
    /// The silicon name claimed (`I2C1`, `SPI2`, `RMT`), if this class claims one.
    pub peripheral: Option<String>,
    /// Role → pin, already claimed (`sda`, `scl`, `tx`, `rx`, `sclk`, …).
    pub pins: BTreeMap<&'static str, ClaimedPin>,
    /// Declassed numbers/enums the class declared (`khz`, `mode`, `baud`, framing…).
    pub params: BTreeMap<&'static str, Param>,
    /// Pool addresses (RMT channels, later LEDC channels, MCPWM operators).
    pub slots: Vec<Slot>,
}

pub struct Slot {
    pub index: u8,
    /// Capabilities from the chip fact (`tx`, `rx`, `any`).
    pub caps: SlotCaps,
    pub owner: Option<Owner>,
}
```

Two honest costs, both accepted deliberately:

- **Loses exhaustive matching.** `match bus { Bus::I2c {..} => … }` becomes
  `resource.param("khz")?`. Mitigation: keep `ClaimedPin` typed, give `params`
  typed accessors whose "missing" arm is a `debug_assert!` + a generic diagnostic,
  and put the *one* exhaustive match at the catalog boundary (a class with no
  codegen block is a load error, so it cannot reach emission).
- **Goldens must not move.** Every migrated class renders byte-identically; the
  `equiv.rs` comparator and the 58 goldens are the gate.

`Device` follows the same logic later (`Device::Bus`/`Pins`/`Rmt` → one endpoint
device carrying a resource id, an optional slot, and the catalog's endpoint
templates), but only once the pool step (§5 step 3) has shown that shape is
really generic. Treat it as a separate decision, not part of this migration.

### 3.2 Engine: three kinds, written once

Peripherals reduce to three shapes. The engine implements the shapes; the catalog
instantiates them.

| Kind | Meaning | Members today | Later |
|---|---|---|---|
| `singleton` | one block, fixed pins, params | `i2c`, `spi`, `uart` | TWAI, I2S |
| `pool` | N slots with capability sets, handed to devices | `rmt` | LEDC, PCNT, MCPWM (pool of pools) |
| `endpoint` | an async runner, no bus handle | (`wifi`, kept hand-written) | — |

What the engine owns, once:

- the claim graph calls (`claim_peripheral`, `claim_pin`, `claim_held`), unchanged;
- slot allocation (generalised `allocate_rmt_channel`) with the capability match
  and the shared-channel rule for `esp32`/`esp32s2`;
- the diagnostic renderer: `(class, issue)` → code + message + label template;
- the emitter hook: render the catalog's codegen block for the board's runtime.

What a catalog entry *cannot* do: express new claim semantics, new diagnostic
shapes, or control flow. If a peripheral needs any of those, it is engine work —
which is the honest signal that it is not a declaration.

### 3.3 Declaration: a peripheral catalog in KDL

**One catalogue, two files, no duplicated truth.**

- `espforge-schema/src/espf.schema.kdl` keeps what it already declares for
  `section "peripherals"` (`:123-228`): tag, attrs, kinds, defaults, help,
  examples. Unchanged — this is the user-facing half.
- New `espforge-schema/src/peripherals.kdl` declares the *mechanism* half, one
  entry per tag, same key:

```kdl
// Construction + arbitration for a peripheral tag. The tag itself, its attrs and
// their defaults live in espf.schema.kdl and must not be repeated here.
peripheral "i2c" {
    format_version 1
    kind "singleton"
    instances "i2c"                 // chip fact: chips::i2c_instances
    id ["i2c0", "i2c1", "i2c2"]      // further gated by `instances`
    peripheral "I2C{instance}"       // claimed name

    pin "sda" use "bidirectional" required #true
    pin "scl" use "bidirectional" required #true

    param "frequency" from "frequency" kind "khz"

    codegen blocking {
        type "espforge_runtime::I2cBus"
        storage "espforge_runtime::I2cBusStorage"
        constructor "espforge_runtime::I2cBus::new({peripheral}, {sda}, {scl}, {frequency})"
    }
    codegen async {
        type "espforge_runtime::AsyncI2cBus"
        storage "espforge_runtime::AsyncI2cBusStorage"
        constructor "espforge_runtime::AsyncI2cBus::new({peripheral}, {sda}, {scl}, {frequency})"
    }
}
```

```kdl
peripheral "rmt" {
    format_version 1
    kind "pool"
    instances "rmt"                  // present/absent from chips::has_rmt
    id ["rmt0"]
    peripheral "RMT"

    slots "channel" {
        capability "tx" from "rmt_tx_channels"
        capability "rx" from "rmt_rx_channels"
        shared #true                 // esp32/s2: one channel, either direction
    }
    param "frequency" from "frequency" kind "khz" default "rmt_base_mhz"

    codegen blocking {
        type "esp_hal::rmt::Rmt<'static, esp_hal::Blocking>"
        constructor "esp_hal::rmt::Rmt::new({peripheral}, {frequency})"
    }
}
```

Standing on the existing DSL is what makes this cheap: the driver manifest already
models exactly these shapes — `Codegen` (`driver.rs:131`), `CtorSpec::Placeholder`
(`:2524`) with `ConstructorCtx` (`:2629`) doing the substitution, per-runtime
`RuntimeDecl` (`:104`), multi-step `StepDecl { call, awaits, then, rebind,
fallible }` (`:121`), `feature` and `dependency` blocks. A peripheral catalog is
that machinery pointed at a noun that currently has no declaration.

**Invariants to enforce with tests (cheap, and they prevent a new split truth):**

1. Every catalog entry has an `element` in `espf.schema.kdl` under
   `section="peripherals"`, and every such element has a catalog entry —
   otherwise loading fails (a contract test in the style of G3.7's
   `the_core_vocabulary_is_the_schema`).
2. A catalog `param` may only name an attr the schema already declares.
3. `format_version` is required and checked like the driver manifest's.
4. Bundled catalogs are `include_str!`-embedded, so `--offline` and the 31
   examples never touch a path.

---

## 4. The one thing KDL cannot do: control flow

A pool needs either unrolled declarations or a loop. Recommend **unrolled**, hard:

- RMT: ≤8 channels × 2 capability groups — finite.
- LEDC: 8 channels, 4 timers — finite.
- MCPWM: 3 modules × (1 timer, 1 operator, 1 comparator, 3 fault inputs) — finite.

A `for`-like idiom in the DSL is a programming language with no type checking and
no compiler; it would import every problem the driver manifest avoided by being
strict (`docs/002` §5.7). If a future peripheral genuinely needs derived indices
("operator *i* uses timer *i/2*"), that derivation belongs in the **engine**
(`SlotCaps::groups(n)`), expressed once in Rust and referenced by name from the
catalog — not embedded as expressions in data.

Same rule for diagnostics: interpolation placeholders (`{chip}`, `{count}`,
`{alternatives}`, `{owner}`, `{id}`) are allowed; conditionals inside a message
are not. Where today's text branches ("has 1 controller, so use i2c0" vs "has 2
controllers, so use i2c0 or i2c1"), the catalog should carry one template per
*rendered case* and the engine picks it, so wording stays under test.

---

## 5. Migration, each step green

The order is chosen so the engine is proven on the simplest class before it is
asked to do pools, and so each step is independently revertible. Goldens are
byte-compared (`espforge-emit/src/codegen/equiv.rs`), so a bad template fails
loudly.

**Step 1 — `Resource` IR, no behavioural change.**
Replace `Bus` with `Resource` in `model.rs`; teach `lower.rs`, `bus_emit.rs`,
`raw_bus.rs`, `devices/{recipe,rmt}.rs` and `espforge-emit` to read
`class`/`params` instead of variants, with hand-written arms still doing the work.
No catalog yet. Gate: 58 goldens unchanged, `cargo test --workspace` green, 31
examples still pass.

**Step 2 — engine + catalog for the simplest singleton (`i2c`).**
Add `kind "singleton"`, the catalog loader, the `(class, issue)` diagnostic
renderer, and migrate `i2c` end-to-end: delete `peripherals/i2c.rs`, keep
`espf.schema.kdl` untouched, move the `quote!` strings into the template. Gate:
goldens identical, `I2C_*` diagnostics identical text, the example lint still
green.

**Step 3 — the pool (`rmt`), which is the actual test of genericity.**
Generalise `allocate_rmt_channel` into the engine, express channels/capabilities
in the catalog, migrate `peripherals/rmt.rs` and `devices/rmt.rs`'s class-specific
parts. Gate: `rmt_tx`/`rmt_rx` goldens unchanged, channel-conflict and
channel-exhausted diagnostics unchanged, `chips.rs::RmtCaps` still the single
source of the per-chip table.

**Step 4 — `spi` and `uart`, then delete the duplicated class arms.**
These two prove multi-param + optional-pin classes (`miso`, `cs`) and the
`Framing` enum mapping. After them `bus_emit.rs` should be mostly gone and
`raw_bus.rs` reduced to "emit a raw handle for an unbound singleton".

**Step 5 — the acceptance test: MCPWM as a catalog file, zero Rust.**
Write `peripheral "mcpwm"` with 3 modules × operator/timer/comparator/faults, add
its `element` to `espf.schema.kdl`, and ship an example. **If step 5 needs a line
of new Rust in `espforge-elements` beyond derived slot grouping, the abstraction
is not finished** — stop and report the gap rather than special-casing.

**Step 6 — project-supplied peripherals.**
Allow `peripheral "<tag>"` in the project manifest (same loader, same
`format_version`, same validation), so a user can ship MCPWM before it is bundled.
This is nearly free once step 5 passes, and it is the thing the `# peripherals`
section of a project manifest is missing today while `# devices` already has it.

**Step 7 — retire the strings from `espforge-elements`.**
Repoint `espforge/tests/boundaries.rs`'s shrink-only ratchet from
`espforge-elements/src` to `espforge-schema/src/peripherals.kdl` (data strings,
which is the desired state), then tighten it to zero for `elements/src`.

---

## 6. What this buys

- Adding a peripheral is a `.kdl` file plus a schema `element`, not six files.
- `espforge-elements` stops knowing `esp_hal` — G2.4's exit criterion — without
  moving emission into `espforge-emit`.
- One slot allocator, one conflict-diagnostic family, one emitter hook.
- The bus vocabulary stops being hardcoded twice. Today it is parsed in
  `espforge-schema/src/driver.rs` (`bus "rmt"` at `:672`, `"spi"` at `:708`,
  `"i2c"`/`"uart"` alongside, with per-kind fields baked into the parser) *and*
  matched in `bus_emit.rs`. After this, a driver manifest's `bus "…"` validates
  against the catalog.
- A user can ship a peripheral the tool has never heard of, with the tool's own
  diagnostics, arbitration and offline behaviour — the "mcpwm" case.

## 7. What it costs

- **Diagnostic precision is the thing that can regress.** Today a bad `<i2c>` is
  named after its class. Templates must keep per-family codes and per-case
  wording; the test is textual equality against the current message set, not
  "renders something".
- **No compiler help for the catalog.** A typo in a template is an error at load
  or at golden time; the mitigation is the strict validation the driver manifest
  already has, plus the example lint.
- **A versioned public format.** Project-supplied peripherals mean
  `format_version` discipline, the same as drivers.
- **Loss of exhaustiveness in the IR.** Accepted in §3.1; the exhaustive match
  moves to the catalog boundary, where a missing entry is a load error.
- **One migration is unavoidable work with no visible feature**: step 1 touches
  every `Bus::` site for zero user-visible change. It is the price of steps 2-6.

## 8. Explicit non-goals / exceptions

- **`<wifi>` stays hand-written.** It is an endpoint with an embassy runner and a
  radio handshake (`peripherals/wifi.rs` + `services/wifi_station.rs`), not a bus
  or a pool. Modelling it as data would need the *service* half of the catalog,
  which is a different design.
- **`<gpio>` stays hand-written.** It emits nothing and claims nothing; a catalog
  entry would be a wrapper around one `GpioDecl` push.
- **No new drivers or peripherals as part of this work.** MCPWM in step 5 is a
  *test fixture* for the abstraction, not a feature delivery; if it needs a
  driver crate, it is out of scope.
- **No `.github/workflows` change** (AGENTS.md), no version bump (AGENTS.md), no
  `espf` grammar change.

## 9. Open questions for the design review

1. **`Resource.params`** — §3.1 already keys by name and stores a typed
   `Param { Khz(u32), U8(u8), Bool(bool), Choice(&'static str), Pins(..) }`.
   The open question is whether to add an opaque `Param::Text(String)` arm for
   project-supplied peripherals whose parameter kind the schema does not have.
   Recommendation: no at first — require every param to name a schema `attr`
   (§3.3 invariant 2), and add `Text` only when a real external peripheral
   cannot be expressed, so the typed set stays the honest one.
2. **Does `Device` collapse too?** `Device::Rmt` is already "a device that is one
   slot of a pool". If step 3 shows that shape is generic, `Device::Bus` + `Rmt`
   become one endpoint device; if not, leave them.
3. **Where the catalog lives**: `espforge-schema/src/` next to `espf.schema.kdl`
   (recommended — the schema crate already parses both `.kdl` dialects and owns
   manifest validation) versus `espforge-drivers/manifests/` (where drivers live,
   but that crate is a leaf and should stay one).
4. **Per-family diagnostic codes** for project-supplied peripherals: reuse the
   bundled family when the class matches, or one `E09xx` generic family? The
   numeric ranges in `codes.rs` have a uniqueness test; this needs a slot.
5. **Kill criterion.** If after step 3 the `spi`/`uart` migrations need new engine
   behaviour per class (rather than new decl fields), stop at the engine and keep
   those two hand-written: that is evidence the abstraction is the wrong shape,
   and a half-migrated tree is worse than a documented split.
