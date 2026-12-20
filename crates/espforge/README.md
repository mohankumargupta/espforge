# espforge

The `espforge` command-line program. This crate is layer L4: it parses flags,
asks terminal questions, renders results and returns exit codes. All compiler
behaviour lives in `espforge-core`; package fetching lives in `espforge-pkg`.

This crate has no library target. Start at `src/main.rs`.

## Reading order

### 1. Entry point and command list

1. `src/main.rs` — the `Cli` type, the `Commands` enum and `main`. The command
   order follows one workflow:
   `examples` -> `new` -> `check` -> `gen` -> `build`, plus `driver`, `doctor`
   and `mcp`.
2. `src/commands/mod.rs` — the command module list.

### 2. Commands in workflow order

3. `src/commands/examples.rs` — lists the embedded examples.
4. `src/commands/new.rs` — starts a project from an example, with flags or a
   prompt sequence.
5. `src/commands/check.rs` — validates a project without writing.
6. `src/commands/generate.rs` — the `gen` command; calls the core project API
   and writes the generated project.
7. `src/commands/build.rs` — runs `gen`, then calls `cargo build` through the
   core build API.
8. `src/commands/answers.rs` — shared flag definitions (`--chip`, `--runtime`,
   `--option`, and others) and their conversion into core override types.

Then read the other commands:

9. `src/commands/driver.rs` — `add`, `update`, `remove`, `list`, `verify`.
   This is the only command that changes the driver lock or fetches packages.
10. `src/commands/doctor.rs` — prints the environment report from the core
    doctor engine.
11. `src/commands/mcp.rs` — a line-based JSON-RPC server with four tools over
    the same core engine.

### 3. Shared terminal and failure handling

12. `src/failure.rs` — the one failure policy: why a command stopped, how it is
    reported, and the exit code (0 success, 1 user input, 2 internal or I/O).
13. `src/report.rs` — printing notes and rendered diagnostic snippets.
14. `src/json.rs` — the `--format json` output, schema 1. This is the only place
    that defines the machine spelling of commands and results.

## Key idea

The CLI should not contain compiler logic. A command:

1. parses flags with `clap`,
2. resolves the source and calls a core API,
3. renders the typed result as human text or JSON,
4. converts the typed failure into an exit code with `failure::exit_code`.

If a rule belongs to validation, lowering or generation, it belongs in
`espforge-core`.

## Tests

- `tests/cli_transcripts.rs` — command behaviour and output transcripts.
- `tests/examples.rs` — example listing and lookup.
- `tests/json_output.rs`, `tests/json_schema.rs` — JSON envelopes.
- `tests/mcp.rs` — the MCP adapter.
- `tests/offline_generation.rs` — generation with no network.
- `tests/compile_examples.rs` — generates and compiles examples; these tests are
  marked ignored and need the ESP Rust targets installed.

Run the host tests with `cargo test -p espforge`.

## Read next

- `crates/espforge-core/README.md` for the compiler pipeline.
- `docs/001-basics.md` for user-facing commands and flags.
- `docs/architecture.md` for the layer boundaries and the MCP surface.
