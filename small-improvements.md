# Small pipeline improvements and the `ResolvedBoard` boundary

This note lists concrete, small changes to the current pipeline. It also
explains why `ResolvedBoard` is the right intermediate product and why a
second board type (for example `AnalysedBoard`) should not be added.

It does not change the architecture in `plans-next-steps.md`. The four
checkpoints (`Catalog -> ParsedProject -> ResolvedBoard -> EmittedProject`)
stay the same.

## Current pipeline

```text
source::resolve_source           read .espf, app.rs, overlays
drivers::collect                 read driver manifests
prepare::prepare
  manifests.sources()            clone every manifest text
  validate_source
    Session::compose             clone baked Schema, parse extra manifests
    validate_parsed              parse -> subst -> config -> lower
      lower_with_config          dispatch -> assemble ResolvedBoard
        board.elements = schema.elements.clone()
  drivers::used                  scan nodes and schema elements
project::check / generate_with
  verify_lock
  project::render                emit Rust -> sort -> overlay -> README
  write::write_project           prune stale -> write every file -> hash
```

## Improvements, in priority order

### 1. Write only changed files (`l3/write.rs::write_project`) — high value

`write_project` calls `std::fs::write` for every artifact on every run. Even
when the bytes are the same, `Cargo.toml`, `generated.rs`, `lib.rs`,
`main.rs` and `build.rs` get new modification times. That can trigger Cargo
work that is not needed.

Add a helper:

```rust
fn write_if_changed(out_dir: &Path, relative: &str, bytes: &[u8]) -> Result<bool, ProjectError>
```

It reads the existing file when present, compares the bytes, and skips the
write when they match.

Rules to keep:

- Keep stale-file pruning (`prune_stale`).
- Keep writing `.espforge/generated-files`.
- Keep reporting every produced file with its SHA-256 in `Written.files`, or
  add a separate "written" flag. Pick one meaning and update tests. Today
  tests and callers read `Written.files` as the list of files generation
  produced.

### 2. Stop Rust emission during `check` (`l3/project.rs::check`) — high value

`check` calls `render()`, which runs the full emitter (`rust`, `manifest`,
`config`, `diagram`) and overlay layering, then discards the artifacts.

`check` only needs to verify:

- `src/app.rs` logic exists.
- Overlay files are valid: formats, `Cargo.extra.toml` merge, `chip.json` /
  `chip.wasm` rules, diagram placeholders.
- The driver lock is valid.

Move overlay validation into its own function that takes `&ResolvedBoard` and
the overlay files. Then `check` can validate without building the Rust
strings. This also makes the checkpoint honest: `check` stops at the board
plus overlay checks, as `plans-next-steps.md` says.

### 3. Remove the full schema clone from `ResolvedBoard`
(`l2/board/assemble.rs:809`) — high value

The code does:

```rust
board.elements = schema.elements.clone();
```

But the field comment in `l2/board/mod.rs` says: "Resolved element
definitions for the tags on this board." The clone keeps every element in the
schema, not only the used ones.

`l2/emit/templates.rs::resolve_driver` then scans this list linearly for each
device (`board.element(&tag)`).

Do this in two steps:

1. Keep only elements whose tag is used by a node on the board (and any
   element looked up through `ResolvedBoard::element`). Check every caller of
   `board.element(...)` before filtering.
2. Resolve each node's driver recipe at lowering time and store the result on
   the node (the `EmitPlan` idea from `plans-next-steps.md` Phase 3B). Then
   emission does not need schema data at all.

Step 1 is small. Step 2 is the cleaner long-term fix.

### 4. Narrow or cache schema composition (`l2/session.rs`,
`l1/schema.rs::extend_composed`) — medium value

When a project has any driver manifest, `extend_composed` does
`base.clone()` on the whole baked `Schema`. Then it runs
`attach_peripherals`, `check_references` and `check_compositions` over the
whole schema again for that run. `Session::compose` also takes cloned manifest
text from `Manifests::sources()`.

Possible changes:

- Validate only the new elements against the base schema instead of cloning
  and rechecking everything.
- Add an optional process-local cache keyed by the manifest text hashes and
  the base schema. This only helps long-lived processes such as `espforge mcp`
  or a future editor server. A one-shot CLI run gains little.

Measure before doing this. No benchmark for it exists today.

### 5. Sort artifacts once (`l2/emit/mod.rs`, `l3/project.rs`) — small value

Artifacts are sorted in `l2/emit/mod.rs::generate`, again in
`l3/project.rs::render`, and again in `with_readme`. Sort once, after overlays
are applied, if a final deterministic order is needed.

### 6. Borrow manifest text instead of cloning it (`l3/drivers.rs`) — small value

`Manifests::sources()` returns `Vec<(String, String)>` and clones every
manifest text. Change `Session::compose` and `validate_source` to accept
borrowed text (`&[(String, &str)]` or an iterator). No behavior change.

### 7. Small lowering cleanup (`l2/dispatch.rs`, `l1/espf/parse.rs`) — small value

- `dispatch.rs::lower_with_config` clones `ProjectConfig` only to pass it
  down. Pass ownership or a reference instead.
- `parse.rs::line_number_for_offset` rebuilds the line-start offset list on
  each call. Compute the list once per parse. The input is small, so the
  gain is small.

## Benchmarks before changes 4 and 7

Create a small timing harness for three inputs:

- blink (minimal GPIO),
- ILI9341 (SPI + display + pins),
- one project with a local driver manifest.

Time each stage: manifest collection, schema composition, parsing, lowering,
board assembly, Rust emission, overlay processing, writing. Then the changes
can be judged by numbers, not guesses. This note has no measurements.

## Why `ResolvedBoard` is the right intermediate

The pipeline runs in layers (`xtask layers` enforces `L0 -> L1 -> L2 -> L3 ->
L4`). The intermediate product of the pure core must sit in `L2` and must not
read files, the environment or the network.

`ResolvedBoard` (`crates/espforge-core/src/l2/board/mod.rs`) holds exactly
what emission reads:

- board metadata and options (`meta`, `options`, `config`),
- flat node arenas (`nodes`, `bindings`, `pins`, `params`, `slots`,
  `slot_values`),
- reserves and interned text (`reserves`, `strings`, `str_values`, `bytes`),
- merged crate dependencies and the active runtime, driver and service
  features,
- `max_heap_bytes`.

All decisions with error diagnostics finish before the board exists: pin
claims, slots, bus modes, driver dependencies and service requirements. That
is the "assembly point" property: `espforge check` can stop at the board (plus
overlay and lock checks), and emission becomes pure formatting.

`ResolvedBoard` is the right product because it is:

- **In the right layer.** It is in `L2`, has no I/O, and is built only from
  parsed input and the `Session` schema.
- **Typed and self-contained.** Emission reads the board without querying
  `Schema` again, except for the `elements` field that change 3 above should
  shrink.
- **One type, one job.** It answers "what hardware does this project
  contain and what features does it need". It does not carry parser state or
  file paths.
- **Testable.** Lowering tests and emit tests share the same product.

### Why not other intermediate types

**Not `Ast` / `ParsedNode` (L1).** That is syntax before semantics. Nodes
still contain strings and raw attributes, with no pin claims, no bus modes and
no dependency merge. Emission cannot use it without re-doing lowering.

**Not `Schema`.** The schema is the catalogue of what is possible, not what
this project chose. It is shared and cached (`LazyLock` in `l1/catalogue.rs`).
An emitted project must not depend on a catalogue lookup at emit time.

**Not `l0::Board`.** It was the old flat EAV board (string ids, slices and
untyped attributes). It needed `seal.rs`, `validate.rs` and a second
capability model to translate to and recheck it, and emission still had to
read `Schema` next to it. That "double IR" was the reason for the
`ResolvedBoard` rewrite. It is gone and should stay gone.

**Not `Checked` / `Prepared` (L3) as the shared product.** Those types belong
to `L3` (`l3/prepare.rs`). They own the source text borrow, the parsed AST,
the `Session`, the option answers, manifests and used drivers. They are the
analysis result for a command, not an emission input. Emission in `L2` cannot
take them without moving I/O types into `L2`.

**Not `EmittedProject` / `Rendered`.** Those are the output side. They are
the result of emission plus overlays and belong to `L3`/`L4`. They must not
be the input to another stage in `L2`.

**Not a new `AnalysedBoard`.** Two options, both bad:

- *Alongside `ResolvedBoard`*: it would be a second board type with the same
  data, plus a translation step between them. That is the same "double IR"
  problem `ResolvedBoard` removed.
- *In place of `ResolvedBoard`*: it would pull parse state, `Session` and
  manifests into the `L2` board. Then the board is no longer pure and
  emission depends on parse and schema again.

The analysis result the document in `improve-pipeline.md` asks for already
exists. It is `Checked` in `l3/prepare.rs`:

- `parsed: Ast`, `session: Session`, `meta`, `config`, `answers`, `options`,
  `board: ResolvedBoard`, `notes`.

And `Prepared` adds `manifests` and `used`. `check`, `gen` and `build` all
call the same `prepare::prepare()`.

If you want the explicit `analyze` / `emit` split from that document, use the
types that exist:

- Treat `Checked` (or rename it to `AnalyzedProject`) as the analysis result
  in `L3`.
- Add `emit(&Checked, &RuntimeSource) -> Result<Rendered, ProjectError>`.
- Keep `ResolvedBoard` as the pure `L2` product inside `Checked`.

That is a rename and a small wrapper, not a new board type.

## Related cleanup already noted elsewhere

`immediate-next-steps.md` and `plans-next-steps.md` list other work
(dead code, manifest collection, lock rules, Phase 5). This note only covers
the pipeline items above. It does not repeat them.
