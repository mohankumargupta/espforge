Your instinct is spot-on. When moving one piece (`ResourceGraph`) out of `espforge-ir` immediately breaks an invariant (`ClaimedPin`) or forces awkward workarounds elsewhere, that is the codebase telling you the **crate seams don't match the real domain boundaries**.

In `espforge`, `espforge-ir` wasn't designed from a clean domain boundary—it was carved out of `espforge-elements` late (`plan-orthogonal-rewrite.md` Phase 4) specifically to break the `espforge-emit -> espforge-elements` dependency while keeping `espforge-schema` and the 61 goldens untouched. That left four real seam misalignments in the workspace.

---

### 1. Why the Current Seams Feel Wrong

#### Seam Misalignment A: `espforge-ir` sits *below* `espforge-schema` instead of *between* lowering and emission
Look at the actual dependency arrows in your `Cargo.toml` files today:

```text
espforge-diagnostics + esp-metadata-generated
              ▲
          espforge-ir   <── (holds Board IR + ResourceGraph + chips + catalogue + OptValue)
              ▲
       espforge-schema  <── (parses KDL into ir::catalogue & ir::chips types)
        ▲           ▲
espforge-elements  espforge-emit
```

Because `espforge-schema` depends on `espforge-ir`:
* `espforge-ir` **cannot** depend on `espforge-schema`.
* So `espforge-schema`'s own types (`Codegen`, `BindingContract`, `PinDirection`, `OptValue`, `ChipMeta`) had to be pushed down into `espforge-ir`.
* And `espforge-ir` had to pull in `esp-metadata-generated` and `espforge-diagnostics` (`DiagCode` on `UniqueParam`).
* Result: `espforge-ir` is simultaneously a **schema primitive crate (below `schema`)**, a **hardware arbitration engine (`ResourceGraph`)**, and an **output IR (above lowering)**.

#### Seam Misalignment B: `ClaimedPin`'s proof boundary was drawn across the wrong edge
Why did `ResourceGraph`, `Undo`, `Conflict`, and `HeldResource` end up in `espforge-ir` in the first place?

Because in Rust, an unforgeable proof token (`ClaimedPin` with private fields) must live in the same crate as its constructor (`ResourceGraph::claim`). When `Board` moved into `espforge-ir`, keeping `ClaimedPin` unforgeable *for `espforge-emit`* dragged lowering's entire transactional state machine into `espforge-ir`.

Look at why that's an artificial boundary:
* `ClaimedPin` proof safety matters **during lowering** (inside `espforge-elements`, where multi-pin buses claim/rollback and detect conflicts).
* Downstream in `espforge-emit`, emitted code now destructures `esp_hal::peripherals::Peripherals { GPIO18, .. } = peripherals;` by value—so **`rustc` itself already makes double-using a pin a compile error (`E0382`)**!
* Once `espforge-elements` finishes `into_board()`, `Board` only needs plain `Pin(u8)`. Keeping `ResourceGraph` internal to `espforge-elements` protects lowering without polluting `espforge-ir`.

#### Seam Misalignment C: Validation is split across `espforge-elements` and `espforge-emit`
Look at `espforge-core/src/project.rs::check` and `espforge-emit/src/pipeline.rs`:
1. `espforge-elements` validates attributes, claims pins, and lowers `Board`—**except** it stops before filling `DriverRecipe` / `ServiceRecipe` templates, leaving raw `attrs` maps on `Driver` and `ProtocolService`, while `Resource` still carries `codegen: Option<Codegen>` and `binding: BindingContract`.
2. Then `espforge-emit::instantiate(&board, &schema)` looks up `schema.element(tag)` **a second time**, resolves maps/types/steps, and can still fail with `UnfilledHoles(Vec<Diagnostic>)`!
3. `espforge-emit::codegen::cargo` merges dependencies and can fail with `DRIVER_DEPENDENCY_CONFLICT` or `PackagePathError`.

Because semantic checking leaked into `espforge-emit`, `pipeline::validate` is no longer enough to validate a spec—`project::check` had to start running `espforge_emit::generate_from_board` in memory just to catch spec and dependency errors!

#### Seam Misalignment D: `espforge-core` mixes pipeline orchestration with a network package manager
`espforge-core` owns `pipeline.rs` / `project.rs` / `source.rs` / `substitutions.rs` **and** `fetch.rs` (`ureq`, `flate2`, `tar`) / `drivers.rs` (`.espforge/drivers.lock`, `$XDG_CACHE_HOME`). Anything that just wants to parse, check, and generate firmware (`check`, `gen`, tests) pulls in the HTTP client and tar extractor.

---

### 2. What the Natural Seams Actually Are

If you align crates to **what actually changes together** (capabilities/knowledge vs. lowering/arbitration vs. code emission vs. package fetching), the seams snap into place cleanly:

```text
               espf                  espforge-diagnostics
          (ESPF syntax)               (DiagCode, render)
                ▲                             ▲
                │                             │
                │                      espforge-schema
                │              (KDL, chips.kdl + esp-metadata,
                │               Codegen, BindingContract, syn)
                │                             ▲
                │                             │
                │         espforge-ir         │
                │   (ZERO-dep pure data:      │
                │    Board, Meta, Resource,   │
                │    Device, Service, Pin(u8),│
                │    OptValue, EnabledOptions)│
                │        ▲           ▲        │
                └────────┼───────────┼────────┘
                         │           │
           espforge-elements       espforge-emit
       (ResourceGraph, LowerCx,   (Codegen over Board + Schema:
        options, core, Recipe      quote!, cargo, wokwi,
        lowering -> Board)         partitions, overlays)
                ▲                       ▲
                └───────────┬───────────┘
                            │
                      espforge-core  <── (optional/separate: espforge-pkg
                   (source, env:,         with ureq/tar/flate2/drivers.lock)
                    pipeline)
                            ▲
                        espforge (CLI)
```

Notice what happens when you draw the seams like this:

1. **`espforge-schema` owns *all* catalog & silicon knowledge:**
   * `espf.schema.kdl`, `services.schema.kdl`, `peripherals.kdl`, `manifests/*.kdl`, `chips.kdl`, `esp-metadata-generated`, `Codegen`, `BindingContract`, `Dependency`, `OptValue`, `PinDirection`, `syn` validation.
   * `espforge` CLI (`doctor`, `new`) reads chip definitions directly from `espforge-schema::chips`.
   * `espforge-schema` depends on **zero** IR/lowering crates (`espforge-diagnostics` + external parser/semver crates only).

2. **`espforge-ir` becomes genuinely minimal (and has zero deps, or only `std`):**
   * Holds only the post-lowering data contract: `Meta`, `Board`, `Resource`, `Device`, `Service`, `ReserveDecl`, `Ident`, `Pin(u8)`, `BusMode`, `Init`, `EnabledOptions` (`BTreeMap<String, OptValue>`).
   * **No** `ResourceGraph`, `Undo`, `Conflict`, `HeldResource`, `Owner` (those live inside `espforge-elements`, where `ResourceGraph` uses an internal `ClaimedPin` token during lowering and unwraps to `Pin(u8)` when producing `Board`).
   * **No** `Codegen`, `BindingContract`, `chips`, `espforge-diagnostics`, or `esp-metadata-generated`.
   * **No** `Ident::type_name()`, `Meta::crate_name()`, or `Board::*_features()` Cargo formatting methods (those belong in `espforge-emit`).

3. **Deciding the `instantiate` seam (`espforge-elements` vs `espforge-emit`):**
   You have one clear choice here depending on whether you want `espforge-emit` to stay `syn`-owning or want `espforge-elements` to finish all semantic checking:
   * **Choice 1 (Keep `syn` in `espforge-emit`, accept `emit` validates codegen):**
     `espforge-elements` lowers everything to pure `espforge_ir::Board` (using `Pin(u8)`), and `espforge-emit` takes `(&Board, &Schema)` to run `instantiate` + `codegen`. Clean separation of concerns (`elements` = hardware/pin/bus arbitration, `emit` = Rust/Cargo generation), with `project::check` calling both.
   * **Choice 2 (Complete semantic checking in `espforge-elements` / a dedicated `espforge-plan` step):**
     Resolve all templates, maps, `UnfilledHoles`, and `DRIVER_DEPENDENCY_CONFLICT` *before* `espforge-emit` runs, so `espforge-emit` receives an already-resolved `EmitPlan` and is **100% infallible** with respect to spec/manifest semantics (failing only on user overlay files or disk I/O).

4. **Isolate `espforge-pkg` (`fetch` + `drivers.lock`) from `espforge-core`:**
   * Only the `espforge driver ...` subcommands and lock verification need `ureq`, `flate2`, `tar`, and cache management. Keeping them in their own module/crate makes the compiler pipeline completely offline by construction.

---

### Summary

Your diagnosis was right: trying to move `ResourceGraph` out of `espforge-ir` while leaving `espforge-ir` *below* `espforge-schema` and leaving `ClaimedPin` across the `elements -> emit` boundary exposes that `espforge-ir` isn't a clean IR—it's a seam created to break a `Cargo.toml` edge rather than to separate domain responsibilities.

If you want to fix the seams cleanly, the two key moves are:
1. **Put `espforge-schema` below `espforge-ir`** (or keep `espforge-ir` dependency-free) by moving `catalogue.rs` and `chips` back into `espforge-schema`.
2. **Keep `ResourceGraph` + `ClaimedPin` private inside `espforge-elements`** and emit plain `Pin(u8)` onto `espforge_ir::Board` once lowering seals the graph.
