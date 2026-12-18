# Cutover checklist and measured results

Status: Phase 8 complete on the root workspace. `old/` remains untouched as a
read-only reference; its removal or archival is a separate user decision.

## 1. Cutover checklist

All items come from `plan-radical-rewrite.md` section 9 and were verified on
the root workspace.

- [x] Root workspace builds with five product crates (`espforge-core`,
  `espforge-pkg`, `espforge`, `espforge-runtime`, `espforge-drivers`) plus
  dev-only `xtask`; `old/` is excluded and unused by the build.
- [x] `cargo xtask layers` and `cargo xtask ci` pass.
- [x] Production dependencies stay inside the section 4 budget. The banned
  crates (`syn`, `quote`, `proc-macro2`, `prettyplease`, `winnow`, `kdl`,
  `toml`, `linkme`, `anyhow`, `include_dir`, production `serde`/`serde_json`)
  are rejected by `xtask layers`. `espforge-core` uses only `semver`,
  `annotate-snippets`, `sha2`, `toml_edit`; only `espforge-pkg` links `ureq`,
  `flate2`, `tar`.
- [x] `L0`-`L2` contain no `std::fs`/`std::process`/`std::env`/`std::net`, no
  mirror graph, no `Box<dyn>`, `linkme`, `FilePlan` or `EmitPlan`.
- [x] Bundled KDL under `crates/espforge-core/data/` is baked into const tables
  by `build.rs`; `check`/`gen` do not parse bundled KDL at runtime. Chips are
  validated against `esp-metadata-generated` at build time only.
- [x] All 34 examples, 18 bundled manifests, external fixtures, negative cases,
  CLI transcripts and schema-1 JSON fixtures match the old oracle (see
  section 2).
- [x] Generated projects compile across installed chip/runtime cells; generated
  Rust has no `unsafe` or `clone_unchecked`; generated `build.rs` is trimmed to
  the linker line (see section 3).
- [x] Runtime/drivers host and DST tests pass; removed dead/duplicate APIs are
  listed in `CHANGELOG.md` and `docs/rewrite/compatibility.md`.
- [x] Performance and line-count measurements recorded (sections 4 and 5).
- [x] `README.md`, `docs/001`-`003`, `docs/rewrite/architecture.md`,
  `docs/rewrite/compatibility.md`, `CHANGELOG.md` and `AGENTS.md` are updated.
- [x] Version stays `0.9.7`; `.github/workflows/` untouched;
  `git diff -- old .github/workflows` is empty.
- [x] Intentional differences are listed in `docs/rewrite/compatibility.md`.

## 2. Compatibility results

Commands run from the workspace root:

```sh
cargo xtask ci
cargo xtask compat verify --bin target/debug/espforge
```

- `cargo xtask ci`: format, clippy `-D warnings`, all workspace tests
  (including `xtask layers` and the generation/JSON/CLI suites) pass.
- `cargo xtask compat verify --bin target/debug/espforge`: 109/109 cases match
  the captured old-oracle corpus (34 examples check+gen, external fixture
  driver/peripheral cases, 17 negative cases, 15 CLI transcripts).
- One approved difference: `negative/bad_manifest_kdl`. The hand-written KDL
  reader reports 2 errors where the old `kdl` crate's recovery reported 8.
  The message, exit code and user-facing text are the same. The allow-list
  entry and rationale are in `xtask/src/compat.rs` and
  `docs/rewrite/compatibility.md` section 8.

## 3. Compile matrix

Command:

```sh
cargo test -p espforge --test golden_projects -- --ignored
```

Result on this host (installed targets: `riscv32imc-unknown-none-elf`,
`riscv32imac-unknown-none-elf`, `riscv32imafc-unknown-none-elf`):

- `every_generated_project_compiles`: 33 generated projects compiled, 28
  skipped because `xtensa-esp32s3-none-elf` is not installed. Skipped cells:
  all 28 `esp32s3` cells across the 34 examples.
- `external_peripheral_package_compiles`: passed.
- Total: 2 passed, 0 failed (about 22 minutes on aarch64 host).
- The non-ignored `every_declared_cell_generates_a_valid_project` covers all
  61 declared example cells (generate + file-set/JSON check + `check`).

## 4. Performance measurements

Method: debug binaries for both implementations (`old` oracle built with
`CARGO_TARGET_DIR=/tmp/espforge-old-target cargo build --locked
--manifest-path old/Cargo.toml -p espforge`; new at `target/debug/espforge`),
same host, warm cache, median of 10 runs, stdout/stderr discarded, run from
the workspace root. Only these measured numbers are reported.

| Command | Example | Old median | New median |
|---|---|---|---|
| `--version` (startup) | — | 7.03 ms | 7.25 ms |
| `check` | `01.Basics/helloworld` | 3000.65 ms | 12.26 ms |
| `gen` | `01.Basics/helloworld` | 2951.27 ms | 14.19 ms |
| `check` | `01.Basics/blink` | 2977.33 ms | 13.85 ms |
| `gen` | `01.Basics/blink` | 2944.81 ms | 16.04 ms |
| `check` | `04.Communication/i2c_multi` | 2972.79 ms | 15.12 ms |
| `gen` | `04.Communication/i2c_multi` | 2974.22 ms | 18.39 ms |
| `check` | `05.Networking/wifi_station` | 2963.28 ms | 13.40 ms |
| `gen` | `05.Networking/wifi_station` | 2975.22 ms | 17.52 ms |

Both binaries exit 0 in every run. The old debug binary spends about 3 s per
check/gen; the new binary does not parse bundled KDL at runtime.

## 5. Line-count comparison

Production `.rs` files under `src/` only (tests excluded):

| Workspace | Lines |
|---|---|
| New product crates (`espforge-core`, `espforge-pkg`, `espforge`, `espforge-runtime`, `espforge-drivers`) | 47,914 |
| New `xtask` (dev-only) | 1,783 |
| Old compiler/product crates (`espf`, `espforge`, `espforge-core`, `espforge-diagnostics`, `espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, `espforge-pkg`, `espforge-examples`, `espforge-runtime`, `espforge-drivers`) | 58,967 |

The new compiler crate `espforge-core/src` measures 37,340 lines, down from
45,932 lines across the old compiler crates (`espf`, `espforge-core`,
`espforge-diagnostics`, `espforge-ir`, `espforge-schema`,
`espforge-elements`, `espforge-emit`).
