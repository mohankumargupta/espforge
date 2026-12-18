# Architecture of the rewritten compiler

The rewrite keeps the user-facing surface of `espforge` (`0.9.7`) while replacing
the compiler and workspace layout. The design rules are in
`plan-radical-rewrite.md`; this page describes what is implemented.

## Workspace map

```text
crates/
├── espforge-core/     compiler: L0 + L1 + L2 + L3 modules
│   ├── build.rs       validates chips against esp-metadata and bakes KDL data
│   ├── build/         build-time generator helpers
│   ├── data/          authoring KDL: schema, services, peripherals, chips, manifests
│   ├── src/
│   │   ├── l0/        pure ingredients
│   │   ├── l1/        formats, baked catalogue, diagnostics renderer
│   │   ├── l2/        pure lowering and emission
│   │   └── l3/        session/workspace I/O and host commands
│   └── tests/         layer, golden and regression tests
├── espforge-pkg/      package fetch/archive trust (only network crate)
├── espforge/          L4 CLI binary (package name stays `espforge`)
├── espforge-runtime/  no_std runtime and bus/service adapters
├── espforge-drivers/  target-side bundled driver modules
xtask/                 dev-only `layers`, `ci`, `compat` commands
examples/              34 embedded examples (source for the baked catalogue)
docs/                  user guide 001-003 and rewrite notes
```

`old/` is excluded from the workspace and is a frozen reference; the build
does not use it.

## Layers

Dependencies point one way only: `L0 -> L1 -> L2 -> L3 -> L4`. `cargo xtask
layers` checks every import and manifest entry.

| Layer | Location | Contents | Rules |
|---|---|---|---|
| L0 | `crates/espforge-core/src/l0` | Flat board model, IDs/spans, pin and slot bitmasks, chip/option definitions, diagnostics, error types | No external crates, no I/O, no process/env/network |
| L1 | `crates/espforge-core/src/l1` | Hand-written ESPF scanner and KDL v2 reader, template scanner, schema/driver parsing, baked catalogue accessors, diagnostic renderer | Pure; uses L0 only; no filesystem at runtime for bundled data |
| L2 | `crates/espforge-core/src/l2` | Shared sequence, option resolution, validation, lowering, arbitration, sealing, direct emission | Pure; uses L0+L1; no I/O, no `syn`/`quote`/parser/codegen crates |
| L3 | `crates/espforge-core/src/l3` | Source discovery, manifest collection and lock, overlays, project write/prune, `check`/`gen`/`build`/`new`, `driver`, `doctor`, JSON envelopes | Only layer touching filesystem, process or environment |
| L4 | `crates/espforge/src` | Argument parsing, prompts, rendering, and the stdio MCP adapter (`mcp`) | Uses the re-exported L3 API only; `clap`/`cliclack` |

`espforge-pkg` depends on `espforge-core` public types and owns the network and
archive crates (`ureq`, `flate2`, `tar`, `sha2`). The target leaves
(`espforge-runtime`, `espforge-drivers`) never depend on compiler crates.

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
3. **Bundled catalogue** (`espforge-core/build.rs`): `data/*.kdl` is parsed at
   build time into constant tables, and `examples/` is baked into static
   example data. `espforge check`/`gen` never parse bundled KDL at runtime.
   Chip entries are validated against `esp-metadata-generated` at build time.
4. **Lowering** (`l2`): options are resolved, the ESPF tree is validated
   against the schema, and the result is lowered into one flat, sealed `Board`
   with pin/slot masks and resolved bindings. Arbitration checks conflicts and
   bus/device sharing once.
5. **Emission** (`l2/emit`): files are written directly with `fmt::Write`.
   No intermediate `EmitPlan` or proc-macro codegen crate exists. Emission
   reads the sealed board; it does not re-run lowering rules.
6. **Output and packaging** (`l3`): overlays are layered, stale optional files
   are pruned, files and digests are returned, and the driver lock is verified
   and recorded. JSON output is one `schema: 1` envelope rendered in L3.

## Automation surface (`espforge mcp`)

`espforge mcp` is an optional Phase 9 adapter in L4. It speaks JSON-RPC 2.0
over stdin/stdout (one object per line) and exposes four tools that call the
L3 engine directly: `espforge_examples`, `espforge_check`,
`espforge_generate` and `espforge_doctor`. Tool results contain the same
schema-1 envelopes as `--format json`; a schema-1 failure sets `isError: true`.
Invalid tool names, arguments or methods return JSON-RPC error codes
(`-32700`, `-32600`, `-32601`, `-32602`). The adapter adds no dependencies and
no compiler logic.

## Adding a bundled driver (manifest-only)

1. Add `crates/espforge-core/data/manifests/<tag>.kdl` (`format_version 2`,
   examples, bus, attrs, codegen). See `docs/002-external-driver-manifest.md`.
2. If it uses a crates.io dependency, declare it with `dependency` in the
   manifest; no Rust code is needed in `espforge-drivers`.
3. Add its fixture/example coverage and run `cargo test --workspace` and
   `cargo xtask compat verify --bin target/debug/espforge`.

## Adding a bundled driver (Rust module)

1. Add the module under `crates/espforge-drivers/src/` and gate it behind a
   feature in `crates/espforge-drivers/Cargo.toml`.
2. Add the manifest under `crates/espforge-core/data/manifests/` with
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
3. Extend tests/goldens and the compatibility corpus. The schema example
   fragment must pass `espforge check` in tests.

## Verification

- `cargo xtask layers`: layer imports, forbidden crates, I/O isolation.
- `cargo xtask ci`: formatting, clippy `-D warnings`, workspace tests, layers.
- `cargo xtask compat verify --bin target/debug/espforge`: old-oracle
  compatibility corpus (examples, all example cells, fixtures, negative and
  CLI cases); intentional differences are approved in `xtask/src/compat.rs`
  and listed in `docs/rewrite/compatibility.md`.
- `cargo test -p espforge --test golden_projects -- --ignored`: generates and
  compiles every example cell whose Rust target is installed.
