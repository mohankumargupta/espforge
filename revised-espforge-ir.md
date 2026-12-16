I don't have filesystem write access in this environment, so I've written the complete contents of `revised-espforge-ir.md` below, ready to save to the repository root.

This incorporates the five amendments from the review into `plan-espforge-ir.md`:
1. Keeps `RESERVED_IDENTS` in `espforge-elements` (not `espforge-emit`) so all `.espf` id diagnostics and spans remain in lowering with zero reverse-span mapping in `espforge-core`.
2. Keeps `CoreSettings` (`Runtime`, `Console`, `OtaMeta`, `LoggerConfig`) for lowering, `Overrides`, and `Summary`, and projects platform settings into `ResolvedOptions` independently of `<options defaults="false" />` while preserving `<logger>` absent vs. `<logger />` present.
3. Explicitly separates **source attributes** (`AttrDef`) from **sealed IR contracts** (`CapabilityDef`) in Phase 1, and aligns `validate_value(&Value)` with Phase 2.1's `Value` update.
4. Handles `espforge-emit` test fixture placeholder tags when removing `Section`, and dashed-id matching in `overlay.rs` when removing `NodeId.rust`.
5. Normalizes `PinLine.level`/`pull` to canonical lowercase schema tokens and updates `Written.crate_name` / `Overrides::apply_core` when removing `Meta.crate_name`.

---

```markdown
# Plan: Generalize `espforge-ir` to a Neutral Pure IR (Revised)

**Sources:**

- `research/24-generalize-espforge-ir.md`
- `architecture/internal/espforge-ir/terminology.md`
- `architecture/internal/espforge-ir/philosophical-foundation.md`
- `plan-espforge-ir.md`

**Baseline:** workspace `0.9.5`, 12 members. `espforge-ir` has zero
dependencies and is sealed before emission. It still carries ESP-specific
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
| `Section` | It names a source document section. | `espforge-elements` / `espforge-emit` (via schema role + `stage`) |
| `Access` | It describes generated-code field placement. | `espforge-emit` |
| `NodeId.rust` | It is a target-language spelling. | `espforge-elements` (validation) / `espforge-emit` (codegen naming) |
| `Meta.crate_name` | It is a target-language package name. | `espforge-emit::naming` |
| `RESERVED_IDENTS` | It is a generated Rust name rule. | `espforge-elements` (enforced at lowering; verified by `espforge-emit` drift test) |
| `CsPolarity`, `SpiConfig`, `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing` | They are protocol vocabulary. | `espforge-schema` + emission mapping |
| `Value::Framing` | It is a protocol-specific value variant. | `espforge-schema` contracts + neutral `Value` |
| `PinLine.level` / `pull` PascalCase values (`"High"`, `"Up"`) | They are Rust enum variant spellings (`espforge_runtime::{Level, Pull}`). | Canonical lowercase schema tokens (`"high"`, `"up"`) mapped in emission |
| `cs_idle`, `cs_polarity`, `idle_level` PascalCase values (`"High"`, `"ActiveLow"`, `"Low"`) | They are Rust enum variant spellings (`espforge_runtime::{Level, CsPolarity}`). | Canonical lowercase schema tokens (`"low"`/`"high"`, `"active-low"`/`"active-high"`) mapped in emission template holes |
| String-key accessors (`address`, `spi_config`, `cs_polarity`, `channel`, `direction`, `clk_divider`, `idle_level`, `carrier_ticks`, `framing`, `khz`, `peripheral`) | They hide protocol rules and defaults in the IR. | `espforge-schema` + `espforge-elements` |
| `Meta.runtime`, `Meta.console`, `Meta.ota`, `Meta.logger` | They are platform/service settings. | `espforge-schema` options + `ResolvedOptions` (`CoreSettings` kept in lowering/core) |
| `Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`, `LoggerConfig` | They are ESP/platform settings, not board shape. | `espforge-schema` / `espforge-elements` / `espforge-emit` |
| `Node.mode` and `BusMode` | They are execution choices (`esp-hal` blocking/async). | Lowering keeps internal `BusMode`; sealed node stores schema attribute `exec_mode` |
| `Node.access` | It is generated-code placement. | `espforge-emit` |
| `Binding.class` name | "Class" is less clear than the neutral term capability. | Rename to `Binding.capability` |
| `NodeId.raw` + `NodeId.rust` | The IR needs one neutral id. | `NodeId(String)` newtype over a neutral string |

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

`espforge-ir` must not name `Schema`, `Board` lowering rules, target names,
source positions, diagnostics, or protocol choices.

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

`PinLine.level` and `PinLine.pull` store canonical lowercase schema tokens
(`"low"`, `"high"`, `"none"`, `"up"`, `"down"`) rather than PascalCase Rust
variant names (`"Low"`, `"High"`, `"Up"`). Sealed protocol enum tokens use the
same rule: `cs_idle` is `"low"` or `"high"`, `cs_polarity` is `"active-low"` or
`"active-high"`, and `idle_level` is `"low"` or `"high"`. Emission maps every
canonical token to its Rust variant name. Use the `.espf`-style spellings for
`cs_polarity` (`"active-low"`, `"active-high"`), matching the existing driver
schema wording. Keep the `peripherals.kdl` templates unchanged
(`Level::{bind:cs_idle}`, `CsPolarity::{bind:cs_polarity}`,
`Level::{bind:idle_level}`); `espforge-emit/src/codegen/emit/templates.rs` maps
the token to the Rust variant when it fills the hole.

**D-3. Schema contracts separate source syntax from sealed IR contracts, without duplicating truth.**

Existing KDL files distinguish two levels that must not be blurred:
- **Source attributes (`AttrDef`):** what the user writes in `.espf` (e.g.,
  `frequency="40000kHz"`, `carrier_hz="38000"`, `duty="50"`, `baud_rate="115200"`).
- **Sealed IR attributes (`CapabilityDef`):** what lowering seals onto `Node.params`
  and `Binding.params` (e.g., `spi_khz`, `spi_mode`, `cs_idle`, `cs_polarity`,
  `carrier_high`, `carrier_low`, `baud`, `parity`, `stop_bits`, `exec_mode`).

Build the normalized `CapabilityDef` / `AttributeDef` view from the existing KDL
elements, `peripherals.kdl` (`param`, `slot`, `device { ... }`), `DriverRecipe`,
and `ServiceRecipe`. Do not add a second hand-maintained vocabulary table.

**D-4. `NodeId` is neutral in the IR; lowering keeps `.espf` id validation; emission owns target naming.**

`NodeId` in `espforge-ir` carries one neutral string (`NodeId(String)`).
`espforge-elements` keeps `.espf` identifier validation (`is_rust_ident`,
`keywords::is_rust_keyword`, `RESERVED_IDENTS`, `__` prefix, `ID_DUPLICATE`
across `-`/`_` collisions) so 100% of `.espf` id errors continue to be reported
as located `Diagnostic`s from `pipeline::validate`, without pushing spec errors
into `espforge-emit` or building a reverse id-to-span lookup in `espforge-core`.

`espforge-emit/src/naming.rs` owns all target-language spelling (`rust_ident`,
`type_name`, `crate_name`, reserve struct/field names). `espforge-emit`'s
`every_name_the_generated_code_binds_is_reserved` test continues checking
generated bindings against `espforge_elements::RESERVED_IDENTS`.

**D-5. Platform settings become resolved options on the sealed board, keeping `CoreSettings` in lowering/core.**

`runtime`, `console`, `ota`, and `logger` leave `espforge_ir::Meta` and are
recorded in `ResolvedOptions` using schema-declared option contracts:

- `runtime`: `blocking` or `embassy`.
- `console`: `uart` or `jtag-serial`.
- `ota`: flag (`true` iff `<ota />` is present).
- `ota_flash_size`: `2MB`, `4MB`, `8MB`, or `16MB` (present when `<ota />` is active).
- `ota_rollback`: flag (present when `<ota />` is active).
- `logger`: flag (`true` iff `<logger />` is present — preserves the distinction
  between "no `<logger>` element (use `esp-println` env logger)" and
  "`<logger />` (use `FilteredLogger`)").
- `logger_level`, `logger_drivers`, `logger_network`, `logger_hal`: log levels
  or `inherit` for category filters (present when `logger` is active).

Two rules protect existing behavior:
1. `<options defaults="false" />` and user `<options ... />` / `--option` flags
   must **never** override or disable `runtime`, `console`, `ota_*`, or
   `logger_*`: those are resolved from `# espforge` elements (`<runtime>`,
   `<console>`, `<ota>`, `<logger>`) and `--runtime`/`--console` CLI overrides
   *after* user `<options>` resolution (or marked non-settable in `<options>`).
2. `espforge-elements` / `espforge-core` keep a typed `CoreSettings` struct
   (`Runtime`, `Console`, `OtaMeta`, `LoggerConfig`) for `core_from_section`,
   `Overrides::apply_core`, `Summary`, and `espforge` CLI `AnswerArgs`. Only
   the sealed `espforge_ir::Meta` shrinks to `{ name, description, chip }`.

**D-6. Execution mode is data, not a core enum.**

Delete `Node.mode` and the IR `BusMode` enum. Lowering keeps its internal
`BusMode` type in `espforge-elements/src/graph.rs` for conflict and mode checks.
Sealing writes a schema-declared enum attribute `exec_mode` (`blocking` | `async`)
on nodes whose capability contract carries an execution mode. The IR carries the
token without knowing what it means. Do not reuse the SPI attribute name `mode`.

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
`Board` has no warnings field. Lowering returns `Lowered { board, warnings }` in
`espforge-elements`.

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

List all uses of:

- `espforge_ir::{Section, Access, BusMode, Runtime, Console, FlashSize, OtaMeta,
  LogLevel, LoggerConfig, CsPolarity, SpiConfig, RmtDirection, RmtLevel, Parity,
  StopBits, Framing, Value::Framing, NodeId.rust, NodeId.raw, Meta.crate_name,
  RESERVED_IDENTS}`.
- String-key accessors on `Node` and `Binding`.
- `Node.params`, `Node.slots`, `Node::class()`, and `Binding.params` in emission.
- `PinLine.level` and `PinLine.pull` values across `schema`, `elements`, and `emit`.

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

**Goal:** add the schema contract view for sealed node/binding attributes and
declare protocol, capability, and project-setting vocabulary. Effort: **M**.
Blast radius: `espforge-schema`, plus tests.

**1.1 Add the capability contract view.**

Create `espforge-schema/src/capability.rs` with:

- `CapabilityDef`: capability/node tag, sealed node attributes, binding
  attributes, slots, and provider facts.
- `AttributeDef`: name, `ValueKind`, required flag, default value, allowed
  values, and numeric range.
- `ValueKind`: `Int`, `Text`, `Flag`, `Enum`, and `Bytes`. List values exist
  only for project options (`OptValue::List`), not for sealed attributes.
- `ValueError`: unknown capability, unknown attribute, wrong kind, value outside
  allowed choices, missing required value, or invalid combination.
- `Schema` lookup methods: `capability(name)`, `attribute(capability, name)`,
  `default_value(capability, name)`, and `validate_kind(capability, name, ...)`.

Build this view from the existing KDL (`peripherals.kdl` `param`/`slot`/`device`
blocks, `espf.schema.kdl` elements, `DriverRecipe`, `ServiceRecipe`). Do not
duplicate the vocabulary in a second table.

*(Note: `validate_value(..., value: &espforge_ir::Value)` covering `Enum` and
`Bytes` is wired in Phase 2.1 when those `Value` variants are added to `espforge-ir`.)*

**1.2 Normalize sealed attributes into contracts.**

Cover every attribute sealed onto `Node.params` and `Binding.params`, noting
where sealed keys differ from source `.espf` attribute names:

- **I2C:** `peripheral`, `frequency` (kHz), and binding `address` (`Int`).
- **SPI:** `peripheral`, `frequency` (kHz), `mode` (`0..=3`), and binding
  `spi_khz`, `spi_mode`, `cs_idle` (`Enum("low"|"high")`), `cs_polarity`
  (`Enum("active-low"|"active-high")`).
- **UART:** `peripheral`, `baud` (`Int`), `parity` (`Enum`), `stop_bits` (`Enum`).
- **RMT:** `peripheral`, `frequency` (kHz), and binding `channel` (`Int`),
  `direction` (`Enum("tx"|"rx")`), `clk_divider` (`Int`), `idle_level`
  (`Enum("low"|"high")`), `carrier_high` (`Int`), `carrier_low` (`Int`).
- **LEDC / PCNT / pooled peripherals:** declared `param`s, `slot`s, and `device` values.
- **Pin recipes (`<led>`, `<button>`):** `runtime` (`Text`), `active_low` (`Flag`) /
  `pull_up` (`Flag`).
- **Pin lines (`PinLine`):** `direction`, `open_drain`, `level` (`"low"`/`"high"`),
  `pull` (`"none"`/`"up"`/`"down"`).
- **Services:** `<wifi_station>` (`ssid`, optional `password`), `service_recipe`
  coerced attributes.
- **Execution mode (`exec_mode`):** `Enum("blocking"|"async")` for nodes that
  carry an execution mode (D-6).

Keep the current allowed spellings and defaults. Do not hard-code ESP element
tags in `espforge-ir`.

**1.3 Declare shared capability names and combinations.**

Make the schema the authority for capability names (`i2c`, `spi`, `uart`, `rmt`,
`ledc`, `pcnt`, `gpio`, `wifi`, `network`, and service/device capabilities),
which attributes belong to each capability, and which combinations are valid.

**1.4 Add project-setting option contracts.**

`espf.schema.kdl` already declares the derived `ota` option (computed from
`<ota />` in `# espforge`). Keep that option; do not add a second `ota` option.
Extend it with the remaining project-setting contracts described in D-5
(`runtime`, `console`, `ota_flash_size`, `ota_rollback`, `logger`,
`logger_level`, `logger_drivers`, `logger_network`, `logger_hal`), owning their
allowed values and defaults (`ota_flash_size = "4MB"`, `ota_rollback = true`,
`logger_level = "info"`, `logger_hal = "warn"`, etc.) so defaults do not stay
hardcoded in `core.rs` or `LoggerConfig::default`. Keep
`<options defaults="false" />` isolated from these `# espforge` settings per D-5.

**1.5 Add schema tests.**

Add unit tests proving:

- every existing element and sealed attribute resolves to a contract;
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

Replace `Value` with `Int(u64)`, `Text(String)`, `Flag(bool)`, `Enum(String)`,
and `Bytes(Vec<u8>)`. Remove `Value::Framing` and `Value::framing`. Add only
simple type readers (`int`, `text`, `flag`, `enum_value`, `bytes`). Do not add
any method that applies a default or knows an attribute's meaning.

Wire `Schema::validate_value(&self, capability, name, value: &espforge_ir::Value)`
in `espforge-schema/src/capability.rs`.

Keep `Node::param(name)`, `Node::pin(name)`, `Binding::pin(name)`,
`Binding::slot(name)`, and generic number/text/flag/enum readers. Remove
protocol rules from them.

**2.2 Move protocol vocabulary out of `espforge-ir`.**

Move these types to `espforge-schema/src/vocabulary.rs` (or the schema's
existing value module):

- `CsPolarity`
- `SpiConfig`
- `RmtDirection`
- `RmtLevel`
- `Parity`
- `StopBits`
- `Framing`

Update `espforge-schema/src/lib.rs` to re-export schema-owned types instead of
removed IR types. Update `espforge-schema/src/driver.rs` and schema tests. Keep
`Direction` and `OptValue` in `espforge-ir` (shared with `espforge-schema` per
D-9).

Remove these protocol types and their exports from `espforge-ir/src/model.rs`
and `espforge-ir/src/lib.rs`.

**2.3 Delete string-key protocol accessors from `espforge-ir`.**

Delete these `Node` and `Binding` methods:

- `Node::framing`, `Node::khz`, `Node::peripheral`.
- `Binding::address`, `Binding::spi_config`, `Binding::cs_polarity`,
  `Binding::channel`, `Binding::direction`, `Binding::clk_divider`,
  `Binding::idle_level`, `Binding::carrier_ticks`.

Keep `Node::slot_spec(capability)` as a structural pool lookup.

Rename `Binding.class` to `Binding.capability` and `Binding::class()` to
`Binding::capability()`. Update all callers.

**2.4 Resolve protocol values and normalize pin tokens in lowering.**

In `espforge-elements/src/seal.rs`, convert lowered typed values into neutral
values using schema canonical spellings:

- SPI settings: `spi_khz: Int`, `spi_mode: Int`, `cs_idle: Enum("low"|"high")`,
  `cs_polarity: Enum("active-low"|"active-high")`. In `graph.rs::spi`, replace
  the `("High", "ActiveLow")` / `("Low", "ActiveHigh")` pairs with the
  canonical tokens. Update `ResourceBinding::cs_polarity()` to compare against
  `"active-high"`.
- I2C address: `address: Int`.
- RMT settings: `channel: Int`, `direction: Enum("tx"|"rx")`, `clk_divider: Int`,
  `idle_level: Enum("low"|"high")`, `carrier_high: Int`, `carrier_low: Int`.
  In `seal.rs`, write `idle_level` as `"low"`/`"high"`, not `"Low"`/`"High"`.
- UART framing: `parity: Enum`, `stop_bits: Enum` (no `Value::Framing`).
- `PinLine.level` / `PinLine.pull`: normalize `"Low"`/`"High"`/`"None"`/`"Up"`/`"Down"`
  in `driver.rs` / `seal.rs` to lowercase canonical tokens (`"low"`, `"high"`,
  `"none"`, `"up"`, `"down"`).
- Keep lowering's rich typed structs in `espforge-elements`; only the sealed
  board loses the protocol types.

Update `espforge-elements/src/{resource.rs, graph.rs, lower.rs}` and tests where
`Resource` or `ResourceBinding` used the old IR types.

**2.5 Decode generic values in emission.**

Add one emission helper module (`espforge-emit/src/codegen/values.rs`) that
decodes a node or binding attribute using the schema contract and canonical
token. It must return an emitter bug (`EmitCx::bug`) or typed internal error
when a required value is missing or has the wrong kind, and must never apply a
hidden default.

Update:

- `espforge-emit/src/instantiate/mod.rs`;
- `espforge-emit/src/codegen/emit/{bus.rs, device.rs, raw.rs, templates.rs}`;
- `espforge-emit/src/codegen/{rust.rs, cargo.rs}`;
- emission test fixtures and unit tests.

Map lowercase `PinLine.level`/`pull` tokens (`"low"`, `"high"`, `"none"`, `"up"`,
`"down"`) to `espforge_runtime::{Level, Pull}` variants in `emit/device.rs::line_from`.

Map the canonical symbolic bind tokens to Rust variant names in
`espforge-emit/src/codegen/emit/templates.rs::binding_value`, through the
`codegen/values.rs` helper:

- `{bind:cs_idle}`: `"low"`/`"high"` -> `Level::Low`/`Level::High`;
- `{bind:cs_polarity}`: `"active-low"`/`"active-high"` ->
  `CsPolarity::ActiveLow`/`CsPolarity::ActiveHigh`;
- `{bind:idle_level}`: `"low"`/`"high"` -> `Level::Low`/`Level::High`.

Update the `espforge-emit/src/codegen/rust.rs` fixture that seals `cs_idle` and
`cs_polarity` to use `Value::Enum` with the canonical tokens.

**2.6 Update exports and tests.**

Confirm `Value` has only neutral kinds, protocol attributes are stored and
decoded through the schema, missing/invalid values are caught before seal or
reported as bugs, and `espforge-ir` remains zero-dependency.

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

Replace every `node.section` check in:

- `espforge-core/src/drivers.rs` (`used()`);
- `espforge-emit/src/instantiate/mod.rs`;
- `espforge-emit/src/codegen/{rust.rs, cargo.rs}`;
- `espforge-emit/src/codegen/emit/mod.rs`.

Use neutral facts and schema contracts instead:

- `node.stage` (`Hardware` vs `Software`) for lifecycle;
- `schema.element(&node.tag)` (`peripheral`, `driver`, `service_recipe`,
  `recipe`, and explicit `gpio`/`wifi`/`wifi_station` roles) via a small
  emission-local classifier (do not add a `Section`-like enum to the IR);
- `node.provides`, `node.slots`, and `node.bindings` for provider/consumer wiring.

Update `espforge-emit/src/codegen/{test_support.rs, rust.rs, cargo.rs}` unit
fixtures so every test node uses a real schema tag matching its role (e.g.,
`"mhz19b"` instead of `"ssd1306"` for a UART device, `"ssd1306"`/`"ili9341"`
for I2C/SPI drivers) or passes a test `Schema`, since `Section` no longer exists
as a fallback tag hint.

**3.2 Remove `Access` from `Node`.**

Delete `Access` from `espforge-ir` and stop setting it in `seal.rs`. Any
placement rule needed is derived in emission from the schema element and role.

**3.3 Make `NodeId` a single neutral id.**

Change `NodeId` to hold one neutral string (`NodeId(String)` with `new(raw)` and
`as_str()`). Remove the `rust` field and the second argument of `NodeId::new`.

Update:

- `espforge-elements/src/seal.rs` and its tests;
- `espforge-emit/src/codegen/rust.rs` (including `Reserved*` struct/field names);
- `espforge-emit/src/codegen/overlay.rs` (match `node.id.as_str() == name || naming::rust_ident(node.id.as_str()) == name` so `a_device_pin_resolves_under_both_id_spellings` continues to pass);
- `espforge-emit/src/codegen/emit/mod.rs` and all `NodeId` lookups;
- `espforge-emit` and `espforge-core` test fixtures.

**3.4 Add an emission naming module.**

Create `espforge-emit/src/naming.rs` with all target spelling:

- `crate_name(&str) -> String` (package/crate name from `Meta.name`);
- `rust_ident(&str) -> String` (`red-led` → `red_led`);
- `pascal_case(&str) -> String` (unifying `emit/mod.rs::pascal_case` and `device.rs::factory_name`);
- reserve struct/field names and factory type names.

Use this module in `codegen/{rust.rs, cargo.rs, wokwi.rs, overlay.rs}`,
`emit/*.rs`, and `espforge-core/src/{answers.rs, project.rs}`.

**3.5 Remove `Meta.crate_name`.**

Delete `crate_name` from `espforge_ir::Meta`. Remove `crate_name` computation
from `espforge-elements/src/core.rs`. Compute it in `espforge-emit` and
`espforge-core` (`answers.rs`, `project.rs::Written`) via `espforge_emit::naming::crate_name`.

**3.6 Move `RESERVED_IDENTS` out of the IR into `espforge-elements`.**

Move `RESERVED_IDENTS` from `espforge-ir/src/lib.rs` to `espforge-elements`
(in `element.rs` or `keywords.rs`, exported at `espforge_elements::RESERVED_IDENTS`).
Keep all `.espf` identifier checks (`RESERVED_IDENTS`, `is_rust_keyword`,
`is_rust_ident`, `__` prefix, `ID_DUPLICATE` across `-`/`_` spellings) in
`espforge-elements` so all id diagnostics keep exact `.espf` spans during
`pipeline::validate` without pushing spec validation back into `espforge-emit`.

Update `espforge-emit/src/codegen/rust.rs::every_name_the_generated_code_binds_is_reserved`
to check against `espforge_elements::RESERVED_IDENTS` (via existing
dev-dependency).

**3.7 Tighten the IR boundary tests.**

Extend `espforge/tests/boundaries.rs`:

- keep `espforge-ir` zero dependencies;
- scan `espforge-ir/src` for removed source/target type names: `Section`,
  `Access`, `crate_name`, `RESERVED_IDENTS`, `rust_name`, or a two-argument
  `NodeId::new`;
- keep existing checks for `Diagnostic` and `Range<usize>`.

**Gate:** `just check-fast`; `cargo test --workspace`;
`cargo test -p espforge --test boundaries`;
`cargo test -p espforge --test emit_invariants`;
`just gates-slow`.

**Stop rule:** if emission needs `Section` or `NodeId.rust` to keep output
stable, move the needed fact into a schema contract or an emission-local helper.
Do not add a neutral-looking enum that only copies `Section`.

---

### Phase 4 — Move platform settings and execution mode out of the IR

**Goal:** reduce `espforge_ir::Meta` to project identity, move platform
settings to `ResolvedOptions`, and remove `BusMode` from the IR. Effort: **L**.
Blast radius: `espforge-ir`, `espforge-schema`, `espforge-elements`,
`espforge-emit`, `espforge-core`, CLI answer flow, tests.

**4.1 Slim `espforge_ir::Meta` while keeping `CoreSettings` for lowering/core.**

Keep only `{ name, description, chip }` on `espforge_ir::Meta`.

Move `Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`, and
`LoggerConfig` out of `espforge-ir` into `espforge-schema/src/vocabulary.rs`
(or `espforge-elements`), and define `CoreSettings` (`runtime`, `console`,
`ota`, `logger`, plus `name`, `description`, `chip`) for `core_from_section`,
`Overrides::apply_core`, `Checked`, `Summary`, and CLI `AnswerArgs`.

Remove `Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`, and
`LoggerConfig` exports from `espforge-ir`.

**4.2 Project `CoreSettings` into `ResolvedOptions`.**

In `espforge-elements/src/options.rs` and `lower.rs`:

- Validate `<runtime>`, `<console>`, `<ota>`, and `<logger>` via `CoreSettings`
  and schema contracts from Phase 1.4.
- Apply schema defaults from Phase 1.4 (removing hardcoded defaults from
  `core.rs` and `LoggerConfig::default`).
- Project the resolved values (`runtime`, `console`, `ota`, `ota_flash_size`,
  `ota_rollback`, `logger`, `logger_level`, `logger_drivers`, `logger_network`,
  `logger_hal`) into `ResolvedOptions` *after* user `<options>` resolution, so:
  - `<options defaults="false" />` cannot accidentally disable `ota_rollback` or
    erase `logger_level` / `runtime` / `console`;
  - `<logger>` absent vs. `<logger />` present remains distinct via the `logger`
    flag (and `logger_*` entries only exist when `logger` is on);
  - user `<options>` / `--option` cannot bypass `# espforge` elements.

**4.3 Read project settings from `ResolvedOptions` in emission.**

Update:

- `espforge-emit/src/codegen/rust.rs` (runtime, console, logger, OTA);
- `espforge-emit/src/codegen/cargo.rs` (runtime features, `log` stripping, `ota` crates);
- `espforge-emit/src/codegen/partitions.rs` (read `ota_flash_size` option; map bytes locally);
- `espforge-emit/src/codegen/config.rs` (`runner`, `esp_config` reading `logger*` options);
- `espforge-emit/src/codegen/emit/logger.rs` (`log_filters` / `esp_log` reading `logger*` options);
- `espforge-emit/src/codegen/wokwi.rs`;
- `espforge-emit/src/substrate/esp_hal.rs` (`main_attribute` reading `runtime` option or an emission-local `ExecRuntime` enum).

Keep the exact generated output. Add tests for `ota`, `logger` (absent,
default `<logger />`, custom filters, and `level="none"`), `<options defaults="false" />`
combined with `<ota />` / `<logger />`, blocking, and embassy projects.

**4.4 Remove `BusMode` from `Node`.**

Delete `BusMode` and `Node.mode` from `espforge-ir`. Keep a lowering-local
`BusMode` in `espforge-elements/src/graph.rs` for conflict and mode checks.

In `seal.rs`, write the resolved mode as the schema-declared attribute
`exec_mode` (`Value::Enum("blocking" | "async")`) on nodes whose contract carries
an execution mode. Do not reuse the SPI attribute `mode`.

Update `espforge-elements/src/seal.rs`, `espforge-emit/src/instantiate/mod.rs`,
`emit/{device.rs, bus.rs}`, `codegen/{rust.rs, cargo.rs, overlay.rs}`,
`test_support.rs`, and tests to decode `exec_mode` through `codegen/values.rs`.

**4.5 Simplify `seal_board`.**

`seal_board` no longer needs `Runtime` or platform option rules; it receives
the resolved `ResolvedOptions` and lowered node data.

**Gate:** `just check-fast`; `cargo test -p espforge-ir -p espforge-schema
-p espforge-elements -p espforge-emit -p espforge-core`;
`cargo test --workspace`; `cargo test -p espforge --test boundaries`;
`cargo test -p espforge --test emit_invariants`; `just gates-slow`.

**Stop rule:** if emission reads a source element or invents a default to
recover a platform setting, fix the schema contract or lowering projection.

---

### Phase 5 — Seal a complete neutral board

**Goal:** make lowering the one place that resolves and validates every value
before sealing. Effort: **M**. Blast radius: `espforge-elements`, schema tests.

**5.1 Validate the whole board against schema contracts before seal.**

In `espforge-elements/src/lower.rs` and `seal.rs`, add a pre-seal validation
pass over the sealed/to-be-sealed `Board` using `Schema::capability` and
`Schema::validate_value`:

- Every node tag / capability name is known to the schema.
- Every node and binding attribute name exists on the relevant capability contract.
- Every value has the right `ValueKind`.
- Every `Enum` token is in the allowed set.
- Every required contract attribute is present (with defaults already applied by lowering).
- Every slot allocation is inside its declared pool.
- Every binding provider exists.
- Every provider-before-consumer cycle is reported.
- Entity ids are unique neutral ids.

Report failures as located `Diagnostic`s with source spans from lowering (or
`E1301` internal bug if lowering missed a rule). Do not store errors on `Board`.

**5.2 Make `seal_board` mechanical.**

Move `provides` resolution into lowering records so `seal_board` needs no
`Schema` reference. `seal_board` converts lowering records into `Board`, sorts
each `InitStage` topologically, and returns cycle errors. Confirm `Board` has
no warnings, diagnostics, spans, schema references, or unresolved state, and
`Lowered { board, warnings }` stays in `espforge-elements`.

**5.3 Add neutral-model fixture tests.**

Add tests proving:

- a direct pin node seals with one `PinLine` and simple attributes;
- an I2C bus and display seal with one provider, one consumer, one binding, and
  resolved attributes;
- a software capability (`<wifi_station>` + `<http_client>`) seals with a
  provider and a binding without a protocol-specific IR type;
- a capability declared only in a test schema passes through lowering,
  contract validation, and sealing without an IR change.

**Gate:** `just check-fast`; `cargo test -p espforge-elements -p espforge-ir
-p espforge-schema`; `cargo test --workspace`; `just gates-slow`.

**Stop rule:** if a validation failure has no source span at lowering, keep the
fact in lowering or add it before seal. Do not add spans or error types to the
IR.

---

### Phase 6 — Emission reads only the neutral board and schema

**Goal:** remove the last assumptions that emission shares IR internals.
Effort: **M**. Blast radius: `espforge-emit`, `espforge-core`, tests.

**6.1 Make `instantiate` consume the neutral board.**

Update `espforge-emit/src/instantiate/{mod.rs, dependencies.rs}`:

- dispatch by schema element contract (`driver`, `service_recipe`, `peripheral`,
  `recipe`), not `Section`;
- decode attributes through `codegen/values.rs` and schema contracts;
- decode `exec_mode` through the schema contract;
- derive dependencies, features, Rust types, constructors, and arguments from
  board values plus schema recipes;
- report any board/schema disagreement as an internal `E1301` bug.

Do not re-run lowering defaults or validation here.

**6.2 Update every emitter to use neutral data and naming.**

Review and update:

- `espforge-emit/src/codegen/emit/mod.rs`: collect by node shape and schema
  contract, not section. Unbound peripheral buses only emit raw handles when
  their schema peripheral declares `raw`/`raw_type`.
- `espforge-emit/src/codegen/emit/{bus.rs, device.rs, raw.rs, pin.rs, service.rs, templates.rs}`:
  decode schema attributes via `values.rs`; use `&node.tag` (deciding cleanly
  to remove `Node::class()` or keep it solely as a tag alias).
- `espforge-emit/src/codegen/rust.rs`: use `naming` for crate, reserve, field,
  and type names; read `ResolvedOptions` and `exec_mode`.
- `espforge-emit/src/codegen/cargo.rs`: use `naming` for package name; read
  `ResolvedOptions` and schema contracts.
- `espforge-emit/src/codegen/partitions.rs`: read `ota_flash_size` option.
- `espforge-emit/src/codegen/wokwi.rs`: use `naming` for crate and binary names.
- `espforge-emit/src/codegen/overlay.rs`: resolve pins from `Node.pins`,
  `Binding.pins`, and `PinTarget` using neutral id + `naming::rust_ident`.
- `espforge-emit/src/{pipeline.rs, project.rs}`: use options and naming helpers.

**6.3 Make test fixtures neutral.**

Update `espforge-emit/src/codegen/test_support.rs` and unit fixtures to build a
neutral `Board` with `Meta { name, description, chip }`, `ResolvedOptions`,
reserves, and nodes using valid schema tags.

**6.4 Verify both happy flows.**

Test end-to-end (`parse` → `resolve` → `lower` → `seal` → `emit`):

1. Direct pin device (`<led>` on GPIO18).
2. Bus-bound device (`<i2c>` + `<ssd1306>`).
3. Software provider/consumer pair (`<wifi_station>` + `<http_client>`).

**Gate:** `just check-fast`; `cargo test -p espforge-emit -p espforge-core`;
`cargo test --workspace`; `cargo test -p espforge --test emit_invariants`;
`just gates-slow`.

**Stop rule:** if emission needs a fact that is neither in the neutral board nor
in the schema contract, decide whether it is lowering data or emission data and
put it in that layer. Do not restore it to `espforge-ir` as an ESP field.

---

### Phase 7 — Remove the old surface, tighten guards, and sync docs

**Goal:** finish deletion and make the neutral boundary permanent.
Effort: **S**. Blast radius: all crates, tests, docs.

**7.1 Delete obsolete exports and shims.**

- Remove all deleted types and constants from `espforge-ir/src/lib.rs`.
- Remove shim re-exports in `espforge-elements`, `espforge-schema`, and tests.
- Remove dead imports and dead test helpers.
- Run `cargo clippy --workspace --all-targets -- -D warnings`.
- Confirm `espforge-ir/Cargo.toml` has an empty `[dependencies]` section.

**7.2 Extend boundary ratchets.**

In `espforge/tests/boundaries.rs`:

- Keep the zero-dependency check on `espforge-ir`.
- Keep the no-`Diagnostic` and no-source-span checks on `espforge-ir`.
- Add a word-boundary scan over `espforge-ir/src` refusing all removed
  vocabulary: `Section`, `Access`, `BusMode`, `Runtime`, `Console`, `FlashSize`,
  `OtaMeta`, `LogLevel`, `LoggerConfig`, `CsPolarity`, `SpiConfig`,
  `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing`, `crate_name`,
  `RESERVED_IDENTS`, `rust_name`.
- Keep `panic_budget` at zero for `espforge-ir`.

**7.3 Sync the architecture documents.**

Update `architecture/internal/espforge-ir/terminology.md` and
`architecture/internal/espforge-ir/philosophical-foundation.md`:

- replace "current crate still differs" / gap lists with the landed neutral state;
- update `Binding.capability`, `NodeId`, `Value`, `Meta`, and `ResolvedOptions`;
- keep the neutrality test, crate interaction table, and statecharts aligned
  with the code.

Do not edit `.github/workflows/` or bump versions.

**7.4 Final verification.**

Run:

- `just check-fast`;
- `cargo test --workspace`;
- `cargo test -p espforge --test boundaries`;
- `cargo test -p espforge --test emit_invariants`;
- `cargo test -p espforge --test panic_budget`;
- `just gates-slow` (or `just gates` + `compile_fail` + `generated_projects_compile`).

Confirm:

- `espforge-ir` has zero dependencies.
- `espforge-ir` has no diagnostics, spans, protocol enums, target names, source
  sections, platform settings, or lowering rules.
- `Board` has only `meta`, `options`, `reserves`, and `nodes`.
- Every default is declared by the schema and applied by lowering.
- Every emission lookup uses schema contracts or neutral values.
- Workspace version is still `0.9.5`, and `.github/workflows/` is unchanged.

**Gate:** all verification checks above pass.

---

## 5. Phase order and risks

The order matters:

1. Schema contracts first (separating source attrs from sealed IR contracts).
2. Generic values and lowercase pin tokens second, removing protocol types and
   accessors from the IR.
3. Source (`Section`, `Access`) and target (`NodeId.rust`, `Meta.crate_name`,
   `RESERVED_IDENTS` → `elements`) facts third.
4. Platform settings and `exec_mode` fourth, keeping `CoreSettings` for
   lowering/CLI and isolating `<options defaults="false" />`.
5. Pre-seal contract validation fifth.
6. Emission reads only the neutral board and schema sixth.
7. Deletion, ratchets, and doc sync last.

Main risks and controls:

| Risk | Control |
|---|---|
| The schema becomes a second lowering engine. | Keep only contracts, defaults, and allowed values in schema. Keep resolution, conflicts, and sealing in `espforge-elements`. |
| `<options defaults="false" />` breaks `<ota />` or `<logger />`. | Project `# espforge` settings (`CoreSettings`) into `ResolvedOptions` after user `<options>` resolution, and keep an explicit `logger` presence flag. |
| Moving `RESERVED_IDENTS` to `emit` splits id errors. | Keep `RESERVED_IDENTS` and id validation in `espforge-elements` (removed from `espforge-ir`); `emit` keeps its `#[cfg(test)]` drift check. |
| Source attrs vs. sealed IR attrs mismatch (`baud_rate` vs `baud`, `carrier_hz` vs `carrier_high`). | Define `CapabilityDef` strictly for sealed `Node.params` / `Binding.params` keys, derived from `peripherals.kdl` `param`/`device` and element contracts. |
| Removing `Section` breaks dummy test tags in `espforge-emit`. | Update `test_support.rs` and `rust.rs` fixtures to use real schema tags matching each role. |
| A move changes generated output. | Keep output byte-stable unless a phase names the change. Review every output delta. |
| The schema learns about the board graph. | Schema never names `Board`, `Node`, `Binding`, `NodeId`, or lowering contexts. |

## 6. Done definition

The plan is complete when all of these are true:

- `espforge-ir` is a zero-dependency, pure data crate.
- It contains only neutral board structure: nodes, capabilities, bindings, pins,
  slots, reserves, simple values, project identity, and resolved options.
- It contains no source sections, no generated-code placement, no Rust names,
  no reserved identifier list, no protocol enums, no platform settings, no
  hidden defaults, no diagnostics, and no spans.
- `espforge-schema` owns capability names, attribute names, value kinds,
  allowed values, defaults, valid combinations, protocol vocabulary, and
  project option definitions.
- `espforge-elements` resolves every value, validates the board against the
  schema, owns `.espf` id validation, and seals the neutral board. Warnings and
  diagnostics stay outside the board.
- `espforge-emit` reads only the sealed board and the schema. It derives target
  names, code placement, dependencies, and artifacts. It does not repeat
  lowering checks or defaults.
- A new protocol needs schema data and emission support, not a new core IR type.
- A new target needs emission support, not a board model change.
- All workspace checks pass, the version stays `0.9.5`, and no CI file changes.
```
