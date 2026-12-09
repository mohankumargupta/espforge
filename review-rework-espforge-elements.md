# Review: `research/19-rework-espforge-elements.md`

**Reviewer:** Buffy (Codebuff)
**Baseline reviewed:** workspace `0.9.4`, branch `dev`, 2026-12-10
**Method:** every number and file reference in the plan was re-measured against the working tree with `grep`/`wc`/`ls`; no builds were run.

---

## Verdict

The diagnosis is accurate almost line-for-line, and the target architecture is the right one. The plan is **doable**, but its phase order wastes an entire phase, and three things it needs are missing (diagnostic codes for user-supplied peripherals, an ambiguity rule for capability matching, and a runtime-version check for locked peripheral packages).

Recommended order, if nothing else in this review is adopted: **`11-manifest-only-drivers` gaps first → `<reserve>` → Resource IR + catalog with LEDC as the acceptance test → user packages.** Phase 1 as written is the one phase to cut.

---

## 1. What checks out

Measured, not assumed:

| Claim in the plan | Measured | Verdict |
|---|---|---|
| `espforge-elements` is ~16.5k lines | 16,525 across `src/**/*.rs` | accurate |
| 207 `quote!` sites across 9 files | 207 occurrences, 9 files (list identical) | accurate |
| 62 `esp_hal` references across 5 files | `boundaries.rs` lists sum to 62; 55 lines / 50 `esp_hal::` | accurate (occurrence count, matching the ratchet) |
| `espforge-elements` pulls `quote`, `proc-macro2`, `espforge-drivers` | yes, in both `[dependencies]` and `[build-dependencies]` | accurate |
| 8 bundled manifests spell `esp_hal::` | `ads111x, bme680, mhz19b, sht31, sht4x, bh1750, ds3231, sgp30` — exactly those 8 of 17 | accurate |
| `BlockingI2cEndpoint` / `BlockingSpiEndpoint` / `UartDevice` aliases missing | only `BlockingRmt{Tx,Rx}Endpoint` exist (`espforge-runtime/src/hw/rmt.rs:174-207`) | accurate |
| `parse_peripheral` does not exist | only `parse_driver` (`espforge-schema/src/driver.rs:154`) | accurate |
| The bus vocabulary is stated twice in the schema | kinds at `driver.rs:591` and `:1043`, field validation at `:672` and `:789` | accurate |
| 58 goldens, 31 examples, `check-fast/target/full` | 58, 31, all three recipes present | accurate |
| `Lowered::emit` is exported from elements | `espforge-elements/src/element.rs:118-130`, called from `espforge-emit/src/codegen/rust.rs:180-243` | accurate |

That level of accuracy is unusual for this folder — it reads like it was written against the code rather than from memory. The two findings that matter most are also the ones that are easy to get wrong, and both are right:

- **`espforge-elements` depends on `espforge-drivers` for the composed schema, not for emission.** `espforge-elements/src/schema.rs:45` is the only consumer of `espforge_drivers::MANIFESTS`. The `quote`/`proc-macro2` deps are a separate problem from the driver dep, and the plan treats them as separate problems (Phase 0 vs Phase 1). Good.
- **The layer stack has drifted from its own documentation.** `espforge-emit` was supposed to own code generation, but `Lowered::emit` puts the tokens in the elements crate, and `rust.rs`'s own comment ("An element's own file owns every token it prints") says so. The plan's G2.4 framing is honest about this.

---

## 2. The change I'd make before anything else: cut Phase 1

Phase 1 moves all 207 `quote!` sites into `espforge-emit`. Phase 3 then replaces the peripheral half of that emission with **codegen templates in a catalog** — deleting the code Phase 1 just wrote and re-expressing it as data.

`19-peripheral-ir.md` §2 already says this ("the strings move to data, not to another crate... `espforge-emit` does not grow"), and this plan quotes that document as a source but then ignores its ordering.

Concretely: after Phase 1, the `bus_emit.rs` and `raw_bus.rs` arms live in `espforge-emit/src/codegen/`. Phase 3 migrates `i2c`, `rmt`, `spi`, `uart` to templates, so those arms are deleted. Every affected golden is regenerated and diffed **twice** for the same net change. Two byte-identical golden migrations of the same code is the single most expensive thing in this plan.

**Fix:** fold Phase 1 into Phases 2–3.

1. `19-peripheral-ir` Step 1: `Resource` IR, no behaviour change.
2. Migrate classes one at a time; each migration physically removes that class's `quote!` block from `espforge-elements`.
3. Only the *residue* gets relocated to `espforge-emit` at the end — `devices/pin.rs` (5), `model.rs` pin construction (17 at `:1593`, `:1874`), `services/wifi_station.rs` (7), `services/mod.rs` (1), plus `element.rs`'s trait (3).
4. Ratchet to zero once, at the end, instead of being driven to zero and then re-plumbed.

The only argument for the other order is "elements stops naming `esp_hal` sooner", and that is a cosmetic win that costs a phase.

---

## 3. Gaps the plan does not close

### 3.1 Diagnostic codes for user-supplied peripherals

§5 correctly promises that migrated built-ins keep their `DiagCode` families. Phase 4 gives users `peripheral "twai"` with **no code family to render into**: today `<rmt>` reports `RMT_INVALID_ID`, `RMT_INVALID_FREQUENCY`, `RMT_CHANNEL_CONFLICT` — per-class constants. `19-peripheral-ir.md` flags this as open question 4; this plan skips it.

Decide before Phase 3, not during Phase 4: **one generic family with `{class}` / `{id}` interpolation**, allocated once in `codes.rs` (which has a range/uniqueness test to satisfy), and used by every catalog-driven class including the bundled ones. Otherwise every new class costs a code block plus a wording test, which is exactly the six-files-per-peripheral cost the plan exists to remove.

### 3.2 Capability matching has an unhandled failure mode

`bus "i2c"` today matches a closed enum, so it matches exactly one kind, always. With `provides "i2c"` it can match:

- **zero** providers — today a driver naming a bus kind is always satisfiable; after Phase 4 it may not be. Is that a load error, a `check` diagnostic, or a rustc error inside generated code?
- **two or more** providers — two `<i2c>` blocks on different pins. `bus="$i2c0"` disambiguates, but bare `bus "i2c"` does not.

Both need a named diagnostic and a stated resolution rule. Phase 4's acceptance test exercises the happy path only.

### 3.3 Runtime-version drift in locked peripheral packages

Phase 4 puts `peripheral` nodes in `drivers/*.kdl` and extends `.espforge/drivers.lock` to cover them. A user package's `codegen` template can name a constructor that the pinned `espforge-runtime` does not have. `syn` validation cannot catch a missing method, so the failure surfaces as an opaque `rustc` error inside generated code — the worst place for it.

Minimum viable fix: let a package declare a required `espforge-runtime` version beside `dependency`, and check it at load against the workspace's `RUNTIME_VERSION`. Neither doc 19 covers this.

### 3.4 Phase 2 has no kill criterion

Phase 2 is the riskiest step: it rewrites `model.rs` (2,711 lines) and `lower.rs` (3,780 lines) with byte-identical goldens and zero user-visible change. The plan gives a kill criterion for Phase 3 (spi/uart) but none for Phase 2.

Add one: **if `check_i2c_addresses`, `check_bus_modes` and `raw_bus` cannot be re-expressed parameterically in a day each, stop and keep those three class-specific** rather than growing a `params["…"].unwrap()` maze.

---

## 4. Smaller concerns

1. **`<reserve>` is Phase 5, but it is the cheapest and most valuable item in the plan.** `Cargo.extra.toml` already covers extra dependencies, but there is no conflict-checked escape hatch for silicon: `Peripherals::steal()` is the only path, and there is zero `reserve` support anywhere in the schema. A user blocked on I2S + DMA today gets nothing from Phases 0–4 and a multi-week no-feature refactor before relief. Move it to Phase 1.
   - It needs one design detail the plan leaves out: `<reserve>` moves `esp_hal` singletons onto `Context`, so `app.rs` must name `esp_hal` types itself. That is fine (application code is not a manifest), but it should be stated, and the generated `Reserved*` type needs a shape — per-reserve generated struct, or a generic handle — plus a story for unused reserved fields.
2. **The acceptance test should be a feature, not a fixture.** `19-peripheral-ir` proposes MCPWM; this plan says "MCPWM or TWAI". `research/12-ledc.md` and `12-pcnt.md` already describe exactly what the `pool` shape must express, and both are things users asked for. **Build LEDC through the generic engine**: it validates the abstraction *and* ships value, where a MCPWM fixture proves less and helps nobody.
3. **Phase 0's manifest destination is left as a fork** ("host-only crate, or `espforge-schema/manifests/`"). The actual dependency is one line (`espforge-elements/src/schema.rs:45`), so state the answer: manifests move to `espforge-schema`, `espforge-drivers` drops its `include_str!` table, and `build.rs`'s `rerun-if-changed=../espforge-drivers/src/lib.rs` goes away.
4. **`Resource` is a fat record set** — `id`, `class`, `provides`, `peripheral`, `pins`, `params`, `slots`, `codegen`. The plan admits it loses exhaustiveness, which is right, but does not carry over the mitigation `19-peripheral-ir` §3.1 spelled out: typed accessors whose "missing" arm is a `debug_assert!` + one generic diagnostic, and the *one* exhaustive match moved to the catalog boundary where a missing entry is a load error.

---

## 5. What is genuinely good

- **§2.3 (keep `# peripherals` and `# devices` distinct)** is the most important paragraph in the document. "One engine, different domain" is exactly right, and it is where the retired `# components` mistake would come back if the engine were allowed to absorb devices.
- **The three shapes (`singleton` / `pool` / `hand_written`) plus "KDL never grows control flow"** is the correct boundary, and `12-rmt.md` / `12-ledc.md` / `12-pcnt.md` support it: all three blocks are finite (≤8 channels, 4 timers, N units), so unrolled declarations suffice.
- **The endpoint-alias work (Phase 0)** is independently valuable. Manifests spelling `esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>` inside `type` and `endpoint` strings is the ugliest part of the current `.kdl` files, and fixing it has nothing to do with the big refactor.
- **Byte-identical diagnostic wording as a hard gate**, rather than "renders something", is the best guardrail in the document. It is also the thing most likely to be quietly dropped during implementation.
- **Phased migration ordered simplest-first** (`i2c` → `rmt` → `spi` → `uart`) means the abstraction is proven on a singleton before it is asked to do pools, and each step is independently revertible.

---

## 6. Elsewhere in `research/`, ranked

1. **`11-manifest-only-drivers.md` — highest immediate leverage.** The three additive codegen gaps (`CtorArg::Bus` at an arbitrary position, `{address}` inside a wrapped expression, `then { rebind #true / fallible #false }`) are small, don't touch the IR, and unlock 8 real drivers. Do this before any of doc 19.
2. **`10-brittle.md` §1 and §4 — cheap, real bugs.** Duplicate ids across sections escaping to `rustc`, `<spi>` refusing `SPI3`, `gen` silently pruning lockfile entries, `env:NAME` span overrun. Several are preconditions for doc 19's Phase 4 lockfile story. Note it is **partially stale**: it claims `<i2c>`/`<spi>` never call `claim_peripheral`; they do now (`peripherals/i2c.rs:82`, `spi.rs:73`, `uart.rs:105`, `rmt.rs:81`, `wifi.rs:45`).
3. **`08-improve-ux.md` — orthogonal and likely the biggest usage lever.** Nothing in the architecture churn changes what it costs to start a project.
4. **`01-top-priorities.md` / `02-architecture-flaws.md` — mostly already fixed.** Per-instance `*Storage` cells exist (`espforge-runtime/src/hw/i2c.rs:92`, `spi.rs`), and `ResourceGraph` has checkpoint/rollback. Treat them as historical; do not let their stale claims drive work.
5. **`15-lints.txt` + `18-improve-codebase.md` Layer 6 — largely landed.** `just check-fast/check-target/check-full` all exist and `install-hooks` writes a pre-push hook. The remaining gap is habitual use, and CI itself is off-limits per `AGENTS.md`.
6. **Skip for now:** `01-statechart.md` (models a retired `manifest.json` drift flow), `18-improve-codebase.md` Layers 4–5 (Kani/TLA+/DST is a project of its own), `06-multitransport.md` and `05-variants.md` (wrong layer — device manifests, not peripheral IR), `13-categories.md` (docs housekeeping).

---

## 7. Suggested revised phase list

| # | Phase | Why here |
|---|---|---|
| 0 | Endpoint aliases + move bundled manifests to `espforge-schema` | Small, independent, removes `esp_hal` from 8 manifests and `espforge-drivers` from `espforge-elements` |
| 1 | `<reserve>` raw-silicon escape hatch | Immediate relief for I2S/ADC/TWAI users; validates the escape-hatch idea before the refactor |
| 2 | `Resource` IR (`19-peripheral-ir` Step 1), hand-written arms retained | The prerequisite for everything else; one kill criterion attached |
| 3 | Catalog engine for `i2c`, then `rmt` (pool), then `spi`/`uart`; each migration deletes its own `quote!` | One pass over the goldens, not two |
| 4 | **LEDC through the generic engine** | Acceptance test that ships a feature instead of a fixture |
| 5 | Relocate the residual emission to `espforge-emit`; ratchet to 0/0 | Finishes G2.4 with whatever is left |
| 6 | Open `peripheral "<tag>"` to project packages | Needs 3.1/3.2/3.3 above resolved first |

---

## 8. Bottom line

Factually reliable, architecturally sound, and honest about its costs — the cost section names the two real regressions (diagnostic precision, loss of exhaustiveness) instead of pretending they are free. The changes I would insist on are ordering (cut Phase 1), sequencing (`<reserve>` and `11-manifest-only` first), and three missing contracts (diagnostic families for external peripherals, ambiguous-capability resolution, runtime-version pinning for locked packages).

Nothing in the repository was modified for this review, and no build or test was run; the measurements above are read-only.
