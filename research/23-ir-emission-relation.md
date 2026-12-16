# IR and emission relation

Date: 2026-12-15
Status: diagnosis and options for Phase 3 and Phase 4 of `23-seams-restructure.md`.

## Question

Phase 3 moves several items out of `espforge-ir`:

- `Ident::rust_name()`, `Ident::type_name()`, `Meta::crate_name()`, and
  `carrier_ticks()` go to `espforge-emit` or `espforge-runtime`.
- `LoweredBoard` is deleted, but `warnings` has no new home.
- Shared value enums are unified in `espforge-ir`, while Phase 2 first moves
  `PinDirection` into `espforge-schema`.

When an item has no natural home, the crate seams may be wrong. This note argues
the data model is wrong: one type holds two different stages of the pipeline.

## Diagnosis

The plan describes `espforge-ir` as "pure post-lowering data". The code does not
match that description. It mixes **source facts** (used for checking and
diagnostics) with **resolved facts** (used for emission), and then recomputes the
resolved facts at the end.

Evidence from the current code:

1. **Source spans are in the IR.**
   `Ident` carries `span: Range<usize>` and `GpioDecl` carries `span: Range<usize>`
   (`espforge-ir/src/model.rs`). The doc comments say the spans exist for
   pin-conflict diagnostics. Emission never reads them. These are source
   positions, not post-lowering data.

2. **Naming is a conversion rule, not a method on a source token.**
   `Ident::rust_name()` and `Ident::type_name()` turn a written id (`red-led`)
   into a Rust name (`red_led`, `RedLed`). The same rule is needed in three
   places:
   - Lowering checks duplicates and Rust keywords with `id.rust_name()`
     (`espforge-elements/src/element.rs`, `devices/rmt.rs`, `devices/recipe.rs`).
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

### Why a helpers crate does not fix this

The plan's graph stores peripheral settings in an open
`params: BTreeMap<String, Value>` bag. That is fine for peripheral-specific
values. It becomes a problem when cross-cutting facts exist only as raw inputs,
so every later stage must re-derive them. Each stage then needs the same rule:

- Lowering needs naming to validate and emit needs naming to print.
- Lowering needs `carrier_ticks` to validate and emission/runtime needs it to set
  hardware.
- Lowering needs pin contracts and emission needs pin modes.

A shared helpers crate gives the rule a location, but keeps the re-derivation.
The host check and the emitted code can still disagree. It also creates a second
"shared" leaf next to `espforge-ir` and weakens the zero-dependency property when
`espforge-ir` must depend on it.

## Two solutions

### Solution A — Seal the resolved facts into the graph

Treat the pipeline as two data stages:

1. **Source/spec stage** (parser, schema, lowering):
   raw ids with spans, catalog contracts such as `PinDirection`, unresolved
   options, diagnostics and warnings.
2. **Sealed hardware plan** (`espforge-ir::Board`):
   pure values with no spans, no diagnostics, no schema types.

Changes:

- Replace `Ident` on graph nodes with a resolved `Name` (a valid Rust
  identifier). Keep the raw text only where a user-facing string is needed.
  Move the source id and its span into parsing/lowering types.
- Do naming once in lowering, when sealing the graph. Delete
  `Ident::rust_name()`, `Ident::type_name()`, `Meta::crate_name()` methods from
  the sealed model and the duplicate `factory_name`.
- Keep `schema::PinDirection` as the catalog contract. Store the resolved pin
  mode (direction plus open drain) in `PinLine`. Delete the converters from
  `espforge-emit/src/instantiate/mod.rs`; lowering owns the conversion.
- Resolve derived hardware values in lowering and store them on the node or
  binding: clock divider, carrier high/low ticks. Use the numbers directly in
  emission and runtime. Keep `carrier_ticks()` in schema/chip capability code
  where lowering can call it; it is not IR and not runtime.
- Keep the `warnings` result wrapper in `espforge-elements` (for example
  `Lowered { board, warnings }`). The sealed `Board` has no `Diagnostic` and
  `espforge-ir` has no diagnostics dependency.
- Do not unify the three pin types. Keep the contract, mode, and claim types
  separate and named for their role.

Pros:

- Each rule runs once. Validation and emission consume the same resolved value,
  so they cannot disagree.
- No new crate. `espforge-ir` stays a zero-dependency pure-data leaf because
  resolved names, modes, and numbers are still plain data.
- Emission becomes a renderer: no renaming, no unit conversion, no re-check.
- All four homeless items get a clear owner.

Cons:

- Storing Rust names in the plan makes the plan Rust-specific. This fits the
  project today (`espforge` emits Rust for `esp-hal` only). If a second backend
  arrives, store a neutral resolved id plus a backend spelling step.
- Spans are no longer available after lowering. Lowering must produce all
  location-carrying diagnostics before it seals the plan. Emission warnings
  (overlay and Cargo merge) are strings with paths, not `.espf` spans, so they
  are unaffected.

### Solution B — Keep a neutral graph and add an emission-plan step

Keep `Board` as a neutral hardware graph (pins, providers, bindings, raw params
and ids). Add a resolution step before codegen, either inside `espforge-emit` or
in a new host crate, that builds an `EmitPlan` with resolved Rust names, pin
modes, and derived values. `EmitPlan` goes to codegen.

Changes:

- Define `EmitPlan` (see `23-plan-terminology.md`) with resolved names and fields.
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

## Which solution this note favours

**Solution A.**

Reasons:

1. It removes the duplication instead of giving it a home. The carrier ticks,
   names, and pin modes are computed once and used by both the checker and the
   emitter.
2. It keeps the plan's own property: `espforge-ir` is zero-dependency pure data.
   Resolved names and numbers add no dependency. `Diagnostic` leaves the IR.
3. Emit does no semantic work, which matches Phase 1 (all user errors come from
   `pipeline::validate` with `.espf` spans).
4. It keeps the existing two pipeline stages. Solution B needs a third stage or
   puts validation back into emission.
5. The Rust-specific name in the plan is acceptable: this tool generates Rust
   only. A future backend can add a rendering step without changing the
   hardware facts.

Solution A also gives Phase 3 and Phase 4 a clear rule: if a value can be
computed from source data, compute it during lowering and store the result in
the plan. Do not add a helper crate for a rule that two stages need.

## What this means for the Phase 3 and Phase 4 plan

- Phase 3 should not "unify shared enums in `espforge-ir`". Keep catalog
  contracts in schema and resolved modes in the plan.
- Phase 3 should not delete `LoweredBoard` without moving the result wrapper
  (with `warnings`) into `espforge-elements`.
- Phase 3's move of `rust_name`, `type_name`, and `crate_name` to emit is the
  wrong direction. They belong to lowering's sealing step, as resolved fields.
- Phase 4 should not add `RmtTxChannel::with_carrier`. Lowering should store the
  resolved carrier ticks; emission passes them to the existing
  `with_carrier_high` / `with_carrier_low` API.
- Add a boundary assertion that `espforge-ir` has no `Diagnostic` and no
  `Range<usize>` source spans.
