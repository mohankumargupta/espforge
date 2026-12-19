You are heading in the right direction on **discipline and boundaries**, while your unease comes from a real mismatch inside the compiler core: you built **general-purpose compiler infrastructure (`rustc`-style arena sealing, EAV boards, and KDL meta-languages)** for what is actually a **hardware wiring & code generator**.

Here is an honest assessment of what is solid, where the friction is, how many places a change actually touches today, and a cleaner checkpoint model that fits `espforge`.

---

## 1. What is genuinely strong (keep these foundations)

- **Layer isolation and dependency discipline (`xtask/src/layers.rs`):** The one-way rule (`L0 -> L1 -> L2 -> L3 -> L4`), with `L0..L2` completely free of filesystem/env/network I/O and zero `syn`/`quote`/`prettyplease`/`serde`/`kdl` bloat in production, is a massive win.
- **No hidden `static`s in `espforge-runtime`:** Having `generated.rs` own `*Storage` (`I2cBusStorage`, `SpiBusStorage`, `LedcTimerStorage`, `HttpClientStorage`, `OtaStorage`) and pass `&'static` references into `espforge_runtime` avoids global-state collisions and keeps the firmware side clean.
- **Transactional resource arbitration (`LowerCx::checkpoint`/`rollback`, `hold_runtime_resources`):** Claiming pins, physical peripherals (`UART0`, `FLASH`, `TIMG0.timer0`), and finite slots (`ledc`, `pcnt`, `rmt`) before emission catches real hardware conflicts at `espforge check` time.
- **Build-time validation against `esp-metadata-generated` (`crates/espforge-core/build.rs`):** Validating `chips.kdl` against `esp-metadata-generated` at compile time keeps chip pin tables honest.
- **Thin L4 adapters (`commands/`, `json.rs`, `mcp.rs`):** CLI and `mcp` share the exact same L3 `project::check` / `generate_with` path and schema-1 envelopes.

---

## 2. How easy is it to add things today? (Touchpoint audit)

### Adding a new **Driver**
- **Best case — user/external manifest-only driver:** 1 file (`drivers/<tag>.kdl`) + `espforge driver add`. This seam works well as long as the crate fits `driver_parse.rs` (`Type::new(...)` without turbofish, struct literals, CS-less SPI, or IRQ pins—all documented in `docs/002-external-driver-manifest.md` §10).
- **Bundled manifest-only driver:** 4–5 places:
  1. `crates/espforge-core/data/manifests/<tag>.kdl`
  2. `ORDER` in `crates/espforge-core/build.rs` (hardcoded `[&str; 22]`)
  3. `MANIFESTS` in `crates/espforge-core/tests/l1_parse.rs` (manual `include_str!` list)
  4. `TAGS` in `crates/espforge-drivers/src/lib.rs` (manual list + doc comment)
  5. Hardcoded count assertion in `crates/espforge-core/tests/l1_catalogue.rs` (`devices == 24`)
- **Bundled Rust-backed driver:** Adds `crates/espforge-drivers/src/<tag>.rs`, `src/lib.rs` cfg gates, and `Cargo.toml` features.

### Adding a new **Service**
- **If it fits `service_recipe`** (async network client calling `new(storage?, stack(), Config { ... }, extra_args...)`):
  1. `crates/espforge-runtime/Cargo.toml` (feature + optional deps + host `dev`/target deps)
  2. `crates/espforge-runtime/src/services/<name>.rs`, `services/mod.rs`, and `src/lib.rs` (duplicated `#[cfg(...)]` gates)
  3. `crates/espforge-core/data/services.schema.kdl`
  4. Hardcoded counts in `l1_catalogue.rs` & `l1_parse.rs` (`services == 6`)
- **If it doesn't fit `service_recipe`** (e.g. a blocking service, Ethernet `provides "network"`, or background task spawn in `main.rs`): you touch **8+ places** (`l2/services/`, `l2/dispatch.rs`, `l2/records.rs`, `l2/seal.rs`, `l2/emit/rust.rs`, `l2/session.rs`, `l1/schema.rs`). Notice `l2/services/recipe.rs` already has TLS-specific logic (`if attr.name == "insecure"`) inside the "generic" interpreter, and `l2/emit/rust.rs` hardcodes `wifi_station` and `heap_line`.

### Adding a new **Peripheral** (e.g., `adc`, `i2s`, `twai`)
This currently has the **most friction** (6–10+ files):
1. `crates/espforge-runtime/src/hw/<periph>.rs` + `lib.rs` + `Cargo.toml`.
2. `crates/espforge-core/data/chips.kdl` + `l1/chips_model.rs` + `l0/chip.rs` (`ChipDef`) + `l1/chips.rs` + `build.rs`.
   - **Concrete landmine:** `ChipDef` in `crates/espforge-core/src/l0/chip.rs` has `const _: () = assert!(core::mem::size_of::<ChipDef>() <= 64);` and currently uses **62 bytes**. Adding one more capability field (`u32` or a `u64` mask) breaks that assertion.
3. Split schema declarations: `crates/espforge-core/data/espf.schema.kdl` (for the `<element>`) **and** `crates/espforge-core/data/peripherals.kdl` (for lowering/codegen)—or a hand-written file in `l2/peripherals/` like `uart.rs`.
4. Closed binding enums: `BindingStyle` in `l0/consts.rs` and `l1/schema.rs`, `SLOT_TABLES` (duplicated in `l1/chips.rs` and `l1/schema.rs`), `l2/devices/recipe.rs` (`match contract.style`), `l2/peripherals/recipe.rs` (`owner_kind`, `chip_instances`, `param_default`), and `l2/emit/rust.rs` (`is_resource`, `emit_raw_bus`, `render_main`).

---

## 3. Why the seams feel awkward right now

### A. The "Double IR" Tax (`l2/records.rs` → `seal.rs` → `l0/board.rs` → `validate.rs` → `l2/emit/`)
Right now, lowering builds rich typed structs in `l2/records.rs` (`Resource`, `ResourceBinding`, `Device`, `Service`). Then:
1. `l2/seal.rs` (~520 lines) flattens those typed structs into an untyped Entity-Attribute-Value graph (`l0::Board` with `StrId`, `Slice`, `Scalar`, `Param`).
2. `l1/schema.rs::build_capabilities` (~150 lines) synthesizes a second `CapabilityDef` contract, and `l2/validate.rs` (~180 lines) re-validates `Board` against it, returning `E1301` internal bugs if `seal.rs` and `build_capabilities` drift.
3. `l2/emit/` then **un-erases** `Board` by re-reading `Schema` alongside `Board`, querying `node_param_text(board, node, "peripheral")`, matching `tag == "uart"` / `"wifi_station"`, and re-running `resolve_driver`.

In a compiler with 100,000 AST nodes or cross-process binary serialization, flat string-interned arenas (`StrId`/`Slice`/`StringTable`) pay for themselves. For an `.espf` file with ~15 nodes, it costs ~1,500 lines of translation/re-validation boilerplate and still doesn't make `l0::Board` self-contained enough for `emit` to drop `Schema`.

### B. Over-generalizing bundled silicon into KDL DSLs
External `drivers/*.kdl` **must** be declarative because users write them without recompiling `espforge`.

By contrast, ESP32 chip peripherals (`i2c`, `spi`, `uart`, `ledc`, `pcnt`, `rmt`, `wifi`) are a **finite, fixed set** backed by `esp-hal` in `espforge-runtime`. Trying to express every silicon quirk (`ledc` shared controller, `pcnt` whole-block mode, `rmt` dual tx/rx pools + clock divider + carrier ticks) in `peripherals.kdl` forces you to invent new KDL keywords (`whole_block_mode`, `default_from`, `when=`, `shared_prelude`) and embed raw Rust snippets inside KDL strings (`peripherals.kdl`) where `rustc` can't type-check them until an example compiles. Meanwhile `uart` still had to fall back to `l2/peripherals/uart.rs`.

### C. Small drift & leftover artifacts in the codebase
- `crates/espforge-core/src/l2/arbiter.rs` is dead code (`Arbiter` is tested in isolation, exported in `l2/mod.rs`, and never called; `ResourceGraph` in `l2/records.rs` uses `BTreeMap` + `Vec<Undo>`).
- `l0::StringTable` implements static-blob interning, yet `seal_board` initializes `StringTable::empty()`.
- `CoreSettings` (`l2/core.rs`) parses `runtime`, `console`, `ota`, `logger` into typed structs, then `l2/options.rs` converts them into `OptValue::Str` derived options, then `project_options` parses those strings back into `u8` fields on `l0::Options`.
- `peripherals.kdl`'s header comment says `rmt` is absent (it's present), `HAND_WRITTEN_BINDINGS` in `driver_parse.rs` still lists `"rmt"`, and `SLOT_TABLES` is defined twice (`l1/chips.rs` and `l1/schema.rs`).

---

## 4. A clearer checkpoint model (the "Assembly Point")

A great mental model for `espforge` is **Zephyr's Devicetree pipeline** (`dts + yaml bindings → EDT (Extended Devicetree) → code generation`) combined with **Terraform's Plan → Apply**.

Instead of treating `espf.txt` like a general-purpose programming language with `HIR → MIR → Sealing → Codegen`, treat it as **four crisp, one-way checkpoints**:

```text
  inputs (.espf, src/app.rs, drivers/*.kdl, substitutions.env, overlays)
     │
     ▼
  [1. Catalog]          Baked chips/built-ins + project drivers/*.kdl composed once.
     │
     ▼
  [2. ParsedProject]    ESPF syntax + env:NAME substitutions + CLI overrides + typed ProjectConfig.
     │                  (No CoreSettings -> string -> Options round-trip.)
     ▼
  [3. ResolvedBoard]    <── THE ASSEMBLY POINT (stop here for `espforge check`)
     │                  • All pins, peripherals, slots, and runtime holds allocated.
     │                  • Every node already holds its resolved bus mode, dependencies,
     │                    and concrete emission plan (no re-reading Schema in emit!).
     │                  • Overlay placeholders and `src/app.rs` presence verified here.
     ▼
  [4. GeneratedCrate]   Pure mechanical formatting from ResolvedBoard -> Cargo.toml,
                        generated.rs, lib.rs, main.rs, diagram.json + overlays + disk write.
```

### Why `ResolvedBoard` as the single assembly point fixes the friction
1. **`espforge check` and `espforge gen` share the exact same boundary:** `check` produces `ResolvedBoard` (plus overlay/app checks) and stops; `gen` takes `ResolvedBoard` and renders files.
2. **Emission becomes dumb formatting:** `l2/emit` never has to re-query `Schema`, re-check `recipe_of`, or re-check `node_exec_mode`, because `ResolvedBoard` already holds typed `BusPlan`, `DevicePlan`, `ServicePlan`, `ReservePlan`, and `MergedDependencies`.
3. **You eliminate the middle translation tax:** `seal.rs`, `validate.rs`, `CapabilityDef`, and untyped `StrId`/`Slice`/`Scalar` lookups vanish—while keeping `L0` (`ChipDef`, `Pin`, `PinMask`, `Diagnostic`, `Span`), `L1` (parsers + baked catalogue), `L2` (pure resolution/planning + pure formatting), and `L3` (workspace I/O + overlays + lockfile).

*(And regarding `src/app.rs`: keeping it as an opaque copied file in `L3` is the right call. Parsing arbitrary user Rust in `espforge` to verify `setup`/`forever` signatures would pull `syn` back in; letting `cargo build` type-check `src/app.rs` against `generated.rs` is the right seam.)*

---

## 5. Concrete next steps (incremental, no second rewrite needed)

1. **Prune the small rough edges first:**
   - Remove unused `l2/arbiter.rs`.
   - Deduplicate `SLOT_TABLES` (`l1/chips.rs` / `l1/schema.rs`) and clean up `HAND_WRITTEN_BINDINGS` + the stale `peripherals.kdl` comment.
   - Remove the 64-byte `#[repr(C)]` cap on `ChipDef` (`l0/chip.rs`)—there are 11 chips, so clarity beats bit-packing when adding future peripherals like `adc` or `i2s`.
   - Auto-collect `data/manifests/*.kdl` in `l1_parse.rs` / `build.rs` (or generate `TAGS` / manifest counts) so adding a new manifest doesn't break hardcoded counts (`24`, `61`, `34`) across 4 test files.
2. **Keep `CoreSettings` directly in `ProjectConfig`:** Stop round-tripping `runtime`, `console`, `ota_*`, and `logger_*` through `options.rs` string derivation. Keep `options.rs` strictly for `<options ... />` flags (`alloc`, `unstable-hal`, `wokwi`, `probe-rs`, etc.).
3. **Draw a clean line between "bundled silicon/services" and "extensible driver ecosystem":**
   - Keep `manifests/*.kdl` (`format_version 2`) for **drivers**—that's where external extensibility delivers huge value.
   - For **bundled peripherals and services**, prefer simple typed Rust handlers in `l2` over inventing new KDL DSL features (`whole_block_mode`, `default_from`, `when=`) whenever new hardware doesn't look like I2C/SPI.
4. **Converge `l2/records.rs` + `l0/board.rs` into one `ResolvedBoard`:** Let `l2` produce the concrete resolved plans directly so `seal.rs`, `validate.rs`, and `build_capabilities` can be deleted cleanly.
