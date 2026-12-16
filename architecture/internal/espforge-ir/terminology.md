# espforge-ir terminology

This glossary defines the terms used for `espforge-ir`. It follows the neutral
direction in `research/24-generalize-espforge-ir.md`.

## Pipeline and layer terms

**IR (intermediate representation)**
The pure data that lowering passes to emission. The `espforge-ir` crate owns it.
It holds the board graph and project data. It holds no dependencies, no source
spans, no diagnostics, and no lowering rules.

**Board**
The sealed graph of one project. Type: `Board`. It holds `meta`, `options`,
`reserves`, and `nodes`. Emission reads the board and never runs lowering rules
again.

**Pure data**
Data that describes only the result of lowering. Pure data has no source
positions, no error types, no parsing logic, and no dependency on another
workspace crate. `espforge-ir` is a pure data crate with zero dependencies.

**Seal (sealing)**
The last step of lowering. Lowering resolves values and validates the sealed
board against the schema contracts, then freezes the result into a `Board`.
After sealing, later stages cannot see partial or unresolved facts.

**Lowering**
The stage before the IR. Lowering reads a checked project and the schema. It
resolves names, pins, modes, defaults, and derived hardware values. It checks
the result and builds a sealed `Board`.

**Emission**
The stage after the IR. Emission reads a `Board` and the schema to write Rust
files, build files, and simulator files. Emission owns execution details and
target-language details. It does not repeat lowering checks.

**Schema**
The owner of meaning for a board. The schema defines capabilities, attributes,
value types, allowed values, defaults, and valid combinations. In this project
it lives in `espforge-schema`. Lowering validates against the schema, and
emission reads the same schema when it generates output.

**Contract**
A rule declared by the schema. `CapabilityDef` holds a capability's sealed node
attributes, binding attributes, slot names, and provided interface. Each
`AttributeDef` gives an attribute's `ValueKind`, required flag, default, allowed
tokens, and numeric range. The IR is typed by contract, not by a
protocol-specific Rust type.

**Registry**
A declared set of parts that gives meaning to a generic graph. For this project
the schema is the registry. The registry keeps the graph neutral and the rules
strict.

**Structure**
What is connected to what, what owns what, and when each thing is initialized.
The IR owns structure.

**Vocabulary**
What a connection means: interface names, attributes, allowed values, and
defaults. The schema owns vocabulary.

**Execution**
How the model becomes source code, build files, or another artifact. Emission
owns execution.

**Core graph**
The small, stable shape of the board: nodes, capabilities, bindings, and
values. Protocol choices, platform settings, source structure, and generated
code details do not belong in the core graph.

**Hardware or platform service**
A project or platform choice, such as logger settings, update settings, flash
layout, console selection, or runtime choice. In the implemented model these are
resolved project options (`ResolvedOptions`), not fields in the core graph.

**Source span**
A byte range in a source file. Spans support diagnostics. They are not board
data and never appear in `espforge-ir`.

**Diagnostic**
A located error or warning for a user. Diagnostics are not board data and never
appear in `espforge-ir`.

## Neutral board model

**Node**
One thing on the board: a device, a bus, a service, or a provider. Type: `Node`.
A node has an identity, tag, init stage, capabilities, bindings, pins, values,
slots, and init time.

**Capability**
A role that a node offers or consumes. The schema names the capability. A node
can offer several capabilities. A binding names the capability that a consumer
uses.

`Node.provides` lists the capability names a node offers. `Binding.capability`
names the capability that a binding consumes. Both are strings, and the schema
gives them meaning.

**Attribute**
A named value on a capability or a binding. The schema gives the attribute its
type, allowed values, and default. Attributes are typed by the schema, not by a
protocol-specific Rust struct in the IR.

`Node.params` and `Binding.params` hold sealed attributes as
`BTreeMap<String, Value>`. The IR readers (`number`, `text`, `flag`, `enum_value`,
`param`, `pin`, `slot`) are structure-only lookups; meaning stays in the schema
and in lowering.

**Value**
A simple piece of data on a node, binding, or capability. Type: `Value`. The
value kinds are `Int(u64)`, `Text(String)`, `Flag(bool)`, `Enum(String)`, and
`Bytes(Vec<u8>)`. The schema says which value kind is valid at a given
attribute. Readers are `int`, `text` (for `Text` or `Enum`), `flag`,
`enum_value`, and `bytes`.

**Binding**
A connection from a consumer to a provider. Type: `Binding`. It says that this
node uses that capability, with these settings. One node can have several
bindings.

A binding carries:

- `provider`: the `NodeId` of the provider node.
- `capability`: the capability name that the binding consumes.
- `slots`: allocated slot numbers, keyed by slot name.
- `pins`: pin lines owned by the connection, keyed by pin role.
- `params`: binding attributes, keyed by attribute name.

**Provider**
A node that offers a capability. A provider can be a hardware bus, a service, or
a device that provides an interface to another device.

**Consumer**
A node that uses a capability from a provider through a binding.

**Binding settings**
The values that one binding carries: its allocated slots, its pins, and its
attributes. Binding settings belong to the edge between consumer and provider,
not to the whole board.

**Neutral id**
An identifier that is independent of the source spelling and the
target-language spelling. Type: `NodeId`, one neutral string with `new(raw)`,
`as_str()`, `Display`, and `From<&str>`. It survives in the IR.

**Target-language name**
A name used by generated code, for example a Rust identifier or a crate name.
Target-language names belong to lowering or emission (`espforge-emit` naming),
not to board structure.

**Hardware specificity**
A real hardware detail, such as SPI polarity, UART framing, or flash size. It is
not forbidden. It belongs to capability vocabulary or project options, not to a
fixed field or enum in the core graph.

## Board contents

### Project data

**Meta**
Project identity from the `# espforge` section. Type: `Meta`. It holds `name`,
`description`, and `chip`. Platform settings and target names are not fields
here.

**Project options**
The resolved options of a project. Type: `ResolvedOptions`, a read-only map from
option name to `OptValue`. An `OptValue` is `Bool(bool)`, `Str(String)`, or
`List(Vec<String>)`. The schema defines each option, its default, allowed
values, and derived rule. `CoreSettings` lower `# espforge` elements into these
options before sealing; `Meta` stays board identity.

Schema-owned platform options include `runtime`, `console`, `ota`,
`ota_flash_size`, `ota_rollback`, `logger`, `logger_level`, `logger_drivers`,
`logger_network`, and `logger_hal`. They are derived from `<runtime>`,
`<console>`, `<ota>`, and `<logger>` (or absent when those elements are absent).

### Node data

**NodeId**
A sealed element id. Type: `NodeId`, one neutral string. The Rust spelling is
derived by emission with the same naming helpers used for every target name.

**Tag**
The node family name, such as `i2c`, `ili9341`, or `http_client`. Field:
`Node.tag`. The schema resolves the tag's capability contract and element
section during emission.

**InitStage**
When a node is built or brought up. Type: `InitStage`: `Hardware` or `Software`.
Initialization is a core board concept.

**Init**
When a device is brought up. Type: `Init`: `Boot` or `Deferred`. Initialization
is a core board concept.

**Provides**
The capability names that a node offers. Field: `Node.provides`. The schema owns
the meaning of each name.

**Params**
The attribute values on a node. Field: `Node.params`. This is the sealed
representation of node attributes; accessors are generic and structure-only.

**Slots and SlotAlloc**
A finite pool that a provider hands out. Type: `SlotAlloc`: `name`,
`capability`, and `slots`. A node's `slots` list declares the pools it offers. A
binding's `slots` map holds the allocated slot number for each slot name.

A slot is an allocation detail inside a capability. The pool name and its
meaning are capability vocabulary.

**Exec mode**
The resolved execution mode of a node is a sealed enumeration attribute named
`exec_mode` on the node contract, with canonical tokens `blocking` and `async`.
The IR has no `BusMode` field. Emission decodes the token against the schema.

### Pins

**Pin**
A GPIO number. Type: `Pin(u8)`. Pin identity is a general board concept.

**PinLine**
One sealed pin line. Type: `PinLine`: `target`, `mode`, `optional`, `level`, and
`pull`. A pin line is a resolved connection, not a source reference. Canonical
tokens in `level` and `pull` are lowercase.

**PinTarget**
Where a pin line points. Type: `PinTarget`:

- `Chip(Pin)`: a GPIO on the chip.
- `Provider { node, pin }`: a pin offered by another node.
- `Deferred`: the target is not fixed at seal time.

**PinMode**
The resolved drive mode of a pin line. Type: `PinMode`: `direction` and
`open_drain`.

**Direction**
The resolved drive direction of a pin line. Type: `Direction`: `Output`,
`Input`, or `Bidirectional`.

Do not confuse `Direction` with other pin types. The schema pin contract says
what a template requires from a pin, and includes open drain as a choice.
Lowering has a separate conflict-claim type. `Direction` is the resolved value
that survives in the IR.

**Optional, level, and pull**
Pin line settings on `PinLine`. `optional` says that the connection may be
absent. `level` gives an output level. `pull` gives an input pull resistor.

### Reserves

**ReserveDecl**
One lowered `<reserve>`. Type: `ReserveDecl`: `id`, `peripherals`, and `pins`. A
reserve is raw silicon that the app takes directly. It is not a normal node
binding.

### Schema-owned vocabulary and contracts

Protocol and platform vocabulary lives in `espforge-schema`, not in
`espforge-ir`: `Runtime`, `Console`, `FlashSize`, `OtaMeta`, `LogLevel`,
`LoggerConfig`, `CsPolarity`, `SpiConfig`, `RmtDirection`, `RmtLevel`, `Parity`,
`StopBits`, and `Framing`. Lowering converts typed protocol values to canonical
neutral `Value` entries using the schema contracts before sealing.

The schema also owns the capability contract view: `CapabilityDef` (`name`,
`attributes`, `binding_attributes`, `slots`, `provides`), `AttributeDef`
(`name`, `kind`, `required`, `default`, `allowed`, `range`), `ValueKind`, and
`ValueError`. `Schema::capability`, `attribute`, `binding_attribute`,
`default_value`, `validate_kind`, `validate_binding_value`, and `validate_value`
expose it to lowering and emission.

Generated-code naming and reserved identifiers live in lowering/emission, not in
the IR. `espforge-elements::RESERVED_IDENTS` and the `espforge-emit` naming
module own those target-language rules.

## The neutrality test

For every IR type and field, ask one question:

> Is this the shape of a board, or is it the meaning of one platform's part of
> a board?

- If it is shape, keep it in the IR.
- If it is meaning, give it a name and a contract in the schema.
- If it is execution, move it to emission.
- If it is source organization or target-language naming, move it out.
