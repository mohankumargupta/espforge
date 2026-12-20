# xtask

Developer-only task runner for the espforge workspace. It has zero runtime
dependencies and is not published. You run it with `cargo xtask <command>`.

## Commands

- `cargo xtask layers` — check layer imports, forbidden crates and manifest
  dependency rules. Prints `layers: ok` or a list of violations.
- `cargo xtask ci` — run `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, then `layers`. Stops at the first failure.
- `cargo xtask` or `cargo xtask --help` — print usage.

The `justfile` calls `cargo xtask layers` from `check-fast` and `check-full`.

## Reading order

1. `src/main.rs` — argument dispatch and the `ci` sequence.
2. `src/layers.rs` — read in this order:
   - `workspace_root` — finds the workspace root from the crate directory.
   - `run` — runs the checks and prints violations.
   - `check_workspace` — the main walk over `espforge-core/src/l0..l3`, the CLI
     sources and the crate manifests.
   - `check_layer_source` and `check_use_statement` — the per-file import rules.
   - `check_crate_source` — rules for the other product crates.
   - `parse_manifest`, `check_manifests` — dependency budget checks on
     `Cargo.toml` files.
   - `strip_noise`, `tokens` — simple tokenizer that removes comments and
     strings before import scanning.
3. `mod tests` at the bottom of `src/layers.rs` — examples of violations and
   allowed imports.

## What the layer check enforces

- Core layers point one way only: `l0 -> l1 -> l2 -> l3`.
- `l0` has no external crates and no I/O.
- Forbidden crates never enter a production dependency graph: `syn`, `quote`,
  `proc-macro2`, `prettyplease`, `winnow`, `kdl`, `toml`, `linkme`, `anyhow`,
  `include_dir`, `serde`, `serde_json`.
- `l2/emit/` never references `Schema`.
- L4 (`crates/espforge`) uses only the L3 API, package crate, `clap` and
  `cliclack`.
- Dependency rules per manifest, including that the runtime and driver leaf
  crates do not depend on compiler crates.

See `docs/architecture.md` for the layer table and crate boundaries.

## Tests

The layer checker has unit tests inside `src/layers.rs`.

Run:

```text
cargo test -p xtask
cargo xtask layers
```

## Changing the rules

Change the rule data near the top of `src/layers.rs` (`BANNED`,
`KNOWN_EXTERNALS`, layer module list) and the checks in `check_layer_source`,
`check_crate_source` or `check_manifests`. Add a unit test for the new rule.
Keep `docs/architecture.md` in sync when a rule changes.
