# Applying SolidCraft Principles to `espforge`

**Baseline:** `espforge` `0.9.4`  
**Reference:** `tangency-labs/solidcraft` (`0.59.0`: `AGENTS.md`, `docs/architecture.md`, `docs/book/src/dev/schemas.md`, `docs/book/src/reference/glossary.md`, `README.md`)

---

## 1. Untangle the Layer Ladder (`L0`–`L4` + Adapter Seam)

### SolidCraft Building Block
SolidCraft enforces a strict, acyclic dependency ladder (`docs/architecture.md`, `cargo xtask layers`):
- **Domain/IR crates (`L0`–`L2`)** contain pure geometry/timeline models and emit zero UI or backend-specific implementation code.
- **Adapter crate (`crates/kernel`)** is the single seam wrapping `truck` / `solidcore`.
- **Engine (`L4`)** owns the session and command contracts.

### Current Coupling in `espforge`
1. **`espforge-elements` emits `esp_hal` Rust `TokenStream`s:** `bus_emit.rs`, `raw_bus.rs`, `devices/pin.rs`, `services/wifi_station.rs`, and `model.rs` (`Lowered::emit`) all pull in `quote`/`proc_macro2` and generate raw `esp_hal::gpio::Output::new`, `esp_hal::rmt::Rmt::new`, and `unsafe { registry.peripherals.*.clone_unchecked() }`. Meanwhile, `espforge-emit` sits downstream as a separate crate just to wrap those `TokenStream`s into files.
2. **`espforge-elements` depends on `espforge-drivers`:** The target `no_std` driver crate (`espforge-drivers`) also serves as the host-side carrier for `MANIFESTS` (`espforge-drivers/manifests/*.kdl`), coupling host lowering to a target crate.
3. **`.kdl` manifests leak `esp_hal` generics:** Manifests like `sht31.kdl` and `ads111x.kdl` hardcode `esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>`, whereas `mhz19b.kdl` and `ws2812_rmt.kdl` already use `espforge_runtime` aliases.

### Concrete Refactor
1. **Move `Lowered::emit` (`quote!` / `TokenStream`) out of `espforge-elements` into `espforge-emit`:**
   - Keep `espforge-elements` pure IR (`Board`, `Bus`, `Device`, `Service`, `ResourceGraph`, `ChipSpec`, `ValidatedAttrs`) with **zero** `quote` / `proc-macro2` / `esp_hal::` strings.
   - Make `espforge-emit` the single backend adapter (or split `BackendEmitter` strategies inside `espforge-emit`, enabling future HALs like `esp-idf-hal` without touching lowering).
2. **Decouple bundled manifests from the target `espforge-drivers` crate:**
   - Move `manifests/*.kdl` into a host-only crate (or `espforge-schema` / `espforge-catalog`), leaving `espforge-drivers` purely as a `no_std` target crate.
3. **Standardize `espforge-runtime` endpoint/pin aliases across all manifests:**
   - Export `BlockingI2cEndpoint`, `AsyncI2cEndpoint`, `BlockingSpiEndpoint`, `AsyncSpiEndpoint`, `BlockingUartEndpoint`, `AsyncUartEndpoint`, `OutputPin`, `InputPin`, `OpenDrainPin`, `Bidirectional` from `espforge-runtime`, and ban raw `esp_hal::` paths in `.kdl` manifests.

---

## 2. Parse, Don't Validate: Typed Contracts (`checked!`) Before Lowering

### SolidCraft Building Block
Every command in `tangency-labs/solidcraft` defines a typed `Params` contract (`#[schemars(deny_unknown_fields)]`) and `Result` reply (`docs/book/src/dev/schemas.md`). Validation and coercion happen **once** in front of the handler via `checked!`, and `coverage_tests.rs` fails if a command bypasses it or leaves keys unchecked.

### Current Gap in `espforge`
- `DeviceRecipeElement::lower` (`espforge-elements/src/devices/recipe.rs`) runs `generated::validate(tag, node)` (which constructs `{tag}::Attrs` and immediately throws it away with `.map(|_| ())`) or `dynamic_attrs::validate(element, node)` (which also returns `()`).
- `lower_recipe` then re-parses raw strings from `ParsedNode` (`attrs::opt_hex`, `attrs::opt_pin_or_ref`, `.parse::<u8>().unwrap_or(0)`).
- `dynamic_attrs::validate` doesn't check duplicate scalar keys (`address="0x44" address="0x45"`), ignores empty `PinOrRef` / `Ref` strings (`cs=""`), and `espforge-schema::parse_attr` never validates `AttrDef.default` against `kind`, `range`, or `choices`.

### Concrete Refactor
1. **Unify all recipe elements onto one `dynamic_attrs::coerce` contract:**
   - Keep `build.rs`-generated `Attrs` structs **only** for the 9 hand-written elements (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `wifi`, `rmt_tx`, `rmt_rx`, `wifi_station`) whose Rust code reads static fields (`attrs.baud_rate`, `attrs.parity`, etc.).
   - Remove `device_recipe` / `service_recipe` tags from `build.rs` so bundled and user-supplied manifests follow one path with zero drift.
   - Change `dynamic_attrs::validate` to `dynamic_attrs::coerce(element, node) -> Result<ValidatedAttrs<'a>, Vec<Diagnostic>>`:
     ```rust
     pub enum AttrValue<'a> {
         Ident(&'a str),
         Str(&'a str),
         Pin(u8),
         Freq(&'a str),
         Hex(u8),
         U32(u32),
         Bool(bool),
         Choice(&'a str),
         Ref(Ref<'a>),
         PinOrRef(PinOrRef<'a>),
     }

     pub struct ValidatedAttrs<'a> {
         values: BTreeMap<&'a str, Spanned<AttrValue<'a>>>,
     }
     ```
   - Inside `coerce`: reject unknown keys, reject duplicate scalar keys (via `node.to_object()`), reject empty `Ref`/`PinOrRef`, enforce `range` and `choices`, and pre-populate `AttrDef.default` values.
   - Pass `&ValidatedAttrs<'a>` to `lower_recipe` and `ServiceRecipeElement::lower`; remove all `.unwrap_or(0)` / raw `ParsedNode` re-parsing.
2. **Validate `AttrDef.default` at schema load (`espforge-schema/src/lib.rs::parse_attr`):**
   - Mirror `parse_option`: check `default=` against `AttrKind`, `choices`, and `range` when parsing KDL, so user manifests fail at manifest load rather than inside `lower_recipe`.

---

## 3. Crash-Safety & Hostile Input Discipline

### SolidCraft Building Block
`AGENTS.md` enforces: *"Never crash: no unwrap/expect/panic/unsafe outside tests; errors use Result; input is hostile: clippy -D warnings, hostile_params_never_panic."*

### Current Hazards in `espforge`
1. **Span overrun after `env:NAME` substitution (`espforge-core/src/substitutions.rs`):**
   - `resolve()` mutates `attr.val = Cow::Owned(resolved)` while keeping `attr.val_offset` pointed at `env:NAME`. Downstream (`espf::diag::attr_span`, `attrs::span_of`), `val_offset .. val_offset + val.len()` overruns into neighbouring attributes or past EOF whenever `resolved.len() > "env:NAME".len()`.
   - **Fix:** Store `pub val_span: Range<usize>` on `TagAttribute` at parse time so spans always underline the original `env:NAME` token in the `.espf` file.
2. **`panic!()` / `.expect()` in non-test lowering/emission paths:**
   - `devices/recipe.rs`, `services/recipe.rs`, and `model.rs` contain `panic!` calls for missing schema defaults/endpoints/pins (`"deferred device ... has no endpoint"`, `"has no mapping for ..."`) and `.expect("... is a Rust literal")`.
   - **Fix:** Enforce those invariants when loading `Schema` (`espforge-schema/src/driver.rs`), convert remaining runtime checks to `Result` / `Diagnostic`, and add a workspace hostile-input fuzz/property test (`hostile_espf_and_kdl_never_panic`) feeding arbitrary `.espf` and `.kdl` bytes through `parse_espf`, `load_composed`, and `pipeline::validate`.

---

## 4. Single Source of Truth & Automated Structural Gates (`xtask` Pattern)

### SolidCraft Building Block
Every structural rule in SolidCraft has an executable gate (`cargo xtask layers`, `cargo xtask lists`, `coverage_tests.rs`, `unconverted.txt` shrinking-only rule, `no generated-file edits`, CI enforcement).

### Current Split Truths in `espforge`
1. **`core.rs` vs. `espf.schema.kdl`:** `core.rs` keeps a manual `KNOWN_ATTRS` list, `FlashSize::parse`, and `LogLevel::parse`.
2. **Chip capabilities split across 6 sites:** `esp-metadata-generated`, `chips.rs`, `pin_caps.rs`, `wokwi.rs::board()`, `doctor.rs::CHIPS`, and hardcoded `"spi2"` in `peripherals/spi.rs`.
3. **`check` vs. `gen` divergence:** `espforge check` skips `overlay::render` and `Cargo.extra.toml` merging, so `check` can pass and `gen` fail.
4. **CI is manual-only (`.github/workflows/ci.yml`):** `workflow_dispatch` only.

### Concrete Refactor
1. **Unify chip data into one `ChipSpec` registry** (covering `rust_target`, `is_xtensa`, `i2c_instances`, `uart_instances`, `has_usb_serial_jtag`, `rmt_caps`, `pin_caps`, `wokwi_board: Option<&'static str>`, and `doctor` metadata), removing `wokwi::board()`'s silent `_ => "board-esp32-devkit-c-v4"` fallback.
2. **Run `espforge_emit::generate_from_board` in-memory during `espforge check`:**
   - Since `generate_from_board` is already pure (zero filesystem writes), running it during `check` eliminates the `check`-vs-`gen` gap for overlays, `Cargo.extra.toml`, and dependency conflicts.
3. **Add contract & boundary tests (or `cargo xtask` checks):**
   - Pin `core.rs::KNOWN_ATTRS`, `FlashSize`, `LogLevel::CHOICES`, `doctor::CHIPS`, and `wokwi::board()` against `espf.schema.kdl` and `chips::offered_chips()`.
   - Add a `proptest` differential test comparing `generated::validate` and `dynamic_attrs::coerce` (`research/16-drift-driver-manifest.md`).
   - Add a boundary test asserting `espforge-elements/src` contains no tag-specific `device_recipe`/`service_recipe` branches and that bundled `.kdl` manifests use runtime endpoint aliases (tracking any legacy exceptions in a shrinking-only list like `unconverted.txt`).
   - Enable `push` / `pull_request` triggers in `.github/workflows/ci.yml`.

---

## 5. Ubiquitous Language, Machine Introspection & Explicit Trust

### SolidCraft Building Blocks
- **Glossary (`docs/book/src/reference/glossary.md`):** *"One idea, one term / One term, one idea"*, with deprecated terms kept as documented aliases (`docs/compatibility.md`).
- **Self-describing schemas (`commands`, `describe_command`, `--results`):** Everything inspectable as JSON Schema 2020-12.
- **Inert package inspection (`plugin.inspect` + `plugin.run`):** Separate inspecting a third-party package and computing its SHA-256 content identity from approving/running it.

### Concrete Additions to `espforge`
1. **Normalize vocabulary & diagnostic codes:**
   - Audit legacy `COMPONENT_*` codes and `component!` wording vs. the 4-section `peripherals` / `devices` / `services` model, documenting aliases cleanly.
   - Fix `HttpsClient` / `WssClient` so `insecure="false"` cannot silently use `UnsecureProvider` (either verify certificates or fail lowering with an explicit diagnostic until verification is implemented).
2. **Expose machine-readable schemas and diagnostics from `espforge` CLI:**
   - `espforge check --json` emitting `espforge_diagnostics::Diagnostic` directly (reusing your existing `code`, `severity`, `primary`, `labels`, `help`, `fixes` fields).
   - `espforge catalog --json` / `espforge describe <tag> --json` dumping `Schema` (`Element`, `AttrDef`, `AttrKind`, `default`, `range`, `choices`, `example`) for editors, CI scripts, and AI agents.
3. **Inert `espforge driver inspect <source>`:**
   - Before writing `drivers/` or `.espforge/drivers.lock`, print the manifest's crates (`version`/`path`/`git`), resolved endpoints/features, `syn`-checked constructor shape, and SHA-256 hash—matching SolidCraft's `plugin.inspect` separation between inspection and trust approval.
