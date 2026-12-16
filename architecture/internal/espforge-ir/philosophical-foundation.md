# Philosophical foundation of espforge-ir

This document gives the reason for a general, pure IR crate. It describes the
landed design. `terminology.md` defines the words used here.

The short form is:

> `espforge-ir` owns only the shape of a board. The schema owns the meaning of
> its parts. Emission owns the path to an artifact.

This split keeps the middle of the pipeline small and stable. It also keeps the
two sides that use the middle honest.

## Two properties, not one

A good `espforge-ir` needs two separate properties.

**Pure** means data only. A pure crate has no dependencies. It holds no source
spans, no diagnostics, no parser, and no lowering rules. `espforge-ir` is pure.
It has zero dependencies and is sealed before emission.

**General** means neutral shape. A general crate describes the board, not the
meaning of one platform's part of the board. `espforge-ir` is general. Its model
holds nodes, capabilities, bindings, pins, slot pools, reserves, simple values,
project identity, and resolved options. Protocol vocabulary, platform settings,
source sections, and target-language names live outside the crate.

Purity protects the boundary between lowering and emission. Neutrality protects
the future. A pure but ESP-shaped IR looks clean while only ESP hardware exists.
It starts to cost work when the next chip, the next protocol, or the next
consumer arrives.

## Why a general pure IR is correct

The IR should change only when the shape of a board changes.

When vocabulary leaks into the IR, every new protocol becomes an IR change. SPI
polarity, UART framing, RMT settings, and flash sizes are real hardware facts.
They should live in capability vocabulary or project options. They should not
force a new core enum variant.

When execution leaks into the IR, every new target becomes an IR change. A Rust
name, a generated field placement, and a name reserved by generated code are
target details. They belong to lowering or emission.

When source organization leaks into the IR, the graph carries facts that do not
describe hardware. A source section says how a document is arranged. It does
not say how the board works.

A general IR has three direct benefits.

1. **It is easier to extend.** A new protocol adds schema data and emission
   support. A new target does not change every existing board.
2. **It is easier to inspect.** A person can read the graph without knowing ESP
   vocabulary. A tool can walk the graph without understanding one vendor's
   buses.
3. **It is easier to trust.** Source positions, compiler names, and generated
   code details cannot appear in a model that was never meant to hold them.

The boundary test becomes a rule about ownership, not only a list of banned
imports.

## Three jobs and one owner each

A board model has three separate jobs.

| Job | Question it answers | Owner |
|---|---|---|
| Structure | What is connected to what, what owns what, and when is it initialized? | `espforge-ir` |
| Vocabulary | What does a connection mean: interface names, attributes, allowed values, defaults? | `espforge-schema` |
| Execution | How does the model become source code, build files, or another artifact? | `espforge-emit` |

Source facts are a fourth job. The parser and lowering own source positions,
source sections, and diagnostics. These facts help check and explain a project.
They are not board data.

Each fact should have one owner. Lowering should resolve a value once and seal
the result. Emission should read that result. A rule must not run in two places
with a chance to disagree.

## Why a generic graph is still safe

A general IR is only safe when something else owns the rules. Without a
registry, a generic graph becomes an untyped bag of strings. With a registry,
the graph stays neutral and the rules stay strict.

The schema is that registry. It declares capabilities, attributes, value types,
allowed values, defaults, valid combinations, and chip facts. Lowering validates
against the schema before it seals the board. Emission reads the same schema
when it writes output.

This is why the IR can be generic without being weak. Lowering can use rich,
typed Rust structs while it checks a board. The sealed board carries simple
values. Every name and type was checked before sealing. The graph is typed by
contract, not by a protocol-specific type name.

This borrows a useful discipline from Matter and Bluetooth. Both describe many
products with a small, stable shape and a registry of declared parts. We borrow
the discipline, not the whole model.

## What stays and what moves

The core graph should stay small and stable.

**Keep in the core:**

- Node identity and the neutral id.
- Capabilities a node offers or consumes.
- Bindings from a consumer to a provider.
- Attributes and simple values.
- Pins and resolved pin lines.
- Slot pools and allocated slots.
- Initialization stage and initialization time.
- Reserves for raw silicon.
- The project envelope, where it describes the board: project identity, chip,
  options, and reserves.

**Move to the schema:**

- Capability names and the meaning of each capability.
- Attribute types, allowed values, defaults, and valid combinations.
- Protocol vocabulary such as SPI polarity, UART framing, and RMT settings.
- Platform services such as logger settings, update settings, flash layout,
  console choice, and runtime choice.
- Chip facts such as pin capabilities and peripheral limits.

**Move to emission:**

- Target-language names and spelling rules.
- Generated-code placement.
- Names reserved by generated code.
- Runtime and framework mappings.
- Build files, simulator files, and other artifacts.

**Keep out of the IR:**

- Source spans.
- Diagnostics and warnings.
- Source sections.
- Parser and lowering rules.
- Dependencies on other crates.

Some facts are close to universal. Identity, connection, initialization,
ownership, pins, and values are good core candidates. A pin is a better core
citizen than a chip-select polarity. Pins cross hardware boundaries. A
chip-select polarity is the vocabulary of one connection.

The schema must not become an empire. If a fact is used only by one emitter and
no graph reader inspects it, keep it near emission. Neutrality means a small
board model, not a universal device framework.

## Landed state

The neutral boundary is implemented across the workspace.

In `espforge-ir`:

- `Board` holds `meta`, `options`, `reserves`, and `nodes`; `Meta` holds only
  `name`, `description`, and `chip`.
- `Node` holds `id`, `tag`, `stage`, `provides`, `bindings`, `pins`, `params`,
  `slots`, and `init`.
- `Binding` holds `provider`, `capability`, `slots`, `pins`, and `params`.
- `NodeId` is one neutral string (`NodeId::new(raw)`), with no target spelling.
- `Value` has the neutral kinds `Int`, `Text`, `Flag`, `Enum`, and `Bytes`.
- `ResolvedOptions` carries project and derived platform settings in `Board`.
- `Pin`, `PinLine`, `PinTarget`, `PinMode`, and `Direction` carry resolved pin
  structure; canonical tokens are lowercase and symbolic enums use schema
  tokens.
- There are no source sections, code-placement fields, protocol enums, platform
  settings, string-key protocol accessors, hidden defaults, diagnostics, spans,
  or reserved-identifier lists.

In the surrounding crates:

- `espforge-schema` owns capability contracts (`CapabilityDef`, `AttributeDef`,
  `ValueKind`, `ValueError`), protocol vocabulary (`Runtime`, `Console`,
  `FlashSize`, `LogLevel`, `LoggerConfig`, `CsPolarity`, `SpiConfig`,
  `RmtDirection`, `RmtLevel`, `Parity`, `StopBits`, `Framing`), project option
  definitions, and the derived option rules.
- `espforge-elements` owns element implementations, option resolution, lowering,
  canonical value conversion, board validation, sealing, and `RESERVED_IDENTS`.
- `espforge-emit` owns target names, generated-code placement, codegen values,
  runtime/logger/OTA/flash-size mapping, and artifacts.
- `espforge-core` coordinates source discovery, validation, lowering, and
  emission.
- `espforge-ir` stays a zero-dependency leaf crate. `espforge/tests/boundaries.rs`
  keeps the purity and removed-vocabulary checks exact.

The work was not to empty the IR. The aim is an IR that would still make sense
if ESP hardware, Rust, and KDL disappeared and something else took their place.

## How the crates interact

The pipeline has a clear direction:

```text
source (.espf)
    |
    v
espf  ----------------------+
                            |
espforge-schema ------------+--> espforge-elements --(lower + seal)--> Board
    |                                                               |
    |                                                               v
    +----------------------------> espforge-emit <-------------- espforge-ir
                                      |
                                      v
                                  generated files
```

`espforge-core` coordinates the pipeline. It calls validation, lowering, and
emission. It does not add board rules.

`espforge-ir` is the leaf. It has no outgoing dependency. Every other crate
that names it may do so. It never names them.

| Crate | What it owns | Interaction with the IR |
|---|---|---|
| `espf` | Parses source text and records spans. | Does not use the IR. Lowering reads its output. |
| `espforge-diagnostics` | Diagnostic codes, errors, warnings, and rendering. | Never appears in the IR. Lowering keeps diagnostics separate. |
| `espforge-schema` | Contracts, capabilities, attributes, defaults, chip facts, and driver definitions. | Gives meaning to neutral names and values. It may share simple value types with the IR. It never holds a board graph. |
| `espforge-elements` | Element implementations, option resolution, lowering, and sealing. | Reads the schema and parsed source. Validates the board. Produces the sealed `Board`. Keeps warnings outside it. |
| `espforge-core` | Source discovery, substitutions, the shared pipeline, and project commands. | Moves a `Board` from lowering to emission. It does not edit board meaning. |
| `espforge-emit` | Target names, Rust code, Cargo files, overlays, and simulator files. | Reads the `Board` and the schema. Owns execution details. It does not repeat lowering checks. |
| `espforge-runtime` and `espforge-drivers` | Support crates used by generated projects. | Never open the IR. Emitted code names them. |
| `espforge-examples` | Example specs and assets. | Supplies input to the pipeline. It is not part of the IR boundary. |

The schema is the shared dictionary for both sides of the IR. Lowering uses it
to check and resolve. Emission uses it to turn resolved names and values into
target code. The IR itself does not call the schema.

## Two happy flows

Both flows cross the same boundary. Lowering writes the IR. Emission reads it.
The schema is consulted on both sides. The IR stays silent in the middle.

### Flow 1: a direct pin device

The spec has one `<led>` device on GPIO18. No bus is involved.

```mermaid
stateDiagram-v2
    direction TB
    state "Parse (espf): sections, nodes, spans" as Parse
    state "Resolve (elements + schema): CoreSettings, options, defaults" as Resolve
    state "Lower (elements): claim GPIO18, build led" as Lower
    state "Seal (elements): validate contracts, build Board, drop spans" as Seal
    state "Emit (espforge-emit + schema): write Rust, Cargo, diagram" as Emit

    [*] --> Parse: source .espf
    Parse --> Resolve: parsed source
    Resolve --> Lower: resolved settings
    Lower --> Seal: pin and id accepted
    Seal --> Emit: sealed Board
    Emit --> [*]: generated project
```

The `<led>` node keeps its neutral id, its resolved pin line, and its simple
attribute values. The source span stops at sealing.

### Flow 2: a bus-bound device

The spec has an I2C bus and a display on it. The display binds to the bus. The
bus is the provider. The display is the consumer.

```mermaid
stateDiagram-v2
    direction TB
    state "Parse (espf): sections, nodes, spans" as Parse
    state "Resolve (elements + schema): CoreSettings, options, defaults" as Resolve
    state "Lower i2c (elements): claim SDA and SCL, offer a capability" as LowerBus
    state "Lower ssd1306 (elements): resolve binding, address, slots" as LowerDevice
    state "Seal (elements): validate contracts, provider, consumer, binding, pins" as Seal
    state "Emit (espforge-emit + schema): bus and driver code" as Emit

    [*] --> Parse: source .espf
    Parse --> Resolve: parsed source
    Resolve --> LowerBus: resolved settings
    LowerBus --> LowerDevice: provider ready
    LowerDevice --> Seal: binding checked against the schema
    Seal --> Emit: sealed Board
    Emit --> [*]: generated project
```

The sealed board has two nodes and one binding. The binding names the provider,
the capability it consumes, its allocated slots, its pins, and its attributes.
Emission reads that binding to build the bus and the display driver. It does
not resolve the address or slot again.

A software provider follows the same shape. A Wi-Fi station offers a network
capability. An HTTP client binds to that capability. The IR does not need a new
core type for each new capability.

## Costs and guardrails

A general IR has costs.

- The schema becomes more important. A missing contract leaves a name without
  meaning.
- Lowering and emission both need schema lookups.
- Generic values need validation before sealing.
- A reader sometimes needs the schema to understand a capability name.

These costs are acceptable because the schema already owns these facts. The
rules do not disappear. They move to the layer that can enforce them and explain
them to the user.

The guardrails are simple:

- Keep the IR high-level and small. Do not add a new core type for each part.
- Validate every name and value against the schema before sealing.
- Do not add commands, events, subscriptions, or a protocol stack to the IR.
- Do not duplicate a lowering rule in emission.
- Keep the IR at zero dependencies.
- Ask of every type and field: is this the shape of a board, or the meaning of
  one platform's part of a board? Keep shape. Give meaning a schema contract.
  Move execution to emission. Move source organization and target naming out.

Deletion is a sign of progress. Each protocol enum, platform config struct, and
hidden default removed from the IR is a rule that has moved to the layer that
owns it.

## Decision

Adopt the general pure IR as the design of `espforge-ir`.

`espforge-ir` is both pure and general. New features should first try to fit the
core graph. A protocol should add vocabulary and emission support, not a core
enum. A target should add emission support, not a board change. A platform
service should be an option or a capability.

The final test is simple: the board model should still make sense if ESP
hardware, Rust, and KDL were replaced by something else.
