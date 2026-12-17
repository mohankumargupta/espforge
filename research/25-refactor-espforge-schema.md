Below is a complete, ready-to-save `refactor-espforge-schema.md` tailored directly to the current `espforge-schema` codebase.

---

```markdown
# Refactoring Plan: `espforge-schema`

## 1. Executive Summary

`espforge-schema` is the workspace's KDL schema, peripheral-catalogue, chip-table, and driver-manifest compiler. Its public API and several existing submodules (`capability`, `catalogue`, `chips`, `manifests`, `syntax`, `vocabulary`, `requirement`) are already well structured.

The current maintenance bottlenecks are concentrated in three places:

1. **Split ownership between `lib.rs` and submodules:** Public model types (`DriverRecipe`, `ServiceRecipe`, `OptionDef`, `Dependency`, `Recipe`, `SchemaError`) live in `lib.rs`, while driver parsing/compilation lives in `driver.rs` (~1,600 lines) and SemVer requirement logic lives in `requirement.rs`.
2. **Duplicated KDL and template-scanning infrastructure:** Low-level KDL helpers (`positional_strings`, `prop`, `child_flag`, `hex_byte`/`literal_hex`, `parse_range`) and `{placeholder}` scanners (`syntax::substitute`, `driver::substitute`/`first_placeholder`, `peripheral::substitute_template`/`template_holes`) are implemented multiple times with subtle behavioral drift.
3. **Tangled responsibilities in `lib.rs`:** `lib.rs` mixes crate facade/re-exports, data model definitions, KDL parsing for core elements/options/services, multi-source composition (`load_all`, `load_composed`, `extend`), and cross-reference validation (`check_references`, `check_compositions`).

### Goals
- Separate pure schema IR structs, KDL parsing, template compilation, and cross-file validation into cohesive, single-responsibility modules.
- Eliminate duplicated KDL readers, placeholder scanners, and validation helpers.
- Reduce `src/lib.rs` from ~1,900 lines to a thin ~120-line crate facade.
- Preserve **100% public API compatibility** (`espforge_schema::*` paths, types, constants, and `SchemaError` spans) so downstream crates (`espforge-elements`, `espforge-emit`, `espf`, `espforge-core`) require zero changes.

### Non-Goals
- **No `serde` for KDL parsing:** KDL nodes combine positional arguments, named properties, repeated child blocks, and byte spans while collecting *all* diagnostics in a single pass (`SchemaError`). Manual `kdl` traversal with a shared reader helper remains the right fit.
- **No rewrite of healthy modules:** `capability.rs`, `catalogue.rs`, `manifests.rs`, and `vocabulary.rs` remain structurally untouched.
- **No `syn` AST fields inside `Schema`:** `Schema` must remain `Send + Sync` for `LazyLock<Schema>` in `schema()`.

---

## 2. Baseline Audit: Current Duplications & Coupling

| Area | Current Locations | Issue / Drift Found |
| :--- | :--- | :--- |
| `{placeholder}` scanning | `syntax.rs`, `driver.rs`, `peripheral.rs` | Three separate scanners. `syntax::substitute` and `peripheral::substitute_template` track `\"` escaped quotes inside string literals; `driver::first_placeholder` does not. |
| Hex byte parsing | `lib.rs` (`hex_byte` & `literal_hex`) | Two identical `u8` parsers in the same file. |
| Inclusive range parsing | `lib.rs` (`parse_range` -> `u32`), `peripheral.rs` (`parse_range` -> `u8`) | Duplicated `"a..=b"` parser with differing numeric types. |
| Interface name validation | `lib.rs` (`is_interface_name`), `driver.rs` (inline closure in `"provides"`) | `lib.rs` enforces `[a-z][a-z0-9_]*`; `driver.rs` allows a leading digit (`"1net"`). |
| Boolean flag helpers | `lib.rs` (`child_flag`, `prop_flag`), `driver.rs` (`child_flag`, `child_flag_option`), `peripheral.rs` (`flag_node`, `flag_prop`) | Three different conventions for reporting non-bool values and handling bare flags. |
| `load_composed` peripheral lookup | `lib.rs` (`load_composed`) | Clones `schema.peripherals` into a temporary `Schema` and calls `drain(..inherited)` solely because `driver::parse_driver` takes `&Schema` instead of `&[PeripheralDecl]`. |
| `Dependency` + SemVer math | `lib.rs` (`Dependency`), `requirement.rs` (`overlap`, `stricter`) | Split across two files even though `requirement.rs` is only ever called by `Dependency`. |

---

## 3. Target Module Architecture

```text
espforge-schema/src/
├── lib.rs                 # ~120 lines: lints, module tree, pub use facade, embedded KDL, schema()
├── error.rs               # SchemaError + SchemaCtxt (error accumulator & span helpers)
├── kdl_read.rs            # Shared KDL readers & primitive parsers (no domain logic)
├── syntax.rs              # Existing RustType/RustExpr/TypeTemplate + unified template scanner
│
├── schema.rs              # Schema, Section, Element, AttrDef, AttrKind, Example, Recipe,
│                          # RESERVED_NAMES + parse_section / parse_element / parse_attr / parse_recipe
├── options.rs             # OptionDef, Kind, Compat, Requires + parse_options / parse_option
├── service.rs             # ServiceRecipe, ServiceField + parse_service_recipe / parse_service_field
├── deps/
│   ├── mod.rs             # Dependency (moved from lib.rs) + parse_dependency
│   └── requirement.rs     # SemVer window math (moved from src/requirement.rs)
│
├── driver/
│   ├── mod.rs             # DriverRecipe, DeviceArg, CtorArg, Step, Runtimes, AsyncMode,
│   │                      # RmtBusConfig, PoolBus, RecipePart, AddressNeed, USABLE_I2C_ADDRESSES
│   ├── parse.rs           # KDL -> intermediate *Decl structs (parse_driver, bus, pin, step, compose)
│   └── compile.rs         # *Decl -> DriverRecipe + syn constructor/placeholder validation
│
├── peripheral/
│   ├── mod.rs             # PeripheralDecl, PeripheralKind, IdRule, PeripheralName, Pin/Param/Slot
│   ├── parse.rs           # KDL -> PeripheralDecl + template validation
│   └── attach.rs          # attach(&mut Schema, &mut SchemaCtxt) + external element synthesis
│
├── check.rs               # load, load_all, load_composed, Schema::extend,
│                          # check_references, check_compositions, literal_fits
│
├── capability.rs          # Unchanged (updates internal imports only if needed)
├── catalogue.rs           # Unchanged
├── chips.rs               # Unchanged public API; optionally shares primitive KDL entry helpers
├── manifests.rs           # Unchanged
└── vocabulary.rs          # Unchanged
```

### Module Dependency DAG (Acyclic)

1. **Tier 0 (Primitives & Errors):** `error.rs`, `kdl_read.rs`, `vocabulary.rs`, `catalogue.rs`, `manifests.rs`
2. **Tier 1 (Syntax & SemVer):** `syntax.rs`, `deps/` (`requirement.rs` + `Dependency`)
3. **Tier 2 (Domain Verticals):** `chips.rs`, `options.rs`, `service.rs`, `peripheral/`, `driver/`
4. **Tier 3 (Core Model & Derived Views):** `schema.rs`, `capability.rs`
5. **Tier 4 (Orchestration & Public Facade):** `check.rs`, `lib.rs`

---

## 4. Phased Implementation Plan

Each phase is designed to compile and pass the full workspace test suite independently (`cargo test -p espforge-schema` and `cargo test --workspace`).

---

### Phase 0: Baseline & Safety Net

**Objective:** Lock down current behavior, diagnostics, and public API surface before moving code.

#### Work Items
- [ ] **P0.1 — Baseline test run:** Run `cargo test --workspace` and `cargo clippy -p espforge-schema --all-targets` and record clean baseline.
- [ ] **P0.2 — Verify `clippy.toml` lint enforcement:** Confirm `#[cfg_attr(not(test), deny(...))]` stays at the top of `src/lib.rs` throughout all moves.
- [ ] **P0.3 — Optional diagnostic baseline test:** Add a quick unit test (or verify existing error tests in `lib.rs`, `driver.rs`, `peripheral.rs`) confirming exact error messages, labels, and `span` ranges for:
  - Unknown top-level node
  - Invalid KDL syntax
  - Duplicate tag across composed sources (`load_composed`)
  - Broken `to=` / `see_also` / `compose` references
  - Invalid `driver` template placeholder and `peripheral` hole

**Exit Criteria:** All existing unit tests, doc tests, and `proptest` suites pass untouched.

---

### Phase 1: Shared Error Context & KDL Reader (`error.rs`, `kdl_read.rs`)

**Objective:** Replace scattered KDL helper functions and raw `&mut Vec<SchemaError>` plumbing with one uniform infrastructure layer (modeled on `serde_derive_internals`'s `ctxt.rs`).

#### Work Items
- [ ] **P1.1 — Create `src/error.rs`:**
  - Move `SchemaError` out of `lib.rs` (re-export as `pub use error::SchemaError;` in `lib.rs`).
  - Introduce `pub(crate) struct SchemaCtxt { errors: Vec<SchemaError> }` with:
    - `push(&mut self, span: Range<usize>, msg: impl Into<String>, label: impl Into<String>)`
    - `push_node(&mut self, node: &KdlNode, msg: impl Into<String>, label: impl Into<String>)`
    - `push_entry(&mut self, entry: &KdlEntry, msg: impl Into<String>, label: impl Into<String>)`
    - `extend(&mut self, errors: Vec<SchemaError>)`
    - `is_empty(&self) -> bool` / `into_sorted_errors(self) -> Vec<SchemaError>` (sorts by `span.start` once on exit).
- [ ] **P1.2 — Create `src/kdl_read.rs`:**
  - Consolidate span & node helpers:
    - `node_range(n: &KdlNode) -> Range<usize>`
    - `entry_range(e: &KdlEntry) -> Range<usize>`
    - `children(node: &KdlNode) -> &[KdlNode]`
    - `positional_strings(node: &KdlNode, cx: &mut SchemaCtxt) -> Vec<(String, Range<usize>)>`
    - `positional_string(node: &KdlNode, cx: &mut SchemaCtxt) -> Option<(String, Range<usize>)>`
    - `positional_u32(node: &KdlNode, cx: &mut SchemaCtxt) -> Option<u32>`
    - `positional_i128(node: &KdlNode) -> Option<i128>`
    - `props(node: &KdlNode, key: &str, cx: &mut SchemaCtxt) -> Vec<(String, Range<usize>)>`
    - `prop(node: &KdlNode, key: &str, cx: &mut SchemaCtxt) -> Option<(String, Range<usize>)>`
    - `prop_u32(node: &KdlNode, key: &str, cx: &mut SchemaCtxt) -> Option<u32>`
    - `prop_flag(node: &KdlNode, key: &str) -> bool` and strict `flag_prop(node: &KdlNode, key: &str, cx: &mut SchemaCtxt) -> Option<bool>`
    - `child_string(...)`, `child_flag(...)`, `flag_node(...)`
  - Consolidate shared scalar/identifier validators:
    - `pub fn hex_byte(text: &str) -> Option<u8>` (delete duplicate `literal_hex` in `lib.rs`!)
    - `parse_range<T: std::str::FromStr + Ord>(text: &str) -> Option<(T, T)>` (replaces both `lib.rs`'s `u32` version and `peripheral.rs`'s `u8` version)
    - `is_rust_path(text: &str) -> bool`
    - `is_interface_name(name: &str) -> bool` (replaces inline closure in `driver.rs` `"provides"` arm, fixing the leading-digit divergence)
    - `parse_requires_runtime(node: &KdlNode, cx: &mut SchemaCtxt) -> Option<String>`
    - `diag_code_prop(node: &KdlNode, key: &str, cx: &mut SchemaCtxt) -> Option<DiagCode>` (replaces `code_prop` in `peripheral.rs` and unifies with `recipe` `invalid=` parsing).
- [ ] **P1.3 — Adopt `SchemaCtxt` & `kdl_read` incrementally:**
  - Keep `err(...)` compatibility wrapper temporarily if needed during Phase 1, then migrate `lib.rs`, `driver.rs`, and `peripheral.rs` to `kdl_read`.
  - Keep `chips::load(...) -> Result<Vec<ChipDef>, Vec<String>>` public signature unchanged; optionally reuse pure non-error helpers from `kdl_read` where zero error-format change occurs.

**Exit Criteria:** Zero duplicate `hex_byte`/`literal_hex` or `parse_range` implementations; `cargo test -p espforge-schema` passes.

---

### Phase 2: Unify Template Placeholder Scanning (`syntax.rs`)

**Objective:** Replace the 3 independent `{placeholder}` scanners across `syntax.rs`, `driver.rs`, and `peripheral.rs` with one battle-tested scanner in `syntax.rs`.

#### Work Items
- [ ] **P2.1 — Parameterize `syntax::substitute`:**
  - Define a small internal config or helper in `syntax.rs`:
    - `allow_escaped_braces: bool` (`{{` / `}}` literal braces, needed by `peripheral.rs`)
    - `allow_colon: bool` (`{pin:sda}` / `{param:frequency}` / `{bind:cs}`, needed by `peripheral.rs`)
  - Ensure `\"` inside string literals is handled consistently across all modes (fixes the missing escape tracking in `driver::first_placeholder`).
- [ ] **P2.2 — Add `syntax::extract_holes` / `syntax::first_hole`:**
  - Implement `extract_holes(text: &str, allow_escaped_braces: bool) -> Vec<String>` and `first_hole(text: &str) -> Option<String>` using the same string-literal state machine.
  - Replace:
    - `driver::substitute`
    - `driver::first_placeholder`
    - `driver::validate_placeholders` (can call `extract_holes` or shared validator)
    - `peripheral::substitute_template`
    - `peripheral::template_holes`
- [ ] **P2.3 — Expand `syntax.rs` property tests:**
  - Verify `proptest!` in `syntax.rs` exercises both `allow_escaped_braces = true/false` and `\"` inside string literals without panicking.

**Exit Criteria:** Only one `{placeholder}` scanner exists in the entire crate (`src/syntax.rs`); `driver.rs` and `peripheral.rs` contain zero character-by-character brace loops.

---

### Phase 3: Extract `deps/`, `options.rs`, and `service.rs`

**Objective:** Move self-contained domain concepts and their parsers out of `lib.rs`.

#### Work Items
- [ ] **P3.1 — Create `src/deps/` (`mod.rs` + `requirement.rs`):**
  - Move `Dependency` and its methods (`source_kind`, `same_source`, `absorb`, `use_mode`) from `lib.rs` into `src/deps/mod.rs`.
  - Move `src/requirement.rs` into `src/deps/requirement.rs` (`pub(crate) mod requirement;` or `mod requirement;`).
  - Move `parse_dependency` from `driver.rs` into `src/deps/parse.rs` (or `src/deps/mod.rs`) since both `driver` and `peripheral` call it!
  - Move `Dependency` unit tests from `lib.rs` into `src/deps/mod.rs`.
  - Re-export `pub use deps::Dependency;` in `lib.rs`.
- [ ] **P3.2 — Create `src/options.rs`:**
  - Move `Kind`, `Compat`, `Requires`, `OptionDef` from `lib.rs` into `src/options.rs`.
  - Move `parse_options` and `parse_option` into `src/options.rs`.
  - Add focused unit tests for `options` parsing (invalid kind, missing choices, list default, duplicate option).
  - Re-export `pub use options::{Compat, Kind, OptionDef, Requires};` in `lib.rs`.
- [ ] **P3.3 — Create `src/service.rs`:**
  - Move `ServiceRecipe`, `ServiceField` from `lib.rs` into `src/service.rs`.
  - Move `parse_service_recipe`, `parse_service_field` from `lib.rs` into `src/service.rs`.
  - Move `SERVICE_RECIPE` tests from `lib.rs` into `src/service.rs`.
  - Re-export `pub use service::{ServiceField, ServiceRecipe};` in `lib.rs`.

**Exit Criteria:** `lib.rs` shrinks by ~600+ lines; `Dependency` is co-located with `requirement.rs` and `parse_dependency`; all public exports remain identical.

---

### Phase 4: Restructure `driver/` and `peripheral/`

**Objective:** Give `driver` and `peripheral` ownership of their own public model structs, cleanly separating KDL parsing from compilation/attachment, and removing `load_composed`'s `clone()`/`drain()` workaround.

#### Work Items
- [ ] **P4.1 — Convert `driver.rs` into `src/driver/`:**
  - `src/driver/mod.rs`:
    - Move `DriverRecipe`, `DeviceArg`, `CtorArg`, `Step`, `Runtimes`, `AsyncMode`, `RmtBusDirection`, `RmtBusIdle`, `RmtBusConfig`, `PoolBus`, `RecipePart`, `PartAttr`, `PartSource`, `AddressNeed`, `USABLE_I2C_ADDRESSES` from `lib.rs` into `driver/mod.rs`.
    - Re-export all of them in `lib.rs` (`pub use driver::{...};`).
  - `src/driver/parse.rs`:
    - Internal `*Decl` structs (`TransportDecl`, `BusDecl`, `PinDecl`, `Level`, `Pull`, `RuntimeDecl`, `StepDecl`, `Codegen`, `MapDecl`, `MapValue`, `BusBinding`).
    - `parse_driver` signature changed from `(&KdlNode, &mut Schema, &mut Vec<SchemaError>)` to accept read-only lookup slices/context: `(&KdlNode, &[PeripheralDecl], &mut Schema, &mut SchemaCtxt)` (or pass `&[PeripheralDecl]` into `binding_for` / `pool_of`).
    - `parse_transport`, `parse_bus`, `parse_pin`, `parse_compose`, `parse_codegen`, `parse_runtime`, `parse_step`, `parse_map`.
  - `src/driver/compile.rs`:
    - `build_recipe`, `parse_constructor`, `parse_steps`, `wrapped_argument`, `sentinels`, `template_text`, `add_bus_attrs`, `add_union_bus_attrs`, `absorb_dependency`, `implementation_dependency`, `pin_template`, `validate_type`, `validate_type_in`, `validate_expr`.
  - Keep existing unit tests & `proptest` (`arbitrary_driver_text_never_panics`) wired up in `driver/mod.rs` (or `driver/tests.rs`).
- [ ] **P4.2 — Convert `peripheral.rs` into `src/peripheral/`:**
  - `src/peripheral/mod.rs`:
    - Public types: `PeripheralDecl`, `PeripheralKind`, `IdRule`, `IdLimit`, `PeripheralName`, `PeripheralPin`, `PinUsage`, `PeripheralParam`, `PeripheralSlot`, `ParamKind`.
  - `src/peripheral/parse.rs`:
    - `parse_peripheral`, `parse_ids`, `parse_peripheral_name`, `parse_pin`, `parse_param`, `parse_slot`, `parse_binding`, `parse_codegen`, `parse_codegen_runtime`, `validate_templates`, `validate_codegen`, `check_hole`.
  - `src/peripheral/attach.rs`:
    - `attach(schema: &mut Schema, cx: &mut SchemaCtxt)` — attaches `PeripheralDecl`s to `# peripherals` elements, synthesizes `Element`s for external `peripheral` blocks with inline element fields, and validates pin/param/attribute consistency.
  - Keep existing unit tests & `proptest` (`arbitrary_peripheral_text_never_panics`) intact.

**Exit Criteria:** `driver` and `peripheral` each own their types, parsing, and compilation/attachment; no file exceeds ~550–650 lines.

---

### Phase 5: Core Schema Model, Validation Passes & Thin `lib.rs` (`schema.rs`, `check.rs`)

**Objective:** Separate the core schema AST (`Schema`, `Section`, `Element`, `AttrDef`, `AttrKind`, `Recipe`, `Example`) from composition/cross-validation (`load`, `load_all`, `load_composed`, `extend`, `check_references`, `check_compositions`).

#### Work Items
- [ ] **P5.1 — Create `src/schema.rs`:**
  - Move `RESERVED_NAMES`, `Schema`, `Section`, `Element`, `Recipe`, `Example`, `AttrDef`, `AttrKind` from `lib.rs`.
  - Move `parse_section`, `parse_element`, `parse_recipe`, `parse_example`, `parse_attr`, `check_default`, `build_kind` into `src/schema.rs` (or `src/schema/mod.rs` + `src/schema/parse.rs` if preferred).
- [ ] **P5.2 — Create `src/check.rs`:**
  - Move `load`, `load_all`, `load_composed`, `parse_into`, `Schema::extend` from `lib.rs` into `src/check.rs`.
  - Move `check_references`, `check_compositions`, `literal_fits` into `src/check.rs`.
  - Simplify `load_composed`: remove `one.peripherals = schema.peripherals.clone(); ... one.peripherals.drain(..inherited);` by passing `&schema.peripherals` as read-only lookup context into `parse_into` -> `driver::parse_driver`.
  - Structure `load_all` / `load_composed` as clear sequential pipeline passes:
    1. Parse each source into `Schema` (collecting errors in `SchemaCtxt`)
    2. `peripheral::attach(&mut schema, &mut cx)`
    3. `schema.capabilities = capability::build(&schema)`
    4. `check_references(&schema, &mut cx)`
    5. `check_compositions(&schema, &mut cx)`
- [ ] **P5.3 — Slim `src/lib.rs` down to a pure crate facade (~100–130 lines):**
  - Keep crate-level docs and `#![cfg_attr(not(test), deny(...))]`.
  - Declare modules (`pub mod capability;`, `pub mod catalogue;`, `pub mod chips;`, `pub mod manifests;`, `pub mod syntax;`, `pub mod vocabulary;`, and private `mod check; mod deps; mod driver; mod error; mod kdl_read; mod options; mod peripheral; mod schema; mod service;`).
  - Keep all `pub use ...` re-exports matching the pre-refactor public API 1:1.
  - Keep `SCHEMA_KDL`, `PERIPHERALS_SCHEMA_KDL`, `SERVICES_SCHEMA_KDL`, and `schema() -> &'static Schema`.
  - Distribute `lib.rs` integration/schema-contract tests appropriately (`schema.rs` for element/recipe parsing, `check.rs` for composition/bundled-schema tests).

**Exit Criteria:** `src/lib.rs` is ~120 lines; `check.rs` owns all multi-source loading and cross-entity validation; no `clone() + drain()` hack remains in `load_composed`.

---

### Phase 6: Final Verification & Polish

**Objective:** Confirm zero regressions across the entire `espforge` workspace and tighten internal ergonomics.

#### Work Items
- [ ] **P6.1 — Verify full public API parity:**
  - Run `cargo doc -p espforge-schema --no-deps` and verify every public module and re-export renders cleanly with zero broken intra-doc links.
- [ ] **P6.2 — Run workspace tests & clippy:**
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace` (including `espf` example fragment parsing, `espforge-elements`, `espforge-emit`, and property tests).
- [ ] **P6.3 — Optional follow-up hardening (separate PR):**
  - Consider bringing `chips.rs`'s `reject_unknown_props` pattern to `kdl_read.rs` for `element`, `driver`, and `peripheral` blocks if stricter typo detection on KDL attributes is desired (deferred from this refactor so diagnostic behavior stays 100% unchanged during the structural move).

---

## 5. Summary Checklist

| Phase | Primary Files Created / Touched | Risk | Public API Change? |
| :--- | :--- | :--- | :--- |
| **0. Baseline** | Tests / Clippy verification | None | No |
| **1. Error & KDL Reader** | `error.rs`, `kdl_read.rs` | Low | No |
| **2. Unified Template Scanner** | `syntax.rs`, `driver.rs`, `peripheral.rs` | Low | No (fixes `\"` edge case in `first_placeholder`) |
| **3. Deps, Options, Service** | `deps/`, `options.rs`, `service.rs` | Low | No |
| **4. Driver & Peripheral Split** | `driver/{mod,parse,compile}.rs`, `peripheral/{mod,parse,attach}.rs` | Medium | No |
| **5. Schema, Checks & Thin Facade** | `schema.rs`, `check.rs`, `lib.rs` | Medium | No |
| **6. Verification** | Full workspace `test`, `clippy`, `doc` | None | No |
```
