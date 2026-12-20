# espforge-core

The host-side compiler library behind `espforge`. It reads an ESPF project file,
resolves it against the schema and chip data, and emits a complete Rust project
with Cargo files and build scripts. It has no command-line interface; the
`espforge` crate is the CLI.

This is the largest crate. Read it one layer at a time.

## Start with these docs

1. `docs/architecture.md` — the workspace, the four layers, and the checkpoints.
2. `docs/004-journey-blink.md` — one example followed through the pipeline.
3. `docs/003-espf-file-format.md` — the input syntax when you need it.

## The one rule

Dependencies go one way only: `l0 -> l1 -> l2 -> l3`.

- `l0` has pure data types. No I/O, no external crates.
- `l1` parses formats and exposes the baked catalogue. Still pure.
- `l2` lowers the hardware and emits files. No I/O, no `Schema` lookup in `l2/emit`.
- `l3` is the only layer that touches files, processes and environment.

`cargo xtask layers` checks this rule. If you see a dependency going the other
way, stop and check the layer rules first.

## Reading order

Follow one blink project from text to generated project. This path uses the real
call order and points out where the important types appear.

### 1. Public surface and layers

1. `src/lib.rs` — the public API and the four layer modules.
2. `src/l0/lib.rs` — the six ingredient modules.
3. `src/l0/diag.rs` — `Diagnostic`, stable codes, `ProjectError`. Read the first
   part now; the codes table is reference material.
4. `src/l0/ids.rs`, `src/l0/pins.rs`, `src/l0/options.rs` — string table and
   slices, pin lines and masks, resolved option bits.
5. `src/l0/chip.rs`, `src/l0/consts.rs` — fixed chip facts and shared constants.

### 2. Input, parsing and orchestration

6. `src/l3/source.rs` — where an ESPF file comes from, `Source`, `app_logic`,
   overlays and the runtime source.
7. `src/l1/espf/parse.rs` — the hand-written ESPF parser and the `Ast` type.
   Note that `Ast` is still syntax, not hardware.
8. `src/l3/prepare.rs` — the shared front half: parse, validate, substitute,
   read core settings and options, apply flags, resolve, lower.
9. `src/l2/core.rs` — `CoreSettings` and the typed `ProjectConfig`.
10. `src/l2/options.rs` — `Answers` and the option resolution rules.
11. `src/l2/session.rs` — `Session`, the baked schema plus project drivers.
12. `src/l3/substitutions.rs` and `src/l1/espf/subst.rs` — `env:NAME` handling.

### 3. Lowering and assembly

13. `src/l2/dispatch.rs` — `lower_with_config`; walks peripherals, devices and
    services in order and collects diagnostics.
14. `src/l2/context.rs` — `LowerCx` (the working lowering context), `Lowered`,
    and `into_board_with_config`, which calls assembly when lowering ends.
15. `src/l2/records.rs`, `src/l2/resource.rs`, `src/l2/dynamic_attrs.rs` — the
    hardware records, resource graph and the single attribute coercion path.
16. `src/l2/peripherals/` — hand-written peripheral lowering (`gpio`, `adc`,
    `uart`, `wifi`, `reserve`). Start with `peripherals/mod.rs`.
17. `src/l2/devices/mod.rs` and `src/l2/devices/recipe.rs` — generic driver
    lowering from schema recipes.
18. `src/l2/services/mod.rs` and `service` recipe files — service lowering.
19. `src/l2/board/mod.rs` — the `ResolvedBoard` fields. This is the single
    representation every emitter reads.
20. `src/l2/board/assemble.rs` — `assemble_board`; turns lowering records into
    one `ResolvedBoard`.

### 4. Emission and output

21. `src/l2/emit/mod.rs` — `generate(&ResolvedBoard, runtime_path, source_dir)`
    and the `Artifact` / `GeneratedBase` types.
22. `src/l2/emit/rust.rs` — `generated.rs`, `lib.rs`, `main.rs`, `build.rs`.
23. `src/l2/emit/manifest.rs`, `config.rs`, `deps.rs`, `diagram.rs` — Cargo,
    toolchain/cargo config, dependency paths, Wokwi and partition files.
24. `src/l2/emit/templates.rs` and `writer.rs` — shared emission helpers and
    text escaping.
25. `src/l3/project.rs` — render plus overlays; the public `check`, `generate`,
    `generate_with` entry points.
26. `src/l3/overlays.rs` — overlay files, `Cargo.extra.toml` merging, README
    generation and placeholder handling.
27. `src/l3/write.rs` — writes files, `src/app.rs` and the source document;
    prunes stale outputs through `.espforge/generated-files`.
28. `src/l3/build.rs` — runs `cargo build` in the output directory.

### 5. Supporting files

Read these when a specific question points to them:

- `src/l1/schema.rs` — the schema model, KDL parsing and cross-source checks.
- `src/l1/driver_parse.rs` — driver manifest parsing and the recipe model.
- `src/l1/kdl_read.rs` — the hand-written KDL reader.
- `src/l1/catalogue.rs`, `src/l1/chips.rs`, `src/l1/chips_model.rs`,
  `src/l1/deps.rs`, `src/l1/espf/subst.rs` — catalogue access, chip data,
  dependency version rules, substitution checks.
- `src/l1/diag_render.rs` — human diagnostic snippets.
- `src/l1/examples.rs`, `src/l1/examples_scan.rs` — baked examples.
- `build.rs`, `data/*.kdl` — build-time catalogue generation. `build.rs` bakes
  the schema, chip data and examples into `OUT_DIR/bundled.rs`.
- `src/l3/drivers.rs` — driver manifest collection, lockfile and verification.
- `src/l3/new.rs`, `src/l3/doctor_engine.rs`, `src/l3/answers.rs`,
  `src/l3/json.rs` — project scaffolding, environment checks, flag overrides and
  the schema-1 JSON model.

## Key types in order

| Type | Role |
| --- | --- |
| `Source` | One ESPF input: name, text, directory, optional example. |
| `Ast` | Parsed sections and nodes, still user syntax. |
| `CoreSettings` | Project name, chip, runtime, console, OTA, logger. |
| `ProjectConfig` | Resolved typed configuration and provenance. |
| `Session` | Baked schema plus project driver manifests. |
| `LowerCx` | Working context that builds hardware records during lowering. |
| `ResolvedBoard` | Final hardware model: flat arenas, config, dependencies, features. |
| `Lowered` | `ResolvedBoard` plus lowering warnings. |
| `GeneratedBase` | Generated text artifacts before overlays. |
| `Rendered` | Artifacts plus binary assets and overlay warnings. |
| `Written` | Report of files written, with paths and SHA-256 digests. |

## Tests

- `src/l2/tests/` — lowering and board invariants.
- `tests/l1_parse.rs`, `tests/l1_catalogue.rs`, `tests/l2_emit.rs`,
  `tests/l3_project.rs` — layer and regression tests.
- Run `cargo test -p espforge-core`.

## Common tasks

- Change ESPF syntax: `l1/espf/parse.rs`, then `l1/schema.rs` if the grammar data
  changes.
- Add a schema element or peripheral: `data/*.kdl`, then lowering in `l2/`, then
  emission in `l2/emit/`.
- Change generated files: `l2/emit/mod.rs` and one emitter module. Remember
  `l2/emit` must not reference `Schema`.
- Change an output overlay or pruning rule: `l3/overlays.rs` or `l3/write.rs`.
