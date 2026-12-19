# Next-step architecture plan (`espforge`)

This plan applies the architectural lessons from Zephyr (`dtlib` → `edtlib` →
`gen_defines`), Terraform (`init` vs `plan` → `apply`), Diplomacy (two-way
parameter negotiation before emission), and NixOS (priority provenance, pure
inputs, and complete output pruning) incrementally onto the existing workspace.

It is **not** a second rewrite. The layer wall (`xtask layers`), the hand-written
parsers (`l1/espf`, `l1/kdl_read`, `l1/template`), the runtime storage pattern
(`espforge-runtime`), `espforge-pkg`, CLI/MCP JSON envelopes, and the 34
examples stay intact.

## Guardrails

1. **Do not bump the workspace version.** Keep `Cargo.toml` at `0.9.10`.
2. **Do not edit `README.md`.**
3. **Keep `L0 -> L1 -> L2 -> L3 -> L4` enforced by `cargo xtask layers`**, with
   zero banned dependencies (`syn`, `quote`, `prettyplease`, `serde`,
   `serde_json`, `kdl`, `toml`, `anyhow`, `winnow`, `linkme`, `include_dir`) in
   production crates.
4. **Keep `src/app.rs` opaque.** Never parse user Rust inside `espforge`.
5. **Keep `drivers/*.kdl` (`format_version 2`)** as the external driver plugin
   format, and keep `check`/`gen`/`build` strictly offline.
6. **Do not introduce lazy/recursive evaluation** (avoid NixOS `lib.mkIf`-style
   fixpoints or Diplomacy Scala lazy thunks). Evaluation stays eager and ordered
   so diagnostics keep exact byte spans.
7. **Run `cargo xtask ci` after every phase and after every Phase 3 slice.**
   Phase 6 is the final full check, not the first check.

## Target pipeline (4 checkpoints)

```text
  inputs (.espf, src/app.rs, drivers/*.kdl, substitutions.env, overlays)
     │
     ▼
  [1. Catalog]          Baked chip tables + built-ins + project/cached drivers.
     │
     ▼
  [2. ParsedProject]    ESPF syntax + env:NAME substitutions + CLI overrides +
     │                  one unified ProjectConfig (with priority provenance).
     ▼
  [3. ResolvedBoard]    <── THE ASSEMBLY POINT (`espforge check` stops here)
     │                  • Silicon claims, holds, and slot pools allocated.
     │                  • Diplomacy-style upward/downward negotiation settled
     │                    (BusMode, slots, SPI clock/mode, features, heap, deps).
     │                  • Every node holds its concrete EmitPlan.
     │                  • Overlay placeholders & `src/app.rs` presence verified.
     ▼
  [4. EmittedProject]   Pure formatting from &ResolvedBoard (no &Schema lookup)
                        + overlay layering + tracked output pruning.
```

---

## Phase 0: Baseline and safety net

### Work items

- [ ] Confirm clean baseline with `cargo xtask ci`, `just check-fast`, and
      `just check-target`.
- [ ] Run `cargo test -p espforge --test compile_examples -- --ignored` and
      record which chip targets compiled or skipped in this environment.
- [ ] **Save a byte-level output baseline for all 34 examples before any code
      change.** Phase 3 refactors emission; `cargo xtask ci` alone does not
      prove the generated files are unchanged.
  - Choose one command that generates an example, for example
    `espforge gen` or the `compile_examples` test. Record the exact command.
  - For each example, copy every file in `build/` except `target/` to a folder
    outside the repo (for example `/tmp/espforge-baseline/<example>/`).
  - Save a hash list (`path` + sha256). After every Phase 3 slice, regenerate
    and compare. Any difference is a regression.
- [ ] Confirm `git diff -- README.md` is empty and `Cargo.toml` is `0.9.10`.

---

## Phase 1: Prune dead seams and brittle ceilings

### Goal

Remove leftover rewrite artifacts, eliminate duplicated constants, and remove
hardcoded limits/counts that cause friction whenever a new chip capability or
driver manifest is added.

### Work items

- [ ] **Delete unused `Arbiter`:**
  - Remove `crates/espforge-core/src/l2/arbiter.rs` and `pub mod arbiter;` in
    `crates/espforge-core/src/l2/mod.rs` (`ResourceGraph` in `l2/records.rs`
    already owns all pin/peripheral arbitration and rollback).
- [ ] **Lift the 64-byte `#[repr(C)]` ceiling on `ChipDef`:**
  - In `crates/espforge-core/src/l0/chip.rs`, remove `#[repr(C)]` and
    `const _: () = assert!(core::mem::size_of::<ChipDef>() <= 64);` (currently
    62/64 bytes). There are 11 chips; clarity for future peripherals (`adc`,
    `i2s`, `twai`) matters more than packing into one cache line.
- [ ] **Deduplicate peripheral slot/binding tables:**
  - Remove duplicate `SLOT_TABLES` in `crates/espforge-core/src/l1/schema.rs`
    and import `crate::l1::chips::SLOT_TABLES`.
  - Remove stale `("rmt", BusBinding::Rmt)` from `HAND_WRITTEN_BINDINGS` in
    `crates/espforge-core/src/l1/driver_parse.rs` (`rmt` is in
    `peripherals.kdl`).
  - Update the stale header comment in `crates/espforge-core/data/peripherals.kdl`
    that still claims `rmt` is absent.
- [ ] **Stop hardcoding manifest/example counts across unrelated tests:**
  - In `crates/espforge-core/build.rs`, load `data/manifests/*.kdl` sorted
    alphabetically by file stem (removing the manual `ORDER: [&str; 22]` list)
    and emit `BUNDLED_DRIVER_TAGS` into `bundled.rs`.
  - In `crates/espforge-core/tests/l1_parse.rs`, read `data/manifests/*.kdl`
    from disk in the test instead of maintaining a parallel 22-item `MANIFESTS`
    array.
  - In `crates/espforge-core/tests/l1_catalogue.rs` and
    `crates/espforge/tests/examples.rs`, replace exact hardcoded counts
    (`24`, `34`, `61`) with non-empty/structural invariants (e.g., every
    example cell has `>= 1` chip and runtime; every manifest file in
    `data/manifests/` is present in `catalogue::schema()`).
  - Keep `crates/espforge-drivers/src/lib.rs` `TAGS` synced via a test in
    `espforge` (or `l1_catalogue`) that checks `TAGS` against `data/manifests/`
    only for drivers that declare `codegen.feature` vs manifest-only tags.

### Acceptance

- `cargo xtask ci` passes.
- Adding a dummy `.kdl` manifest under `data/manifests/` requires touching zero
  hardcoded count lists in `build.rs` or `tests/`.

---

## Phase 2: Unify `ProjectConfig` and override provenance (NixOS lesson)

### Goal

Eliminate the `CoreSettings → derived string options → l0::Options` round-trip
and make every override (CLI flag, `ESPFORGE_RUNTIME_PATH`, ambient process env
var) visible with consistent precedence and `note:` reporting.

### Work items

- [ ] **Introduce a single `ProjectConfig`:**
  - Merge `CoreSettings` (`l2/core.rs`) and resolved build flags (`l0/options.rs`)
    into one typed `ProjectConfig` struct (or `CoreSettings` + `BuildFlags`)
    carrying `name`, `description`, `chip`, `runtime`, `console`, `ota`,
    `logger`, and user `<options>` flags (`alloc`, `unstable-hal`, `wokwi`,
    `probe-rs`, `stack-smashing-protection`, `keep-zig-source`, plus derived
    `embassy`/`wifi` bools).
  - Remove the string-round-tripped derived entries (`runtime`, `console`,
    `ota_flash_size`, `ota_rollback`, `logger`, `logger_level`,
    `logger_drivers`, `logger_network`, `logger_hal`) from
    `crates/espforge-core/data/espf.schema.kdl` and `l2/options.rs::derived_value`
    / `project_options` (first check if any test or `--option` flag allows
    setting them—they are `derived=#true`, so users already cannot set them via
    `<options>` or `--option`, only via dedicated `--runtime` / `--console` CLI
    flags!).
- [ ] **Explicit priority / provenance model:**
  - Track field provenance (`Default < Spec < Derived < CliFlag`) cleanly for
    `ProjectConfig` and `<options>`, so `Overrides::apply_core` and
    `options::resolve` share one precedence and `note:` rule.
- [ ] **Make ambient environment overrides explicit:**
  - In `crates/espforge-core/src/l3/substitutions.rs` (and `l1/espf/subst.rs`),
    record when a process environment variable shadows an entry in
    `substitutions.env` and emit a `note:` line (matching `--chip` / `--option`
    override notes, without leaking secret values in the note text—e.g.
    `note: process environment overrides WIFI_PASSWORD from substitutions.env`).
  - In `crates/espforge-core/src/l3/source.rs` / `prepare.rs`, emit a `note:`
    when `ESPFORGE_RUNTIME_PATH` overrides the published runtime.

### Acceptance

- `CoreSettings` values never convert to `OptValue::Str` and back.
- Existing `l2/options.rs` and `l3/answers.rs` tests pass, plus new tests for
  `substitutions.env` override notes and `ESPFORGE_RUNTIME_PATH` notes.

---

## Phase 3: Make `ResolvedBoard` the single Assembly Point + Diplomacy negotiation

### Goal

Collapse the double IR (`l2/records.rs` → `seal_board` → `l0::Board` →
`validate_board` → `l2/emit` re-reading `Schema`) into **one typed,
topologically ordered `ResolvedBoard`** produced by explicit two-way
negotiation. After this phase, `l2/emit` never imports `Schema`.

This phase is the largest one. Do it in four slices. After each slice, run
`cargo xtask ci` and compare the example output hashes with the Phase 0
baseline. Stop and fix any difference before the next slice.

### Slice 3A: Publish the typed board (no behavior change)

- [ ] Define `ResolvedBoard` in `crates/espforge-core/src/l2/board.rs` (or
      re-export it from `l2/records.rs`), built from the existing lowering
      records:
  - `config: ProjectConfig`
  - `gpios: Vec<GpioDecl>`
  - `buses: Vec<ResolvedBus>` (topologically ordered)
  - `devices: Vec<ResolvedDevice>` (topologically ordered, bus + busless + pin)
  - `services: Vec<ResolvedService>` (topologically ordered, providers before clients)
  - `reserves: Vec<ReserveDecl>`
  - `dependencies: MergedDependencies`
  - `runtime_features: Vec<String>`
  - `driver_features: Vec<String>`
  - `service_features: Vec<String>`
  - `max_heap_bytes: Option<u32>`
- [ ] Keep `seal_board` and `l2/emit` working as they are. Do not change any
      generated output in this slice.

**Acceptance for 3A:** `cargo xtask ci` passes and the example output hashes
match the Phase 0 baseline.

### Slice 3B: Negotiation and `EmitPlan`

- [ ] Move topological sorting and cycle detection (`sort_stage` from
      `l2/seal.rs`) into `LowerCx::finish()` so `ResolvedBoard` preserves exact
      provider-before-consumer ordering.
- [ ] Split `l2/dispatch.rs` into two explicit sub-phases inside `lower`:
  1. **Wire & claim:** Lower `# peripherals`, `# devices`, `# services`, claim
     pins/peripherals/holds with transactional rollback (`checkpoint`/`rollback`),
     and record directed edges (`Device → Bus`, `Service → NetworkProvider`).
  2. **Negotiate (Upward → Settle → Downward):**
     - **Upward:** Collect per-bus `RuntimeSupport` votes, slot requests, unique
       binding parameter claims, crate `Dependency` entries, `heap_bytes`, and
       runtime/service features.
     - **Settle & check:** Resolve each bus's `BusMode` (`E0909`), allocate any
       deferred/negotiated slots, run `check_unique_binding_params` (`E0708`),
       `check_exclusive_driver_modes` (`E0911`), `check_driver_dependencies`
       (`E0914`), and merge `Cargo` dependencies (`MergedDependencies`) with
       manifest-relative paths ready to resolve.
     - **Downward:** Push each bus's settled `BusMode`, allocated slot, default
       `(khz, mode)`, and endpoint type down to its attached devices, and
       materialize each node's concrete **`EmitPlan`** (resolved Rust type,
       constructor call, steps, factory fields, peripheral/pin claims, and
       active Cargo features).
- [ ] `EmitPlan` is a new type. Emission can still read `Board` in this slice.
      The goal is that every value emission needs is already on
      `ResolvedBoard` when the slice ends.

**Acceptance for 3B:** `cargo xtask ci` passes and the example output hashes
match the Phase 0 baseline.

### Slice 3C: Switch `emit` and `l3` to `ResolvedBoard`, one file at a time

- [ ] Update `l2/emit/mod.rs::generate` signature to take
      `(&ResolvedBoard, runtime_path: Option<&str>, source_dir: Option<&str>)`
      with **no `&Schema` parameter**.
- [ ] Switch the emit files in this order, removing each file's `Schema`
      lookups and `Board` lookups as you go:
      `deps.rs` → `config.rs` → `diagram.rs` → `manifest.rs` → `templates.rs` →
      `rust.rs`. After each file, run `cargo xtask ci` and compare the example
      output hashes.
- [ ] Update `l3/prepare.rs` (`Checked::board: ResolvedBoard`), `l3/project.rs`,
      `l3/drivers.rs::used` (explicitly matching both `Device::Bus` and
      `Device::Pins` alongside active peripherals), and
      `l3/overlays.rs::render_placeholders` (pin lookups directly over
      `ResolvedBoard`).
- [ ] **Migrate the tests that read `l0::Board`.** They break when
      `l0/board.rs` is deleted:
  - `crates/espforge-core/src/l2/tests/support.rs`:
    `lower_sealed`, `lower_sealed_with`.
  - `crates/espforge-core/src/l2/tests/devices.rs`: `node_named` and the
    tests that use it (blink, oled, wifi + http, custom capability).
  - `crates/espforge-core/src/l2/dispatch.rs`: `TestBoard`.
  - Change these helpers and assertions to read `ResolvedBoard`. Keep the same
    test intent and assertions.

**Acceptance for 3C:** `cargo xtask ci` passes, the example output hashes
match the baseline, and `l2/emit` has zero `Schema` imports.

### Slice 3D: Delete the obsolete EAV sealing and double-validation layer

- [ ] Delete `crates/espforge-core/src/l2/seal.rs`.
- [ ] Delete `crates/espforge-core/src/l2/validate.rs`.
- [ ] Delete `CapabilityDef`, `AttributeDef`, `ValueKind`, and
      `build_capabilities` from `crates/espforge-core/src/l1/schema.rs` (and
      `emit_capability` / `emit_attr_def_model` from `build.rs`).
- [ ] Delete `crates/espforge-core/src/l0/board.rs` (and prune unused
      `StringTable` / `CHIP_STR_BLOB` / `CHIP_STR_OFFSETS` if nothing else in
      `l0` or `l1` uses them).
- [ ] Add a check in `xtask/src/layers.rs` (or an integration test) asserting
      that `crates/espforge-core/src/l2/emit/` never imports `Schema`.

**Acceptance for 3D:**

- `cargo xtask ci` and `cargo xtask layers` pass, and the example output hashes
  still match the Phase 0 baseline.
- `E1301` post-seal capability-drift errors no longer have a second schema copy
  to drift against.
- `l2/emit` compiles with zero references to `l1::schema::Schema`.

---

## Phase 4: Hermetic `build/` pruning and strict lock verification (NixOS + Terraform)

### Goal

Ensure `espforge gen` never leaves stale overlay/chip files in `build/` and
treat `.espforge/drivers.lock` with Terraform-grade predictability.

Do this phase as three items. Each item has its own check, so run
`cargo xtask ci` after each one.

### Work items

- [ ] **Item 4.1 — Manifest-tracked output pruning (`l3/write.rs`):**
  - Replace hardcoded `OPTIONAL_OUTPUTS = &["diagram.json", "partitions.csv", "wokwi.toml"]`
    with `.espforge/generated-files.json` (or newline-delimited
    `.espforge/generated-files`), listing every relative path written by the
    last `gen` (excluding `target/`).
  - On each `gen`, remove any previously generated file (and clean empty
    directories such as `chip/`) that is absent from the new `Rendered` set.
  - Keep Cargo's `target/` directory untouched so incremental firmware builds
    stay fast.
- [ ] **Item 4.2 — Verify `payload_sha256` on cached packages (`l3/drivers.rs`):**
  - In `drivers::verify`, verify both `manifest_sha256` and (for cached remote
    packages) `payload_sha256` using the shared tree-hashing logic moved from
    `espforge-pkg/src/fetch.rs::payload_hash` into `l3/drivers.rs`.
- [ ] **Item 4.3 — Separate lockfile verification (`gen`/`check`) from lockfile mutation (`driver`):**
  - **Decide first, then code.** This is a behavior change, so write the answer
    at the top of the item before you change anything.
  - The question: should `generate_with` (`l3/project.rs`) stop silently
    rewriting `.espforge/drivers.lock` on `gen` for unlocked local drivers?
    If yes, should `gen` emit a clear error that points users to
    `espforge driver add --local`, both when `.espforge/drivers.lock` exists
    and when it does not?
  - **Decision (implemented): Yes.** `gen` and `check` verify the lock
    read-only and never rewrite it. When local/used drivers have no lock or a
    missing/stale entry, they fail with `DRIVER_LOCK_MISSING` /
    `DRIVER_LOCK_STALE` and the missing-entry fix line
    `espforge driver add --local '<path>'`. Only `driver add|update|remove`
    mutate the lock. `l3_project.rs`, `offline_generation.rs` and
    `compile_examples.rs` were updated to record local locks explicitly.
  - Check `offline_generation.rs` and `l3_project.rs` carefully. Update those
    tests on purpose if you tighten this rule.
  - If the answer is no, keep the current behavior and close the item with a
    short note that says why.

### Acceptance

- Item 4.1: Generating with `chip.json` + `chip.wasm` + `chip/`
  (`keep-zig-source`), then deleting those overlay files and re-running
  `espforge gen`, cleanly removes them from `build/`.
- Item 4.2: Tampering with a cached driver's crate `.rs` file (not just
  `driver.kdl`) is caught offline by `espforge check` / `espforge gen` as
  `DRIVER_LOCK_STALE`.
- Item 4.3: The decision is written down, and the code and tests match it.

---

## Phase 5: Cleanly separate bundled silicon from extensible drivers (Zephyr + Terraform)

### When to do this phase

Do this phase last. Do it when you add the next peripheral or service, or
when a KDL hook gets in the way. Do not do it as cleanup after Phase 4.
Before you delete any KDL hook, add a test that proves no bundled or external
package uses it.

### Goal

Make adding a new ESP32 peripheral (`adc`, `i2s`, `twai`) or a new service
require writing straightforward, type-checked Rust in `l2` instead of inventing
new KDL DSL constructs, while keeping `drivers/*.kdl` first-class for external
drivers.

### Work items

- [ ] **Freeze KDL DSL growth for `peripherals.kdl` and `services.schema.kdl`:**
  - Keep `espf.schema.kdl` + `services.schema.kdl` + `peripherals.kdl` as the
    documentation/attribute/validation vocabulary (so `dynamic_attrs::coerce`,
    example checks, and docs stay schema-driven).
  - For bundled silicon peripherals whose lowering/codegen has non-trivial rules
    (`ledc`, `pcnt`, `rmt`, `uart`, and future `adc`/`i2s`/`twai`), prefer
    small, dedicated Rust modules in `l2/peripherals/` that produce `ResolvedBus`
    and `EmitPlan` directly. Remove one-off KDL hooks such as `whole_block_mode`,
    `default_from`, `shared_storage`, `shared_prelude`, and `when=` only after a
    test proves no external peripheral package relies on them.
  - Keep external `peripheral "<tag>"` manifest support (`fx_link` in
    `compile_examples.rs` / `offline_generation.rs`) working for the existing
    contract.
- [ ] **Clean up service recipe special-casing (`l2/services/recipe.rs`):**
  - Move the hardcoded `if attr.name == "insecure"` check out of the generic
    `ServiceRecipeElement` into a dedicated `tls_policy` / `require_insecure`
    attribute or dedicated handler for `https_client` / `wss_client`.
  - Provide a clean `l2/services/` Rust handler path for future services that
    spawn tasks, support blocking mode, or provide `"network"` (like Ethernet).
- [ ] **Close the top external-driver manifest gaps when needed (`l1/driver_parse.rs`):**
  - With the `ResolvedBoard` cleanup complete, adding features like turbofish
    paths or CS-less SPI endpoints to `driver_parse.rs` + `l2/devices/recipe.rs`
    only touches driver parsing and `EmitPlan` construction—never `seal.rs`,
    `validate.rs`, or `l2/emit/`.

### Acceptance

- Adding a mock or real new peripheral (e.g. `twai` or `adc`) touches only:
  1. `espforge-runtime/src/hw/<name>.rs`
  2. `chips.kdl` + `ChipDef` (unconstrained by 64 bytes)
  3. `espf.schema.kdl` (attributes + examples)
  4. `l2/peripherals/<name>.rs` + `l2/dispatch.rs`
- External `fx_link` peripheral test and `offline_generation.rs` still pass.

---

## Phase 6: Documentation and full verification

### Work items

- [ ] Update `docs/architecture.md` to document the 4-checkpoint pipeline
      (`Catalog → ParsedProject → ResolvedBoard → EmittedProject`), Diplomacy
      upward/downward negotiation, and manifest-tracked pruning.
- [ ] Keep `lessons-from-zephyr-terraform.md` and
      `lessons-from-diplomacy.md` (both at the repo root, not under `docs/`)
      aligned with the implemented `ResolvedBoard` symbols.
- [ ] Run the full verification suite:
  ```sh
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo xtask layers
  cargo xtask ci
  just check-target
  cargo test -p espforge --test compile_examples -- --ignored
  cargo package --list -p espforge-core
  ```
- [ ] Confirm `git diff -- README.md` is empty and `Cargo.toml` version is still
      `0.9.10`.
