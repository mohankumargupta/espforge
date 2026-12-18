Looking through the current `0.9.7` tree, `espforge` has already landed its major architectural boundaries (`espforge-ir` is zero-dependency, `espforge-elements` has no `quote!`/`esp_hal`, `espforge-pkg` is isolated). What makes the codebase feel heavy now is **post-refactor residue**: intermediate types, parallel representations, stale plans, and duplicated helpers left behind by those migrations.

Below is an aggressive simplification plan ordered from **zero-risk deletions** to **structural collapses**, keeping `AGENTS.md` intact (version stays `0.9.7`, `.github/workflows/` untouched).

---

## Tier 1: Zero-Risk Dead Weight & Clutter Deletion

These items are pure subtraction and immediately shrink what humans and agents have to read:

1. **Remove completed/superseded planning docs at root and in `research/`**
   - **Root:** All 11 files (`aggressive-codebase-gardening.md`, `critic.md`, `plan-espforge-ir.md`, `plan-orthogonal-rewrite.md`, `plan-seams.md`, `planperipherals.md`, `review-rework-espforge-elements.md`, `revised-espforge-elements.md`, `revised-espforge-ir.md`, `rewrite-solidcraft-principles.md`, `simplify-adding-peripherals.md`) describe `0.9.4`/`0.9.5` transitions that are already done or superseded. Keep only `README.md`, `CHANGELOG.md` (sync it with `0.9.7`), and `AGENTS.md` at the root.
   - **`research/`:** 45 files of historical notes (`01-statechart.md` through `25-revised-refactor.md`). Delete what is implemented; keep only genuinely active feature specs (if any, such as `12-*.md` or `08-improve-ux.md`) under `architecture/proposals/` or `docs/`.
   - **Stale example appendix:** `espforge-examples/src/examples/01.Basics/helloworld/example.espf.txt` still ends with the obsolete `ESPF FILE FORMAT` footer listing `# components` as mandatory. Remove that footer.

2. **Delete unused & redundant IR/schema/runtime items**
   - **`DriverRecipe::deps` and `DriverPlan::deps`** (`espforge-schema/src/driver/mod.rs`, `compile.rs`, `espforge-emit/src/instantiate/mod.rs`, `dependencies.rs`): `deps: Vec<String>` is leftover v1 scaffolding duplicating `dependencies: Vec<Dependency>`. Delete it and remove the `if dependencies.is_empty()` fallback in `dependencies.rs::merge`.
   - **`OverlayLowered` trait** (`espforge-elements/src/element.rs`, `devices/pin.rs`): implemented only on `PinDevice` (`pin.rs`) and superseded by `espforge-emit/src/codegen/overlay.rs` reading `espforge_ir::Board` directly (`node.pin(role)`). Delete the trait and `Device::overlay_attr` / `PinDevice::overlay_attr` in `graph.rs`.
   - **`Wifi` and `NetworkInterface`** (`espforge-runtime/src/hw/wifi.rs`): leftover pre-service handles (`Wifi::start_in`); generated projects exclusively emit `WifiStation` and call `station.stack()`. Delete both if no external caller depends on them.
   - **`EmitCx` alias methods** (`espforge-emit/src/codegen/emit/mod.rs`): `field()`, `init()`, and `once()` are 1-line duplicates of `device_field()`, `device_init()`, and `device_once()`. Keep one set.
   - **`espforge-core/src/project.rs::generate_source`**: 1-line alias for `generate`. Delete it.
   - **`espforge-elements/src/resource.rs::i2c` and `spi`**: hand-written constructors for buses that already lower via `peripherals.kdl` + `resource::declared`. Move into test fixtures if only tests use them.
   - **`espforge-elements/src/devices/pin.rs::pin_device`**: helper reading the global `schema()` singleton; remove or make test-only.
   - **Legacy v1 lock fields** (`espforge-core/src/drivers.rs`): `LockEntry::{krate, package_sha256}`, `LockCrate`, and `drivers::record()` (test-only beside `record_merged()`). `drivers::list` can read `entry.dependencies.first()` directly.

---

## Tier 2: Collapse Redundant Pipeline Representations (Biggest Architectural Win)

Right now, a small `.espf` spec passes through **8 intermediate representations**:
`ParsedNode` → `espf::value::Object` → `ValidatedAttrs` → **`elements::graph::{Resource, Device, Service, Driver, ResourceBinding}`** → **`espforge_ir::{Board, Node, Binding}`** → `EmitPlan` → `EmitParts` → `Generated`.

### 1. Eliminate `espforge-elements/src/graph.rs` pre-seal mirror types (~1,000+ lines deleted)
`graph.rs` and `seal.rs` (~1,350 lines combined) exist because `graph.rs` used to be the IR before `espforge-ir` was generalized to `Node`/`Binding`/`Value`. Today `elements` builds a full parallel AST (`Resource`, `Device::{Pin, Bus, Pins}`, `Service::{WifiStation, Protocol}`, `Driver`, `ResourceBinding`, `TransportBinding::{Catalogue, Rmt}`, `ClaimedAuxPin`, `AttrValue`) and then `seal.rs` converts every field 1-to-1 into `espforge_ir::{Node, Binding, Value, PinLine}`.

**Simplification:**
- Keep `ResourceGraph`, `ClaimedPin`, `Owner`, `Conflict`, `HeldResource`, and `Ident` in `espforge-elements` for pin/peripheral arbitration during lowering.
- Have `LowerCx` store `espforge_ir::Node`s directly (or small lowering-local metadata like `exclusive_crates` / `manifest` alongside `Node` until `into_board` seals and sorts them).
- Delete `Device`, `Service`, `Driver`, `PinDevice`, `PinsDevice`, `BusDevice`, `ProtocolService`, `WifiStationService`, `Resource`, `ResourceBinding`, `TransportBinding`, `AttrKind`, `AttrValue`, and most of `seal.rs`.
- Also eliminates `lower::TestBoard` / `RawLowered` / `lower_raw` (`lower.rs`), unifying lowering tests on `Board` directly.

### 2. Unify `espforge_schema::schema()` and `espforge_elements::schema::schema()`
Currently **two separate `OnceLock`/`LazyLock<Schema>` singletons** exist:
- `espforge_schema::schema()` loads `[SCHEMA_KDL, SERVICES_SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]` (without `DRIVER_MANIFESTS`).
- `espforge_elements::schema::schema()` (`bundled()`) loads the same 3 files **plus** `DRIVER_MANIFESTS`.
- `espforge_pkg::manifest_element_text` runs `load_all` on the 3 core files AND calls `espforge_schema::schema()`.

**Simplification:** Put `core_schema()` and `bundled_schema()` in `espforge-schema` (which already owns `DRIVER_MANIFESTS` and all `.kdl` files), and delete `bundled_sources()` / `bundled()` from `espforge-elements/src/schema.rs`.

### 3. Collapse `espf::value::Object` into `dynamic_attrs` (or vice versa)
`espf/src/value.rs` (~520 lines of `Value`, `Object`, `assemble`, `get_str`, `get_u32`, `get_bool`) is used **only** by `espforge-elements/src/options.rs::answers_from_node` (for `<options>`). Every other element in the workspace uses `dynamic_attrs::coerce`.
- If `<options>` reads `ParsedNode.attributes` directly (or uses `dynamic_attrs`), `espf/src/value.rs` can either be deleted outright or kept strictly if dotted/append attributes (`a.b="v"`, `servers+="x"`) are planned for general elements. Right now, `service_recipe` elements like `<ntp servers+=... />` don't even support `AttrKind::List` in `dynamic_attrs::coerce` (`dynamic_attrs.rs:304` returns `Err(invalid)`!). Either wire `List` into `dynamic_attrs::coerce` or drop the unused `Object` machinery.

---

## Tier 3: Deduplicate Parsers, Emitters, and Runtime Helpers

1. **Unify `emit_uart` and `uart_device` (`espforge-emit/src/codegen/emit/{bus.rs, raw.rs}`)**
   - `bus.rs:197-272` and `raw.rs:42-119` copy-paste ~75 lines of reading `peripheral`, `tx`, `rx`, `baud`, `parity`, `stop_bits` and generating `UartDevice::build(...)`. Extract one `build_uart(&mut EmitCx, schema, resource)` helper returning `(TokenStream /* ty */, TokenStream /* init */)`.

2. **Unify `emit_pins` and `emit_bus` (`espforge-emit/src/codegen/emit/device.rs`)**
   - `emit_pins` (155 lines) and `emit_bus` (235 lines) duplicate deferred factory generation (`fields`, `pin_inits`, `call_args`, `factory_body`, `DeferredInit`, `AsyncMutex`, `step_statements`). Collapse into one `emit_driver` taking `endpoint: Option<(TokenStream, Option<RustType>)>`.

3. **Unify KDL primitive readers in `espforge-schema`**
   - Currently duplicated across 6 places: `kdl_read.rs`, `deps/parse.rs` (`child_flag`, `child_flag_option`), `service.rs` (`prop_flag`), `peripheral/parse.rs` (`flag_node`, `flag_prop`), `driver/blocks.rs` (`child_integer`), and `driver/codegen.rs` (4 inline bool parsers + repeated `summary`/`description`/`see_also` blocks).
   - Move `child_bool`, `prop_bool`, `child_i128`, `parse_summary_desc` into `espforge-schema/src/kdl_read.rs`.

4. **Deduplicate `Ident::type_name` and `espforge-emit/src/naming.rs`**
   - `graph.rs::Ident::type_name` and `naming.rs::{type_name, pascal_case}` implement the same PascalCase algorithm. Keep only `espforge-emit/src/naming.rs`.
   - Also delete `devices::span_of` / `services::span_of` one-line wrappers over `espf::diag::attr_val_span`.

5. **Deduplicate `check` and `generate_with` (`espforge-core/src/project.rs`)**
   - Both run the exact same sequence (`drivers::collect` → `pipeline::validate_source` → `drivers::used` → `verify_lock` → `overlay_files` → `runtime_source` → `espforge_emit::generate_from_board`). Extract one `prepare_project(...)` helper; `check` returns `CheckReport`, `generate_with` writes to disk + updates lock.
   - Share `OVERLAY_FILES` between `espforge-core/src/source.rs` and `espforge-emit/src/project.rs::layer_overlay` so adding an overlay file updates one list.

6. **Deduplicate `espforge-runtime/src/services/` networking helpers**
   - `https_client.rs::resolve`, `ws_client.rs::resolve`, and `ntp.rs::resolve` are 3 copies of `Ipv4Addr` + `stack.dns_query`. Put one `resolve_ipv4` helper in `services/mod.rs`.
   - `http_client.rs::parse_url` and `ws_proto.rs::parse_ws_url` parse the exact same `scheme://host[:port]/path` shape; share one `parse_authority_url` helper.
   - `https_client.rs` repeats `TcpSocket` + `TlsConnection` handshake setup in `request` and `stream_request`; extract one `open_tls` helper.

---

## Tier 4: Larger Structural Simplifications (Optional / Trade-Offs)

If you want to push further after Tiers 1–3:

1. **Collapse `Recipe` (`<led>`, `<button>`) into `driver` (`bus "none"`)**
   - Right now an entire 3rd recipe pipeline (`schema::Recipe` + `PinRecipeElement` + `emit/pin.rs`, ~350 lines) exists solely for `<led>` and `<button>`.
   - They fit `bus "none"` drivers (`espforge_runtime::Led` / `Button`) except for two backwards-compatible quirks: accepting either `pin="18"` OR `gpio="$gpio18"`, and reporting `E0601`/`E0602`. If you're willing to migrate `<led>`/`<button>` to standard `PinOrRef` (`pin="18"` or `pin="$gpio18"`)—or let `driver` accept an `invalid` code + pin alias—that entire middle tier disappears.

2. **Make `espforge-emit` testing independent of `espforge-elements`**
   - `espforge-emit` currently depends on `espforge-elements` (and `espf`) in `[dev-dependencies]` mostly because `codegen/test_support.rs` calls `espforge_elements::{CoreSettings, resolve, apply_flag, schema::schema}`. Constructing `espforge_ir::Board` + `ResolvedOptions` directly in `test_support.rs` (using `espforge_schema::bundled_schema()`) removes `espforge-elements` and `espf` from `espforge-emit/Cargo.toml` completely.

3. **Simplify `espforge-elements` ↔ `espforge-ir` boundary (`PinUse` vs `Direction`)**
   - `claim_pin` in `elements` takes `PinUse`, while `PinLine` in `ir` stores `PinMode { direction, open_drain }`, and `peripherals/recipe.rs` + `devices/recipe.rs` convert between `espforge_schema::PinDirection`, `espforge_ir::Direction`, and `PinUse` in three places (`pool_pin_direction`, `pin_use`, `direction`). One `pin_claim_mode(PinDirection) -> (PinMode, PinUse)` helper unifies all three.

---

### Where would you like to start?
If you want to execute this cleanly in small, verified steps, **Tier 1 + Tier 3 (#1–#5)** can be done in one pass without changing any public behavior or generated output, followed by **Tier 2 (#1: deleting `graph.rs` mirror types into `espforge-ir` directly)** for the largest line-count reduction. Let me know which tier or crate you want to tackle first.
