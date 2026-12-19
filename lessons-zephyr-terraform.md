
# Lessons from Zephyr and Terraform for `espforge`

`espforge` is not a general-purpose programming language compiler; it is a
**declarative hardware-wiring and code-generation tool**. Two mature tools live
in that exact problem space:

- **Zephyr's Devicetree pipeline** (`dtlib` → `edtlib` → `gen_defines`), which
  turns a hardware description + driver bindings + board pin facts into
  generated code.
- **Terraform** (`validate` → `plan` → `apply` + `.terraform.lock.hcl`), which
  turns declarative configuration + extensible providers into a dependency graph
  and reproducible outputs.

Both tools converged on the same structural checkpoints. Comparing `espforge`
against them highlights why parts of the current pipeline feel natural and why
other parts cause friction.

---

## 1. The core checkpoint model: Parse → Plan (Assembly Point) → Emit

### How Zephyr and Terraform structure the flow

- **Zephyr** uses three distinct stages:
  1. **`dtlib` (Syntax):** Parses `.dts` text into a raw syntax tree with zero
     hardware meaning.
  2. **`edtlib` (Resolution / "Extended Devicetree"):** Joins the syntax tree
     with YAML bindings (`dts/bindings/`), checks required properties, matches
     buses, resolves references, and produces **one resolved `EDT` graph**.
  3. **`gen_defines` (Emission):** Walks the `EDT` and mechanically prints C
     header macros—it does **not** re-read YAML bindings to figure out what a
     node means.
- **Terraform** splits execution into **Plan** and **Apply**:
  1. **`plan`:** Parses config, resolves variables, builds one dependency DAG,
     validates every resource against its provider schema, and produces a
     **complete `Plan`**.
  2. **`apply`:** Executes the `Plan` mechanically. It never
     re-validates schemas or re-decides ordering.

### What this means for `espforge`

Right now, `espforge-core` has an extra translation step in the middle:

```text
  Current:
    parse_espf ─► LowerCx (l2/records.rs) ─► seal_board ─► l0::Board (untyped EAV)
                                                               │
                 l2/emit (re-reads Schema + Board) ◄── validate_board (E1301)

  Zephyr / Terraform shape:
    parse_espf + env + overrides ─► ResolvedBoard (the Assembly Point) ─► emit
```

In `espforge` today:
1. `l2/records.rs` builds a typed graph (`Resource`, `ResourceBinding`,
   `Device`, `Service`).
2. `l2/seal.rs` erases those types into `l0::Board` (string-interned `StrId`,
   `Slice`, `Scalar`, `Param`).
3. `l2/validate.rs` re-checks that erased `Board` against
   `Schema::capabilities` (which `l1/schema.rs::build_capabilities` had to
   build in parallel), reporting `E1301` if `seal.rs` drifted.
4. `l2/emit/` then re-reads `Schema` alongside `l0::Board` (`element.driver`,
   `element.service_recipe`, `tag == "uart"`, `node_param_text`) to reconstruct
   what `l2/records.rs` already knew.

**The lesson:** Replace `l2/records.rs` + `l2/seal.rs` + `l0::Board` +
`l2/validate.rs` with **one typed `ResolvedBoard`** (your equivalent of
Zephyr's `EDT` / Terraform's `Plan`):

- **Every design decision finishes before `ResolvedBoard`:** pin claims,
  peripheral holds, slot allocations, bus modes (`blocking` vs `async`),
  dependency merges, and resolved Rust type/constructor/step plans all live
  inside `ResolvedBoard`.
- **`espforge check` stops at `ResolvedBoard`** (plus checking `src/app.rs`
  exists and resolving overlay placeholders against `ResolvedBoard`).
- **`espforge gen` (L2 `emit`) becomes pure formatting:** it takes
  `&ResolvedBoard` and writes `Cargo.toml`, `generated.rs`, `lib.rs`, `main.rs`,
  and `diagram.json` without needing `Schema` again or risking `E1301`
  schema-vs-board mismatches.

*(Note: `l0` remains valuable for the shared primitive types—`ChipDef`, `Pin`,
`PinMask`, `Diagnostic`, `Span`—without needing an untyped EAV `Board` arena.)*

---

## 2. Where the data-driven boundary belongs (Bindings vs. Core)

### How Zephyr and Terraform draw the line

- **Terraform** separates **Core** (graph, variables, lifecycle) from
  **Providers** (extensible plugins). Providers are separate
  because third-party ecosystems are unbounded, while Core is deliberately
  closed and stable.
- **Zephyr** uses YAML bindings (`compatible = "..."`) so anyone can describe a
  new external sensor/display without patching Zephyr's build scripts.
  Meanwhile, `gen_defines.py` itself is written in Python—not a YAML DSL—because
  emitting C macros for SoC quirks is easier to maintain in real code.

### What this means for `espforge`

`espforge` currently has **five** ways to define elements:
1. Hand-written Rust (`gpio`, `uart`, `wifi`, `reserve`, `wifi_station`)
2. Pin `recipe` (`led`, `button`)
3. `peripheral` catalogue DSL (`peripherals.kdl`: `i2c`, `spi`, `ledc`, `pcnt`, `rmt`)
4. `driver` manifest DSL (`manifests/*.kdl`: `ssd1306`, `sht31`, ...)
5. `service_recipe` DSL (`services.schema.kdl`: `http_client`, `ntp`, ...)

Look at where friction appears when adding new hardware:
- **External drivers (`drivers/*.kdl`)** are `espforge`'s equivalent of Zephyr
  bindings / Terraform providers. Keeping them declarative in KDL is essential
  because users add sensors and displays without modifying `espforge`.
- **Bundled ESP32 peripherals (`i2c`, `spi`, `ledc`, `pcnt`, `rmt`, `uart`, ...)**
  are a finite set of on-chip silicon blocks backed by `esp-hal` in
  `crates/espforge-runtime`. Trying to express every hardware quirk in
  `peripherals.kdl` (`whole_block_mode`, `default_from`, `when=`,
  `shared_prelude`, raw Rust code strings) forced `l1/schema.rs` and
  `l2/peripherals/recipe.rs` to grow a mini-language while `uart` still had to
  stay in Rust.

**The lesson:** Keep KDL manifests for **extensible drivers** (the ecosystem
plugin boundary), and keep **bundled silicon peripherals and core services** in
clean, small Rust handlers in `l2` whenever a block has non-trivial rules
(clocks, DMA, interrupts, multi-task startup). A 40-line Rust handler that the
compiler type-checks is far easier to add for `adc`, `i2s`, or `twai` than
inventing new KDL template syntax.

---

## 3. One dependency & bus graph instead of split passes

### How Zephyr and Terraform do it

- **Zephyr's `edtlib`** attaches bus identity (`bus: i2c` on the controller,
  `on-bus: i2c` on the child) and computes dependency ordinals once across the
  tree.
- **Terraform** builds **one** DAG over all resources (`provider` → `vpc` →
  `subnet` → `instance`). Topological order, cycle detection, and
  cross-resource validation all run over that single graph.

### What this means for `espforge`

`espforge` already has the right instincts here—`l2/seal.rs::sort_stage`
topologically sorts providers before consumers, and `l2/dispatch.rs` runs
`check_bus_modes`, `check_exclusive_driver_modes`, and
`check_driver_dependencies`.

The friction is that those relationships are rebuilt multiple times:
- `l2/options.rs` inspects `# peripherals` via `DerivedInputs` before lowering.
- `l2/dispatch.rs` lowers section-by-section, then runs separate cross-device
  loops over `cx.devices()`.
- `l2/emit/deps.rs` walks `board.nodes` again to merge crate dependencies and
  check `same_source`.
- `l2/core.rs` parses `CoreSettings` (`runtime`, `console`, `ota`, `logger`),
  which `l2/options.rs` turns back into strings (`derived_value`), which
  `project_options` parses back into `l0::Options` bytes.

**The lesson:**
- Keep `ProjectConfig` (`CoreSettings`) directly typed—don't round-trip
  `<runtime>`, `<console>`, `<ota>`, and `<logger>` through string-based
  `<options>` resolution.
- Compute **one** graph in `l2` (`ResolvedBoard`) where dependencies, resolved
  `BusMode`, and topological order are finalized once and read directly by
  emission.

---

## 4. Strict separation of `init` (network/lock) from `plan`/`apply` (offline)

### How Terraform does it

Terraform enforces a hard wall:
- **`terraform init`** is the only step that hits the network, downloads
  providers into a local cache, and writes `.terraform.lock.hcl`.
- **`terraform plan` and `terraform apply`** are strictly offline—they read the
  cached providers and verify `.terraform.lock.hcl` without touching remote
  registries.

### What this means for `espforge`

`espforge` already follows this pattern cleanly:
- `espforge-pkg` (`espforge driver add|update|verify`) is the only crate with
  network/archive access (`ureq`, `tar`, `flate2`), writing to the cache and
  `.espforge/drivers.lock`.
- `check`, `gen`, and `build` (`espforge-core::l3::drivers`) never link
  `espforge-pkg` and verify the lock offline.

One subtle Terraform refinement to keep in mind: in `l3/project.rs`, `generate_with`
currently writes `.espforge/drivers.lock` if local drivers were used (`record_merged`).
Deciding whether `gen` should *only verify* an existing lock (or require
`espforge driver add --local` first, like `terraform init`) avoids surprises if
you ever want CI builds to treat the workspace as read-only outside `build/`.

---

## 5. Overlays and opaque user code

### Overlays (Zephyr `.overlay` vs. `espforge` overlays)

In Zephyr, `.overlay` files are Devicetree fragments merged **before** `edtlib`
runs, so they participate in the exact same validation.

In `espforge`, customization sits at two different points:
1. **Spec-level overrides (`--chip`, `--runtime`, `--option`, `substitutions.env`):**
   Applied **before** `ResolvedBoard` is built (`l3/answers.rs`,
   `l3/substitutions.rs`), so all pin/chip checks apply to the overridden board.
2. **Output-level overlays (`Cargo.extra.toml`, `diagram.json`, `partitions.csv`,
   `.cargo/config.toml`):** Applied **after** codegen (`l3/overlays.rs`).

`espforge`'s split is right for non-ESPF files like `Cargo.extra.toml` and
`diagram.json`. The important detail—which `l3/project.rs::check` already does—is
validating `diagram.json` placeholders (`{{ board }}`, `{{ <id>.pin }}`) and
`Cargo.extra.toml` parsing during `espforge check` against `ResolvedBoard`, so
`check` and `gen` fail identically.

### User Rust code (`src/app.rs`)

Neither Zephyr nor Terraform parses application code (`main.c` or deployed
workloads) during hardware/plan generation. Treating `src/app.rs` as an opaque
file copied into `build/src/app.rs`—verified for presence by `check` and
type-checked against `generated.rs` by `cargo build`—is the right boundary. It
keeps Rust parsing (`syn`) completely out of `espforge-core`.

---

## 6. Quick mapping: Zephyr & Terraform → `espforge`

| Concept | Zephyr | Terraform | `espforge` target shape |
|---|---|---|---|
| **Syntax parse** | `dtlib.py` (`.dts` → raw tree) | HCL parser | `l1/espf` + `l1/kdl_read` (keep as-is) |
| **Plugin contract** | YAML bindings (`dts/bindings/`) | Provider schemas | `drivers/*.kdl` (`format_version 2`) |
| **Lock / Fetch** | West manifest | `init` + `.terraform.lock.hcl` | `espforge-pkg` + `.espforge/drivers.lock` (keep offline wall) |
| **Assembly Point** | `edtlib.EDT` (resolved, typed graph) | `Plan` (validated DAG + actions) | **One `ResolvedBoard`** (collapse `records.rs` + `seal.rs` + `l0::Board` + `validate.rs`) |
| **Codegen / Output** | `gen_defines.py` (reads `EDT` only) | `apply` (runs `Plan` only) | `l2/emit` (reads `ResolvedBoard` only; no second `Schema` lookup) |
| **App boundary** | C application compiles against `devicetree_generated.h` | Workload runs on provisioned infra | `src/app.rs` copied verbatim; `cargo build` checks it against `generated.rs` |

---

## Implemented state

The plan described above is now in the tree:

- `l2/board/mod.rs` holds `ResolvedBoard` (arenas, `ProjectConfig`, merged
  `dependencies`, feature vectors, `max_heap_bytes`, cloned `elements`).
  `l2/board/assemble.rs::assemble_board` is the former seal step; `l2/seal.rs`,
  `l2/validate.rs`, `l2/arbiter.rs` and `l0/board.rs` are gone.
- `ProjectConfig` in `l2/core.rs` owns typed options and provenance; the
  schema capability model (`CapabilityDef`/`AttributeDef`/`ValueKind`) is gone.
- `l2/emit::generate(&ResolvedBoard, runtime_path, source_dir)` has no
  `Schema` parameter, and `xtask layers` rejects `Schema` under `l2/emit/`.
- `l3/write.rs` tracks generated files in `.espforge/generated-files` and
  prunes anything the next generation does not write (except `target/`).
- `l3/drivers.rs` has the shared `payload_hash`; `verify` checks both
  `manifest_sha256` and cached `payload_sha256`.
- `gen`/`check` only verify `.espforge/drivers.lock`; they never rewrite it.
  A missing lock is `DRIVER_LOCK_MISSING` and points to
  `espforge driver add --local`; only `driver` commands mutate the lock.
