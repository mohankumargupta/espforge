This revised plan is a **major improvement** over the first draft. Grounding it in the real file sizes (`driver.rs` at 4,833 lines > `lib.rs` at 3,718 lines), dropping `SchemaCtxt`, sequencing pure moves before hard splits, and explicitly baking in `AGENTS.md` + plans 23/24 makes it far more practical and lower-risk.

Here is a quick audit of what you got right and **four concrete catches** worth fixing in the doc before starting Phase 1:

---

### What Works Really Well

* **Dropping `SchemaCtxt`:** Keeping `&mut Vec<SchemaError>` and `err(span, msg, label)` eliminates massive signature churn across 146 tests and dozens of functions for virtually zero benefit.
* **Pure moves first (Phases 1–3 before 4–6):** Extracting `error.rs`, `kdl_read.rs`, `deps/`, `options.rs`, `service.rs`, and unifying the `{placeholder}` scanner shrinks `lib.rs` and `driver.rs` *before* doing the trickier structural splits.
* **Explicitly naming the 2 behavior changes:** Calling out `provides "1net"` and `\"` inside `first_placeholder` (plus tests for `ids range > 255` and `load_composed` cross-file `bus` resolution) ensures nothing sneaks through unnoticed.
* **Workspace constraints (`AGENTS.md` & plans 23/24):** Capturing the 97-file footprint, zero new crates, no version bump, and no workflow edits keeps the refactor tightly scoped.

---

### 4 Concrete Catches to Fix in the Plan

#### 1. `peripheral/parse.rs` will exceed your 950-line ceiling
In Section 2.5 you set the bar at **"no source file over 950 lines, tests excluded"**, and in Phase 5 you split `peripheral.rs` (1,775 lines of code) into `peripheral/{mod,parse,attach}.rs`:
* `peripheral/mod.rs` (the public structs/enums) is ~220 lines.
* `peripheral/attach.rs` (`attach`) is ~140 lines.
* That leaves **`peripheral/parse.rs` at ~1,400 lines** — well over 950.

**Fix:** Mirror `driver/` by adding `peripheral/codegen.rs` (moving `parse_codegen`, `parse_codegen_runtime`, `validate_templates`, `validate_*_template`, `validate_codegen`, `check_hole`, `set_once` — ~450 lines). That brings `peripheral/parse.rs` down to ~900 lines (or lower once `substitute_template` and `template_holes` move to `syntax.rs` in Phase 3).

#### 2. `driver/dependency.rs` vs `deps/` — and `driver/blocks.rs` at ~930 lines
* Right now `peripheral.rs` calls `driver::parse_dependency` — the **only** reason `peripheral` depends on `driver`. If you move `parse_dependency` into `deps/` during **Phase 2** (alongside `Dependency` and `requirement.rs`), you break that `peripheral -> driver` coupling cleanly. What's left (`absorb_dependency` and `implementation_dependency`) is only ~50 lines and can live directly in `driver/compile.rs` or `driver/parse.rs` instead of needing a separate `driver/dependency.rs`.
* `driver/blocks.rs` is estimated at ~930 lines, right against the 950-line limit. Splitting out `driver/codegen.rs` (`parse_codegen`, `parse_runtime`, `parse_step`, `parse_steps`, `parse_map`) keeps every `driver/` file comfortably under ~600 lines.

#### 3. Small factual correction about `syntax.rs`
In Section 1 / 2.4, the plan says: *"False: `syntax.rs` has one test and no proptest."*
* Looking at `syntax.rs`, its **one** test *is* a `proptest!` (`a_template_is_never_a_panic`), and it has zero plain `#[test]` unit tests.
* Your plan for Phase 3 (**put the new scanner proptests in `tests/properties.rs`**, plus unit tests for `\"` escaping and `allow_escaped_braces`/`allow_colon`) is still the right call — just tweak that line in the table so the fact check stays 100% accurate.

#### 4. Watch `schema.rs` size in Phase 6
After removing `DriverRecipe` & friends, `Dependency`, `OptionDef`, `ServiceRecipe`, `SchemaError`/`kdl_read`, and `check.rs`, `schema.rs` will land around ~750–850 lines of code (under 950, so it passes as-is — just don't be surprised if `schema.rs` ends up close to `schema/{mod,parse}.rs` territory).

---

### Verdict

With those two small layout tweaks (`peripheral/codegen.rs` and `driver/codegen.rs` + moving `parse_dependency` into `deps/`), **this plan is ready to execute as written**.
