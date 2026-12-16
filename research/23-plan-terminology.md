### 1. Is `EmitPlan` / `FilePlan` like a database execution plan?

**Partly in spirit, but different in mechanics.**

In `espforge`, the word `Plan` is actually used in **two distinct ways**, and only one of them resembles a database plan:

#### A. `EmitPlan` (`espforge-emit/src/instantiate/mod.rs`) — closest to a DB Physical Plan
At a high level, the pipeline mirrors a database binder/planner:

| Database Engine (`apache/datafusion`) | `espforge` | Role |
|---|---|---|
| SQL AST | `espf::Parsed` | Unchecked syntax |
| **Catalog** (tables, columns, types) | `espforge_schema::Schema` | Available definitions & rules |
| **`LogicalPlan`** | `espforge_ir::Board` | Validated semantics, independent of output syntax |
| **`ExecutionPlan`** (`PhysicalPlan`) | **`EmitPlan`** (`DriverPlan`, `ServicePlan`) | Concrete Rust types, paths, expressions, and step lists filled from the catalog |
| Execution engine | `codegen` (`emit/*`, `rust.rs`, `cargo.rs`) | Mechanically prints the plan without re-querying catalog rules |

**Where it is different from a database execution plan:**
1. **No cost-based optimization or algebraic rewrites:** A database planner explores *many* equivalent operator trees (pushing filters down, reordering joins, picking hash join vs. sort-merge join based on cardinality statistics) to minimize runtime cost. `EmitPlan` has **one deterministic mapping** from `(Board, Schema)` to Rust syntax. In compiler terms, `EmitPlan` is **template instantiation / lowering IR**, not query optimization.
2. **Flat lookup map, not an operator DAG:** A DB `ExecutionPlan` is a composable tree of streaming runtime operators. `EmitPlan` is a keyed dictionary (`BTreeMap<String, DriverPlan>`, `BTreeMap<String, ServicePlan>`) consumed sequentially by codegen loops.
3. **Partial vs. total physical boundary:** In a clean DB engine like DataFusion, `ExecutionPlan` completely replaces logical expressions with physical ones. In `espforge`, `EmitPlan` only covers drivers and services—peripherals still carry their templates inside `Resource` and get expanded later in `emit/bus.rs` and `emit/templates.rs`.

#### B. `FilePlan` (`espforge-emit/src/codegen/plan.rs`) and `new::Plan` (`espforge/src/commands/new.rs`) — "Action / Dry-Run Plans"
These are **not** execution trees at all. They follow the **Plan-before-Effect** pattern (like `terraform plan`):
* `FilePlan` computes the exact sorted list of `(out_path, builder_fn)` artifacts before writing anything.
* `new::Plan` collects all validated user choices (`{ example, chip, dir }`) before `write(&plan)` touches the filesystem.

---

### 2. GitHub Projects Using This Approach

Depending on which half of `espforge`'s planning you want to study, these Rust repositories are strong references:

#### 1. Multi-stage Codegen IR (`Board` $\to$ `EmitPlan` $\to$ `Codegen`)
* **[`mozilla/uniffi-rs`](https://github.com/mozilla/uniffi-rs)** (`uniffi_bindgen::pipeline` / `docs/manual/src/internals/bindings_ir.md`)
  * **Pattern:** Models FFI binding generation as an explicit IR pipeline: raw metadata (UDL + proc-macros) $\to$ **Initial IR** $\to$ **General IR** (resolving FFI names, recursive types, defaults) $\to$ **Language-specific IR** (the exact equivalent of `EmitPlan`) $\to$ final template/codegen.
  * **Why study it:** Shows how to keep language/syntax-specific instantiation (`EmitPlan`) cleanly downstream of semantic validation (`General IR`).
* **[`rust-lang/cargo`](https://github.com/rust-lang/cargo)** (`UnitGraph` / `Compilation` in `src/cargo/core/compiler/`)
  * **Pattern:** Resolves dependencies, target triples, and feature unification into a concrete **`UnitGraph`** (`HashMap<Unit, Vec<UnitDep>>`) before spawning `rustc` jobs.

#### 2. Plan-Before-Effect / Artifact Manifests (`FilePlan`, `new::Plan`)
* **[`axodotdev/cargo-dist`](https://github.com/axodotdev/cargo-dist)** (`dist plan` $\to$ `DistGraph` / `dist-manifest.json` $\to$ `dist build`)
  * **Pattern:** Explicitly separates **planning** (`cargo dist plan`, which inspects the workspace and computes a machine-readable `DistGraph` / `dist-manifest.json` of every binary, tarball, installer, and CI job) from **building** and **publishing**. Notice `espforge` already uses `cargo-dist` in `dist-workspace.toml`.
* **[`DeterminateSystems/nix-installer`](https://github.com/DeterminateSystems/nix-installer)** (`Planner` $\to$ `InstallPlan` $\to$ `Action`s)
  * **Pattern:** Separates **`Planner`** (inspects OS/environment and decides what needs to happen), **`InstallPlan`** (a pure, inspectable list of steps + metadata), and **`Action`** (executes or reverts those steps).
* **`cardano-init`** (`struct FilePlan { entries: Vec<FileEntry> }`)
  * **Pattern:** Uses the exact same `FilePlan` abstraction as `espforge-emit/src/codegen/plan.rs`—gathering template assignments into a deterministic, sorted `FilePlan` in memory so `--dry-run` and snapshot tests run without touching disk.
* **[`astral-sh/uv`](https://github.com/astral-sh/uv)** (`uv_installer::plan`)
  * **Pattern:** Computes an installation plan diffing resolved packages against the target directory before executing any downloads or file writes.

#### 3. True Database Execution Planning (for contrast)
* **[`apache/datafusion`](https://github.com/apache/datafusion)** (`LogicalPlan` $\to$ `ExecutionPlan`)
  * **Pattern:** Worth comparing if you want to see why a DB `ExecutionPlan` needs a separate trait/operator tree (`Optimization`, `Partitioning`, `SortOrder` enforcement, and `LogicalPlan` vs `ExecutionPlan` type decoupling), whereas a deterministic code generator only needs a **resolved binding plan**.

---

### Practical Terminology Takeaway for `plan-espforge-restructure.md`

If you want names that match what each struct actually does (and eliminate confusion between DB planning and code generation):
* **`EmitPlan`** $\to$ **`ResolvedCodegen`** or **`EmitPlan`** (specifically: *"every recipe template and dependency resolved into concrete Rust ASTs ready for printing"*).
* **`FilePlan`** $\to$ **`OutputManifest`** or **`FilePlan`** (already idiomatic for file generators like `cardano-init`).
* **`new::Plan`** $\to$ **`ScaffoldConfig`** or **`NewPlan`** (CLI intent before materialization).
