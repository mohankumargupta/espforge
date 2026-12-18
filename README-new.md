# espforge

`espforge` generates an ESP32 `no_std` Rust project from a small `.espf` /
`.espf.txt` hardware specification and a `src/app.rs`. It supports bare-metal
`blocking` and `embassy` projects, bundled and external drivers, Wokwi
overlays, machine-readable JSON output, and an optional MCP server
(`espforge mcp`) for automation tools.

The rewritten compiler lives at the workspace root (`crates/`). Its
user-facing contract is unchanged: 34 bundled examples, the same CLI and JSON
schema, and the package name/version (`espforge` `0.9.7`). The original
implementation is kept untouched in `old/` as a read-only reference.

## Quick start

```sh
cargo build
target/debug/espforge doctor
target/debug/espforge examples
target/debug/espforge new --example blink --chip esp32c3 --dir blink
cd blink
../target/debug/espforge build
```

Or generate straight from an embedded example:

```sh
espforge check --example blink
espforge gen --example blink --out build
espforge check --example blink --format json
```

## MCP server

`espforge mcp` starts a Model Context Protocol server on stdin/stdout (one
JSON-RPC 2.0 message per line). It is a thin adapter over the same engine and
schema-1 JSON envelopes as the `--format json` output. It offers four tools:
`espforge_examples`, `espforge_check`, `espforge_generate` and
`espforge_doctor`. Each tool result carries the envelope as text; schema-1
failures set `isError: true`.

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  | espforge mcp
```

## Workspace

| Crate | Purpose |
|---|---|
| `crates/espforge-core` | Compiler layers L0–L3: flat board model, hand-written ESPF/KDL/template scanners, baked catalogue, lowering, direct emission, project I/O and overlays |
| `crates/espforge-pkg` | Driver package fetch/archive trust (only crate with network/archive dependencies) |
| `crates/espforge` | Command-line binary (`examples`, `new`, `check`, `gen`, `build`, `driver`, `doctor`, `mcp`) |
| `crates/espforge-runtime` | `no_std` runtime and bus/service adapters used by generated projects |
| `crates/espforge-drivers` | Target-side bundled driver modules |
| `xtask` | Developer gates: layers, CI, compatibility harness |

## Documentation

- [docs/001-basics.md](docs/001-basics.md) — first project, commands, app file, overlays
- [docs/002-external-driver-manifest.md](docs/002-external-driver-manifest.md) — writing `.kdl` driver manifests
- [docs/003-espf-file-format.md](docs/003-espf-file-format.md) — the `.espf` file grammar
- [docs/rewrite/architecture.md](docs/rewrite/architecture.md) — layers, data model, adding drivers/peripherals
- [docs/rewrite/compatibility.md](docs/rewrite/compatibility.md) — compatibility contract and intentional differences
- [docs/rewrite/cutover.md](docs/rewrite/cutover.md) — cutover checklist and measured results
- [CHANGELOG.md](CHANGELOG.md) — release notes

## Development checks

Run the full workspace gate:

```sh
cargo xtask ci
cargo xtask layers
cargo xtask compat verify --bin target/debug/espforge
cargo test -p espforge --test golden_projects -- --ignored
```

`golden_projects` is the CI compile gate: it generates every declared example
cell and compiles each one whose target is installed (the CI workflow installs
`riscv32imc-unknown-none-elf`; missing targets are skipped and named). The
compatibility harness uses the old oracle binary from
`/tmp/espforge-old-target/debug/espforge` by default (`--old-bin` overrides
it).
