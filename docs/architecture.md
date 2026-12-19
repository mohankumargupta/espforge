# Architecture of the compiler

The compiler keeps the user-facing surface of `espforge` (`0.9.10`) while
using layered host crates and direct emission.

## Workspace map

```text
crates/
├── espforge-core/     compiler: L0 + L1 + L2 + L3 modules
│   ├── build.rs       validates chips against esp-metadata and bakes KDL data
│   ├── data/          authoring KDL: schema, services, peripherals, chips
│   ├── src/
│   │   ├── l0/        pure ingredients
│   │   ├── l1/        formats, baked catalogue, diagnostics renderer
│   │   ├── l2/        pure lowering and emission
│   │   └── l3/        session/workspace I/O and host commands
│   └── tests/         layer and regression tests
├── espforge-drivers-manifest/  bundled driver manifests (data only: .kdl + tag list)
├── espforge-pkg/      package fetch/archive trust (only network crate)
├── espforge/          L4 CLI binary (package name stays `espforge`)
├── espforge-runtime/  no_std runtime and bus/service adapters
├── espforge-drivers/  target-side bundled driver modules
xtask/                 dev-only `layers`, `ci` commands
examples/              34 embedded examples (source for the baked catalogue)
docs/                  user guide 001-003 and this architecture page
```

## Layers

Dependencies point one way only: `L0 -> L1 -> L2 -> L3 -> L4`. `cargo xtask
layers` checks every import and manifest entry.

| Layer | Location | Contents | Rules |
|---|---|---|---|
| L0 | `crates/espforge-core/src/l0` | IDs/spans and string table, pin and slot bitmasks, chip/option definitions, diagnostics, error types | No external crates, no I/O, no process/env/network |
| L1 | `crates/espforge-core/src/l1` | Hand-written ESPF scanner and KDL v2 reader, template scanner, schema/driver parsing, baked catalogue accessors, diagnostic renderer | Pure; uses L0 only; no filesystem at runtime for bundled data |
| L2 | `crates/espforge-core/src/l2` | Shared sequence, `ProjectConfig` option resolution, lowering, `ResolvedBoard` assembly, direct emission | Pure; uses L0+L1; no I/O, no `syn`/`quote`/parser/codegen crates; `l2/emit` never references `Schema` |
| L3 | `crates/espforge-core/src/l3` | Source discovery, manifest collection and lock, overlays, manifest-tracked project write/prune, `check`/`gen`/`build`/`new`, `driver`, `doctor`, JSON envelopes | Only layer touching filesystem, process or environment; `gen`/`check` verify the lock, `driver` mutates it |
| L4 | `crates/espforge/src` | Argument parsing, prompts, rendering, and the stdio MCP adapter (`mcp`) | Uses the re-exported L3 API only; `clap`/`cliclack` |

`espforge-pkg` depends on `espforge-core` public types and owns the network and
archive crates (`ureq`, `flate2`, `tar`, `sha2`). The target leaves
(`espforge-runtime`, `espforge-drivers`) never depend on compiler crates.
`espforge-drivers-manifest` is a data-only crate with no dependencies; it
exports the bundled manifests as raw KDL text, and only
`espforge-core/build.rs` reads them (as a build dependency).

The production dependency budget is enforced in `xtask/src/layers.rs` and
`Cargo.toml`: `syn`, `quote`, `proc-macro2`, `prettyplease`, `winnow`, `kdl`,
`toml`, `linkme`, `anyhow`, `include_dir`, `serde` and `serde_json` are banned
from every production graph. `toml_edit` is used only in L3 overlays;
`annotate-snippets` only in the diagnostic renderer; `sha2` only in L3.

## Data model and pipeline

1. **Input** (`l3/source.rs`): a project file, an embedded example, or the
   single `.espf`/`.espf.txt` in a directory. Overlays and local driver
   manifests are discovered beside it.
2. **Formats** (`l1/espf`, `l1/kdl_read`, `l1/schema`, `l1/driver_parse`,
   `l1/template`): ESPF is scanned directly into flat nodes and spans; KDL v2
   and templates are parsed by hand-written scanners with no runtime `kdl` or
   `syn` dependency.
3. **Bundled catalogue** (`espforge-core/build.rs`): `data/*.kdl` and the
   manifests exported by `espforge-drivers-manifest` are parsed at build time
   into constant tables, and `examples/` is baked into static example data. `espforge check`/`gen` never
   parse bundled KDL at runtime. Chip entries are validated against
   `esp-metadata-generated` at build time.
4. **Checkpoints** (`l2`): the pipeline has four checkpoints:
   `Catalog → ParsedProject → ResolvedBoard → EmittedProject`.
   - `Catalog` is the baked schema/chip/example data in L1.
   - `ParsedProject` is `l3/prepare.rs::Checked`: parsed ESPF, substitution and
     answer resolution into one typed `ProjectConfig` (with provenance), and
     the driver manifests this run reads.
   - `ResolvedBoard` is the single assembly point in `l2/board/`
     (`mod.rs` + `assemble.rs::assemble_board`). It owns the flat node,
     binding, pin, parameter, slot, reserve and string arenas, plus the typed
     `config`, merged `dependencies`, `runtime_features`, `driver_features`,
     `service_features`, `max_heap_bytes` and the element catalogue cloned
     from the schema. `LowerCx::finish`/`into_board_with_config` produces it.
     The Diplomacy-style negotiation is eager: devices/services vote upward
     (bus mode, unique addresses, slots, crate dependencies, heap and
     features), the provider settles one mode/slot/type, and the settled
     values are pushed down into each node before assembly ends.
   - `EmittedProject` is the file set from `l2/emit::generate(&ResolvedBoard,
     runtime_path, source_dir)`. It formats directly with `fmt::Write` and has
     no `Schema` parameter or lookup.
5. **Emission** (`l2/emit`): `config.rs`, `diagram.rs`, `manifest.rs`,
   `templates.rs` and `rust.rs` read only the `ResolvedBoard` fields, its
   `element(tag)` catalogue and its predicates (`is_peripheral`, `is_device`,
   `is_service`, `is_resource`). `xtask layers` fails if any file under
   `l2/emit/` references `Schema`.
6. **Output and packaging** (`l3`): overlays are layered; the previous
   generation's file list is read from `.espforge/generated-files` and any
   file that is absent from the new `Rendered` set is removed (empty
   directories such as `chip/` are cleaned; `target/` is never touched). The
   new list is written after every artifact, asset, `src/app.rs` and
   `.espforge/source.espf.txt`. `gen`/`check` verify `.espforge/drivers.lock`
   read-only: both `manifest_sha256` and cached `payload_sha256` are checked,
   and a missing/stale lock is an error that points to
   `espforge driver add --local`. Only `espforge driver add|update|remove`
   mutate the lock. JSON output is one `schema: 1` envelope rendered in L3.

## Automation surface (`espforge mcp`)

`espforge mcp` is an optional adapter in L4. It speaks JSON-RPC 2.0 over
stdin/stdout (one object per line) and exposes four tools that call the L3
engine directly: `espforge_examples`, `espforge_check`, `espforge_generate`
and `espforge_doctor`. Tool results contain the same schema-1 envelopes as
`--format json`; a schema-1 failure sets `isError: true`. Invalid tool names,
arguments or methods return JSON-RPC error codes (`-32700`, `-32600`,
`-32601`, `-32602`). The adapter adds no dependencies and no compiler logic.

## Adding a bundled driver (manifest-only)

1. Add `crates/espforge-drivers-manifest/manifests/<tag>.kdl`
   (`format_version 2`, examples, bus, attrs, codegen). See
   `docs/002-external-driver-manifest.md`. Nothing else is needed: the manifest
   crate embeds every `manifests/*.kdl` in sorted file-stem order, and the
   `espforge-core` build script bakes it into the schema.
2. If it uses a crates.io dependency, declare it with `dependency` in the
   manifest; no Rust code is needed in `espforge-drivers`.
3. Add its fixture/example coverage and run `cargo test --workspace` and
   `just check-full`.

## Adding a bundled driver (Rust module)

1. Add the module under `crates/espforge-drivers/src/` and gate it behind a
   feature in `crates/espforge-drivers/Cargo.toml`.
2. Add the manifest under `crates/espforge-drivers-manifest/manifests/` with
   `feature "<name>"` in `codegen` and the matching dependency/feature names.
3. Prefer the bundled driver's manifest examples over new syntax; the
   catalogue and tests read both the manifest and the compiled feature.

## Adding a peripheral or service

1. Add the declaration to `crates/espforge-core/data/peripherals.kdl` or
   `services.schema.kdl` / `espf.schema.kdl`. The build script bakes it into
   the catalogue; there is no runtime KDL load path.
2. Add lowering in `l2/peripherals` or `l2/services` if the new element needs
   board records, slot arbitration or generated code, and emission in
   `l2/emit`.
3. Extend the tests. The schema example fragment must pass `espforge check` in
   tests.

## Verification

- `cargo xtask layers`: layer imports, forbidden crates, I/O isolation.
- `cargo xtask ci`: formatting, clippy `-D warnings`, workspace tests, layers.
- `cargo test -p espforge --test compile_examples -- --ignored`: generates and
  compiles every example cell whose Rust target is installed.
- `just check-full`: the full local gate, including target checks and the
  compile gate.
- `cargo package --list -p espforge-drivers-manifest`: confirms the bundled
  manifests are included in the published crate; `cargo package -p espforge-core`
  builds alone against it.
