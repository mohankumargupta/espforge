Mitchell Hashimoto’s codebases (Terraform’s core graph, Packer, Ghostty, `libxev`) share a very distinct taste:

1. **Concrete over clever.** Prefer a 20-line exhaustive `match` over linker slices, trait-object registries, and function-pointer dispatch tables.
2. **One data model, not a relay race of wrappers.** Don’t translate `A -> B -> C -> D` inside one compiler just to satisfy an intermediate abstraction.
3. **Delete defensive self-frameworks.** Validate *external* inputs ruthlessly once at the boundary; don’t build runtime reflection systems to double-check your own workspace code against yourself.
4. **Keep the repository quiet.** Dead plans, old migrations, and unused helper aliases rot faster than code and mislead every future reader.

Your `0.9.7` codebase has great fundamentals (`espforge-ir` has zero dependencies, `espforge-elements` emits zero `quote!`/`esp_hal`, `espforge-runtime` has zero hidden statics). What makes it feel heavy right now is **refactor scar tissue**: intermediate ASTs, duplicate registries, and dynamic dispatch left behind by past migrations.

Here is how to take `espforge` to that next level of simplicity and elegance, ordered from highest-impact structural cuts down to cleanups—all respecting `AGENTS.md` (version stays `0.9.7`, `.github/workflows/` untouched).

---

## 1. Kill `linkme`, `Box<dyn Element>`, and `registry.rs`

Right now, `espforge-elements` uses a linker-section distributed slice (`#[distributed_slice] pub static ELEMENTS`), a forwarding `impl Element for &'static dyn Element`, a canary test to make sure the linker didn't dead-strip it, and `Session::from_schema` heap-allocating every tag into a `BTreeMap<String, Box<dyn Element>>`.

All of that machinery exists to dispatch **5 hand-written elements** (`gpio`, `uart`, `wifi`, `reserve`, `wifi_station`) and **4 recipe interpreters** (`PinRecipeElement`, `DriverElement`, `ServiceRecipeElement`, `PeripheralElement`).

**The Hashimoto version:** Delete `registry.rs`, the `Element` trait, `linkme`, all 4 `*Element` wrapper structs, and `Session.elements`. `Session` is just `&Schema`, and `lower_section` calls one plain function:

```rust
fn lower_node<'s>(
    node: &ParsedNode<'_>,
    def: &'s espforge_schema::Element,
    cx: &mut LowerCx<'s>,
) -> Result<(), Reported> {
    match def.tag.as_str() {
        "gpio" => peripherals::gpio::lower(node, def, cx),
        "uart" => peripherals::uart::lower(node, def, cx),
        "wifi" => peripherals::wifi::lower(node, def, cx),
        "reserve" => peripherals::reserve::lower(node, def, cx),
        "wifi_station" => services::wifi_station::lower(node, def, cx),
        _ if def.recipe.is_some() => devices::pin::lower(node, def, cx),
        _ if def.driver.is_some() => devices::recipe::lower(node, def, cx),
        _ if def.service_recipe.is_some() => services::recipe::lower(node, def, cx),
        _ if def.peripheral.is_some() => peripherals::recipe::lower(node, def, cx),
        _ => Err(cx.internal(node_span(node), format!("`<{}>` has no lowering", def.tag))),
    }
}
```

**Deletes:** `linkme` from workspace dependencies, `espforge-elements/src/registry.rs`, `Element` trait objects, `Box` allocations per element, and the `Session::elements` map.

---

## 2. Eliminate the Pre-Seal Double IR (`elements::graph` → `seal` → `espforge-ir`)

Today, an `.espf` file passes through **8 representations**:
`ParsedNode` → `espf::value::Object` → `ValidatedAttrs` → **`elements::graph::{Resource, Device, Service, ...}`** → **`espforge_ir::{Board, Node, Binding}`** → **`EmitPlan`** → **`EmitParts`** → `Generated`.

Look at `espforge-elements/src/graph.rs` and `espforge-elements/src/seal.rs`:
`graph.rs` defines `Resource`, `Device::{Pin, Bus, Pins}`, `Service::{WifiStation, Protocol}`, `Driver`, `PinDevice`, `PinsDevice`, `BusDevice`, `ProtocolService`, `WifiStationService`, `ResourceBinding`, `TransportBinding::{Catalogue, Rmt}`, `ClaimedAuxPin`, `AttrKind`, `AttrValue`, `BusMode`, `ResourceParam`, and `SlotSpec`—and then `seal.rs` mechanically translates every single one into `espforge_ir::{Node, Binding, Value, PinLine, SlotAlloc}`.

**The Hashimoto version:**
- `ResourceGraph` stays strictly for **resource arbitration** (`pins`, `peripherals`, `held`, `undo` journal, `ClaimedPin`).
- `LowerCx` builds `espforge_ir::Node` and `espforge_ir::Binding` **directly** (plus a tiny lowering-only sidecar for `exclusive_crates` and `gpio` declarations).
- `seal.rs` collapses to **just `sort_stage`** (topological provider-before-consumer sort) + moving `reserves` and `nodes` into `Board`.

**Deletes:** ~900 lines of duplicate AST structs and 1-to-1 conversion boilerplate across `graph.rs`, `seal.rs`, `resource.rs`, and `lower.rs` (including test-only `TestBoard`, `RawLowered`, and `lower_raw`, which only exist to inspect the pre-seal graph).

---

## 3. Delete the Self-Reflection Bureaucracy (`capability.rs` + `validate.rs` + `values.rs`)

Right now:
1. `espforge-schema/src/capability.rs` walks `Schema.elements` at the end of every load and builds a runtime reflection map (`CapabilityDef`, `AttributeDef`, `ValueKind`).
2. `espforge-elements/src/validate.rs` runs `validate_board(&board, schema)` right after `seal_board` to verify that `elements` didn't misspell a field it just wrote.
3. `espforge-emit/src/codegen/values.rs` looks up `schema.capability(&node.tag)` just to read `exec_mode` or `parity` before immediately matching the string in Rust anyway (`match parity_token { "none" => ..., "even" => ..., "odd" => ... }`).

This is your compiler type-checking *itself* with a stringly reflection engine—after `dynamic_attrs::coerce` already validated the user input against `Schema.elements`.

**The Hashimoto version:**
- Delete `espforge-schema/src/capability.rs` and `espforge-elements/src/validate.rs`.
- In `espforge-emit`, read `node.enum_value("exec_mode")` / `node.text("parity")` / `node.number("baud")` directly and match exhaustively (`"blocking" | "async"`, `"none" | "even" | "odd"`, `"1" | "2"`), calling `cx.bug(...)` on an unexpected token.
- Keep `values.rs` as a tiny ~40-line pure token-to-Rust-variant mapper (`level_variant`, `pull_variant`, `cs_polarity_variant`, `runtime`, `logger_config`, `flash_size`).

**Deletes:** ~700 lines of runtime reflection and redundant schema rebuilding on every `load_all` / `load_composed`.

---

## 4. Merge `instantiate/` (`EmitPlan`) into `emit/` (One Pass, Not Two)

Inside `espforge-emit`, `pipeline.rs` currently runs two separate intermediate passes before writing files:
1. `instantiate::instantiate(board, schema)` builds `EmitPlan { drivers: BTreeMap<String, DriverPlan>, services: BTreeMap<String, ServicePlan> }`.
2. `codegen::generate` calls `rust::generate` which calls `emit::collect(..., &plan)` which walks `board.nodes`, looks up `DriverPlan`/`ServicePlan` by `id`, and builds `EmitParts`.

`EmitPlan` has no other backend consumer—it's a private handoff inside `espforge-emit` that splits driver/service logic across `instantiate/mod.rs` and `emit/{device,service}.rs`.

**The Hashimoto version:**
- Let `emit/device.rs` and `emit/service.rs` resolve the recipe/type/constructor/steps directly from `(node, schema)` while walking `board.nodes` once.
- Keep `dependencies::merge(board, schema)` as a pure function called by `cargo.rs` (resolving driver + peripheral dependencies directly from `board.nodes` + `schema`).
- At the same time, collapse the massive duplication in `emit/device.rs` (`emit_pins` vs `emit_bus` share ~95% of their deferred factory, `AsyncMutex`, and `step_statements` code) and in `emit/bus.rs::uart_device` vs `emit/raw.rs::emit_uart` (~75 lines of identical `UartDevice::build` + framing emission).

**Deletes:** `EmitPlan`, `DriverPlan`, `ServicePlan`, `PeripheralDependencies`, `FixtureBoard` plan-sync boilerplate in `test_support.rs`, plus ~250 lines of duplicated emitter code.

---

## 5. Kill `FilePlan`, `BuildContext`, and Function-Pointer Dispatch (`codegen/plan.rs`)

Look at `espforge-emit/src/codegen/plan.rs` and `codegen/mod.rs`:
To emit **8 to 11 static file paths**, `plan.rs` defines `BuildContext`, `type FileBuilder = fn(&BuildContext<'_>, &'static str) -> Result<String>;`, `PlannedFile`, `FilePlan` (which allocates a `Vec`, sorts by `out_path`, and loops calling function pointers to 8 one-line wrapper functions in `codegen/mod.rs`: `firmware`, `manifest`, `cargo_config`, `esp_config`, `toolchain`, `wokwi`, `diagram`, `partitions`).

**The Hashimoto version:** Delete `plan.rs` and those 8 wrapper functions. `codegen::generate` becomes 20 lines of obvious, linear Rust:

```rust
pub fn generate(
    board: &Board,
    schema: &Schema,
    meta: &Meta,
    opts: &ResolvedOptions,
    runtime: &RuntimeSource,
    source_dir: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let chip = chip::Chip::resolve(&meta.chip)?;
    let mut artifacts = rust::generate(board, schema, meta, opts)?;
    artifacts.push(Artifact::new(".cargo/config.toml", config::cargo_config(opts, &chip)?));
    artifacts.push(Artifact::new(".cargo/esp-config.toml", config::esp_config(opts)));
    artifacts.push(Artifact::new("Cargo.toml", cargo::manifest_at(meta, opts, runtime, &chip, board, schema, source_dir)?));
    artifacts.push(Artifact::new("rust-toolchain.toml", config::toolchain(&chip)?));
    if opts.is_on("wokwi") {
        artifacts.push(Artifact::new("diagram.json", diagram::build(&chip)?));
        artifacts.push(Artifact::new("wokwi.toml", wokwi::build(meta, &chip)?));
    }
    if opts.is_on("ota") {
        artifacts.push(Artifact::new("partitions.csv", partitions::build(opts)));
    }
    artifacts.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(artifacts)
}
```

Anyone reading `codegen/mod.rs` now sees every emitted file and its exact condition in 3 seconds without jumping through `FilePlan` → `PlannedFile` → `FileBuilder` → `BuildContext`.

---

## 6. Collapse `espf::value::Object` (Used by One Element)

`espf/src/value.rs` (~520 lines: `Object`, `Value`, `Spanned`, `assemble`, `insert`, `insert_at`, `insert_leaf`, `get_bool`, `get_u32`, `get_array`, `get_object`) has **one caller in the entire workspace**: `espforge-elements/src/options.rs::answers_from_node` (`node.to_object()?`).
- Every other element (`core.rs`, `peripherals/`, `devices/`, `services/`, including `<reserve peripherals+="..." />` and `<ntp servers+=... />`) reads `ParsedNode.attributes` directly.
- If `answers_from_node` checks `ParsedNode.attributes` for duplicate keys and reads `attr.val` directly (just like `dynamic_attrs::coerce` does), you can delete `espf/src/value.rs` completely. *(Note: if you want to keep `a.b="v"` / `+=` tree assembly documented in `docs/003`, then instead wire `dynamic_attrs::coerce` to support `AttrKind::List` and drop `answers_from_node`'s separate parser—either way, remove the split.)*

---

## 7. Unify the Remaining Split Helpers & Dead Scaffolding

Small surgical cuts across the remaining crates:

- **One `schema()` singleton (`espforge-schema`):** Currently `espforge_schema::schema()` parses `[SCHEMA_KDL, SERVICES_SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]` while `espforge_elements::schema::schema()` parses those same 3 files *plus* `DRIVER_MANIFESTS` into a second `OnceLock<Schema>`. Move `bundled()` into `espforge-schema` (`core_schema()` + `bundled_schema()`) so all KDL loading lives in one crate.
- **One KDL reader (`espforge-schema/src/kdl_read.rs`):** Consolidate the 5 duplicate flag/int parsers scattered across `deps/parse.rs` (`child_flag`, `child_flag_option`), `service.rs` (`prop_flag`), `peripheral/parse.rs` (`flag_node`, `flag_prop`), `driver/blocks.rs` (`child_integer`), and `driver/codegen.rs` (inline bool/summary loops) into `kdl_read.rs`.
- **One `pipeline` & `project` path (`espforge-core`):**
  - Collapse `pipeline.rs`'s 5 wrapper functions (`validate`, `validate_with`, `validate_source`, `validate_with_dir`, `validate_parsed`) into 2 clear functions (`validate`, `validate_source`).
  - Extract one shared `prepare()` helper in `project.rs` used by both `check` and `generate_with`. Delete `generate_source`.
  - Remove `LockCrate` / `LockEntry::{krate, package_sha256}` v1 migration fields and `drivers::record()` (`drivers::list` can read `entry.dependencies.first()`).
  - Share `OVERLAY_FILES` between `espforge-core/src/source.rs` and `espforge-emit/src/project.rs`.
- **One `EmitCx` API (`espforge-emit/src/codegen/emit/mod.rs`):** Delete `field`, `init`, and `once` aliases in favor of `device_field`, `device_init`, and `device_once`.
- **One PascalCase helper:** Delete `Ident::type_name` in `elements/src/graph.rs` (already in `emit/src/naming.rs`), and delete `devices::span_of` / `services::span_of` wrappers over `espf::diag::attr_val_span`.
- **One DNS / URL / TLS setup path (`espforge-runtime/src/services/`):** Deduplicate `resolve()` across `https_client.rs`, `ws_client.rs`, and `ntp.rs`; share URL authority parsing between `http_client.rs` and `ws_proto.rs`; extract `open_tls` inside `https_client.rs`. Delete dead `Wifi` / `NetworkInterface` in `hw/wifi.rs`.
- **Clean the repo surface:**
  - Delete the 11 stale root plan/review `.md` files and the 45 obsolete files in `research/` (keeping `architecture/` + `docs/` as the canonical docs).
  - Strip the outdated `# components` appendix from `espforge-examples/src/examples/01.Basics/helloworld/example.espf.txt`.

---

## 8. One Step Further: Collapse Host Crate Overhead (Optional)

Once `espforge-ir` is simple and `linkme` is gone, look at the **12-crate workspace** through Ghostty/Hashimoto eyes:
- Keeping `espforge-runtime` (`no_std`), `espforge-drivers` (`no_std`), `espforge-examples`, `espforge-pkg` (network/archive isolation), and `espforge` (CLI) separate makes total sense—those are **real compilation, target, or trust boundaries**.
- Splitting the host compiler into **6 tiny crates** (`espf`, `espforge-diagnostics`, `espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, `espforge-core`) forces 7 `Cargo.toml`s, 7 identical `clippy.toml` files, cross-crate re-export chains (`ir` → `schema` → `elements` → `core`), `test_support.rs` duplication, and `espforge-emit` needing `espforge-elements` in `[dev-dependencies]`.
- If you ever want fewer moving parts without losing modularity: `espf`, `diagnostics`, `schema`, `ir`, `elements`, `emit`, and `core` can be clean internal **modules** of 2–3 crates (`espforge-schema` + `espforge-core` + `espforge-pkg`), enforced by Rust module visibility (`pub(crate)`) instead of 7 separate `Cargo.toml` manifests. *(Keep `espforge-ir` / `espf` separate only if external tools consume them independently on crates.io.)*

---

## Summary Impact

If you execute **Items 1–7** (leaving crate boundaries intact):
- **~3,000–3,500 lines of host Rust removed** (`registry.rs`, `graph.rs` mirror types, `seal.rs` boilerplate, `capability.rs`, `validate.rs`, `plan.rs`, `EmitPlan` handoffs, `espf/value.rs`, duplicated emitters/KDL readers) with **zero change to `.espf`, `.kdl`, or generated firmware output**.
- **~8,500 lines of stale root/research prose removed** so the repository reflects the actual `0.9.7` code.
- **Zero proc-macro linker magic (`linkme`)**, zero `Box<dyn Element>`, zero function-pointer `FilePlan` dispatch, and a linear compiler pipeline anyone can trace top-to-bottom in one sitting:

```text
  source (.espf + drivers)
      │
      ▼  espf::parse_espf + substitutions::resolve
  Parsed AST
      │
      ▼  elements::lower (concrete match + ResourceGraph + seal sort)
  espforge_ir::Board
      │
      ▼  emit::generate (direct linear Rust/Cargo/Wokwi generation)
  Generated firmware crate
```

If you'd like, pick which cut you want to make first (e.g., **#1 removing `linkme` + `registry.rs`**, **#3 removing `capability.rs` + `validate.rs`**, **#5 deleting `plan.rs`**, or **#7 pruning dead files/docs**) and we can map out the exact patch or execute it step by step.
