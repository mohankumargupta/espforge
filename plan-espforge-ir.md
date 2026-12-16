# Plan: Generalize `espforge-ir` to a Neutral Pure IR

**Sources:**

- `research/24-generalize-espforge-ir.md`
- `architecture/internal/espforge-ir/terminology.md`
- `architecture/internal/espforge-ir/philosophical-foundation.md`

**Baseline:** workspace `0.9.5`, 12 members. `espforge-ir` has zero
dependencies. It is sealed before emission. It still carries ESP-specific
vocabulary, source facts, target-language names, and hidden defaults.

**Guardrails (`AGENTS.md`):**

1. Never bump the workspace version. Keep `version = "0.9.5"`.
2. Never edit `.github/workflows/`.
3. Keep `espforge-ir` a zero-dependency leaf crate.
4. Keep `espforge-ir` free of diagnostics, source spans, parser code, lowering
   rules, schema loaders, and emitter code.

**Goal:** `espforge-ir` owns only the shape of a board. `espforge-schema`
owns the meaning of its parts. `espforge-elements` lowers and seals. `espforge-emit`
writes artifacts. A new protocol adds schema and emission work, not an IR enum.
A new target adds emission work, not a board change.

**Non-goals:** Do not build a universal device framework. Do not add commands,
events, subscriptions, or a protocol stack to the IR. Do not create another
crate for naming or values. Do not move ESP-specific emission logic out of
`espforge-emit`. Do not change generated project behavior unless a phase names
the change.

---

## 1. Current gaps and target owners

| Current IR fact | Why it is not neutral | Target owner |
|---|---|---|
| `Section` | It names a source document section. | `espforge-elements` / `espforge-emit` |
| `Access` | It describes generated-code field placement. | `espforge-emit` |
| `NodeId.rust` | It is a target-language spelling. | `espforge-elements` / `espforge-emit` |
| `Meta.crate_name` | It is a target-language package name. | `espforge-emit` |
| `RESERVED_IDENTS` | It is a generated Rust name rule. | `espforge-emit` |
| `CsPolarity`, `SpiConfig`, `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing` | They are protocol vocabulary. | `espforge-schema` + emission mapping |
| `Value::Framing` | It is a protocol-specific value variant. | `espforge-schema` contracts + neutral `Value` |
| String-key accessors such as `address`, `spi_config`, `cs_polarity`, `channel`, `direction`, `clk_divider`, `idle_level`, `carrier_ticks` | They hide protocol rules and defaults in the IR. | `espforge-schema` + `espforge-elements` |
| `Meta.runtime`, `Meta.console`, `Meta.ota`, `Meta.logger` | They are platform/service settings. | `espforge-schema` options + `ResolvedOptions` |
| `Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`, `LoggerConfig` | They are ESP/platform settings, not board shape. | `espforge-schema` / `espforge-elements` / `espforge-emit` |
| `Node.mode` and `BusMode` | They are execution choices (`esp-hal` blocking/async). | Lowering keeps the rule; the sealed value is a schema attribute |
| `Node.access` | It is generated-code placement. | `espforge-emit` |
| `Binding.class` name | "Class" is less clear than the neutral term capability. | Rename to `Binding.capability` |
| `NodeId.raw` only | The IR needs one neutral id. | `NodeId` newtype over a neutral string |

The following stay in the core graph:

- `Board`: `meta`, `options`, `reserves`, `nodes`.
- `Node`: id, tag, init stage, capabilities offered, bindings, pins, attributes,
  slots, init time.
- `Binding`: provider, capability, slots, pins, attributes.
- `Pin`, `PinLine`, `PinMode`, `PinTarget`, `Direction`, `SlotAlloc`, `Init`,
  `InitStage`, `ReserveDecl`.
- Neutral values and simple lookup helpers that do not apply defaults.
- The project envelope facts that describe the board: project name,
  description, chip, options, and reserves.

`espforge-ir` must not name `Schema`, `Board` rules, target names, source
positions, diagnostics, or protocol choices.

---

## 2. Decisions

**D-1. One owner for each fact.**

- Structure lives in `espforge-ir`.
- Vocabulary, contracts, and defaults live in `espforge-schema`.
- Resolution, validation, and sealing live in `espforge-elements`.
- Target names, code placement, dependencies, and artifact layout live in
  `espforge-emit`.
- Source positions, warnings, and diagnostics live with parsing and lowering.

**D-2. The IR uses simple generic values.**

Replace protocol-specific `Value` variants and accessor return types with:

```text
Value =
  Int(u64)
  Text(String)
  Flag(bool)
  Enum(String)
  Bytes(Vec<u8>)
```

`Enum` carries a schema-declared token. `Bytes` reserves a simple kind for
future contracts. `OptValue` stays the separate value type for project options.
The schema validates every attribute name, value kind, allowed token, and
default before sealing.

**D-3. Schema contracts are derived from existing schema sources.**

Do not add a second hand-maintained vocabulary. Build a normalized capability
view from the existing KDL elements, attributes, recipes, peripheral blocks, and
manifests. Add a `CapabilityDef` / `AttributeDef` view and lookup methods. The
existing KDL remains the single source of truth.

**D-4. Target naming moves to emission.**

`NodeId` carries one neutral id. Emission derives Rust identifiers, type names,
field names, crate names, and reserved-name checks. Lowering keeps only neutral
id validation. When emission rejects a target name, `espforge-core` maps the
neutral id back to the source location for a user-facing diagnostic.

**D-5. Platform settings become resolved options.**

`runtime`, `console`, `ota`, and `logger` settings leave `Meta` and become
schema-declared project options stored in `ResolvedOptions`. The `<runtime>`,
`<console>`, `<ota>`, and `<logger>` source elements remain valid input.
Lowering validates them, applies schema defaults, and writes the resulting
option values.

Option names to add to the schema contract (exact spelling follows the existing
schema style):

- `runtime`: `blocking` or `embassy`.
- `console`: the current console spelling.
- `ota`: flag.
- `ota_flash_size`: `2MB`, `4MB`, `8MB`, or `16MB`.
- `ota_rollback`: flag.
- `logger_level`, `logger_drivers`, `logger_network`, `logger_hal`: log levels
  or `inherit` for the category filters.

**D-6. Execution mode is data, not a core enum.**

Delete `Node.mode` and the IR `BusMode` enum. Lowering keeps its internal
`BusMode` type for conflict checks. Sealing writes a schema-declared enum
attribute such as `exec_mode = blocking | async` where the schema requires it.
The IR carries the token but does not know what it means. Do not reuse the SPI
attribute name `mode`.

**D-7. Keep pins and initialization in the core.**

Pins cross hardware boundaries and are general board facts. `PinLine`,
`PinTarget`, `Direction`, and `PinMode` stay. `Init` and `InitStage` stay because
initialization is board shape. Slot pools and allocated slots stay as neutral
allocation data.

**D-8. The schema must not become an empire.**

The schema owns contracts that lowering and emission both need. A fact used only
by one emitter and never inspected by the graph stays near emission. Do not add
generic product types, commands, events, or protocol state machines.

**D-9. Keep the crate graph unchanged.**

`espforge-schema` may depend on `espforge-ir` for shared simple values such as
`OptValue`, `Value`, `Pin`, and `Direction`. `espforge-ir` never depends on the
schema. Do not add a new crate. Do not add dependencies to `espforge-ir`.

**D-10. Keep output behavior stable unless a phase says otherwise.**

Each phase must keep the workspace suite green. The tests are live semantic
checks; do not reintroduce static golden files. If generated output changes,
review the diff as a deliberate behavior change in the phase that causes it.

---

## 3. Target public shape

This is the intended end state. Exact Rust syntax can follow crate style.

```text
Board {
  meta: Meta,
  options: ResolvedOptions,
  reserves: Vec<ReserveDecl>,
  nodes: Vec<Node>,
}

Meta {
  name: String,
  description: Option<String>,
  chip: String,
}

Node {
  id: NodeId,
  tag: String,
  stage: InitStage,
  provides: Vec<String>,
  bindings: Vec<Binding>,
  pins: BTreeMap<String, PinLine>,
  params: BTreeMap<String, Value>,
  slots: Vec<SlotAlloc>,
  init: Init,
}

Binding {
  provider: NodeId,
  capability: String,
  slots: BTreeMap<String, u8>,
  pins: BTreeMap<String, PinLine>,
  params: BTreeMap<String, Value>,
}
```

`Node` ordering stays provider-before-consumer within each `InitStage`.
`Board` has no warnings field. Lowering returns warnings and diagnostics beside
the board.

---

## 4. Phases

Each phase ends with a green check. Each phase keeps `espforge-ir` zero
dependency. Effort is relative: S = under a day, M = one to three days,
L = a week of focused work.

---

### Phase 0 — Baseline, usage map, and safety net

**Goal:** record the current API and make every later deletion visible.
Effort: **S**. Blast radius: tests and notes.

**0.1 Record the baseline.**

Run `just check-fast`, `cargo test --workspace`, and `just gates`. Record the
current results, the 12 workspace members, the `0.9.5` version, and the zero
dependencies of `espforge-ir`.

**0.2 Map every current IR use.**

Use `rg` or `code_search` to list all uses of:

- `espforge_ir::Section`, `Access`, `BusMode`, `Runtime`, `Console`,
  `FlashSize`, `OtaMeta`, `LogLevel`, `LoggerConfig`, `CsPolarity`,
  `SpiConfig`, `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing`,
  `Value::Framing`, `NodeId.rust`, `NodeId.raw`, `Meta.crate_name`, and
  `RESERVED_IDENTS`.
- The string-key accessors on `Node` and `Binding`.
- `Node.params`, `Node.slots`, and `Binding.params` in emission.

Record the file map in the phase notes. This map drives the per-phase edits.

**0.3 Confirm the durability tests.**

Confirm that `espforge/tests/boundaries.rs`,
`espforge/tests/emit_invariants.rs`, and `espforge/tests/panic_budget.rs` cover:

- `espforge-ir` zero dependencies and no diagnostics or source spans;
- the crate ladder;
- semantic generated-project invariants;
- the zero panic budget for `espforge-ir`.

Do not add a test that fails until a later phase. Add each ratchet in the phase
that removes the old fact.

**Gate:** `just check-fast`; `cargo test --workspace`; `just gates`.

**Stop rule:** if the baseline fails for a reason unrelated to this plan,
record it separately. Do not mix that failure into an IR change.

---

### Phase 1 — Schema owns vocabulary and contracts

**Goal:** add the schema contract view and declare protocol, capability, and
project-setting vocabulary. Effort: **M**. Blast radius:
`espforge-schema`, plus tests.

**1.1 Add the capability contract view.**

Create `espforge-schema/src/capability.rs` with:

- `CapabilityDef`: capability name, attributes, slots, and provider facts.
- `AttributeDef`: name, `ValueKind`, required flag, default value, allowed
  values, and numeric range.
- `ValueKind`: `Int`, `Text`, `Flag`, `Enum`, `Bytes`, and `List`.
- `ValueError`: unknown capability, unknown attribute, wrong kind, value outside
  allowed choices, missing required value, or invalid combination.
- `Schema` lookup methods: `capability(name)`, `attribute(capability, name)`,
  `default_value(capability, name)`, and `validate_value(capability, name, value)`.

Build this view from the existing KDL. Do not duplicate the vocabulary in a
second table.

**1.2 Normalize existing attributes into contracts.**

Cover all current element attributes, driver recipe attributes, bus settings,
peripheral settings, and service settings. Include:

- I2C address and bus frequency.
- SPI frequency, mode, and chip-select polarity.
- UART parity, stop bits, and baud rate.
- RMT direction, channel, clock divider, idle level, carrier high, and carrier
  low.
- GPIO direction, pull, open drain, and level.
- Peripheral slots and their allowed values.
- Service fields and their minimum, range, non-empty, and const rules where the
  schema must share them with the IR boundary.

Map each existing `AttrKind` and recipe field to a `ValueKind`. Keep the current
allowed spellings and defaults.

**1.3 Declare shared capability names and combinations.**

Make the schema the authority for names such as `i2c`, `spi`, `uart`, `rmt`,
`ledc`, `pcnt`, `gpio`, `wifi`, `network`, and service capabilities. Declare
which attributes belong to a capability and which combinations are valid.

Do not hard-code ESP element tags in `espforge-ir`. Schema tag names stay in
schema data.

**1.4 Add project-setting option definitions.**

Extend the schema option model or add the project option definitions described
in D-5. Give each option:

- its allowed values;
- its default;
- its compatibility or requirement rules where they exist today;
- its existing user spelling.

Keep the source elements `<runtime>`, `<console>`, `<ota>`, and `<logger>` valid.
The schema owns their defaults. Do not leave defaults in `core.rs` or
`LoggerConfig::default`.

**1.5 Add schema tests.**

Add unit tests that:

- every existing element and attribute resolves to a contract;
- every current default is unchanged;
- every enum choice is accepted and every unknown choice is refused;
- every capability lookup fails cleanly for an unknown name;
- `load` and `load_composed` build the contract view for every source.

**Gate:** `cargo test -p espforge-schema`; `cargo test --workspace`;
`just check-fast`.

**Stop rule:** if the schema contract needs to name `Board`, `Node`,
`Binding`, `NodeId`, or a lowering context type, the contract view is in the
wrong layer. Keep it as data only.

---

### Phase 2 — Neutral values and removal of hidden IR rules

**Goal:** make the IR carry only structured data. Move protocol types and
default logic to schema, lowering, and emission. Effort: **L**. Blast radius:
`espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, and
tests.

**2.1 Change the neutral value type in `espforge-ir/src/model.rs`.**

Replace `Value` with `Int`, `Text`, `Flag`, `Enum`, and `Bytes`. Remove
`Value::Framing` and `Value::framing`. Add only simple type readers such as
`as_int`, `as_text`, `as_flag`, and `as_enum`. Do not add a method that applies
a default or knows an attribute's meaning.

Keep `Node::param(name)`, `Node::pin(name)`, `Binding::pin(name)`,
`Binding::slot(name)`, and generic number/text/flag readers. Remove protocol
rules from them.

**2.2 Move protocol vocabulary out of `espforge-ir`.**

Move these types to `espforge-schema/src/vocabulary.rs` (or the schema's
existing value module):

- `CsPolarity`.
- `SpiConfig`.
- `RmtDirection`.
- `RmtLevel`.
- `Parity`.
- `StopBits`.
- `Framing`.

Update `espforge-schema/src/lib.rs` so it re-exports the schema-owned types
instead of the IR types. Update `espforge-schema/src/driver.rs` and all schema
tests that name them. Keep `Direction` and `OptValue` shared from `espforge-ir`
only if they stay general; otherwise move them in a later cleanup.

Remove these types and their exports from `espforge-ir/src/model.rs` and
`espforge-ir/src/lib.rs`.

**2.3 Delete string-key protocol accessors from `espforge-ir`.**

Delete these `Node` and `Binding` methods:

- `Node::framing`, `Node::khz`, `Node::peripheral`.
- `Binding::address`, `Binding::spi_config`, `Binding::cs_polarity`,
  `Binding::channel`, `Binding::direction`, `Binding::clk_divider`,
  `Binding::idle_level`, `Binding::carrier_ticks`.

Keep generic slot lookup if it does not apply a rule. If a caller needs a
capability's slot pool, pass the capability name and return the stored pool.

Rename `Binding.class` to `Binding.capability` and `Binding::class()` to
`Binding::capability()`. Update all callers. This matches the terminology in
`terminology.md`.

**2.4 Resolve protocol values in lowering.**

In `espforge-elements/src/seal.rs`, convert lowered typed values into neutral
values using the schema's canonical spellings.

- Write SPI settings as schema-declared attributes: `spi_khz`, `spi_mode`, and
  `cs_polarity` with the schema tokens.
- Write I2C address as an `Int` under the schema attribute name.
- Write RMT settings as schema-declared enum and integer attributes:
  direction, channel, clock divider, idle level, carrier high, and carrier low.
- Write UART framing as schema-declared parity and stop-bit attributes. Do not
  create a `Value::Framing` value.
- Keep `spi_khz` / `spi_mode` spelling compatible with current schema
  attributes unless the schema phase renames them in one reviewed change.
- Keep lowering's rich typed structs in `espforge-elements`; they are allowed to
  stay typed. Only the sealed board loses the protocol types.

Update `espforge-elements/src/resource.rs`, `graph.rs`, `lower.rs`, and tests
where `Resource` or `ResourceBinding` used the old IR types. Prefer schema
types or lowering-local types.

**2.5 Decode generic values in emission.**

Add one emission helper module, for example
`espforge-emit/src/codegen/values.rs`. It decodes a node or binding attribute
using the schema contract and canonical token. It must return an emitter bug
(`EmitCx::bug`) or a typed internal error when a required value is missing or
has the wrong kind. It must not apply a default.

Update:

- `espforge-emit/src/instantiate/mod.rs`;
- `espforge-emit/src/codegen/emit/bus.rs`;
- `espforge-emit/src/codegen/emit/device.rs`;
- `espforge-emit/src/codegen/emit/raw.rs`;
- `espforge-emit/src/codegen/emit/templates.rs`;
- `espforge-emit/src/codegen/rust.rs` where it reads attributes;
- `espforge-emit/src/codegen/cargo.rs` where it reads node facts;
- emission test fixtures and unit tests.

Replace every deleted accessor call with a schema-aware read. Keep the mapping
from token to Rust type or expression in emission.

**2.6 Update the export surface and tests.**

Update `espforge-ir/src/lib.rs` and all imports. Add or keep tests that prove:

- `Value` has only neutral kinds.
- A protocol-specific attribute is stored and decoded through the schema.
- A missing or invalid value is caught before seal or reported as a bug, never
  silently defaulted by the IR.
- `espforge-ir` still has zero dependencies.

**Gate:** `just check-fast`; `cargo test -p espforge-ir -p espforge-schema
-p espforge-elements -p espforge-emit`; `cargo test --workspace`;
`cargo test -p espforge --test boundaries`;
`cargo test -p espforge --test emit_invariants`.

**Stop rule:** if a new IR accessor or method starts to interpret a protocol
token, stop. Put the meaning in the schema contract and the decoding in
lowering or emission.

---

### Phase 3 — Remove source and target-language facts

**Goal:** remove document organization and Rust naming from the IR.
Effort: **M**. Blast radius: `espforge-ir`, `espforge-elements`,
`espforge-emit`, `espforge-core`, tests.

**3.1 Remove `Section` from `Node`.**

Delete `Section` from `espforge-ir/src/model.rs` and `espforge-ir/src/lib.rs`.
Stop setting it in `espforge-elements/src/seal.rs`.

Replace every `node.section` check. Start with the known sites:

- `espforge-elements/src/seal.rs`;
- `espforge-emit/src/instantiate/mod.rs`;
- `espforge-emit/src/codegen/rust.rs`;
- `espforge-emit/src/codegen/cargo.rs`;
- `espforge-emit/src/codegen/emit/mod.rs`.

Use neutral facts and schema contracts instead:

- `node.stage` and `node.bindings` for lifecycle and connection shape;
- `schema.element(&node.tag)` and its `recipe`, `driver`, `service_recipe`, or
  `peripheral` fields for element role;
- `node.provides`, `node.slots`, and `node.bindings` for provider and consumer
  facts;
- a small emission-local role helper if several call sites need the same
  classification. Do not add a `Section`-like enum to the IR.

Add tests for raw unbound buses, bound buses, pin devices, busless drivers,
services, GPIO nodes, and Wi-Fi nodes. These are the current callers that depend
on the distinction.

**3.2 Remove `Access` from `Node`.**

Delete `Access` from the IR and stop setting it in `seal.rs`. Emission computes
field placement from the schema element and the node's role. If current code
does not read `Access`, remove it with no replacement. If a reader appears, put
that placement rule in emission.

**3.3 Make `NodeId` a single neutral id.**

Change `NodeId` to hold one neutral string. Remove the `rust` field and the
second argument of `NodeId::new`. Replace `.raw` with the neutral accessor
(`as_str()` or equivalent).

Update:

- `espforge-elements/src/seal.rs` and its tests;
- `espforge-emit/src/codegen/rust.rs`, especially reserve type and field names;
- `espforge-emit/src/codegen/overlay.rs`;
- `espforge-emit/src/codegen/emit/mod.rs` and all `NodeId` maps;
- test fixtures in `espforge-emit` and `espforge-core`.

**3.4 Add an emission naming module.**

Create `espforge-emit/src/naming.rs` with all target spelling:

- crate/package name from `Meta.name`;
- Rust identifier from a neutral id;
- Rust type name and field name from a neutral id;
- reserve type and field names;
- reserved-name validation;
- the existing PascalCase rule, moved from `emit/mod.rs` if it fits.

Use this module in `codegen/rust.rs`, `codegen/cargo.rs`, `codegen/wokwi.rs`,
`codegen/overlay.rs`, `pipeline.rs`, and any README or filename generation that
uses the crate name.

**3.5 Remove `Meta.crate_name`.**

Delete `crate_name` from `espforge_ir::Meta`. Compute it in emission from
`Meta.name` with `naming::crate_name`. Update:

- `espforge-elements/src/core.rs` and its tests;
- `espforge-emit/src/codegen/cargo.rs`;
- `espforge-emit/src/codegen/rust.rs`;
- `espforge-emit/src/codegen/wokwi.rs`;
- `espforge-emit/src/pipeline.rs`;
- every test that constructs `Meta`.

**3.6 Move `RESERVED_IDENTS` out of the IR.**

Move the constant and the collision check to `espforge-emit/src/naming.rs`.
Remove the check from `espforge-elements/src/element.rs` and remove the constant
from `espforge-ir/src/lib.rs`.

Emission validates generated names before printing output and reports a
user-facing target-name error with the neutral node id. `espforge-core` maps
that error back to the source element so `check` and `gen` still show a located
diagnostic.

Update the emitter drift test in `codegen/rust.rs` to use the emission naming
module. Add tests that the old reserved names are still rejected and that the
message points at the source element.

**3.7 Tighten the IR boundary tests.**

Extend `espforge/tests/boundaries.rs`:

- keep `espforge-ir` zero dependencies;
- scan `espforge-ir/src` for forbidden source/target type names: `Section`,
  `Access`, `crate_name`, `RESERVED_IDENTS`, `rust_name`, `NodeId::new` with a
  second spelling argument, or equivalent;
- keep the existing checks for `Diagnostic` and `Range<usize>`.

Add a separate check only after Phase 4 for the remaining names.

**Gate:** `just check-fast`; `cargo test --workspace`;
`cargo test -p espforge --test boundaries`;
`cargo test -p espforge --test emit_invariants`;
`just gates-slow`.

**Stop rule:** if emission needs `Section` or `NodeId.rust` to keep output
stable, move the needed fact into a schema contract or an emission-local helper.
Do not add a neutral-looking enum that only copies `Section`.

---

### Phase 4 — Move platform settings and execution mode out of the IR

**Goal:** reduce `Meta` to project identity and move platform settings to
resolved options. Remove `BusMode` from the IR. Effort: **L**. Blast radius:
`espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`,
`espforge-core`, CLI answer flow, tests.

**4.1 Slim `Meta`.**

Keep only:

- `name`;
- `description`;
- `chip`.

Remove `runtime`, `console`, `ota`, and `logger`. Remove the associated IR types:
`Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`, and `LoggerConfig`.
Move any typed versions still needed for parsing and emission to
`espforge-schema/src/vocabulary.rs` or keep them as lowering-local types. Do not
leave them in `espforge-ir`.

Update `espforge-ir/src/lib.rs` exports and every `Meta` construction in:

- `espforge-elements/src/core.rs` and lowering tests;
- `espforge-core/src/answers.rs` and `tests/plan_emission.rs`;
- `espforge-emit/src/codegen/test_support.rs`, `rust.rs`, `cargo.rs`, `plan.rs`,
  `partitions.rs`, `overlay.rs`, and tests.

**4.2 Resolve project settings into options.**

In `espforge-elements/src/core.rs` and `espforge-elements/src/options.rs`:

- Parse `<runtime>`, `<console>`, `<ota>`, and `<logger>` as today.
- Validate values against the schema options from Phase 1.
- Apply schema defaults, not local defaults.
- Write the results into `ResolvedOptions`.
- Keep source spans and diagnostics in lowering. Do not put them on `Board`.

Update `espforge-core/src/answers.rs` and `espforge/src/commands/answers.rs` so
interactive answers set the options through the normal option path. Keep the
current user-facing prompts and errors.

**4.3 Read project settings from options in emission.**

Update:

- `espforge-emit/src/codegen/rust.rs` for runtime, console, logger, and OTA
  behavior;
- `espforge-emit/src/codegen/cargo.rs` for runtime features and package
  settings;
- `espforge-emit/src/codegen/partitions.rs` for flash-size layout. Move
  `FlashSize::bytes` logic here as emission-local mapping from the schema token.
- `espforge-emit/src/codegen/emit/logger.rs` for log filters and logger config.
  Move `LoggerConfig::default` behavior to schema defaults and lowering.
- `espforge-emit/src/codegen/wokwi.rs` for simulation settings;
- `espforge-emit/src/substrate/esp_hal.rs` for runtime choice. Replace the
  `espforge_ir::Runtime` import with the schema/runtime option type or a local
  emission enum.

Keep the exact generated output. Add tests for `ota`, `logger`, blocking
runtime, and embassy runtime projects.

**4.4 Remove `BusMode` from `Node`.**

Delete `BusMode` and `Node.mode` from `espforge-ir`. Keep a lowering-local
`BusMode` in `espforge-elements/src/graph.rs` (or `lower.rs`) for conflict and
mode checks.

In `seal.rs`, write the resolved mode as a schema-declared node attribute named
`exec_mode` with canonical tokens `blocking` and `async`. Do not reuse the SPI
attribute `mode`. Declare the attribute in the schema with `ValueKind::Enum`.

Update `espforge-elements/src/seal.rs`, `espforge-emit/src/instantiate/mod.rs`,
`emit/device.rs`, `emit/bus.rs`, `codegen/rust.rs`, `codegen/cargo.rs`,
`codegen/overlay.rs`, `test_support.rs`, and their tests. Replace mode reads
with schema-aware decoding of `exec_mode`.

**4.5 Remove dead platform lookups from sealing.**

`seal_board` must no longer need `Runtime` or platform option rules. It receives
the already resolved `ResolvedOptions` and lowered node data. Keep only the
provider-before-consumer sort and mechanical conversion.

**Gate:** `just check-fast`; `cargo test -p espforge-ir -p espforge-schema
-p espforge-elements -p espforge-emit -p espforge-core`;
`cargo test --workspace`; `cargo test -p espforge --test boundaries`;
`cargo test -p espforge --test emit_invariants`; `just gates-slow`.

**Stop rule:** if emission reads a source element directly to recover a platform
setting, the lowering or option path is incomplete. Fix lowering. If an option
contains a default that emission applies, move the default to the schema.

---

### Phase 5 — Seal a complete neutral board

**Goal:** make lowering the one place that resolves and validates every value
before sealing. Effort: **M**. Blast radius: `espforge-elements`, schema tests.

**5.1 Validate the whole board against schema contracts before seal.**

In `espforge-elements/src/lower.rs` and `seal.rs`, add a validation pass before
`Board` construction:

- Every node capability name is known to the schema.
- Every node and binding attribute name exists on the relevant capability.
- Every value has the right `ValueKind`.
- Every enum token is in the allowed set.
- Every required attribute is present.
- Every default was applied by lowering, not left absent.
- Every slot allocation is inside its declared pool.
- Every binding provider exists.
- Every provider-before-consumer cycle is reported.
- Entity ids are unique and valid neutral ids.

Report failures as located `Diagnostic`s with source spans from lowering. Do not
store the errors in `Board`.

**5.2 Make `seal_board` mechanical.**

Remove `Schema` from `SealInput` if validation now happens before sealing.
Move `provides` resolution and capability validation into lowering records.
`seal_board` converts lowering records into `Board`, sorts stages, and returns
cycle errors.

Confirm `Board` has no warnings, diagnostics, spans, schema references, or
unresolved state. Keep `LoweredBoard` and warnings outside the IR.

**5.3 Add neutral-model fixture tests.**

Add tests that:

- a direct pin node seals with one pin line and simple attributes;
- an I2C bus and display seal with one provider, one consumer, one binding, and
  allocated slots;
- a software capability (for example Wi-Fi station plus HTTP client) seals with
  a provider and a binding without a protocol-specific IR type;
- a capability declared only in a test schema can pass through lowering and
  sealing without an IR change.

**Gate:** `just check-fast`; `cargo test -p espforge-elements -p espforge-ir
-p espforge-schema`; `cargo test --workspace`; `just gates-slow`.

**Stop rule:** if a validation failure has no source span at lowering, keep the
fact in lowering or add it before seal. Do not add spans or error types to the
IR.

---

### Phase 6 — Emission reads only the neutral board and schema

**Goal:** remove the last assumptions that emission shares IR internals.
Effort: **M**. Blast radius: `espforge-emit`, `espforge-core`, tests.

**6.1 Make instantiate consume the neutral board.**

Update `espforge-emit/src/instantiate/mod.rs` and `instantiate/dependencies.rs`:

- dispatch by schema element contract, not `Section`;
- decode attributes through `codegen/values.rs` and schema contracts;
- read the resolved execution mode attribute through the schema;
- derive dependencies, features, Rust types, constructors, and arguments from
  board values plus schema recipes;
- report a board/schema disagreement as an internal `E1301` bug.

Do not re-run lowering defaults or validation here.

**6.2 Update every emitter to use neutral data and naming.**

Review and update:

- `espforge-emit/src/codegen/emit/mod.rs`: collect by node shape and schema
  contract, not section.
- `espforge-emit/src/codegen/emit/bus.rs`, `device.rs`, `raw.rs`, `pin.rs`,
  `service.rs`, `templates.rs`: decode schema attributes; keep ESP-specific tag
  handling inside emission where it is genuinely an emission rule.
- `espforge-emit/src/codegen/rust.rs`: use `naming` for crate, reserve, field,
  and type names; read options and `exec_mode` through schema-aware helpers.
- `espforge-emit/src/codegen/cargo.rs`: use `naming` for package name; read
  runtime options and node facts from neutral fields. No `Section` filters.
- `espforge-emit/src/codegen/partitions.rs`: read OTA options and compute
  partition values from schema tokens.
- `espforge-emit/src/codegen/wokwi.rs`: use `naming` for crate and binary names.
- `espforge-emit/src/codegen/overlay.rs`: resolve pins from `Node.pins`,
  `Binding.pins`, and `PinTarget`; remove `Access` and `NodeId.rust` use.
- `espforge-emit/src/pipeline.rs` and `project.rs`: use options and naming
  helpers; do not read removed `Meta` fields.

Emission may remain ESP-aware. It must not depend on source sections, stored
Rust names, or hidden IR helper rules.

**6.3 Make test fixtures neutral.**

Update `espforge-emit/src/codegen/test_support.rs` and unit fixtures to build a
small neutral `Board` with only `Meta { name, description, chip }`,
`ResolvedOptions`, reserves, and nodes. Fixtures should not need lowering
internals to construct a board. Keep lowering integration tests where they
belong.

**6.4 Verify both happy flows.**

Exercise and test the two flows from
`architecture/internal/espforge-ir/philosophical-foundation.md`:

1. A direct pin device (`<led>` on GPIO18): parse → resolve → lower → seal →
   emit.
2. A bus-bound device (`<i2c>` + `<ssd1306>`): bus provider, device consumer,
   binding, slots, pins → emit.

Also exercise a software provider/consumer pair so the binding model is not
tested only for hardware buses.

**Gate:** `just check-fast`; `cargo test -p espforge-emit -p espforge-core`;
`cargo test --workspace`; `cargo test -p espforge --test emit_invariants`;
`just gates-slow`.

**Stop rule:** if emission needs a fact that is neither in the neutral board nor
in the schema contract, decide whether it is lowering data or emission data.
Add it to the right layer. Do not restore it to `espforge-ir` as an ESP field.

---

### Phase 7 — Remove the old surface, tighten guards, and sync docs

**Goal:** finish deletion and make the neutral boundary permanent.
Effort: **S**. Blast radius: all crates, tests, docs.

**7.1 Delete obsolete exports and shims.**

- Remove all deleted types and constants from `espforge-ir/src/lib.rs`.
- Remove shim re-exports in `espforge-elements`, `espforge-schema`, and tests
  that only existed to bridge old names.
- Remove dead imports and dead test helpers.
- Run `cargo clippy --workspace --all-targets -- -D warnings`.
- Confirm `espforge-ir/Cargo.toml` has an empty `[dependencies]` section.

**7.2 Extend boundary ratchets.**

In `espforge/tests/boundaries.rs`:

- Keep the zero-dependency check.
- Keep the no-`Diagnostic` and no-source-span checks.
- Add a word-boundary scan over `espforge-ir/src` that refuses the removed
  vocabulary: `Section`, `Access`, `BusMode`, `Runtime`, `Console`, `FlashSize`,
  `OtaMeta`, `LogLevel`, `LoggerConfig`, `CsPolarity`, `SpiConfig`,
  `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing`, `crate_name`,
  `RESERVED_IDENTS`, `rust_name`.
- Allow the word `Framing` only if a neutral future test needs it; do not keep
  an exception for the old protocol type.
- Keep `panic_budget` at zero for `espforge-ir`.

**7.3 Sync the architecture documents.**

Update `architecture/internal/espforge-ir/terminology.md`:

- describe the implemented neutral model;
- remove "current crate still differs" entries that are no longer true;
- list the surviving IR types and value kinds;
- document project options and schema contracts;
- keep the neutrality test and its question.

Update `architecture/internal/espforge-ir/philosophical-foundation.md`:

- replace the "current status and the full landing" gap list with the landed
  state;
- keep the justification, crate interaction table, and both statecharts;
- make the statecharts match the final names and options.

Do not edit `.github/workflows/` or bump versions.

**7.4 Final verification.**

Run:

- `just check-fast`;
- `cargo test --workspace`;
- `cargo test -p espforge --test boundaries`;
- `cargo test -p espforge --test emit_invariants`;
- `cargo test -p espforge --test panic_budget`;
- `just gates-slow` (or `just gates` plus the generated-project compile).

Check:

- `espforge-ir` has zero dependencies.
- `espforge-ir` has no diagnostics, spans, protocol enums, target names, source
  sections, or lowering rules.
- `Board` has only `meta`, `options`, `reserves`, and `nodes`.
- Every current default is declared by the schema and applied by lowering.
- Every emission lookup uses schema contracts or neutral values.
- The workspace version is still `0.9.5`.
- `.github/workflows/` is unchanged.

**Gate:** the final verification list above. All checks pass.

---

## 5. Phase order and risks

The order matters:

1. Schema contracts first, so lowering and emission have one vocabulary source.
2. Generic values second, so protocol types can leave the IR without a cycle.
3. Source and target facts third, so the remaining IR is board shape.
4. Platform settings fourth, so `Meta` and `Node` stop carrying execution data.
5. Seal validation fifth, so every value is resolved before storage.
6. Emission reads the neutral board sixth.
7. Deletion and ratchets last.

Main risks and controls:

| Risk | Control |
|---|---|
| The schema becomes a second lowering engine. | Keep only contracts, defaults, and allowed values in schema. Keep resolution, conflicts, and sealing in `espforge-elements`. |
| Emission repeats a lowering default. | Missing values are bugs. Defaults live in schema and run once at lowering. |
| Target-name errors lose their source location. | Emission returns the neutral id. `espforge-core` maps it back to the source element. |
| A move changes generated output. | Keep output byte-stable unless a phase names the change. Review every output delta. |
| A temporary duplicate protocol type drifts. | Keep duplicates only inside one phase. Delete the old type in the same phase that switches callers. |
| The IR gains a new general-looking helper that hides meaning. | Every IR method must be structure-only. Meaning belongs in schema, lowering, or emission. |
| The schema learns about the board graph. | Schema never names `Board`, `Node`, `Binding`, `NodeId`, or lowering contexts. |

## 6. Done definition

The plan is complete when all of these are true:

- `espforge-ir` is a zero-dependency, pure data crate.
- It contains only neutral board structure: nodes, capabilities, bindings, pins,
  slots, reserves, simple values, project identity, and options.
- It contains no source sections, no generated-code placement, no Rust names,
  no reserved identifier list, no protocol enums, no platform settings, no
  hidden defaults, no diagnostics, and no spans.
- `espforge-schema` owns capability names, attribute names, value kinds,
  allowed values, defaults, valid combinations, protocol vocabulary, and
  project option definitions.
- `espforge-elements` resolves every value, validates the board against the
  schema, and seals the neutral board. Warnings and diagnostics stay outside the
  board.
- `espforge-emit` reads only the sealed board and the schema. It derives target
  names, code placement, dependencies, and artifacts. It does not repeat
  lowering checks or defaults.
- A new protocol needs schema data and emission support, not a new core IR type.
- A new target needs emission support, not a board model change.
- All workspace checks pass, the version stays `0.9.5`, and no CI file changes.
