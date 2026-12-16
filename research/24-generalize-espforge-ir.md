# Generalizing espforge-ir

## The concern

`espforge-ir` is pure by the standards we set for it. It has no dependencies.
It has no source spans or diagnostics. It is sealed before emission. Those are
good properties. They protect the boundary between lowering and emission.

But purity is not the same as neutrality.

The IR is still shaped by the platform it came from. Some of its types name
ESP buses and ESP services. Some of its values encode protocol choices as
fixed fields. Some of its rules are hidden in accessor methods that read string
keys and apply defaults. The IR knows too much about what a thing means.

That is a deeper smell than an extra dependency. A dependent IR is visibly
impure. A specific IR looks clean until the next chip, the next protocol, or
the next consumer arrives.

## Structure, vocabulary, and execution

A useful board model has three separate jobs:

1. **Structure** says what is connected to what, what owns what, and what is
   initialized when.
2. **Vocabulary** says what those connections mean. It names interfaces,
   attributes, allowed values, and defaults.
3. **Execution** turns the model into source code, build files, or another
   artifact.

The IR should own structure. The schema should own vocabulary. Emission should
own execution.

When vocabulary leaks into the IR, every new protocol becomes an IR change.
When execution leaks into the IR, every new target becomes an IR change. A
neutral IR changes only when the shape of a board changes.

## Ideas worth borrowing

Matter and Bluetooth solve a similar problem in different domains. Matter
describes devices as endpoints with clusters and typed attributes. Bluetooth
describes devices as services with characteristics. Neither model hard-codes
every product type. They define a small, stable shape and let a registry
describe the parts.

We should borrow the discipline, not the whole model.

Matter is useful because it shows that a generic graph can still be strongly
typed. Cluster definitions give attributes their types and defaults. The graph
does not need a special field for every lamp, lock, or sensor.

Bluetooth is useful because it shows that a small service shape can describe
many vendors and many uses. Vendor-specific behavior fits into declared
services and characteristics instead of forcing a new core type.

The lesson is simple: keep the graph small, and put meaning in declared
contracts.

## A neutral ontology

At its heart, a board is a set of things and relationships:

- A **node** is something on the board: a device, a bus, a service, or a
  provider.
- A **capability** is a role a node offers or consumes. A node can offer
  several capabilities, and each capability can carry attributes.
- An **attribute** is a named value on a capability. It is typed by the schema,
  not by a protocol-specific Rust struct in the IR.
- A **binding** connects a consumer to a provider. It says that this thing uses
  that capability, with these settings.
- A **value** is a simple piece of data: an integer, text, flag, enumeration,
  or byte string. The schema tells us which kind is valid where.

This is not a license to make everything a string. It is the opposite. The IR
carries generic values, but the schema validates every name and type before the
graph is sealed. Lowering can still use rich typed structs internally. The
sealed graph is small and stable.

The IR should be typed by contract, not by type name.

## Specificity is not the enemy

Hardware is specific. SPI polarity is real. UART framing is real. A flash size
is real. The question is not whether the model contains specifics. The question
is where those specifics live.

A protocol detail belongs to the vocabulary of a capability. It does not belong
to the core graph. If a new chip supports the same capability with a different
setting, only the schema and the emitter should change. The IR should not learn
a new enum variant.

Some concepts are close to universal. Identity, connection, initialization,
ownership, and values are good candidates for the core. Pin identity may also
be a general board concept. Pins cross hardware boundaries, so it is reasonable
to debate where they belong. But a pin is a better citizen of the core than a
chip-select polarity.

Source sections and generated-code placement are not board concepts at all.
They describe how a document is organized or how Rust code is laid out. They
belong to lowering or emission. So do target-language names. A neutral id
should survive in the IR even if a source spelling and a Rust spelling differ.

## The schema as the source of meaning

A generic IR is only safe when something else owns the rules.

The schema should define capabilities, attributes, value types, defaults, and
valid combinations. It should be the single place where "this interface has
this property, with this type and this default" is written down. Lowering
validates against that contract before sealing. Emission reads the same
contract when it generates output.

This is the Matter lesson applied to our scale. A generic object is useful when
a registry defines its meaning. Without that registry, the same model becomes
an untyped bag of strings. With it, the model stays neutral and the rules stay
strict.

The schema also becomes the natural home for hardware and platform services.
Logger settings, update settings, flash layout, console selection, and runtime
choice are parts of a project or a platform. They can be options or service
capabilities. They do not need to be permanent fields in the core graph.

## Why neutrality matters

A neutral IR is easier to extend. Adding a protocol should add schema data and
emission support, not new core variants. Adding a target should not require
changing every existing board.

A neutral IR is easier to inspect. A person can read the graph without knowing
ESP-specific terminology. Tools can walk the graph without understanding one
vendor's buses.

A neutral IR is easier to trust. Compiler-specific names, source structure,
and generated-code details cannot leak into a model that was never meant to
hold them. The boundary test becomes a statement of philosophy, not just a list
of banned imports.

A neutral IR also makes deletion a sign of progress. Every protocol enum,
platform config struct, and hidden default removed from the IR is a rule that
has moved to the layer that actually owns it.

## Boundaries and restraint

Neutrality does not mean building a universal device framework. We do not need
commands, events, subscriptions, or a full protocol stack in the IR. The aim
is a small board model with declared capabilities.

We should also avoid making the schema an empire. It should describe the
contracts the IR needs. If a fact is only used by one emitter and never
inspected by the graph, keep it close to emission.

Lowering can stay typed and direct. Diagnostics can stay detailed and located.
Emission can stay completely aware of ESP hardware and Rust. The IR is the
quiet middle: a small, neutral statement of what the board is.

## Working principle

Ask of every IR type and field: is this the shape of a board, or is it the
meaning of one platform's part of a board?

If it is shape, keep it. If it is meaning, give it a name and a contract in the
schema. If it is execution, move it to emission. If it is source organization
or target-language naming, move it out entirely.

The goal is not an empty IR. It is an IR that would still make sense if ESP
hardware, Rust, and KDL all disappeared and something else took their place.
