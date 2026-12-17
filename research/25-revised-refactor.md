# Revised Plan: Refactoring `espforge-schema`

This file corrects `25-refactor-espforge-schema.md` and adds missing points.
It replaces `25-espforge-schema-ideas.md` as the design note for this work.

## 1. Why a revision

The first plan is mostly correct. Its goal is good: split the crate by concern and keep the public API.
But some facts are stale, one phase gives little for its cost, and it misses the largest file.

### Facts checked against the code

| Claim in the first plan | Actual state |
| :--- | :--- |
| `lib.rs` is about 1900 lines | `lib.rs` is 3718 lines: 2985 code, 733 tests |
| `lib.rs` is the bottleneck | `driver.rs` is 4833 lines: 3379 code, 1454 tests. It is larger. |
| `driver.rs` is about 1600 lines | It is 4833 lines |
| Three `{placeholder}` scanners exist | True: `syntax.rs`, `driver.rs`, `peripheral.rs` |
| `hex_byte` and `literal_hex` duplicate each other | True |
| `parse_range` is duplicated | True: `u32` in `lib.rs`, `u8` in `peripheral.rs` |
| `provides` checks differ between `lib.rs` and `driver.rs` | True: `driver.rs` accepts a leading digit |
| `load_composed` clones and drains `peripherals` | True |
| `syntax.rs` proptests cover both scanner modes | False: `syntax.rs` has one test, which is a proptest (`a_template_is_never_a_panic`). It has no plain unit tests. The proptests are in `syntax.rs`, `driver.rs`, `peripheral.rs` and `tests/properties.rs`. |

### File sizes today

| File | Total | Code | Tests |
| :--- | ---: | ---: | ---: |
| `driver.rs` | 4833 | 3379 | 1454 |
| `lib.rs` | 3718 | 2985 | 733 |
| `peripheral.rs` | 2140 | 1775 | 365 |
| `chips.rs` | 1100 | 642 | 459 |
| `capability.rs` | 828 | 572 | 256 |
| `syntax.rs` | 556 | 528 | 28 |
| `requirement.rs` | 284 | 213 | 71 |
| `vocabulary.rs` | 247 | 247 | 0 |
| `catalogue.rs` | 217 | 217 | 0 |
| `manifests.rs` | 87 | 87 | 0 |

Test counts: 146 unit tests in `src/` (60 in `driver.rs`, 30 in `lib.rs`, 24 in `chips.rs`, 18 in `peripheral.rs`, 8 in `requirement.rs`, 5 in `capability.rs`, 1 in `syntax.rs`) plus `tests/properties.rs`.

## 2. Changes to the plan

### 2.1 Fix the target: `driver.rs` is the main file

The first plan splits `driver.rs` into `parse.rs` and `compile.rs`.
The result would be two files of about 1700 and 1050 lines.
That misses the 550–650 line goal by a wide margin.

Split `driver/` by the blocks it reads:

```text
src/driver/
├── mod.rs        # public model types moved from lib.rs, mod tree, re-exports (~450)
├── parse.rs      # parse_driver, dispatch, binding_for, pool_of (~560)
├── bus.rs        # parse_bus, parse_transport, add_bus_attrs, add_union_bus_attrs (~760)
├── blocks.rs     # parse_pin, parse_compose (~280)
├── codegen.rs    # parse_codegen, parse_runtime, parse_step, parse_steps, parse_map (~550)
├── compile.rs    # build_recipe, absorb_dependency, implementation_dependency (~630)
├── template.rs   # parse_constructor, wrapped_argument, sentinels, template_text,
│                 # substitute, validate_*, pin_template, pin_alias (~480)
└── tests/        # the 60 existing tests, one file per area (tests stay large)
```

Use a realistic size limit for this crate: **no source file over 950 lines, tests excluded**.
Move codegen parsing to `codegen.rs`: without it, `blocks.rs` sits at ~930 lines.

`parse_dependency` leaves `driver/` in Phase 2 and moves to `deps/`, together with
`Dependency` and `requirement.rs`. This removes the `peripheral -> driver` dependency.
`peripheral.rs` is the only code outside `driver` that calls `parse_dependency`.

### 2.2 Drop `SchemaCtxt`

The first plan replaces `&mut Vec<SchemaError>` with a `SchemaCtxt` struct.
That struct does the same job as the vector already does.
It changes the signature of nearly every function in the crate.
The gain is close to zero.

Keep these two parts of Phase 1:

- Move `SchemaError` to `error.rs` and re-export it from `lib.rs`.
- Create `kdl_read.rs` for the shared readers and scalar parsers:
  `node_range`, `entry_range`, `children`, `positional_strings`, `prop`, `props`,
  `child_string`, `child_flag`, `prop_u32`, `positional_u32`, `hex_byte`,
  `parse_range<T>`, `is_rust_path`, `is_interface_name`, `parse_requires_runtime`.

Keep `err(span, msg, label)` as a free function. Do not wrap the error list.

### 2.3 List the behavior changes

The first plan says it makes no behavior change, then makes two.
Name them and add one test for each.

1. **`provides` in `driver.rs`.** The inline check allows a leading digit (`"1net"`).
   `is_interface_name` rejects it. After the fix, `"1net"` is an error in a driver manifest too.
   Test: one driver recipe with `provides "1net"` gives the interface-name error.
2. **`first_placeholder` in `driver.rs`.** It ignores `\"` escapes inside string literals.
   After the switch to the shared scanner, a literal with an escaped quote scans correctly.
   Test: one template with `\"` inside a string literal gives the same holes as the shared scanner.

`load_composed` (removing the clone and drain) and `parse_range` (one generic parser) should not change any diagnostic.
Check that with tests for:

- a `peripheral` `ids range` above 255 still fails;
- a `load_composed` source still resolves `bus "<kind>"` against earlier sources.

### 2.4 Fix Phase 2 test locations

`syntax.rs` has one test and it is a proptest. Do these steps:

- Add the shared scanner options (`allow_escaped_braces`, `allow_colon`) in `syntax.rs`.
- Extend `tests/properties.rs` with proptests for both options and for `\"` inside strings.
- Keep the existing proptests in `driver.rs` and `peripheral.rs` as the no-panic guard.

### 2.5 Realistic exit criteria

Replace "no file exceeds 550–650 lines" with these:

- No source file over 950 lines, tests excluded.
- `lib.rs` is a facade of about 130 lines.
- One `{placeholder}` scanner in the crate.
- One `hex_byte` and one `parse_range`.
- All 146 unit tests and all property tests pass.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo doc -p espforge-schema --no-deps` has no broken links.

### 2.6 Test locations per phase

Tests stay next to the code they cover. Decide the test file at the start of each phase, so no test is lost or duplicated.

| Phase | Tests go to |
| :--- | :--- |
| 1 | No test moves. |
| 2 | `Dependency` tests to `deps/mod.rs` (or `deps/tests.rs`); `service_recipe` tests to `service.rs`; `options` tests to `options.rs`. |
| 3 | Scanner proptests stay in `syntax.rs`, `driver.rs` and `peripheral.rs`; new scanner proptests go in `tests/properties.rs`. |
| 4 | The 60 driver tests move to `driver/tests/`, split by area (parse, bus, blocks/codegen, compile/template). |
| 5 | The peripheral tests move to `peripheral/tests/`, split by area (parse, codegen, attach). |
| 6 | The `lib.rs` tests move to `schema.rs` (elements, attrs, recipes, options) and `check.rs` (composition, bundled schema). |

`schema.rs` should land at about 750–850 lines of code after Phase 6. It stays one file (under the 950-line limit). Split it into `schema/` only if it grows over the limit.

## 3. Order of work

Run the pure moves first. They are easy to check and they shrink the big files before the hard split.

| Phase | Work | Risk | Behavior change |
| :--- | :--- | :--- | :--- |
| 0 | Confirm the baseline: `cargo test -p espforge-schema`, clippy | None | No |
| 1 | `error.rs` (move `SchemaError`) and `kdl_read.rs` (shared readers) | Low | No |
| 2 | Move `Dependency`, `requirement.rs` and `parse_dependency` to `deps/`, extract `options.rs` and `service.rs` from `lib.rs` | Low | No |
| 3 | Unify the `{placeholder}` scanner in `syntax.rs` | Low | Yes: `first_placeholder` escaping |
| 4 | Split `driver/` as in section 2.1 | Medium | Yes: `provides` leading digit |
| 5 | Convert `peripheral.rs` to `peripheral/{mod,parse,codegen,attach}.rs` | Medium | No |
| 6 | Extract `schema.rs` (model + parsers) and `check.rs` (load, load_all, load_composed, extend, check_references, check_compositions, literal_fits) | Medium | No |
| 7 | Slim `lib.rs` to a facade, final checks | Low | No |

Each phase must compile and pass `cargo test -p espforge-schema` before the next phase starts.

## 4. Points the first plan missed

1. **`driver.rs` is the main target.** Fix it together with `lib.rs`, not after.
2. **Check plans 23 and 24 first.** `23-seams-restructure.md` and `24-generalize-espforge-ir.md` also move work in and out of `espforge-schema` (codegen, chips, `espforge-ir`).
   Do this refactor first, then re-read those plans.
   Do not let the module layout fight their target boundaries.
3. **Keep the public API byte-for-byte.** 97 files in the workspace refer to `espforge_schema`.
   The re-exports in `lib.rs` must stay complete. Check with `cargo doc` and `cargo test --workspace`.
4. **Keep `chips.rs`, `capability.rs`, `catalogue.rs`, `manifests.rs`, `vocabulary.rs` untouched.** They are healthy.
5. **Do not add libraries.** Use `kdl`, `syn`, `quote`, `proc-macro2`, `semver` and `proptest` as they are today. No `serde`.
6. **Do not bump the workspace version and do not touch `.github/workflows/`.** These are the two rules in `AGENTS.md`.

## 5. What to keep from the ideas file

The comparison of five repositories gives only three useful ideas:

- a shared error accumulator (already in the code as `&mut Vec<SchemaError>`, so no change is needed);
- a split between raw KDL parsing and pure semantic checks (this is `schema.rs` and `check.rs`);
- a small set of named passes for `load_composed` (merge, attach peripherals, resolve links).

The rest of `25-espforge-schema-ideas.md` (`schemars`, `syn`, `rust-analyzer` details) does not apply. You can delete that file.

## 6. Summary checklist

| Phase | Files | Behavior change? |
| :--- | :--- | :--- |
| 0 | none | No |
| 1 | `error.rs`, `kdl_read.rs` | No |
| 2 | `deps/{mod,requirement,parse}.rs`, `options.rs`, `service.rs` | No |
| 3 | `syntax.rs`, `driver.rs`, `peripheral.rs`, `tests/properties.rs` | Yes: `\"` escaping |
| 4 | `driver/{mod,parse,bus,blocks,codegen,compile,template}.rs`, `driver/tests/` | Yes: `"1net"` rejected |
| 5 | `peripheral/{mod,parse,codegen,attach}.rs` | No |
| 6 | `schema.rs`, `check.rs` | No |
| 7 | `lib.rs` | No |
