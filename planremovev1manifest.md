# `planremovev1manifest.md`: Removing the v1 `element` driver manifest

**Status:** implementation plan
**Baseline:** `espforge` workspace `0.9.4`, branch `dev`
**Completes:** `architecture/journey-driver-manifest-v2.md` §5 ("Migration")
**Purpose:** delete the v1 `element "…" section="devices" { device_recipe … }`
driver-manifest format and every code path, test, fixture, warning, command and
document that exists only for it, while leaving the v2 pipeline, the generated
projects and the lockfile behaviour byte-identical.

---

## 0. Terms: what is being removed, and what is not

| Thing | Shape | Fate |
|---|---|---|
| **v1 driver manifest** | `element "<tag>" section="devices" { device_recipe { … } }`, plus optional `crate` / `expose` blocks and `format_version`-less files | **Removed** |
| **v2 driver manifest** | `driver "<tag>" { format_version 2 … }` | Kept; the only accepted format |
| **v1 pin recipe** | `element "<tag>" … { recipe pin="gpio" … }` used by `<led>` / `<button>` (`espforge-elements/src/devices/pin.rs`) | **Kept** — a different format, not a driver manifest |
| **`service_recipe`** | `element "<tag>" section="services" { service_recipe { … } }` (`services.schema.kdl`) | **Kept** |
| **The `element` KDL node** | Still used by `espf.schema.kdl` (peripherals, `led`, `button`, `rmt_*`) and `services.schema.kdl` | **Kept** |
| **Lockfile version 1** | `.espforge/drivers.lock` with manifest-hash-only entries, upgraded in memory (`espforge-core/src/drivers.rs`) | **Kept** — a lock format, not a manifest format |
| **`DeviceRecipe` / `Element.device_recipe` IR** | Shared by the v2 parser and the lowerer | Kept in Phases 1–2, renamed in Phase 3 so no v1 vocabulary remains |

The last row is the important distinction: v2 parses into the same typed
`DeviceRecipe` that `lower_recipe` interprets. Deleting the v1 *parser* must
not delete the shared IR. The plan removes the v1 vocabulary last, as a
mechanical rename with no behavioural change.

**Explicitly out of scope:** the `build.rs`-vs-`dynamic_attrs` split discussed
in `research/16-dynamic-vs-static-attrs.md`, new manifest features, and the
`recipe`/`service_recipe` interpreters. See §8.

---

## 1. Why now

`architecture/journey-driver-manifest-v2.md` line 213 already commits to this:
the frozen v1 file and the equivalence test are deleted "one release after v2
ships, together with the v1 branch in the lowerer." v2 has shipped: every
bundled driver is a `format_version 2` file under
`espforge-drivers/manifests/*.kdl`, and no shipped code reads a v1 manifest.
What is left is dead weight:

- a second parser for the same model (`parse_device_recipe` and its helpers,
  roughly 700 lines in `espforge-schema/src/lib.rs`);
- a v1→v2 text writer (`espforge-core/src/drivers.rs::migrate` and
  `migrate_element`, roughly 345 lines) plus the `espforge driver migrate`
  command;
- a deprecation warning (`warn_v1`) that can only fire for a format nothing
  else supports;
- a frozen fixture (`testing/fixtures/schema-v1/drivers.schema.kdl`) and the
  v1↔v2 equivalence oracle that reads it;
- two v1-only IR types (`PackageRef`, `Expose`) that v2 keeps populated purely
  as a compatibility shim.

Every one of those is a second source of truth for the same driver model. The
goldens, the manifest corpus and the generated-project compile tests already
pin v2 behaviour, so the oracle can be retired without losing coverage.

---

## 2. Invariants (must hold before and after)

1. Every bundled v2 manifest loads and lowers exactly as it does today.
2. Every shipped example and golden project emits byte-identical files.
3. External v2 manifests load from `drivers/`, `--driver-dir` and the cache,
   and `driver add/list/update/remove/verify` keep their output and lock
   entries.
4. `LockCrate` (the `krate` object in `.espforge/drivers.lock`) keeps the same
   `package`/`version`/`path` values for external drivers.
5. `driver verify` still re-hashes manifests and payloads; lockfile version 1
   is still read and upgraded in memory.
6. `recipe` (`<led>`/`<button>`), `service_recipe`, the `element` node and
   `SCHEMA_KDL`/`SERVICES_SCHEMA_KDL` continue to load.
7. Internal renames (Phase 3) do not touch generated output: rustc identifiers
   inside `espforge-schema`/`espforge-elements` are not emitted into projects.

v1 *user* support is the one thing intentionally dropped. That is a breaking
change for a project still carrying a v1 file; §7 R1 covers the release note
and the error message that replaces silent loading.

---

## 3. Inventory: every v1 trace

Line numbers are as of `0.9.4` and will drift; the symbols are the durable
reference.

### 3.1 `espforge-schema`

| File | Symbol / region | Action |
|---|---|---|
| `src/lib.rs` | `Format` enum, `Element::format`, `Format::as_str` (~168–193) | Delete |
| `src/lib.rs` | `Element::package`, `Element::expose` (~155–165) | Replace with `Element::implementation` (Phase 1) |
| `src/lib.rs` | `PackageRef`, `Expose` (~350–390) | Delete after call sites move |
| `src/lib.rs` | `Dependency::from_package`, `Dependency::from_expose` | Delete |
| `src/lib.rs` | `parse_into` arm `"element" => parse_element(..)` | **Keep** — core schema uses it |
| `src/lib.rs` | `parse_element` child arms `device_recipe`, `crate`, `expose` (~1445–1560) | Delete; add targeted `SCHEMA_V1_REMOVED` diagnostics |
| `src/lib.rs` | `parse_package`, `parse_expose` (~1643–1772) | Delete (see Phase 1 for `parse_package`'s temporary return type) |
| `src/lib.rs` | `parse_device_recipe`, `parse_runtimes`, `parse_path_child`, `parse_cs_polarity`, `parse_needs_address`, `parse_device_arg`, `slots` (~1918–2645) | Delete — v1-only helpers |
| `src/lib.rs` | `DEVICE_RECIPE` fixture and its `needs_address` tests (~4328–4391) | Delete; v2 fixed-address coverage stays in `driver.rs` and `manifests.rs` |
| `src/driver.rs` | "v1 compatibility fields" block that fills `package`/`expose` (~559–582) | Delete; fill `Element::implementation` directly |
| `src/driver.rs` | `implementation_dependency` returning `PackageRef` (~888–913) | Return `Option<Dependency>` |
| `src/driver.rs` | module doc "compiles into the v1 `Element` shape" (~10–13) | Reword to "the shared `Element`/`DriverRecipe` IR" (Phase 3) |
| `src/driver.rs` | test asserting `element.format == Format::V2` (~3432) | Delete with `Format` |

### 3.2 `espforge-elements`

| File | Symbol | Action |
|---|---|---|
| `src/model.rs` | `Driver::package`, `Driver::expose` (~1331–1333) | Replace with `Driver::external: bool` |
| `src/model.rs` | three `driver.package.is_some()` error-mapping branches (~1544, ~1805, ~2213) | Use `driver.external` |
| `src/model.rs` | `Board::driver_packages`, `Board::expose_deps` (~2317, ~2429) | Delete (no production caller; tests only) |
| `src/model.rs` | `Board::driver_dependencies` package/expose fallback (~2340–2365) | Drop the fallback; keep the `deps` fallback |
| `src/devices/recipe.rs` | `package: element.package.clone()`, `expose: element.expose.clone()` (~667–668) | `external: element.implementation.is_some()` |
| `src/lower.rs` | test reading `air.driver.package` (~2430) | Assert `element.implementation` / `driver.external` |
| `src/schema.rs` | `compose` tests built from v1 `element` + `device_recipe` text (~457–515) | Rewrite as v2 `driver` text, preserving what each test proves |
| `src/schema.rs` | `demo()` helper (~560) | Rewrite as a v2 driver |
| `src/registry.rs` | messages/comments "`device_recipe`" (~9, 62, 79, 131, 159) | Rename in Phase 3 |
| `src/devices/recipe.rs` | module/type docs "every `device_recipe`" (~1, 37, 48) | Rename in Phase 3 |

### 3.3 `espforge-core`

| File | Symbol | Action |
|---|---|---|
| `src/drivers.rs` | `warn_v1` (~185–196) and its two calls (~133, ~175) | Delete |
| `src/drivers.rs` | `Manifests::warnings` doc comment "`SCHEMA_V1_DEPRECATED` lines" (~61) | Keep the field (other warnings producers may use it), fix the comment |
| `src/drivers.rs` | `migrate`, `migrate_element`, `constructor`, `escape` (~1198–1543) | Delete |
| `src/drivers.rs` | tests `migration_rewrites_the_bundled_v1_fixture` (~1700) | Delete |
| `src/drivers.rs` | `lock_entry`, `add`, `install_cache`, `update` building `LockCrate` from `element.package` (~397, ~419, ~673, ~931, ~1089) | Build from `element.implementation` |
| `src/drivers.rs` | `resolve_package_paths` package-path loop (~563–572) | Delete; `driver.dependencies` already resolves the implementation path |
| `src/drivers.rs` | `manifest_element_text` error text "no `driver`/`element`" (~619) | Say `driver` only |

### 3.4 CLI and fixtures

| File | Symbol | Action |
|---|---|---|
| `espforge/src/commands/driver.rs` | module doc, `DriverCommand::Migrate`, execute arm, help test array (~1, 79–86, 173–181, 211) | Delete the subcommand; expected list becomes `["add","list","update","remove","verify"]` |
| `testing/fixtures/schema-v1/drivers.schema.kdl` | frozen v1 corpus | Delete the directory |
| `espforge-elements/tests/manifests.rs` | `load_v1`, `kind_for_migration`, `attr_map`, `assert_recipe_eq`, `every_bundled_tag_migrated_to_the_same_recipe` | Delete |
| `espforge-elements/tests/manifests.rs` | `every_bundled_tag_has_exactly_one_file_named_after_it`, `a_fixed_address_survives_the_migration` | Keep; rename the second to `a_fixed_address_is_preserved` (it only reads v2) |

### 3.5 Documentation that describes the removed commands

| File | Lines | Action |
|---|---|---|
| `architecture/journey-driver-manifest-v2.md` | 7–10, §5 (206–216) | Rewrite as "v1 was removed"; delete the migration walkthrough |
| `architecture/journey-driver-package.md` | 12–17, 47–78, 106 | Mark the walkthrough historical; point at `testing/fixtures/drivers/accel.kdl` |
| `docs/002-external-driver-manifest.md` | intro (§1) | One sentence: v1 `element`/`device_recipe` files are rejected |
| `research/06-multitransport.md` | 16–17, 52 | Add a historical banner; do not rewrite the research |
| `research/08-improve-ux.md` | 58 | Same banner (it lists `migrate` as a live subcommand) |
| `driverfixes.md` | 14, 91, 106, 179, 265–266, 297–300 | Add a status note that the v1 writer/oracle are gone; leave the historical design record |
| `README.md`, `docs/001-basics.md` | — | No v1/migrate references; no change |

`plandriverfixes.md` §1 and §2.1 talk about the v1 **pin recipe** for
`<led>`/`<button>`. That is the kept format (§0), so the plan leaves those
lines alone.

---

## 4. Prior research: what applies

| Source | Suggestion | Verdict |
|---|---|---|
| `architecture/journey-driver-manifest-v2.md` §5 | Delete the frozen v1 file, the equivalence test, and the v1 branch one release after v2 | **This plan.** It also corrects the record: there is no separate v1 branch in the lowerer; the shared `lower_recipe` reads the same IR, so what disappears is the v1 *parser* and its fixture |
| `research/06-multitransport.md` | "v1 `element` manifests are deprecated; `espforge driver migrate` stays single-bus"; lockfile needs no change | Confirms the lockfile is independent; the migration command itself is removed here, not extended |
| `research/16-dynamic-vs-static-attrs.md` §3 | Use `dynamic_attrs` for every recipe-driven element; stop generating `build.rs` `Attrs` for `device_recipe`/`service_recipe` tags | **Adjacent, not required.** Removing v1 does not change which validator v2 elements use; doing this at the same time would enlarge the risk surface. Follow-up |
| `research/17-apply-solidcraft-principles.md` §4 | Add a boundary test that `espforge-elements/src` has no tag-specific `device_recipe` branches | Becomes cheap after Phase 3; add the grep gate in §6.3 as the first version |
| `research/08-improve-ux.md` | Lists `driver … migrate` among supported subcommands | Documentation-only update (Phase 4) |
| `research/07-driver-external-limitations.md` | Notes the declarative extension mechanism | No v1 dependency; unaffected |

---

## 5. Phases

### Phase 0 — Record the baseline (no code change)

**Why:** every later phase must show zero generated-output churn, and the
registry's golden tests have had version-pinned drift before (see
`plandriverfixes.md` §6). Establish a clean, attributable baseline first.

**Steps**

1. On a clean `dev`, run the full gate in §6.1 and save the result. If the
   committed goldens already differ for release-version reasons, record that
   exact failure and do not "fix" it in this work.
2. Capture the generated-project diff for one blocking and one embassy example
   (`espforge gen --example ssd1306 --chip esp32c3 --out /tmp/before`, same for
   `helloworld`), so Phase 2's parser removal can be compared textually.
3. Note the current `.espforge/drivers.lock` produced by the
   `testing/fixtures/local-driver` fixture; Phase 1 must not change its
   `krate` object.

**Size:** S. **Exit:** a green-or-known-baseline record attached to the PR.

---

### Phase 1 — Replace `PackageRef`/`Expose` with `Dependency` (behaviour-preserving)

**Why first:** these two types are the only v1-era IR that v2 keeps alive. They
are also the riskiest removal because they feed lock entries, path resolution,
`driver add` output and the constructor-error mapping. Doing this **before**
deleting the v1 parser keeps the v1↔v2 oracle running while the representation
changes, so a mistake shows up as an oracle diff rather than a golden diff.

**Exact equivalence to preserve**

Today the v2 parser derives `package` only when `codegen.feature` is absent
(`espforge-schema/src/driver.rs:562`), and `parse_driver` rejects a driver with
neither a feature nor any dependency (`driver.rs:2125`). So for every loadable
v2 manifest:

```
element.package.is_some()  ==  element.device_recipe.feature.is_empty()
```

That identity is the replacement rule for the emission proxy; it is not a new
policy.

**Steps**

1. **Schema IR (`espforge-schema/src/lib.rs`)**
   - Add `pub implementation: Option<Dependency>` to `Element`, documented as
     "the crate the codegen type names; `None` for a bundled feature driver."
   - Delete `Element::package`, `Element::expose`, `PackageRef`, `Expose`,
     `Dependency::from_package`, `Dependency::from_expose`.
   - In `parse_element`, make `parse_package` return `Option<Dependency>` (the
     v1 parse path keeps working for one phase) and fold every `expose` entry
     into `dependencies` exactly as `from_expose` does today. Set
     `implementation` from the package node.
   - Do **not** change `DeviceRecipe::deps` in this phase; it is still the
     bundled `deps` list and `driver_deps()` reads it.

2. **v2 parser (`espforge-schema/src/driver.rs`)**
   - Change `implementation_dependency` to return `Option<Dependency>` (a
     clone of the chosen dependency) instead of `PackageRef`.
   - Set `Element::implementation` directly; delete the temporary
     `package`/`expose` compatibility block. Keep `dependencies` exactly as
     built today.

3. **Lowering/emission (`espforge-elements`)**
   - `Driver` (`model.rs`): replace `package`/`expose` with
     `external: bool`; set it in `devices/recipe.rs` from
     `element.implementation.is_some()`.
   - Replace all three `driver.package.is_some()` branches in `model.rs` with
     `driver.external`.
   - Delete `Board::driver_packages` and `Board::expose_deps`.
   - In `Board::driver_dependencies`, delete the package/expose fallback. The
     `element.dependencies` list already contains `from_package` and
     `from_expose` equivalents; keep the `driver.deps` fallback for bundled
     manifests with no dependency block.

4. **Host-side (`espforge-core/src/drivers.rs`)**
   - Add `LockCrate::from_dependency(&Dependency)` (package/version/path); use
     it in `lock_entry`, `add`, `install_cache` and `update` where
     `element.package` is read today.
   - `driver add`'s crate-name line: `element.implementation` package, else
     `espforge-drivers`.
   - `resolve_package_paths`: delete the separate `element.package` path loop.
     The v2 implementation dependency is already in `driver.dependencies`, and
     the v1 parse path puts it there via `from_package`; both are resolved by
     the loop above it. Verify with `offline_generation`.

5. **Tests**
   - `lower.rs`: the sht31 test asserts `air.driver.external` and
     `board.driver_dependencies()`; add the inverse assertion for `ssd1306`
     (`external == false`).
   - Add lock-entry tests (or extend the existing ones) proving the `krate`
     object is unchanged for an external manifest and absent for a bundled one.
   - The v1 oracle (`manifests.rs`) must still pass unchanged in this phase.

**Verify**

```sh
cargo test -p espforge-schema -p espforge-elements -p espforge-core
cargo test -p espforge-elements --test manifests
cargo test -p espforge --test offline_generation
cargo test -p espforge --test golden_projects -- --ignored
```

**Size:** M (about 15 files, no generated-output change). **Exit:** oracle
green, goldens byte-identical, lock fixture unchanged.

---

### Phase 2 — Delete the v1 front end, its command, warning and fixture

**Why one phase:** `migrate` reads v1 through `load_all`, and the oracle reads
the frozen fixture through the same v1 parser. Removing the parser alone breaks
both; removing them in the same change keeps `dev` green at every commit.

#### 2.1 A targeted error for a v1 file

`parse_element` keeps the `element` node (the core schema needs it), but the
`device_recipe`, `crate` and `expose` children get explicit arms before the
generic unknown-node arm:

```rust
"device_recipe" | "crate" | "expose" => errors.push(err(
    node_range(child),
    format!("`{}` is part of the removed v1 driver format", child.name().value()),
    "rewrite it as `driver \"<tag>\" { format_version 2 ... }`; see docs/002-external-driver-manifest.md",
)),
```

`driver add` and `gen` already print every `SchemaError` with its span, so a
user with a v1 file gets a pointed message instead of "expected summary,
description, attr, …".

#### 2.2 Remove the parser

- Delete `Format`, `Element::format`, `Format::as_str`.
- Delete `parse_package`, `parse_expose`, `parse_device_recipe`,
  `parse_runtimes`, `parse_path_child`, `parse_cs_polarity`,
  `parse_needs_address`, `parse_device_arg` and `slots` from
  `espforge-schema/src/lib.rs`.
- Delete the `device_recipe` / `package` / `expose` variables and validation
  rules from `parse_element` (including the "`{tag}` names a crate but has no
  `device_recipe`" check and the `dependencies` construction tied to `recipe.deps`
  that only v1 populated).
- Delete the `DEVICE_RECIPE` test fixture and its tests.
- `espforge-schema/src/driver.rs`: remove `format: Format::V2` and the format
  assertion.
- Keep `DeviceRecipe`, `DeviceArg`, `CtorArg`, `AddressNeed`, `Runtimes`,
  `AsyncMode`, `CsPolarity`, `Step`, `RecipePart`, `Element::recipe`,
  `Element::service_recipe` — all are v2/shared IR.

#### 2.3 Remove migration, the warning and the CLI subcommand

- `espforge-core/src/drivers.rs`: delete `migrate`, `migrate_element`,
  `constructor`, `escape` and the migration test.
- Delete `warn_v1` and both calls. Keep `Manifests.warnings` (project/pipeline
  consume it) but fix its doc comment so it no longer promises
  `SCHEMA_V1_DEPRECATED`.
- `espforge/src/commands/driver.rs`: delete the `Migrate` variant, its execute
  arm, the module-doc mention and update the subcommand test to
  `["add","list","update","remove","verify"]`.
- Update `manifest_element_text`'s "no `driver`/`element` beyond the core
  schema" error to "no `driver` beyond the core schema".

#### 2.4 Convert the tests that were written in v1 syntax

- `espforge-elements/src/schema.rs`:
  - `a_project_manifest_joins_the_composition` and
    `a_duplicate_tag_names_both_sources`, plus the `demo()` helper, become
    `driver "…" { format_version 2 … codegen { feature "…" … } }` text. Keep
    every assertion (source label, feature form, duplicate-tag message with
    both paths).
  - The bundled-manifest tests (`ssd1306`, `ili9341`, `scd4x`, `sht31`,
    `mhz19b`) already read v2 and stay.
- `espforge-elements/src/lower.rs`: any fixture built from v1 text is rewritten
  as the equivalent v2 driver; no assertion changes.

#### 2.5 Delete the fixture and the oracle

- Delete `testing/fixtures/schema-v1/`.
- In `espforge-elements/tests/manifests.rs`, delete `load_v1`,
  `kind_for_migration`, `attr_map`, `assert_recipe_eq` and
  `every_bundled_tag_migrated_to_the_same_recipe`.
- Keep `every_bundled_tag_has_exactly_one_file_named_after_it` and
  `a_fixed_address_survives_the_migration` (rename the latter to
  `a_fixed_address_is_preserved`).

**Why deleting the oracle is safe:** the oracle compared the v1 parser's typed
recipe with v2's. Once the v1 parser is gone there is nothing to compare. The
behaviour it protected is pinned by (a) the bundled-manifest corpus in
`espforge-elements/tests/manifests.rs`, (b) `golden_projects`, and
(c) `generated_projects_compile` / `offline_generation`. Phase 0 captured the
before state, and Phase 1 ran the oracle one last time with the new IR.

**Verify**

```sh
cargo test --workspace
cargo test -p espforge-elements --test manifests
cargo test -p espforge --test golden_projects -- --ignored
cargo test -p espforge --test generated_projects_compile -- --ignored
cargo test -p espforge --test compile_fail -- --ignored
cargo test -p espforge --test offline_generation
```

**Size:** L (roughly 1,500–1,800 deleted lines across schema, core, CLI, tests and the fixture).
**Exit:** all gates green; `rg` finds no v1 symbol outside the historical docs.

---

### Phase 3 — Rename the shared IR vocabulary

**Why:** the parser is gone, but `device_recipe` survives as a field name, a
type name, a method name and a thousand comments. Leaving it means the v1
format still shapes the code's language (and `research/17`'s boundary test can
never pass). This is a mechanical rename with **zero** generated output: none
of these identifiers is written into a project.

| Old | New |
|---|---|
| `DeviceRecipe` | `DriverRecipe` |
| `Element::device_recipe` | `Element::driver` |
| `Schema::device_recipes()` | `Schema::driver_recipes()` |
| `DeviceRecipeElement` | `DriverElement` (or `DriverRecipeElement`) |
| `lower_recipe` / `devices/recipe.rs` / `recipe` local names | Keep the module; rename only the doc comments and locals that say "device recipe" |
| comments "v1 …", "compiled into the v1 shape" | Neutral wording |

**Steps**

1. Rename the public types/fields/methods with `cargo check` after each crate
   to keep the diff reviewable.
2. Rename `espforge-elements/src/registry.rs` messages and
   `devices/recipe.rs` docs.
3. Do **not** rename `Element::recipe` (pin recipe) or `service_recipe`.
4. Do **not** rename the `devices/recipe.rs` module in this pass; it is the
   generic driver interpreter and the file move adds churn without removing a
   v1 trace. A later cleanup can move it to `devices/driver.rs`.

**Verify**

```sh
cargo test --workspace
cargo test -p espforge --test golden_projects -- --ignored   # expect zero diff
rg -n "device_recipe|DeviceRecipe|device_recipes" \
  --glob '!research/**' --glob '!architecture/**' --glob '!*.md' .
# expected: no matches
```

**Size:** M (mechanical). **Exit:** the grep is empty; goldens unchanged.

---

### Phase 4 — Documentation and release notes

1. **`architecture/journey-driver-manifest-v2.md`**
   - Replace the intro sentences (7–10) with: the v1 form was removed in
     `<release>`; v2 is the only format.
   - Replace §5 ("Migration") with a short "Removal" section: what
     `driver migrate` used to do, the one-line `driver` skeleton a user should
     write instead, and a pointer to `docs/002`.
   - Delete the sentence about the frozen fixture being kept for one release;
     state that it and the oracle are deleted.
2. **`architecture/journey-driver-package.md`**
   - Update the Phase 8 note (12–17): the v1 snippet is historical, `migrate`
     no longer exists, and the live fixture is
     `testing/fixtures/drivers/accel.kdl`.
   - Leave the walkthrough body as a historical record, but make the banner
     unambiguous.
3. **`docs/002-external-driver-manifest.md`**
   - In the intro, add one sentence: an `element` file with `device_recipe`,
     `crate` or `expose` is rejected with a "removed v1 format" error.
4. **`driverfixes.md`**
   - Append to the status block: the v1→v2 writer and the v1↔v2 oracle were
     removed in `<release>`; the references below are historical.
5. **`research/06-multitransport.md`, `research/08-improve-ux.md`**
   - Add a one-line "Historical: v1 manifests and `driver migrate` were
     removed in `<release>`" note where they describe the live CLI. Research
     documents are not rewritten; the banner prevents them being read as
     current.
6. **Release note**
   - There is no `CHANGELOG.md`; wherever releases are written (cargo-dist
     release body), add a **Breaking** entry: v1 `element`/`device_recipe`
     manifests no longer load; `espforge driver migrate` is removed; projects
     must already be `format_version 2`.
7. Do not change `README.md` or `docs/001-basics.md`; neither mentions v1.

**Size:** S. **Exit:** no live document advertises a command or format that no
longer exists.

---

### Phase 5 — Final gate and acceptance

Run the full matrix once on the merged result, in this order (cheapest first):

```sh
cargo test -p espforge-schema
cargo test -p espforge-elements --test manifests
cargo test --workspace
cargo test -p espforge --test offline_generation
cargo test -p espforge --test generated_projects_compile -- --ignored
cargo test -p espforge --test golden_projects -- --ignored
cargo test -p espforge --test compile_fail -- --ignored
```

Plus:

```sh
# 1. No v1 token left in shipped code.
rg -n "device_recipe|PackageRef|Expose|SCHEMA_V1_DEPRECATED|driver migrate|Format::V1" \
  --glob '!research/**' --glob '!architecture/**' --glob '!*.md' \
  --glob '!target/**' .
# expected: no matches

# 2. The removed fixture is gone.
test ! -e testing/fixtures/schema-v1

# 3. The CLI no longer offers migrate.
espforge driver --help | grep -q migrate && echo "STILL PRESENT" || echo "removed"

# 4. v2 still loads and generates.
espforge gen --example helloworld --chip esp32c3 --out /tmp/after
diff -r /tmp/before /tmp/after   # or compare the captured Phase 0 tree
```

**Acceptance checklist**

- [ ] A v1 file fails with the targeted "removed v1 driver format" error and a
      docs pointer, not an unknown-node pile.
- [ ] Every bundled tag still loads, with exactly one manifest file each.
- [ ] `golden_projects` and `generated_projects_compile` show no diff.
- [ ] `offline_generation` passes, including the `fx_accel` path dependency.
- [ ] Lock entries for external drivers keep the same `krate`, `dependencies`
      and hashes; lockfile version 1 still reads.
- [ ] `espforge driver` subcommands are
      `add`, `list`, `update`, `remove`, `verify`.
- [ ] `rg` gate (§5 Phase 5) is empty outside historical docs.
- [ ] No change to `recipe` (`<led>`/`<button>`) or `service_recipe` tests.

---

## 6. Risk register

| # | Risk | Phase | Mitigation |
|---|---|---|---|
| R1 | A user project with a v1 file stops building | 2, 4 | This is the intended breaking change. Ship a targeted error, a docs pointer and a release-note entry. If a non-breaking rollout is required, keep a final `0.9.x` that only hard-errors and point users at the last release that still has `migrate`; do not keep the parser. |
| R2 | `driver.package.is_some()` was a proxy for "external crate error type"; a wrong replacement changes emitted `.map_err` and breaks compilation | 1 | Use the proven identity `feature.is_empty()`; assert `external == true` for `sht31` and `false` for `ssd1306`; `generated_projects_compile` covers both. |
| R3 | Lock `krate` drifts (package/version/path) | 1 | Build `LockCrate` from the same dependency the parser used for `PackageRef`; compare the fixture lock byte-for-byte in Phase 0/1. |
| R4 | Relative `path` dependencies stop resolving after deleting the package-path loop | 1 | `element.dependencies` already includes the implementation dependency in both parse paths; `offline_generation` (`fx_accel`) is the gate. |
| R5 | Converting the `schema.rs` v1 fixtures accidentally drops coverage | 2 | Rewrite each test 1:1 and keep its assertions; do not delete the duplicate-tag or source-label tests. |
| R6 | The typestate/IR rename causes a large blind diff | 3 | Rename crate by crate, run `cargo check`/tests between crates, and gate on zero golden diff. |
| R7 | Historical research docs are mistaken for current docs | 4 | Add explicit "Historical" banners; only `architecture/` and `docs/` are rewritten. |
| R8 | Deleting the oracle removes the only typed-model regression check | 2 | Phase 0 baseline + Phase 1 runs the oracle with the new IR; retain the bundled-manifest corpus, goldens and compile fixtures. Optionally add a checked-in recipe snapshot before deletion. |

---

## 7. Size and ordering summary

| Phase | Scope | Size | Generated-output risk |
|---|---|---|---|
| 0 | Baseline capture | S | none |
| 1 | `PackageRef`/`Expose` → `Dependency` | M | must be zero |
| 2 | Delete v1 parser, migrate, warning, CLI, fixture, oracle | L | must be zero |
| 3 | Rename `DeviceRecipe` vocabulary | M | none by construction |
| 4 | Docs and release note | S | none |
| 5 | Final gate | S | — |

Phase 1 must land before Phase 2: it is the only phase where the old parser and
the new IR coexist, so the v1↔v2 oracle can prove the representation swap.
Phase 2 is the deletion. Phase 3 is cosmetic and can be a separate PR if the
review prefers a smaller diff.

---

## 8. Explicitly out of scope

- **The `build.rs` vs `dynamic_attrs` split** (`research/16-dynamic-vs-static-attrs.md`).
  After this plan, `build.rs` still generates `Attrs` for v2 recipe elements.
  Moving every recipe element onto `dynamic_attrs::coerce` is a separate change
  with its own drift tests.
- **`recipe` (pin) and `service_recipe`.** Different formats, still shipped.
- **Lockfile version 1.** Keep reading and upgrading it; this plan only removes
  *manifest* v1.
- **New manifest features** (`transport`, `compose`, busless drivers, etc.).
  Unaffected, and their tests are part of the gate.
- **A full `devices/recipe.rs` module rename.** Optional follow-up after the
  vocabulary rename; not needed to remove a v1 trace.

---

## 9. Suggested PR split

1. **PR A — Phase 1.** "Replace the v1 package/expose IR with dependency data."
   Behaviour-preserving; oracle and goldens prove it.
2. **PR B — Phase 2.** "Remove the v1 `element` driver manifest." Parser,
   migration, warning, CLI, fixture and oracle in one commit; targeted error
   first.
3. **PR C — Phase 3.** "Rename the shared driver recipe vocabulary."
4. **PR D — Phase 4.** Documentation and release note.

Each PR runs its phase gate from §5 and reports the exact commands and results;
a golden diff is a failure unless the PR says why and re-blesses deliberately.
