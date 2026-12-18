# Rewrite cleanup plan

This plan removes obsolete rewrite files, golden snapshots, the compatibility harness, and the manual CI workflow. It also consolidates the driver manifests and rewrites the tests that currently depend on the removed `old/` tree.

It supersedes the earlier `improve-drivers-goldens.md` draft and corrects the issues found in review.

## Guardrails

Do not break these rules while executing the plan:

1. **Do not bump the workspace version.** Keep `Cargo.toml` at `0.9.10`. Update stale test expectations to `0.9.10`; do not change the version to `0.9.7`.
2. **Do not edit the root `README.md`.** Leave it byte-for-byte unchanged.
3. Do not change `.github/workflows/release.yml`.
4. Do not delete `crates/espforge-core/data/chips.kdl`, `espf.schema.kdl`, `peripherals.kdl`, or `services.schema.kdl`.
5. Do not delete the generated-project compile gate. Keep it under the name `compile_examples`.
6. Do not delete `crates/espforge/tests/offline_generation.rs` without keeping its unique checks. This plan keeps and rewrites it.

## Key decisions

### Manifests stay inside `espforge-core`

Do **not** move manifests to `crates/espforge-drivers/manifests/`.

`crates/espforge-core/build.rs` compiles the bundled manifests into the compiler. Cargo packages do not include files outside the package directory. If `build.rs` reads `../espforge-drivers/manifests`, a packaged or published `espforge-core` crate will fail because those files are absent.

Keep the bundled manifests under `crates/espforge-core/data/manifests/`. This keeps `espforge-core` self-contained and keeps all build-time compiler data in `crates/espforge-core/data/`.

### Golden snapshots are removed; compile coverage stays

- Delete the 8 byte-comparison snapshot directories under `crates/espforge-core/tests/golden/`.
- Delete the golden test in `crates/espforge-core/tests/l2_emit.rs`.
- Keep the fast generated-file check by moving it to `crates/espforge/tests/examples.rs`.
- Keep the ignored compile tests by renaming `crates/espforge/tests/golden_projects.rs` to `crates/espforge/tests/compile_examples.rs`.

### `offline_generation.rs` stays

Keep `crates/espforge/tests/offline_generation.rs` and rewrite it with synthesized fixtures. It covers behavior that other tests do not cover end to end:

- `espforge gen` succeeds with dead proxy variables.
- A custom peripheral package and its companion driver are recorded in `.espforge/drivers.lock`.
- The lock stays beside the spec and stays unchanged after deleting and regenerating the output directory.

### CI workflow

Delete `.github/workflows/ci.yml` as decided. Keep `.github/workflows/release.yml`. Move the compile gate command into `justfile` so local gates still run it.

---

## Phase 0: Baseline and preflight

### Work items

- [ ] Confirm the current file counts:
  - 18 manifests in `crates/espforge-core/data/manifests/`.
  - 4 manifests in `crates/espforge-core/data/`: `bh1750.kdl`, `ds3231.kdl`, `nxp74hc595.kdl`, `sgp30.kdl`.
  - 3 dummy fixture manifests in `crates/espforge-core/data/`: `accel.kdl`, `fx_link.kdl`, `fx_link_sensor.kdl`.
  - 8 golden snapshot directories in `crates/espforge-core/tests/golden/`.
- [ ] Confirm `old/` does not exist. Treat deletion of `old/` as a no-op; the real work is removing references to it.
- [ ] Record the baseline test result with `cargo test --workspace`. Expect failures from stale `0.9.7` expectations and missing `old/testing/fixtures`, but do not fix them in this phase.
- [ ] Confirm there is no active `README.md` edit in the working tree.
- [ ] Create a working branch or commit checkpoint before making changes.

---

## Phase 1: Consolidate the bundled manifests

### Goal

All bundled manifests live in one directory inside `espforge-core/data/`. The schema catalogue includes all 22 manifests. The dummy fixture manifests are removed from production data.

### Work items

- [ ] Move these 4 files from `crates/espforge-core/data/` into `crates/espforge-core/data/manifests/`:
  - `bh1750.kdl`
  - `ds3231.kdl`
  - `nxp74hc595.kdl`
  - `sgp30.kdl`
- [ ] Update the top comments in those 4 files so they no longer call themselves external fixture manifests. Describe them as bundled manifests backed by published crates.
- [ ] Delete these 3 dummy fixture manifests from `crates/espforge-core/data/`:
  - `accel.kdl`
  - `fx_link.kdl`
  - `fx_link_sensor.kdl`
- [ ] Confirm `crates/espforge-core/data/` now contains only:
  - `chips.kdl`
  - `espf.schema.kdl`
  - `peripherals.kdl`
  - `services.schema.kdl`
  - the `manifests/` directory with all 22 manifests
- [ ] Update `crates/espforge-core/build.rs`:
  - Extend the `ORDER` constant from 18 to all 22 manifest names. Append the 4 new names in a stable, chosen order.
  - Keep sorting deterministic: sort by `ORDER` index first, then by file stem alphabetically for any future manifest not in `ORDER`.
  - Keep the existing `cargo:rerun-if-changed=data` directive; it already covers `data/manifests/`.
- [ ] Update `crates/espforge-core/tests/l1_catalogue.rs`:
  - Change the `devices` count from `20` to `24` (`led`, `button`, and 22 manifests).
- [ ] Update `crates/espforge-core/tests/l1_parse.rs`:
  - Add `bh1750`, `ds3231`, `nxp74hc595`, and `sgp30` to `MANIFESTS`.
  - Replace the `include_str!` references to `../data/accel.kdl`, `../data/fx_link.kdl`, and `../data/fx_link_sensor.kdl` in `external_fixture_packages_compose` with inline raw-string constants containing the same KDL.
  - Keep the compose assertions for `fx_accel`, `fx_link`, and `fx_link_sensor`.
- [ ] Update `crates/espforge-drivers/src/lib.rs`:
  - Make `TAGS` list all 22 bundled tags in the same order as `build.rs` `ORDER`.
  - Add the missing `rmt_tx` and `rmt_rx` tags as well as the 4 new tags.
  - Update the manifest-only doc comment to list every manifest-only tag, including the 4 new manifests and the 2 RMT tags.
- [ ] Search for any other hard-coded counts or tag lists that assume 18 manifests or 20 devices, and update them.

### Acceptance

- `cargo check --workspace` passes.
- `cargo test -p espforge-core --test l1_catalogue --test l1_parse` passes.
- No file references `accel.kdl`, `fx_link.kdl`, or `fx_link_sensor.kdl` under `crates/espforge-core/data/`.

---

## Phase 2: Replace fixture-dependent tests

### Goal

No active test reads `old/testing/fixtures`. All fixtures are synthesized inside temporary directories. The compile gate and the offline/lock checks remain.

### Work items

#### 2.1 Rewrite `crates/espforge/tests/offline_generation.rs`

- [ ] Remove every reference to `old/testing/fixtures`.
- [ ] Add `stage_local_driver(root)`:
  - Create `drivers/` with a valid v2 driver manifest for `fx_accel`.
  - Create a minimal dummy crate at `fx-accel-driver/` with the library type used by the manifest.
  - Create `project.espf` using the fixture driver.
  - Create `src/app.rs` with minimal `setup` and `forever` functions.
- [ ] Add `stage_external_peripheral(root)`:
  - Create `drivers/fx_link.kdl` with the custom peripheral declaration.
  - Create `drivers/fx_link_sensor.kdl` with the companion driver.
  - Create a minimal dummy `fx-link-crate/` with the types used by both manifests.
  - Create `project.espf` and `src/app.rs`.
- [ ] Keep `generate_offline(root, out)` using dead proxy values and the `espforge` binary.
- [ ] Keep the assertions in `generation_does_not_touch_the_network`:
  - Generated file contains `FxAccel`.
  - `.espforge/drivers.lock` exists beside the spec, with `"version": 2`.
  - No lock is written under the output directory.
  - Deleting the output and regenerating keeps the lock unchanged.
- [ ] Keep the assertions in `external_peripheral_package_generates_offline`:
  - Generated file contains `FxLinkSensor`.
  - Generated Cargo manifest contains `espforge-fixture-fx-link`.
  - Lock contains both `fx_link` and `fx_link_sensor`.
  - Deleting the output and regenerating keeps the lock unchanged.
- [ ] Keep the file-level doc comment accurate: `check`/`gen`/`build` are offline, and the lock lives beside the spec.

#### 2.2 Replace `crates/espforge/tests/golden_projects.rs`

- [ ] Move `every_declared_cell_generates_a_valid_project` from `golden_projects.rs` to `crates/espforge/tests/examples.rs`.
  - Move the supporting code it needs: `BASE_FILES`, `Cell`, `runtime_from`, `declared_cells`, `generate_cell`, and `check_files`.
  - Keep the assertion that there are 61 declared example cells.
  - Keep the JSON validity check and file-set check.
- [ ] Rename `crates/espforge/tests/golden_projects.rs` to `crates/espforge/tests/compile_examples.rs`.
- [ ] In `compile_examples.rs`, keep only:
  - `every_generated_project_compiles`
  - `external_peripheral_package_compiles`
  - The helpers they need.
- [ ] Change the compile target directory from `target/golden-check` to `target/compile-check`.
- [ ] Rewrite `external_peripheral_package_compiles` to synthesize its fixtures in a temporary directory instead of reading `old/testing/fixtures`.
  - Use a local runtime path, as the current test does.
  - Make the dummy crate compile for the generated target.
  - Keep the missing-target skip behavior and the assertion that the generated project compiles.
- [ ] Update the file-level doc comment so it no longer says the name stays `golden_projects` for CI.
- [ ] Update `crates/espforge/tests/l2_emit.rs`:
  - Replace the stale `0.9.7` expectations with `0.9.10`.
- [ ] Update `crates/espforge/tests/cli_transcripts.rs`:
  - Replace `espforge 0.9.7` with `espforge 0.9.10`.
- [ ] Remove unused imports and helpers left behind by the move.

### Acceptance

- `cargo test -p espforge --test offline_generation` passes.
- `cargo test -p espforge --test examples` passes.
- `cargo test -p espforge --test compile_examples` passes for the fast test.
- `cargo test -p espforge --test compile_examples -- --ignored` compiles available targets or reports skipped targets.
- `rg "old/testing" crates/` returns no matches.

---

## Phase 3: Remove golden snapshots and the manual CI workflow

### Work items

- [ ] Delete `crates/espforge-core/tests/golden/` including all 8 snapshot directories.
- [ ] In `crates/espforge-core/tests/l2_emit.rs`:
  - Remove `GOLDEN_CASES`.
  - Remove `golden_root()`.
  - Remove `goldens_match_approved_outputs()`.
  - Remove imports and helpers used only by the golden test.
- [ ] Delete `.github/workflows/ci.yml`.
- [ ] Leave `.github/workflows/release.yml` unchanged.
- [ ] Update `justfile`:
  - In `check-full`, replace `cargo test -p espforge --test golden_projects -- --ignored` with `cargo test -p espforge --test compile_examples -- --ignored`.
  - In `gates`, make the same replacement.
  - Remove the stale comment that says `AGENTS.md` forbids editing `.github/workflows` and that the workflow stays the release-day one.
  - Update the comment above `check-full` to describe the local gate accurately.
- [ ] Search for `golden_projects` in active files and update every reference to `compile_examples`.
- [ ] Search for `golden-check` and update it to `compile-check`.

### Acceptance

- `crates/espforge-core/tests/golden/` does not exist.
- `.github/workflows/ci.yml` does not exist.
- `.github/workflows/release.yml` is unchanged.
- `cargo test -p espforge-core --test l2_emit` passes.
- `just --dry-run check-full` lists the compile_examples gate.

---

## Phase 4: Remove compatibility harness and rewrite remnants

### Goal

Remove obsolete comparison tooling and scratch files, port any missing negative coverage first, and leave active documentation with no references to removed paths or commands.

### Work items

#### 4.1 Port negative coverage before deleting `compat/`

Create a coverage mapping for all 17 cases under `compat/expected/negative/`:

- `bad_i2c_address`
- `bad_manifest_kdl`
- `bad_option`
- `duplicate_id`
- `invalid_runtime`
- `missing_app`
- `missing_file`
- `missing_required_attr`
- `missing_section`
- `no_sections`
- `pin_conflict`
- `unclosed_tag`
- `undefined_substitution`
- `unknown_chip`
- `unknown_device`
- `unknown_example`
- `v1_manifest`

For each case:

- [ ] Find an existing test that checks the same behavior and error class.
- [ ] If no test exists, add one to `crates/espforge/tests/cli_transcripts.rs` or `crates/espforge/tests/json_output.rs`.
- [ ] Prefer the real CLI binary and JSON output when the old case checked the CLI surface.
- [ ] Do not delete `compat/` until every case has a test or a documented reason it is no longer meaningful.

#### 4.2 Delete compatibility files

- [ ] Delete `compat/`.
- [ ] Delete `xtask/src/compat.rs`.
- [ ] Update `xtask/src/main.rs`:
  - Remove `mod compat;`.
  - Remove the `"compat"` match arm.
  - Remove the `compat` line from `--help`.
  - Remove the `compat capture` / `compat verify` note from the top doc comment.

#### 4.3 Remove root scratch files

- [ ] Delete:
  - `plan-radical-rewrite.md`
  - `radical-rewrite.md`
  - `radical-rewrite-2.md`
  - `radical-rewrite-3.md`
  - `radical-rewrite-4.md`
  - `README-new.md`
  - `improve-drivers-goldens.md` after this `rewrite.md` is committed or accepted
- [ ] Leave the root `README.md` unchanged.

#### 4.4 Move and clean rewrite documentation

- [ ] Move `docs/rewrite/architecture.md` to `docs/architecture.md`.
- [ ] In the moved `docs/architecture.md`:
  - Update the workspace map to show manifests under `crates/espforge-core/data/manifests/`.
  - Remove references to `old/`.
  - Remove `compat`, `cargo xtask compat`, `docs/rewrite/compatibility.md`, and `plan-radical-rewrite.md` references.
  - Remove references to `tests/golden` and `golden_projects`.
  - Update verification commands to use `compile_examples` and `just check-full`.
  - Remove duplicate or stale verification notes.
- [ ] Delete the remaining files under `docs/rewrite/`.
  - Note: this deletes `docs/rewrite/reference/README.md` as part of removing the obsolete directory. Confirm first if the `AGENTS.md` README rule is meant to cover README files outside the project root. The root `README.md` is not touched either way.

#### 4.5 Clean active documentation and manifests

- [ ] Update `docs/001-basics.md`:
  - Remove the stale `component!` alias mention.
  - Remove or replace the broken `../architecture/journey-blink.md` link.
  - Keep the valid `../README.md` link unmodified.
  - Keep the manifest path as `crates/espforge-core/data/manifests/`.
- [ ] Update `docs/002-external-driver-manifest.md`:
  - Remove the `cargo xtask compat` reference in §9.
  - Replace `crates/espforge/tests/golden_projects.rs` with `crates/espforge/tests/compile_examples.rs`.
  - Keep the reference to `offline_generation.rs`.
  - Keep the manifest path as `crates/espforge-core/data/manifests/`.
- [ ] Update `CHANGELOG.md`:
  - Remove links to `docs/rewrite/compatibility.md` and `docs/rewrite/cutover.md`.
  - Update `docs/rewrite/architecture.md` to `docs/architecture.md`.
  - Do not change the workspace version.
- [ ] Update `crates/espforge-core/src/lib.rs`:
  - Remove the `//! Phase 0 scaffold: the layers land phase by phase.` comment.
- [ ] Update `Cargo.toml`:
  - Remove `exclude = ["old"]`.
  - Do not change the workspace version `0.9.10`.

### Acceptance

- `compat/` and `xtask/src/compat.rs` do not exist.
- `docs/rewrite/` does not exist.
- `docs/architecture.md` exists and has no references to removed files or commands.
- No active file mentions `old/`, `cargo xtask compat`, `compat/`, `golden_projects`, or `docs/rewrite/`.
- `git diff -- README.md` is empty.

---

## Phase 5: Update tests and references for the final state

### Work items

- [ ] Run `rg "old/|old/testing|golden_projects|golden-check|xtask compat|docs/rewrite|compat/" crates xtask docs justfile Cargo.toml CHANGELOG.md`.
- [ ] Fix every remaining hit, except historical text that is intentionally kept in this `rewrite.md`.
- [ ] Run `rg "0\\.9\\.7" crates/ justfile Cargo.toml` and fix stale active test expectations.
- [ ] Confirm `Cargo.toml` still has `version = "0.9.10"` and the workspace crate version pins still say `0.9.10`.
- [ ] Confirm `crates/espforge-core/data/` has only the 4 core KDL files and the `manifests/` directory.
- [ ] Confirm `crates/espforge-core/data/manifests/` has exactly 22 `.kdl` files.
- [ ] Check `justfile` has no remaining `golden_projects` target.

---

## Phase 6: Verification

Run from the workspace root. Do not treat a skipped compile target as a pass without reading the output.

### Required checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p espforge --test compile_examples -- --ignored
cargo xtask ci
cargo xtask layers
just check-target
```

### Packaging check

This catches the original manifest-location problem:

```sh
cargo package --list -p espforge-core
```

Confirm the listed files include `data/manifests/*.kdl` for all 22 manifests.

Run a package build if the environment permits it:

```sh
cargo package --allow-dirty -p espforge-core
```

### Reference checks

```sh
rg "old/|old/testing|golden_projects|golden-check|xtask compat|docs/rewrite|compat/" crates xtask docs justfile Cargo.toml CHANGELOG.md
```

```sh
git diff -- README.md
git diff -- .github/workflows/release.yml
```

Both diffs must be empty.

### Final acceptance

- [ ] Workspace tests pass.
- [ ] Clippy passes with warnings denied.
- [ ] Layer check passes.
- [ ] `just check-target` passes for both cores and both runtime modes.
- [ ] Generated-project compile gate runs and reports which targets compiled or skipped.
- [ ] `cargo package --list -p espforge-core` includes all bundled manifests.
- [ ] Root `README.md` is unchanged.
- [ ] Workspace version is still `0.9.10`.
- [ ] No active references to `old/`, `compat/`, golden snapshots, or `xtask compat` remain.
