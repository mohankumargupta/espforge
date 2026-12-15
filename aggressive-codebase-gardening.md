# Aggressive Codebase Gardening

**Status:** G0 and the root-plan half of G1 landed 2026-12-09; `research/`
untriaged (§7)
**Baseline:** `espforge` workspace `0.9.4`, branch `dev`, 2026-12-09
**Rules (AGENTS.md):** never bump the `espforge` version; never change the
GitHub Actions CI. Nothing in this plan edits `version = "0.9.4"` or anything
under `.github/workflows/`, including the release step. Every gate below is a
local command, not a workflow.
**Sources:** `research/14-gardening-espforge-elements.txt`, `research/15-lints.txt`,
`research/16-coupling.md`, `research/16-drift-driver-manifest.md`,
`research/16-dynamic-vs-static-attrs.md`, `research/17-solidcraft.txt`,
`research/17-apply-solidcraft-principles.md`, `research/18-poteto.txt`,
`research/18-improve-codebase.md`, `research/10-brittle.md`,
`research/01-top-priorities.md`, `research/11-manifest-only-drivers.md`,
`research/12-*.md`, `research/06-multitransport.md`, `research/09-substitutions.md`.

---

## 0. Ground truth

Everything below was verified against the tree, not read off the research docs.
Several documents describe a codebase that no longer exists; the plan only
targets what is actually there.

| Fact | Evidence |
|---|---|
| 3,818 lines of stale root planning files (`driverfixes.md`, `drivergaps.md`, `driverglue.md`, `plandriverfixes.md`, `planremovev1manifest.md`, `planrmt.md`, `rmthello.md`, `rmtproblem.md`) | `wc -l *.md` |
| 4,786 lines under `research/`, most written against `0.9.3`/`0.9.4` | `wc -l research/*` |
| CI is manual-only and stays that way (AGENTS.md §2) | `.github/workflows/ci.yml:5-6` — `workflow_dispatch:` only, no `push`/`pull_request`; `release.yml` likewise untouchable |
| No `clippy.toml`, no `deny.toml`, no `rustfmt.toml`, no `[workspace.lints]`, no `xtask` | `ls`, `Cargo.toml` |
| `span_of` exists 4×, `hex_byte` 2× | `espforge-elements/src/attrs.rs:108`, `devices/mod.rs:30`, `services/mod.rs:35`, `services/wifi_station.rs:238`; `espforge-schema/src/lib.rs:1633`, `espforge-elements/src/dynamic_attrs.rs:107` |
| `pin_alias(...).leak()` still leaks on every manifest parse | `espforge-schema/src/driver.rs:2663` |
| Legacy macros are still emitted with the comment "Backward compatibility alias" | `espforge-emit/src/codegen/rust.rs:263` (`async_device!`), `:326` (`component!`) |
| 5 `espforge-elements` files contain `esp_hal` strings | `lower.rs`, `model.rs`, `schema.rs`, `raw_bus.rs`, `bus_emit.rs` |
| 8 bundled manifests hardcode `esp_hal::` paths | `sgp30`, `ds3231`, `bh1750`, `sht4x`, `sht31`, `mhz19b`, `bme680`, `ads111x` |
| `TlsClient`/`WssClient` still build `UnsecureProvider` unconditionally | `espforge-runtime/src/services/{https,wss}_client.rs` |
| `espforge check` stops before `generate_from_board` | doc comment at `espforge-core/src/project.rs:153-161` |
| `testing/justfile` still calls retired `espforge examples get` | `testing/justfile:47` |
| 58 golden projects, 31 examples, 17 bundled manifests, 137-line `compile_fail` suite | `find`/`wc` |
| Zero `TODO`/`FIXME` markers in Rust source | `rg` |

## 1. What is already landed — do not redo

`research/01-top-priorities.md`, `research/02-architecture-flaws.md`,
`research/01-statechart.md` and parts of `research/18-improve-codebase.md`
describe defects that were fixed. Treat these as narrative history, not work:

- Singleton `StaticCell` in bus constructors, `Option::take()` bus stealing,
  non-transactional `ResourceGraph`, unreserved system idents, `# components`
  section support, v1 driver manifests (`Format::V1`, `device_recipe`,
  `driver migrate`) — all gone from the tree. `espf/src/parser.rs:633` proves
  `# components` is rejected with a structural error; `CHANGELOG.md` records the
  v1 removal.
- `pin_caps.rs` is committed deliberately (host-side check, documented header),
  not drift to delete.
- `research/18-improve-codebase.md` §6.2 ("make `check` call
  `generate_from_board`") is still **real**, but the in-memory call exists only
  in `write_checked`. The doc comment at `project.rs:153` still promises the old
  behaviour.
- No version bump, ever (AGENTS.md). The version mismatch between
  `CHANGELOG.md` ("0.9.5 unreleased") and `Cargo.toml` (0.9.4) stays as-is.

---

## 2. Garden order

Deletion is only safe once a machine checks what deletion breaks, so the phases
are ordered by dependency, not by payoff:

```
G0  instrument (local gates + lints + shrink-only allowlist)
G1  paper pruning (3.8k root plans, research triage, docs consolidation)
G2  code deletion ledger (legacy aliases, leaks, duplicate helpers, dead glue)
G3  collapse split truths (one attribute validator, one chip registry)
G4  durability fixes (fail-closed TLS, UART timeouts, lockfile merge, stale build/)
G5  guards that keep it pruned (property, differential, mutation, boundary tests)
```

G1 can land before G0 — it touches no code. Everything after G0 needs the
gates.

---

## G0 — Instrument first

**Goal:** every deletion gets caught the same session it lands, on the machine
that made it. AGENTS.md §2 puts `.github/workflows/` off-limits, so the gate
moves into `justfile` and a local hook instead of into a trigger.

1. Do **not** touch `.github/workflows/ci.yml` or `release.yml` — no new
   triggers, no edited steps, no deleted comments. The manual workflow already
   runs `cargo test --workspace`, `cargo test -p espforge --test golden_projects
   -- --ignored` and `git diff --exit-code`; treat it as the release-day gate it
   is and reproduce it locally as `just check-full` (item 5).
2. Add `[workspace.lints]` in root `Cargo.toml`:
   `clippy::dbg_macro`, `clippy::todo`, `clippy::large_enum_variant`,
   `rust::unused_imports` denied; `unused_qualifications` warn.
3. Add `clippy.toml` for the embedded crates (`espforge-runtime`,
   `espforge-drivers`): `disallowed-types` = `std::string::String`,
   `std::vec::Vec`, `std::collections::HashMap`, `std::time::Instant`;
   `disallowed-macros` = `std::println`, `std::panic`, `std::unreachable`.
   For host library crates (`espforge-core`, `-elements`, `-emit`, `-schema`,
   `espf`, `-diagnostics`): `print_stdout`, `print_stderr`, `exit` via
   `disallowed-macros`. This makes the "library never prints / never exits"
   comment in `espforge-core/src/lib.rs` load-bearing instead of decorative.
4. Turn the `#[allow(dead_code)]` inventory into a shrink-only list. The real
   inventory today is 5 occurrences in 3 files — `ws2812.rs` ×2, `hw/rmt.rs`
   ×2, and one inside a `quote!` in `espforge-emit/src/codegen/rust.rs` that is
   *emitted* into every generated project's `lib.rs` rather than suppressing
   anything here. (The 17 example `app.rs` allows and the `model.rs` ones noted
   in earlier drafts are gone; those counts were stale.) Pattern lifted from
   SolidCraft's `unconverted.txt` (research/17-apply-solidcraft-principles.md
   §4).
5. `justfile`: add the three gates the workflow cannot provide
   (research/18 §6.3, minus its CI changes — see §2 above):
   - `check-fast` — `cargo fmt --all -- --check` plus
     `cargo clippy -p espf -p espforge-schema -p espforge-elements --all-targets`.
     Seconds; run it before every commit. No `-D warnings`: the baseline is 68
     warnings, and the ones that must never ship are denied in
     `[workspace.lints]` instead of by a flag that would fail on style.
   - `check-target` — `cargo check -p espforge-runtime -p espforge-drivers
     --target riscv32imc-unknown-none-elf` and `-unknown-none-elf` for
     `riscv32imac`, the two cores the examples target.
   - `check-full` — exactly the manual workflow's three steps, locally:
     `cargo test --workspace`, `cargo test -p espforge --test golden_projects
     -- --ignored`, `git diff --exit-code`. Plus `just install-hooks`, which
     writes `.git/hooks/pre-push` to run `check-full`, so "manual CI" stops
     meaning "never".

**Gate:** `just check-full` plus `cargo clippy --workspace --all-targets -- -D
warnings` green on `dev` before G2 starts — the same commands the manual
workflow runs, invoked locally because AGENTS.md §2 forbids adding triggers.
Record the clippy baseline count; it only goes down.

---

## G1 — Paper pruning (zero-risk, do immediately)

Agents copy whatever is in the repo. 8.6k lines of superseded prose is the
largest single source of wrong patterns in this project (research/15-lints.txt
§3, research/18 §1.2, research/17-apply-solidcraft-principles.md §4).

| Target | Lines | Action |
|---|---|---|
| `driverfixes.md`, `drivergaps.md`, `driverglue.md`, `plandriverfixes.md` | 2,004 | **Deleted.** Historical; git keeps them. |
| `planrmt.md`, `rmthello.md`, `rmtproblem.md` | 1,237 | **Deleted.** Pending: fold any still-unresolved Wokwi findings into one section of `architecture/journey-async-spi.md`. |
| `planremovev1manifest.md` | 579 | **Deleted.** The removal landed and `CHANGELOG.md` documents it. |
| `research/01-*`, `02-*`, `10-*`, `17-*`, `18-*` | ~2,000 | Delete after G2-G5 harvest their still-true items (this document is that harvest). |
| `research/03..09`, `11..13` | ~1,900 | Move to `architecture/proposals/` if they are wanted-features roadmaps (they are), delete the rest. `12-*.md` are implementable feature specs — keep them out of `research/` so they are not mistaken for current behaviour. |
| `research/14, 15, 16-*` | ~800 | Fold the surviving rules into G0/G3/G5 artifacts, then delete. |
| `research/` directory | — | Ends up empty; remove it. New rules live where a tool enforces them, not in prose. |
| `AGENTS.md` | 2 | Leave it. Two rules now: no version bump, no CI edits. Do not grow, trim or reword it in this plan. |

**Exit criteria:** root directory contains only `README.md`, `CHANGELOG.md`,
`AGENTS.md` plus this plan. Every deleted rule either has a gate in G0/G5 or a
line in `docs/`.

Also in G1: sync `README.md`'s feature list and example names with the 31
directories under `espforge-examples/src/examples`, and delete
`research/05-variants.md`'s "Option 1/2" framing if those are now the documented
behaviour in `docs/002-external-driver-manifest.md`.

---

## G2 — Code deletion ledger

Each item removes a pattern that agents can copy. Ordered by risk, lowest first.

### G2.1 Legacy macro aliases (S, mechanical)

Delete `macro_rules! async_device` (`espforge-emit/src/codegen/rust.rs:263`)
and `macro_rules! component` (`:326`), including their doc comments. Update the
assertions at `:1574-1575`, then regenerate all 58 goldens with
`UPDATE_GOLDENS=1 cargo test -p espforge --test golden_projects` and inspect the
diff with `equiv.rs` helpers rather than by eye. The diff should be limited to
the `src/lib.rs` macro block of each golden.

Keep `device!` and `signal!` as the only surface. This kills the
"blocking board has `component!` but embassy board has `async_device!`" split
that `research/02-architecture-flaws.md` §3 called macro incoherence.

### G2.2 `.leak()` in the manifest parser (S)

`espforge-schema/src/driver.rs:2663` leaks a `&'static str` per parsed pin
alias, so every `espforge check` leaks the whole alias table. Change
`CtorSpec`'s allowed-pin vector to `Vec<String>` (or borrow from the parsed
`Pin` name) and drop `.leak()`. Gate: a test that parses the same manifest
10,000 times and compares a process-level allocation counter, or simply a
`Vec<String>` type that makes leaking impossible.

### G2.3 Duplicate helpers (S)

- `span_of`: 4 copies (`attrs.rs:108` takes a `TagAttribute`, the other three
  take `(node, attr)`). Keep the `(node, attr)` one in `espf/src/diag.rs` as
  `attr_val_span`, have `span_of` call it.
- `hex_byte`: 2 copies (`espforge-schema/src/lib.rs:1633`,
  `espforge-elements/src/dynamic_attrs.rs:107`). Keep the `espforge-schema`
  one `pub`, delete the other.

### G2.4 `esp_hal` glue inside `espforge-elements` (L)

`research/14-gardening-espforge-elements.txt` and
`research/17-apply-solidcraft-principles.md` §1 both say `espforge-elements`
must be pure IR. It is not: `lower.rs`, `model.rs`, `schema.rs`, `raw_bus.rs`,
`bus_emit.rs` carry `esp_hal` type paths and `quote!` emission. Target shape:

- `espforge-elements` exports `Board`/`Bus`/`Device`/`Service`, `ResourceGraph`,
  `ChipSpec`, `ValidatedAttrs` and zero `quote`/`proc-macro2`/`esp_hal` strings.
- `espforge-emit` owns every `TokenStream`.
- A test (`espforge/tests/boundaries.rs`) asserts
  `espforge-elements/src/**` contains no `esp_hal`, `quote!`, or driver crate
  name (`ssd1306`, `sht3x`, `bme680`, `ili9341`). No new crate needed.
- The 8 manifests that hardcode `esp_hal::i2c::master::I2c<'static, …>` switch to
  `espforge_runtime` endpoint aliases; lint the `.kdl` corpus for `esp_hal`.

Do this **last** inside G2 — it is the largest mechanical move (~4 files, 1,818
line `rust.rs` gains the code it currently wraps).

### G2.5 Dead weight audit (M)

Run with G0's lints enabled and no `allow(dead_code)` outside the allowlist:

- `espforge-elements/src/model.rs` (2,731 lines, 5 allows) and `lower.rs`
  (3,737 lines): delete anything reachable only from tests of itself.
- `espforge-runtime/src/hw/ws2812.rs` / `rmt.rs` allows: promote or delete.
- `espforge-emit/src/codegen/cargo.rs` (1,209 lines): `research/10-brittle.md`
  §4 lists the `--runtime-path` sibling-directory assumption; after fixing it,
  check for the now-unreachable branch.
- `pin_caps.rs` is a generated table: add a regenerate command (or a comment
  naming the exact `esp-metadata-generated` version) so nobody hand-edits it.

**Exit criteria for G2:** workspace builds, goldens regenerate to a diff that
touches only the intended files, and `rg "esp_hal|\.leak\(\)|macro_rules!
component"` over `espforge-elements`, `espforge-schema`, `espforge-emit` returns
nothing but tests.

---

## G3 — Collapse split truths

The single biggest durability win, and the one most research docs converge on
(`16-drift-driver-manifest.md`, `16-dynamic-vs-static-attrs.md`,
`17-apply-solidcraft-principles.md` §2).

1. **One coercion path.** `dynamic_attrs::validate -> Result<(), Issue>` becomes
   `coerce(element, node) -> Result<ValidatedAttrs<'a>, Issue<'a>>`, returning a
   `BTreeMap<&'a str, Spanned<CoercedValue<'a>>>` with explicit *and* defaulted
   values. `lower_recipe` and `ServiceRecipeElement::lower` take `&ValidatedAttrs`
   instead of `&ParsedNode` and stop re-parsing strings. Delete every
   `.parse::<u8>().unwrap_or(0)` and `attrs::opt_*` re-read on that path.
2. **Route `PinRecipeElement` through it** (`devices/pin.rs`), so `<led>` and
   `<button>` cannot silently ignore `activelow="true"` typos.
3. **Validate defaults at load.** `espforge-schema/src/lib.rs::parse_attr` checks
   `attr.default` against kind, `range`, `choices`, mirroring `parse_option`.
   A bad `.kdl` fails at manifest load, not inside lowering.
4. **Reject duplicate scalar keys and empty `PinOrRef`/`Ref` values** inside
   `coerce` (scan `node.attributes`; `options.rs::Answers::from_node` already
   does this).
5. **Retire `build.rs` recipe generation.** `espforge-elements/build.rs` (492
   lines) generates `Attrs` for recipe tags and hard-panics on unsupported
   `(AttrKind, required, default)` triples. Keep generation only for the 9
   hand-written elements; delete `generated::validate` for recipes. This deletes
   a whole validator rather than reconciling two.
6. **One chip registry.** Chip facts are spread over
   `esp-metadata-generated`, `chips.rs`, `pin_caps.rs`, `codegen/wokwi.rs`
   (silent `_ => "board-esp32-devkit-c-v4"` fallback), `commands/doctor.rs`
   (`CHIPS`), and `peripherals/spi.rs` (`id.raw != "spi2"`). Collapse to one
   `ChipDef` table in `chips.rs` with `pin_caps`, `wokwi_board: Option<…>`,
   `uart_instances`, `i2c_instances`, `rmt_caps`, `has_usb_serial_jtag`; make
   `doctor` and `wokwi` iterate it exhaustively so adding a chip changes one
   file. Fix `uart_instances("esp32s2")` (2, not 3) and allow `SPI3` where the
   silicon has it.
7. **`core.rs` contract test.** Assert `KNOWN_ATTRS`, `FlashSize`,
   `LogLevel`, `INHERIT_CHOICES` match `espf.schema.kdl` verbatim, so `# espforge`
   parsing stops being a hand-maintained parallel schema.

**Gate:** `cargo test -p espforge-elements --test manifests`,
`cargo test -p espforge --test golden_projects`, plus the new differential test
from G5.

---

## G4 — Durability fixes

Small, high-severity, each closes a silent-wrong-behaviour path.

| Fix | Where | Behaviour change |
|---|---|---|
| Fail closed on TLS | `espforge-runtime/src/services/{https,wss}_client.rs` | `insecure="false"` currently still uses `UnsecureProvider`. Until verification exists, refuse `insecure="false"` at lowering with a diagnostic; when implemented, plumb the flag into `TlsConfig`. Never "looks secure, isn't". |
| Bound `read_line` | `espforge-runtime/src/hw/uart.rs` | Add `read_line_timeout` / `UartError::Timeout`; a disconnected peer must not wedge a `forever()` loop. |
| `SpiConfig::packed` | `espforge-runtime/src/hw/spi.rs` | Assert `khz < (1 << 28)` before packing so config can never alias `NO_CONFIG = u32::MAX`; add the `debug_assert!` from research/18 §4.4. |
| Lockfile merge, not prune | `espforge-core/src/project.rs`, `drivers` | `gen` overwrites `.espforge/drivers.lock` with only currently-used drivers; commenting out `<my_driver />` then `gen` deletes its entry and uncommenting breaks offline. Merge instead of replace. |
| `check` == `gen` minus disk | `espforge-core/src/project.rs:162` | Call `espforge_emit::generate_from_board` in memory inside `check` (it is already pure) and update the `project.rs:153` doc comment that still says it stops short. This is research/18 §6.2, still open. |
| Stale `build/` artifacts | `espforge-emit::write_all` | Remove files a previous generation produced but this one does not (e.g. `partitions.csv` after dropping `<ota />`). |
| Retired test command | `testing/justfile:47` | `espforge examples get` no longer exists; switch to `espforge new --example …` / `gen --example`. |
| `!Sync` clock/wifi | `espforge-runtime/src/{clock.rs,hw/wifi.rs}` | `RefCell` → `critical_section::Mutex<RefCell<…>>`, matching `I2cBus`/`SpiBus`, so `Context` is genuinely `Sync`. |

**Gate:** host unit tests per fix; `cargo check -p espforge-runtime` +
`-p espforge-drivers` on `riscv32imc-unknown-none-elf` and
`riscv32imac-unknown-none-elf`.

---

## G5 — Guards that keep it pruned

Tools, not prose. This is the phase that makes the pruning durable.

1. **Hostile-input property tests** (`proptest`, dev-dep only):
   - `espf`: `parse_espf` and `to_human` never panic on arbitrary UTF-8; every
     span satisfies `start <= end <= src.len()` and lands on a char boundary.
   - `espforge-schema`: `substitute` / `TypeTemplate::fill` never panic on
     unbalanced braces or quoted sentinels; `requirement::overlap` is symmetric
     and reflexive.
   - `espforge-core::fetch`: hostile tar (`..`, absolute paths, symlinks,
     entry bombs) always yields `DRIVER_ARCHIVE_UNSAFE` and writes nothing
     outside `dest`.
   - The span property is what pins the `env:NAME` substitution bug
     (`research/09-substitutions.md`, `10-brittle.md` §3): store `val_span` on
     `TagAttribute` at parse time so expansion cannot corrupt spans. Fix that
     before the property test can pass.
2. **Differential oracle** (`espforge-elements/tests/no_drift.rs`): while both
   validators exist, generate arbitrary `ParsedNode`s and assert
   `generated::validate` and `dynamic_attrs::coerce` agree on
   `Ok`/`Missing`/`Invalid`/`Unknown`. Delete the test together with
   `generated::validate` in G3 — a test that dies with the duplicate is the
   point.
3. **Boundary test** (`espforge/tests/boundaries.rs`): parse each member's
   `Cargo.toml` and assert the ladder — `espforge-schema`/`espf` never depend on
   `elements`/`emit`/`runtime`; `espforge-emit` never depends on
   `espforge-runtime`; `espforge-elements` never on `espforge-drivers`;
   `ureq`/`tar`/`flate2` appear only in `espforge-core`. Also assert
   `espforge-elements/src` has no `esp_hal`/`quote!`/driver-crate strings.
4. **Example lint**: every directory under `espforge-examples/src/examples/`
   passes `project::check`, has no retired terms (`# components`, `component!`),
   and every `diagram.json` placeholder resolves against its `.espf` (including
   bus and auxiliary pins — `codegen/overlay.rs` only handles `Device::Pin`
   today).
5. **Mutation testing** (weekly, not per-PR): `cargo mutants` on `espf`,
   `espforge-schema`, `espforge-elements::{options,lower,rmt}`,
   `espforge-core::{drivers,substitutions}`. Target >85% kill rate on diagnostic
   and lockfile paths; a surviving mutant means a delete-able branch or a
   missing assertion.
6. **`--format json` for `check`/`gen`/`doctor`**: `Diagnostic` already models
   code/severity/spans/fixes independently of `to_human`; exposing it gives
   agents exact spans instead of ANSI scraping. Only build it if an eval or
   script actually consumes it — otherwise it is new surface, not pruning.

---

## 3. Sequencing and size

| Phase | Size | Risk | Blocking |
|---|---|---|---|
| G1 paper pruning | S | none | nothing |
| G0 instrument | S | the first `just check-full` will be red; that is the baseline, not a regression | nothing |
| G2.1 macros + goldens | S | large mechanical golden diff | G0 |
| G2.2 leak, G2.3 helpers | S | low | G0 |
| G4 durability | M | behaviour changes (TLS, lockfile) | G0 |
| G2.5 dead weight | M | depends on lints being honest | G0 |
| G3 split truths | L | touches lowering + schema + build.rs | G0, G2.5 |
| G2.4 elements IR move | L | touches everything downstream | G3 |
| G5 guards | M | proptest dev-deps only | G3 for the oracle |

Suggested sessions, each ending green:

1. G1 + G0.
2. G2.1 + G2.2 + G2.3.
3. G4.
4. G2.5 + G3.1–G3.4.
5. G3.5–G3.7.
6. G2.4.
7. G5.

## 4. Expected deletions

| Kind | Target |
|---|---|
| Prose | ~8,600 lines (root plans 3,818 + `research/` 4,786 minus what folds into `docs/`/`architecture/`) |
| Code | `build.rs` recipe generation (part of 492 lines), `generated::validate`, 2 legacy macros, 3 duplicate `span_of`, 1 duplicate `hex_byte`, `.leak()`, and whatever `dead_code` audit turns up in `model.rs`/`lower.rs`/`cargo.rs` |
| Truths | 4 attribute validators → 1, 5–6 chip tables → 1, 2 TLS postures → 1 |
| Files | `research/` directory removed; 3 root `.md` remain |

## 5. Definition of done

- Root has `README.md`, `CHANGELOG.md`, `AGENTS.md`, this plan.
- `just check-full` reproduces the manual CI workflow locally and fails on
  fmt/clippy/dead-code regressions; the hook makes it run on every push.
- `espforge-elements/src` contains no HAL strings; `espforge-emit` has no
  runtime dependency; a boundary test proves both.
- Exactly one attribute coercion path, one chip registry, one element-attrs
  generator.
- `insecure="false"` cannot silently skip verification; `read_line` cannot hang
  forever; `check` fails wherever `gen` would.
- Property tests cover parser panics and span validity; the dead-code allowlist
  only shrinks.
- `version = "0.9.4"` untouched, and `AGENTS.md` plus
  `.github/workflows/{ci,release}.yml` byte-identical to today.

## 6. Non-goals

New drivers or peripherals from `research/12-*.md`, the esp-idf backend from
`research/16-coupling.md`, the ADC roadmap in `research/07-*`, Kani/TLA+/Alloy
artifacts from `research/18` Layer 4 (the code is not shaped for proofs yet;
G3's single-validator design is the prerequisite), and any `AGENTS.md` growth.
Those are features. This plan only removes things and locks what remains.

Also explicitly out of scope: adding workflow triggers, editing workflow steps
or "fixing" the manual-only comment in `.github/workflows/ci.yml` (AGENTS.md
§2). The gate belongs in `justfile`; the workflow stays exactly as it is.

---

## 7. Landed so far (2026-12-09)

Session 1 of §3. Every line below was verified by running it; nothing here is
aspirational.

**G0, local half**

- `[workspace.lints]` added to the root `Cargo.toml`, opted into by all ten
  members with `[lints] workspace = true`. Denied: `clippy::dbg_macro`,
  `clippy::todo`, `clippy::unimplemented`, `rust::unused_imports`. Warned:
  `clippy::large_enum_variant` (one real instance exists).
  `unused_qualifications` was **dropped**: it fires 66 times on the `crate::`
  paths this codebase writes deliberately, which is noise, not signal.
- `dead-code-allowlist.txt` + `espforge/tests/dead_code_allowlist.rs`. The test
  walks the workspace, counts `allow(dead_code`, and fails on any drift from the
  file. It skips its own source (it names the pattern in its diagnostics) and
  records the emitted `#![allow(dead_code, unused_variables)]` in
  `codegen/rust.rs` as generated output.
- `just check-fast`, `check-target`, `check-full`, `install-hooks`. `check-full`
  chains the first two, then runs the manual workflow's tests and the golden
  compile. It deliberately omits the workflow's `git diff --exit-code`: on a
  dirty tree that asserts nothing about the tests.

**G1, root plans**

- Deleted `driverfixes.md`, `drivergaps.md`, `driverglue.md`,
  `plandriverfixes.md`, `planremovev1manifest.md`, `planrmt.md`, `rmthello.md`,
  `rmtproblem.md` via `git rm`. Root now holds `README.md`, `CHANGELOG.md`,
  `AGENTS.md`, this plan.
- Two dangling references reworded rather than left broken:
  `docs/002-external-driver-manifest.md` §10 and
  `architecture/journey-driver-manifest-v2.md` §3 now say the plan lives in git
  history.

**Incidental, required by the gate**

- `cargo fmt --all` — the tree was **not** rustfmt-clean (29 hunks in 15 files);
  it is now, which is what makes `check-fast` usable.
- Goldens re-blessed with `UPDATE_GOLDENS=1`. `cargo test --workspace` was red
  at rest: every golden pinned `espforge-runtime`/`espforge-drivers = "0.9.3"`
  against a `0.9.4` workspace. The diff is version strings only, and the
  `--ignored` compile test now passes against the fresh manifests. **The
  workspace version is unchanged at `0.9.4`.**

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors / 68 warnings (the recorded baseline), `cargo test
--workspace` green, `cargo test -p espforge --test golden_projects -- --ignored`
green, `just --list` parses.

**Still open in G0:** per-crate `clippy.toml` for `espforge-runtime` and
`espforge-drivers` (a root-level file would apply to the host crates too, so it
needs one file per embedded crate), and installing the pre-push hook on
machines that want it (`just install-hooks`).

### Session 2

**G2.1 legacy macros**

- Deleted `macro_rules! async_device` and `macro_rules! component` from
  `espforge-emit/src/codegen/rust.rs`, and inverted their two unit assertions
  into absence checks. `device!` and `signal!` are now the only surface, on
  both runtimes.
- Re-blessed all 58 goldens. The diff is `532` deletions and **zero**
  insertions: 7 lines per blocking golden (`component!`), 14 per embassy
  golden (`async_device!` + `component!`). No other golden line moved.

**G2.2 `.leak()`**

- `parse_constructor` now builds `allowed` as `Vec<String>`, so
  `pin_alias(...)` is pushed by value instead of leaked. `validate_placeholders`
  became generic over `T: AsRef<str>` so the existing `Vec<&str>` call sites
  (type names, the empty endpoint list) keep working unchanged. No `'static`
  str is manufactured per parsed pin anymore.

**G2.3 duplicate helpers**

- One `span_of` implementation: `espf::diag::attr_val_span(node, attr)`, built
  on the existing `attr_span`. `devices::span_of` and `services::span_of` are
  now one-line wrappers (their call sites are many and read better
  unqualified), and `services/wifi_station.rs` imports the shared one instead
  of carrying a fourth copy.
- One `hex_byte`: `espforge_schema::hex_byte` is now `pub`; the copy in
  `espforge-elements/src/dynamic_attrs.rs` is deleted and its one call site
  calls the schema function.

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors / 68 warnings, `cargo test --workspace` green (no
failures), and `git grep` finds no `macro_rules! async_device`/`component`
under `espforge/tests/golden`.

### Session 3

**G3.1 one coercion path**

- `dynamic_attrs::validate` became `coerce(element, node) ->
  Result<ValidatedAttrs, Issue>`. The map carries every declared value the
  spec wrote **and every schema default**, coerced once into
  `CoercedValue::{Text, Number, Byte, Flag}`. Lowering reads the map; it no
  longer re-parses the same string at each step.
- `lower_recipe` and `ServiceRecipeElement::lower` take the map. The
  `.parse::<u8>().unwrap_or(0)` for `mode` is now `values.number("mode")`, and
  every `attrs::opt_pin_or_ref`/`reference`/`opt_hex`/`opt_number` re-read on
  those paths is gone. `generated::validate` still runs first for a bundled
  tag so its wording is unchanged; it is now redundant and goes in G3.5.
- The service interpreter dropped `value_of` entirely — it had been a second
  reader of the same node.

**G3.2 pin recipes**

`PinRecipeElement` reads `<pin>`, the `$gpio` reference and `active_low` /
`pull_up` from the same map. `attrs::unknown_attribute`, `attrs::pin`,
`attrs::reference`, `bool_of` and `read_bool` are deleted from `devices/pin.rs`:
`<led>` and `<button>` now see every attribute kind the driver recipes do, so a
mistyped `activelow="true"` is refused in one place instead of one per tier.

**G3.3 defaults checked at load**

`parse_attr` keeps the span of `default=` and checks it with `check_default`
against the kind, the `range` and the `choices`, mirroring `parse_option`. A
list attribute cannot have a default. A bad `.kdl` is now a load error, not a
value lowering has to trust.

**G3.4 duplicate and empty values**

`Issue::Duplicate { attr }` is new: `coerce` refuses a scalar key written twice
(a `list` key may repeat). `ref` and `pin_or_ref` values may not be empty. Every
`Issue` match grew the arm — `devices/mod.rs`, `services/mod.rs`,
`services/wifi_station.rs`, `devices/pin.rs` and the five peripheral describers.

**G2.5 dead-weight audit**

- The dead-code lints are honest: 0 `dead_code` warnings, and the allowlist is
  unchanged at 5 occurrences in 3 files. Every one is deliberate — two
  compile-time probes in `hw/rmt.rs`, two target-gated helpers in `ws2812.rs`,
  one emitted into generated projects by `codegen/rust.rs`.
- Deleted `ResourceGraph::pin_claims` (reachable only from its own test, which
  went with it) and `ResourceGraph::peripheral_claims` (reachable only from one
  assertion, now dropped). `PinUse::opposes` stays: it is the pin-clash rule in
  `claim_pin`.
- `codegen/cargo.rs`: the `--runtime-path` sibling-directory rule is real
  behaviour with a test (`a_local_runtime_path_implies_a_sibling_drivers_path`),
  not an unreachable branch.
- `pin_caps.rs` already names the source: “Generated from
  `esp-metadata-generated` 0.5.3 (the per-chip `pins` table it is itself
  generated from), then committed”. Nothing to add.

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors / 67 warnings — one below the 68 baseline, because the
one warning this session introduced (an orphan doc comment) was removed rather
than allowed, and a nested `if` collapsed,
`cargo test --workspace` green, `cargo test -p espforge --test golden_projects
-- --ignored` green with unchanged goldens, and the new tests
`a_scalar_written_twice_is_refused`, `an_empty_reference_is_invalid`,
`a_declared_default_is_filled_and_anchored_at_the_node` and
`a_default_outside_its_kind_range_or_choices_is_a_load_error` pass.

### Session 4

**G3.5 one validator for recipe tags**

- `espforge-elements/build.rs` now generates `Attrs` only for the ten
  hand-written elements (`HAND_WRITTEN` in the build script) and asserts each
  one is still in the composed schema, so a renamed tag fails the build instead
  of silently generating an unused module.
- `generated::validate` and its dispatcher are deleted. A recipe tag — bundled
  (`ssd1306`, `sht31`, …) or declared by a project manifest — now has exactly
  one reader: `dynamic_attrs::coerce`. There is no second validator left to
  disagree with it, rather than two that are reconciled.
- The module docs that described the two-phase validation were rewritten
  (`dynamic_attrs.rs`, `devices/recipe.rs`, `lib.rs`).

**G3.6 one chip registry**

- `pin_caps.rs` is gone; its pin table is `ChipDef::pins` in `chips.rs`. One
  `ChipDef` also carries the description, the Wokwi board and the RMT table.
  `chips::caps`/`def`/`defs` are the only accessors.
- `doctor` iterates `chips::defs()` and derives its RISC-V target rows from the
  same registry; its own `CHIPS`/`ChipInfo`/`Arch` list is deleted. `wokwi::board`
  reads `ChipDef::wokwi_board`, so the silent `_ =>` fallback is gone too.
- Instance counts are read from `esp-metadata`'s per-chip symbols, not
  hand-kept: `uart_instances` (`uart0..=uart2`), `i2c_instances`
  (`i2c0`/`i2c1`), `spi_instances` (`spi2`/`spi3`) and `has_usb_serial_jtag`
  (`usb_serial_jtag_driver_supported`). That fixes `uart_instances("esp32s2")`
  and `("esp32c5")` (2, not 3), `i2c_instances` on `esp32c5`/`esp32c61` (1, not
  2), and adds `esp32c61`/`esp32s31` to the USB-Serial-JTAG gate.
- `SPI3` is accepted where the silicon has it (`esp32`, `esp32s2`, `esp32s3`,
  `esp32s31`, `esp32p4`); the claimed peripheral and the emitted handle come
  from the id, so `<spi id="spi3">` builds `SPI3`. `esp32c3` still refuses it
  with "the id must be spi2". New test
  `a_second_spi_controller_is_allowed_where_the_chip_has_one`.

**G3.7 `core.rs` contract test**

- `the_core_vocabulary_is_the_schema` asserts `KNOWN_ATTRS` equals the schema's
  `espforge` section, tag by tag and attribute by attribute in order;
  `<options>` is named as the one element the core reader does not own.
- `the_flash_sizes_and_log_levels_are_the_schema_choices` asserts
  `FlashSize::CHOICES`, `LogLevel::CHOICES` and `INHERIT_CHOICES` against the
  `ota.flash_size` and `logger.{level,drivers,network,hal}` choice lists.
  `FlashSize` gained `CHOICES`, which the unknown-size diagnostic now reuses.

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors / 67 warnings, `cargo test --workspace` green,
`cargo test -p espforge --test golden_projects -- --ignored` green in 207.86s
with unchanged goldens, `version = "0.9.4"`, and no diff in `AGENTS.md` or
`.github/workflows/`.

### Session 5

§3's session 6 is G2.4, and it is not landable in one pass: `devices/recipe.rs`
builds the *text* of a deferred factory's control line with `line_from(..)` and
immediately stringifies it into a `RustExpr`, so lowering itself needs `quote!`
and `esp_hal::gpio::…` strings. Making `espforge-elements` pure IR means moving
that substitution to emission (a placeholder `RustExpr` that `EmitCx` fills),
which is a design change, not a move. G2.4 therefore stays open with that note;
this session landed G4, which §3 placed before G3 and which had been skipped.

**G4, the three already done (verified, not redone)**

- `.espforge/drivers.lock` is merged, never replaced (`record_merged`), so
  commenting an element out and back in keeps its entry readable offline.
- `espforge_emit::write_all` prunes the optional outputs a generation no longer
  writes (`OPTIONAL_OUTPUTS`: `diagram.json`, `partitions.csv`, `wokwi.toml`).

**G4, TLS fail-closed**

- `embedded-tls` runs every handshake through `UnsecureProvider`; there is no
  trust store. So `insecure="false"` — the declared default — used to generate a
  client that looked verifying and was not.
- `services/recipe.rs` now refuses it: a recipe that declares `insecure` must
  resolve it to `true`, or lowering stops with `E0808`
  (`SERVICE_TLS_UNVERIFIED`) on the attribute's span, naming the way out.
  `insecure="true"` keeps `W0804`. Both bundled networking examples opt in, so
  the goldens are unchanged. New test
  `a_tls_client_that_asks_for_verification_is_refused`; the diagnostics
  slice-range guard gained `801..=808`.

**G4 `check` == `gen` minus disk**

- `project::check` now calls `espforge_emit::generate_from_board` in memory, the
  same call `write_checked` makes, so an unresolvable overlay placeholder fails
  `check` instead of the next `gen`. Overlay reading moved into one
  `overlay_files` helper both paths use, and generated warnings ride back in
  `check`'s notes. The stale doc comment ("stops before generate") is gone.
  New test `check_fails_where_generation_would` asserts `check` and `generate`
  return the identical user error.

**G4 runtime hardening**

- `SpiConfig` packing asserts `khz < 1 << 28` before shifting, so an applied
  configuration can never alias `NO_CONFIG = u32::MAX` and make the next
  transfer reconfigure a live device. Two host tests: the fastest legal clock
  stays below `NO_CONFIG`, and an absurd one panics with the new message.
- `UartDevice::read_line_timeout(buf, timeout_ms)` plus `UartError::Timeout`
  (`TimedOut` for `embedded_io`): a peer that goes silent returns an error
  instead of parking a `forever()` loop. `read_line` is the unbounded wrapper
  over it, so there is one loop. The async port keeps its unbounded
  `read_line` — a timer there needs `embassy-time`, which is a later change.

**G4 retired command**

- `testing/justfile`'s `_espforge example` used `espforge examples get`, which
  no longer exists. It now runs `espforge gen --example … --out …` and then
  `cargo build` in that directory.

**Left in G4**

- `!Sync` `Clock`/`WifiStation` (`RefCell` → `critical_section::Mutex`) is not
  done: it changes runtime initialization order on embassy boards and needs a
  target build to check, which the next item blocks.
- `just check-target` fails on a clean `HEAD` as well: `cargo check -p
  espforge-runtime` cannot satisfy `esp-hal`/`esp-println`'s chip and console
  features on its own (generated projects supply both). Verified by stashing
  this session's tree and re-running; the recipe needs `-F esp-hal/<chip>` and
  `-F esp-println/{<chip>,auto}` to be a real gate. It is pre-existing, not a
  regression here.

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors / 67 warnings (baseline), `cargo test --workspace` green
(27 suites), `cargo test -p espforge --test golden_projects -- --ignored` green
in 222.16s with unchanged goldens, and
`cargo check -p espforge-runtime --target riscv32imc-unknown-none-elf -F
esp-hal/esp32c3 -F esp-println/{esp32c3,auto} [-F embassy]` 0 for both the
blocking and embassy flavour. `version = "0.9.4"`, `AGENTS.md` and
`.github/workflows/` untouched.

### Session 6

§3's session 6 is G2.4, still blocked on the deferred-factory line text (see
Session 5), so this session landed G5 — the guards — minus the two items that
have nothing left to guard.

**G5.1 hostile-input properties (`proptest`, dev-dep only)**

- `espf/tests/properties.rs`: for arbitrary UTF-8, `parse_espf` returns, every
  span it publishes satisfies `start <= end <= len` on a character boundary,
  and `to_human` renders those spans without panicking. The property checks the
  value assembler's diagnostics too, which is where a span is first built out of
  an attribute.
- It found two bugs on its first run, which is the point of the guard:
  - `espforge-diagnostics/src/render.rs::columns` widened an empty span by one
    **byte** (`col_start + 1`). A junk line starting on a multi-byte character
    (`⁴`) made the renderer slice `0..1`, inside the character: a panic in the
    CLI, not in the parser. Both ends now move to a character boundary and a
    span narrower than a character covers that whole character. Regression test
    `an_empty_span_on_a_multibyte_character_renders`; the shrunk case is in
    `espf/tests/properties.proptest-regressions`.
  - the `env:NAME` span corruption `research/10-brittle.md` §3 described:
    `resolve` replaced `val` with the resolved text while every consumer
    recomputed the span as `val_offset + val.len()`, so a resolved value longer
    than its marker underlined other bytes (or past EOF). Fixed at the source:
    `TagAttribute` now stores `val_span`, set by the parser, and all seven
    consumers use it — `espf::diag::attr_span`, `value::insert`,
    `elements::{attrs::span_of, dynamic_attrs, element::ident}`,
    `core::substitutions` (both sites) and `core::spec::chip_value`.
- `espforge-schema`: `overlap` is symmetric and `stricter` always returns one of
  its two inputs (`requirement.rs`); a codegen template is never a panic on
  arbitrary text, whatever the braces or quotes do (`syntax.rs`).

**G5.3 boundary test**

- `espforge/tests/boundaries.rs` reads every member's `Cargo.toml` and asserts
  the ladder: the parser/schema/diagnostics layer names no element, emitter,
  runtime or host crate; `espforge-elements` names no emitter, runtime or host
  crate; `espforge-emit` links no runtime; `espforge-runtime` is a leaf;
  `espforge-drivers` sees the runtime and nothing else of ours; `ureq`/`tar`/
  `flate2` are in `espforge-core` only.
- Two deviations from §G5.3, both because the tree disagrees with the plan:
  - the plan says `espforge-elements` never depends on `espforge-drivers`. It
    does, and must: the composed schema's `# devices` half lives in that crate.
    The edge asserted instead is the one that matters for a cycle — drivers
    depends on the runtime, and nothing depends on drivers above elements.
  - the plan's "no `esp_hal`/`quote!`/driver-name strings in
    `espforge-elements/src`" cannot hold while G2.4 is open. It is a shrink-only
    ratchet in the test file instead: per-file counts for `esp_hal` (5 files,
    62 occurrences) and `quote!` (9 files, 207). A file may only lose
    occurrences, and a new file with either is a failure. Driver names are not
    ratcheted: `registry.rs` and `schema.rs` hold tag names, not crate paths,
    so a hit there is not the smell the check is for.

**G5.4 example lint**

- `espforge/tests/examples.rs`: every one of the 31 bundled examples runs
  through `project::check`, so the spec, the lowering, the app logic and every
  `diagram.json` placeholder are exercised per example, and a second test scans
  every embedded file for `# components`, `component!`, `async_device!` and the
  retired `espforge examples get`.

**G5.5 mutation testing**

- `just mutants` added (four packages, opt-in, weekly). Not run: `cargo-mutants`
  is not installed on this machine, so the recipe is unexercised and there is no
  kill-rate number to report.

**G5.2 and G5.6 — retired**

- G5.2's differential oracle had nothing left to compare: session 4 deleted
  `generated::validate`, and the plan says the oracle dies with the duplicate.
- G5.6 (`--format json`) is skipped on its own condition: no eval or script
  consumes it, so it would be new surface rather than pruning.

**Verified:** `cargo fmt --all -- --check` 0, `cargo clippy --workspace
--all-targets` 0 errors with no new warning — every warning it reports sits in code
this session did not change, and the files it added or rewrote report none —
`cargo test --workspace` green (30 suites, up from 27: `boundaries`, `examples`
and the parser properties),
`cargo test -p espforge --test golden_projects -- --ignored` green with
unchanged goldens, `version = "0.9.4"`, and no diff in `AGENTS.md` or
`.github/workflows/`.
