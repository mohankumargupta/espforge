# Compatibility contract (rewrite phase 0)

This file freezes what the radical rewrite must preserve and what it may change.
The source of truth for the plan is `plan-radical-rewrite.md` section 2; the
reference snapshot lives in `docs/rewrite/reference/` (copied from `old/` at
phase 0, which is read-only from then on).

## 1. Reference snapshot

- `docs/rewrite/reference/001-basics.md`, `002-external-driver-manifest.md`,
  `003-espf-file-format.md`, `README.md`, `schema-1.json`: copies of the old
  user-facing docs and JSON schema fixture.
- `docs/rewrite/reference/diagnostic-codes.md`: every `E####` code found in the
  old crates.
- `old/` stays byte-identical (`git diff -- old` empty). Nothing writes under
  it. The old oracle binary is built outside the tree:

```sh
CARGO_TARGET_DIR=/tmp/espforge-old-target \
    cargo build --locked --manifest-path old/Cargo.toml -p espforge
```

## 2. Must stay identical

| Surface | Contract |
|---|---|
| `.espf` input | Grammar from `003-espf-file-format.md`: four required sections, self-closing tags, multiline tags, block comments, inline `//` comments, `key="v"`, `key+="v"`, `a.b="v"`, `env:NAME` substitutions, `$id` references. |
| Driver manifests | KDL v2 features: `format_version 2`, v1 rejection, `bus`, `transport`, `pin`, `attr` kinds, `compose`, `dependency` sources/features/exclusive modes, `codegen` type/constructor/endpoint/maps/steps/fallible/rebind/awaits/feature, `example`, `see_also`, `summary`, `description`, `category`. |
| External peripherals | `peripherals.kdl`-style external manifest support and local `drivers/*.kdl` loading. |
| Generated files and paths | `Cargo.toml`, `build.rs`, `README.txt`, `rust-toolchain.toml`, `.cargo/config.toml`, `.cargo/esp-config.toml`, `src/lib.rs`, `src/generated.rs`, `src/bin/main.rs`, copied `src/app.rs`, `.espforge/source.espf.txt`, optional `diagram.json`, `wokwi.toml`, `partitions.csv`, plus custom assets (`chip.json`, `chip.wasm`, `chip/`). Stale optional outputs are pruned on write. |
| Generated API | `Context`, `Devices`, `Services`, `device!`, `component!` alias, `service!`, `signal!`, `ctx.ota`, `ctx.logger`, `ctx.delay`, boot/deferred `init()`, async mutex guards, service config/storage types, `DeviceError`. |
| Generated code semantics | Same hardware setup, peripheral/slot allocation, bus sharing, dependency features, Cargo features, Wokwi placeholder expansion, overlay precedence, stale optional output pruning. |
| CLI | Commands `examples`, `new`, `check`, `gen`, `build`, `driver add|list|update|remove|verify`, `doctor`. Flags: `--example`, `--chip`, `--runtime`, `--name`, `--console`, `--option`, `--defaults`, `-D/--driver-dir`, `--out/-o`, `--release`, `--runtime-path`, `--format json`, `--list/-l` (examples), `driver add` flags (`--local`, `--yes`, `--sha256`, `--rev`, `--registry`, `--allow-local-source`, `--dry-run`, `--version`), `driver remove --prune-cache`, `driver verify --refresh`, `driver update --allow-local-source`. Exit codes: `0` success, `1` user input, `2` internal/IO. `note:` / `warning:` reporting. |
| JSON output | `schema: 1` envelopes for `check`, `gen`, `build`, `examples`, `doctor`, failures (`ok: false`, `error` or `diagnostics`) and `cancelled`. Diagnostics have `code`, `severity`, `message`, `labels` (`span.start`/`end` byte offsets, `message`), `help`, `suggestions`. `files` entries have `path` and `sha256`. Pinned by `docs/rewrite/reference/schema-1.json`. |
| Diagnostics | All codes `E0101`..`E1301` (and warning codes), severities, byte spans, pinned messages and ordering in the old diagnostic corpus. |
| Driver lock / packaging | `.espforge/drivers.lock` read/write/verification, `.espforge` cache, local/archive/git/registry sources, offline `check`/`gen`/`build`. |
| Examples | 34 examples under six categories (`01.Basics`, `02.Digital`, `03.Analog`, `04.Communication`, `05.Networking`, `06.Displays`), same keys/categories/names/titles/chips/runtimes/files metadata. |
| Catalogue | 11 chips (`esp32`, `esp32c2`, `esp32c3`, `esp32c5`, `esp32c6`, `esp32c61`, `esp32h2`, `esp32p4`, `esp32s2`, `esp32s3`, `esp32s31`), 18 bundled driver manifests (`ads111x`, `adxl345`, `bme680`, `dht22`, `hx711`, `ili9341`, `mhz19b`, `pulse_counter`, `pwm_led`, `rmt_rx`, `rmt_tx`, `rotary_encoder`, `scd4x`, `sht31`, `sht4x`, `ssd1306`, `tm1637`, `ws2812_rmt`), schema/services/peripherals KDL. |
| Target leaves | `espforge-runtime` and `espforge-drivers` public APIs and Cargo features used by generated projects. |
| CI / packaging constraints | Package name stays `espforge`, version stays `0.9.7`, `.github/workflows/` untouched, ignored test target `espforge` `golden_projects` stays resolvable. Root `Cargo.toml` excludes `old`. |

## 3. Intentional changes

1. Internal architecture is replaced wholesale. Old crates `espf`,
   `espforge-diagnostics`, `espforge-ir`, `espforge-schema`,
   `espforge-elements`, `espforge-emit`, `espforge-core`,
   `espforge-examples` are replaced by the new root workspace: five product
   crates (`espforge-core`, `espforge-pkg`, `espforge`, `espforge-runtime`,
   `espforge-drivers`) plus dev-only `xtask`.
2. Generated text formatting may differ because emission is a direct
   `fmt::Write` writer, not `quote! -> syn -> prettyplease`. Generated code
   stays valid Rust with the same public API and semantics. Old byte-exact
   goldens are reference-only; new goldens are approved once in Phase 4/8.
3. Generated `build.rs` is trimmed to `cargo:rustc-link-arg=-Tlinkall.x` and
   any proven minimal line. Friendly linker/PATH checks move to
   `espforge build` and `espforge doctor`.
4. Bundled KDL is never parsed at runtime: `data/*.kdl` stay authoring inputs
   compiled to `const` tables by `espforge-core/build.rs`.
5. Dead/duplicate runtime helpers may be removed (`Wifi`,
   `NetworkInterface`, duplicate DNS/URL/TLS helpers) only after an API audit;
   every removed public API is listed in the rewrite report/CHANGELOG.
6. Package manager errors move from `Result<_, String>` to a concrete enum;
   user-visible strings stay the same where tests pin them.
7. Production dependencies are trimmed to the section 4 budget. Notably
   `anyhow`, `serde`/`serde_json`, `kdl`, `winnow`, `syn`, `quote`,
   `proc-macro2`, `prettyplease`, `linkme`, `include_dir` and the `toml` crate
   are banned from production graphs.

## 4. Dependency budget and layer rules

Workspace: `crates/espforge-core`, `crates/espforge-pkg`, `crates/espforge`,
`crates/espforge-runtime`, `crates/espforge-drivers`, `xtask` (dev-only).

| Scope | Production | Build | Dev |
|---|---|---|---|
| `espforge-core` | `semver`, `annotate-snippets`, `sha2`, `toml_edit` | `esp-metadata-generated` | `proptest`, `tempfile`, `serde_json` |
| `espforge-pkg` | `espforge-core`, `ureq`, `flate2`, `tar`, `sha2` | — | `tempfile`, `proptest` |
| `espforge` | `espforge-core`, `espforge-pkg`, `clap`, `cliclack` | — | `tempfile`, `serde_json` |
| `espforge-runtime` / `espforge-drivers` | target deps; never compiler crates or the banned list | — | `tempfile`, `proptest` |
| `xtask` | — | — | — |

Layer rules enforced by `cargo xtask layers`:

| Layer | May use | Must not use |
|---|---|---|
| `l0` | std/core collections, fmt; `crate::l0` | any other layer, external crate, `std::{fs,process,env,net,io,path}` |
| `l1` | `l0`; `semver` (L1/L2), `annotate-snippets` only in `l1/diag_render` | higher layers, `std::{fs,process,env,net,path}`, banned crates |
| `l2` | `l0`, `l1`, `semver` | higher layers, I/O/process/env/net, `serde*`, `toml*`, `sha2`, `esp-metadata-generated`, `clap`, `ureq`, `flate2`, `tar` |
| `l3` | `l0`–`l2`, std I/O, `sha2`, `toml_edit`, generated examples table | `ureq`/`flate2`/`tar`, `espforge-pkg`, `clap`, production `serde*` |
| `espforge` (L4) | `espforge-core` L3 API, `espforge-pkg`, `clap`, `cliclack` | `espforge_core::l0|l1|l2`, compiler internals |
| `espforge-pkg` | `espforge-core` public types, `ureq`, `flate2`, `tar`, `sha2` | CLI, runtime, drivers |
| target leaves | their own target deps | compiler crates |

`cargo test --workspace` runs the layer check through `xtask`'s unit test.

## 5. Compatibility harness

`cargo xtask compat` runs one corpus over two binaries:

```sh
# Capture expected transcripts from the old oracle (writes compat/expected/):
cargo xtask compat capture
# Compare a candidate new binary against the captured corpus:
cargo xtask compat verify --bin target/debug/espforge
```

- Each case runs in a fresh temp work directory; the spec writes nothing under
  `old/` and refuses any binary that resolves inside `old/`.
- Normalisation: work directory path becomes `<WORK>`, 64-hex SHA-256 digests
  become `<SHA256>` (file paths, project identity, diagnostics and ordering
  stay comparable), CRLF becomes LF.
- Captured cases (`compat/corpus.txt`, one file per case under
  `compat/expected/`):
  - 34 examples × (`check --example KEY --format json`, `gen --example KEY
    --out WORK/out --format json`),
  - external fixture projects (`local-driver` check/gen, `local-peripheral`
    check) and fixture manifests/peripherals/drivers validation via
    `driver add --dry-run --local`,
  - 17 negative cases (malformed ESPF, unknown chip/tag/example, pin conflict,
    bad required attrs, substitutions, I/O, options, KDL/v1 manifest,
    missing app/file),
  - 15 CLI transcripts (version, help, no-command, examples human/list/json,
    human and JSON check/gen, option/chip overrides, driver list, usage
    errors).
- In-memory parity (diagnostic codes/spans/messages/order) and compile cells
  are added in Phases 2–8 on top of the same corpus.

## 6. Phase gates

Every phase gate runs:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # includes xtask layers test
cargo xtask layers
cargo xtask ci
```

Phase 0 exit gate: empty workspace builds, `cargo xtask layers` and
`cargo xtask ci` pass, corpus captured from the old oracle, `old/` unchanged,
`.github/workflows/` unchanged, version `0.9.7`.

## 7. Phase 4 approved formatting differences

L2 emits base files directly with `fmt::Write`, so generated Rust differs from
the old `quote! -> prettyplease` layout. Approved differences:

- Generated Rust is compact: struct fields, constructor calls, `.map_err`
  chains and `then` steps are on one line instead of prettyplease's wrapped
  form. API names, types, argument order and semantics are unchanged.
- `src/lib.rs` and `src/bin/main.rs` keep the old public API and statements;
  only whitespace and line breaks differ.
- `.cargo/config.toml` writes `[target.<triple>]` directly; `Cargo.toml` data
  matches the old dependency order/features. `build.rs` stays the trimmed
  linker line.
- New goldens live in `crates/espforge-core/tests/golden/` for `helloworld`,
  `blink`, `i2c_multi`, `uart_example`, `spi_example`, `wifi_station`,
  `ota_update` and `ssd1306`. They are pinned from this phase onward.

## 8. Phase 8 approved difference: KDL error recovery

For the malformed manifest case `negative/bad_manifest_kdl`, the hand-written
KDL reader reports 2 diagnostics where the old `kdl` crate's recovery reported
8 (one per malformed token). The reported error message, spans for the bad
node name/unclosed child block, exit code and user-facing text are equivalent.
This difference is approved in `xtask/src/compat.rs` (`approved_difference`)
and is the only non-matching corpus case out of 109.

## 9. Phase 9 addition: `espforge mcp`

The optional stretch added the `espforge mcp` subcommand: a stdio JSON-RPC 2.0
server with four tools (`espforge_examples`, `espforge_check`,
`espforge_generate`, `espforge_doctor`) that return the existing schema-1
envelopes. It is a new surface only; no existing command, flag, envelope,
output file or production dependency changes. `cli/help` and `cli/no-command`
gain one `mcp` line; this is approved in `xtask/src/compat.rs`
(`approved_difference`) by comparing the transcripts after removing that line.
