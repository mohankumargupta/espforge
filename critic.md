This is a **very clean execution** of the refactoring. You hit every major architectural target while keeping the public API surface intact.

---

### What Landed Particularly Well

1. **`src/lib.rs` is now a true ~145-line facade:**
   * All models, KDL parsers, composition passes, and tests are out of `lib.rs`.
   * Every downstream symbol (`Schema`, `Element`, `DriverRecipe`, `PeripheralDecl`, `ServiceRecipe`, `OptionDef`, `Dependency`, `SchemaError`, `hex_byte`, `load*`, `schema()`, and public submodules) stays exported identically via `pub use`.

2. **`deps/` broke the `peripheral -> driver` coupling:**
   * Moving `Dependency` + `parse_dependency` + `requirement.rs` into `src/deps/` removed the awkward cross-module dependency where `peripheral` reached into `driver` just to parse a `dependency` block.

3. **One `{placeholder}` scanner in `src/syntax.rs`:**
   * `pieces(text, style)` + `HoleStyle::{DRIVER, PERIPHERAL}` cleanly replaced all three separate scanners.
   * `\"` escaped quotes inside string literals are now handled everywhere, and `hole_names` in `peripheral/codegen.rs` also gets string-literal awareness for free.
   * Property tests in both `syntax.rs` and `tests/properties.rs` plus the regression test in `driver/tests/template.rs` cover both styles well.

4. **`driver/` and `peripheral/` splits are balanced and readable:**
   * Adding `driver/codegen.rs` and `peripheral/codegen.rs` kept every source file focused and well below the 950-line cap.
   * Moving the 60 driver tests and 18 peripheral tests into `driver/tests/` and `peripheral/tests/` by area makes finding and adding tests dramatically easier.

5. **`kdl_read.rs` + `error.rs` eliminated the duplicated scalars:**
   * One `hex_byte` (no more `literal_hex`), one generic `parse_range<T>`, one `is_interface_name` (now rejecting `"1net"` in `driver` manifests too, with a test for it), and one `is_rust_path`.

---

### Minor Polish Worth Catching (Small / Non-Blocking)

1. **Formatting (`cargo fmt`):**
   There are a few minor indentation glitches from the test moves:
   * `src/driver/tests/bus.rs` (around `a_busless_driver_loads_without_a_bus_attribute`: extra indent on `);` and `assert!`)
   * `src/driver/tests/blocks.rs` (around `a_composition_needs_a_known_driver_on_the_same_bus` and `a_composed_driver_cannot_compose_again`)
   * `src/peripheral/tests/attach.rs` (around `the_bundled_catalogue_declares_its_binding_contracts`)
   Running `cargo fmt -p espforge-schema` will clean all of them up.

2. **Intra-doc link in `src/driver/mod.rs`:**
   Line 11 still has ``[`Element`]`` unqualified (whereas line 384 was updated to ``[`crate::Element::dependencies`]``). Changing line 11 to ``[`crate::Element`]`` avoids broken-link warnings under `--document-private-items`.

3. **`lib.rs` still holds `KdlEntry`, `KdlNode`, `Range` purely for `use crate::*;`:**
   In `src/lib.rs`, `use kdl::{KdlEntry, KdlNode};` and `use std::ops::Range;` are no longer used by `lib.rs` itself — they only exist because submodules (`options.rs`, `service.rs`, `driver/parse.rs`, etc.) use `use crate::*;`. Totally fine to leave as-is for now, or if you ever want `lib.rs` even cleaner, submodules can import from `crate::kdl_read` / `kdl` / `std::ops::Range` directly and drop the `pub(crate) use` list in `lib.rs`.

4. **Two tiny structural leftovers (optional):**
   * `driver/blocks.rs::child_integer` is only called by `driver/bus.rs` (for RMT properties), so it fits better in `driver/bus.rs` or `kdl_read.rs`.
   * `check.rs::load_composed` still has the `one.peripherals = schema.peripherals.clone(); ... drain(..inherited);` workaround. Since `peripherals.kdl` is tiny it's harmless, and you can clean it up anytime by passing `&[PeripheralDecl]` into `driver::parse_driver`.

---

### Quick Verification Checklist

If you haven't run these after the final move yet:
```bash
cargo fmt -p espforge-schema -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc -p espforge-schema --no-deps
```

Overall, the crate went from three overloaded files with duplicated scanners/parsers to a clean, acyclic, domain-modular compiler pipeline without changing a single public API signature.
