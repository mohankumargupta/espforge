I don't have filesystem write access in this environment, so I've written the complete contents of `simplify-adding-peripherals.md` below, ready to save to the repository root.

---

```markdown
# Simplify Adding Peripherals: Eliminating Cross-Crate Coupling

**Baseline:** `espforge` workspace `0.9.4`, branch `dev` (post-Phase 5 of `revised-espforge-elements.md`)  
**Guardrails (`AGENTS.md`):** Never bump the `espforge` version (`0.9.4`); never edit `.github/workflows/`. All verification gates run locally via `cargo` and `just`.  
**Goal:** Make adding a new on-chip peripheral (using `pcnt` as the concrete acceptance test, and opening the door to `twai`, `adc`, `tsens`, and user-supplied `peripheral "<tag>"` packages) require **zero** edits to `espforge-schema` Rust code, `espforge-elements/src/lower.rs`, `peripherals/recipe.rs`, `devices/recipe.rs`, `espforge-emit/src/codegen/cargo.rs`, or `build.rs`.

---

## 1. Current Coupling Diagnosis (Verified Against `0.9.4`)

Phases 0–5 of `revised-espforge-elements.md` moved `quote!` out of `espforge-elements` and introduced `Resource`, `SlotSpec`, and `peripherals.kdl`. However, **adding a new peripheral still breaks the Open-Closed Principle across 4 crates**:

### 1.1 Why `rmt` spans ~18–20 files across 5 crates
`rmt` predates `peripherals.kdl` and stays hand-written across:
- `espforge-diagnostics/src/codes.rs` (`RMT_*` codes + range test)
- `espforge-schema/src/espf.schema.kdl` (`<rmt>`, `<rmt_tx>`, `<rmt_rx>`)
- `espforge-schema/src/lib.rs` (`RmtBusConfig`, `DriverRecipe.rmt`, exact element-count tests)
- `espforge-schema/src/driver.rs` (`"rmt"` branches in `parse_transport`, `parse_bus`, `add_bus_attrs`, `add_union_bus_attrs`)
- `espforge-schema/manifests/ws2812_rmt.kdl` & `manifests.rs`
- `espforge-elements/build.rs` (`HAND_WRITTEN` list)
- `espforge-elements/src/chips.rs` (`RmtCaps`, `has_rmt`, `rmt_caps`)
- `espforge-elements/src/model.rs` (`OwnerKind::Rmt`, `Device::Rmt`, `RmtChannelDevice`, `Board::uses_rmt`)
- `espforge-elements/src/resource.rs` (`SlotSpec::rmt_channels`, `Resource::rmt`, `ResourceBinding::rmt`)
- `espforge-elements/src/pool.rs` (`allocate_rmt_channel`, `carrier_ticks`)
- `espforge-elements/src/peripherals/rmt.rs` & `espforge-elements/src/devices/rmt.rs`
- `espforge-elements/src/devices/recipe.rs` (`"rmt"` arm in `lower_recipe`, `transport_attrs`, `recipe.bus != "rmt"`)
- `espforge-elements/src/lower.rs` (`resource.class() == "rmt"` + hardcoded `known:` test strings)
- `espforge-emit/src/codegen/emit/{mod.rs,rmt.rs,bus.rs,raw.rs}` & `cargo.rs` (`board.uses_rmt()`)
- `espforge-runtime/{Cargo.toml,src/lib.rs,src/hw/rmt.rs}`

### 1.2 Why even post-rework `pcnt` would still touch ~11–13 files across 4 crates
Even using `peripherals.kdl` (the `ledc` path), seven architectural seams still hardcode concrete peripheral names in Rust:

1. **Schema circularity in `espforge-schema/src/driver.rs`:**
   `parse_driver` validates `bus "<kind>"` eagerly during `parse_into` *before* `peripherals.kdl` is attached. Consequently, `parse_transport`, `parse_bus`, `add_bus_attrs`, `add_union_bus_attrs`, and `parse_constructor` hardcode `"i2c" | "spi" | "uart" | "rmt" | "ledc" | "none"` and `PoolBus::ledc()`.
2. **Hardcoded slot tables in `espforge-schema/src/peripheral.rs` & `peripherals/recipe.rs`:**
   `parse_slot` (`peripheral.rs`) rejects any table other than `"ledc_timers" | "ledc_channels"`. `chip_slots` and `lower` (`peripherals/recipe.rs`) switch on `"ledc_timers" | "ledc_channels"` and call `chips::has_ledc(cx.chip())` directly.
3. **Conflated `PeripheralKind::Pool` vs. exclusive silicon block (`peripherals/recipe.rs`):**
   `if decl.kind != PeripheralKind::Pool { cx.claim_peripheral(...) }` skips claiming the physical block on pools so `<ledc>` timers can share `LEDC`. By contrast, `<pcnt>` and `<rmt>` must claim `"PCNT"` / `"RMT"` exclusively **and** publish a finite slot pool (`unit` / `channel`).
4. **Rigid `pooled_binding` in `espforge-elements/src/devices/recipe.rs`:**
   `pooled_binding` assumes every pooled device takes **one output pin** (`&pool.pin`, `Direction::Output`, `PinUse::Output`). A `<pulse_counter>` takes an **input** pin (`PinUse::Input`), and a `<rotary_encoder>` takes **two** input pins (`pin_a`, `pin_b`).
5. **Class-specific invariants leaked into `espforge-elements/src/lower.rs`:**
   - `check_bus_gpio_declarations` skips `resource.class() == "rmt"` by name.
   - `check_spi_cs_gpio_declarations` filters `resource.class() != "spi"` and `resource.pin("cs")` by name.
   - `check_i2c_addresses` filters `device.transport.class() == "i2c"` by name.
   - `lower.rs` mixes ~335 lines of lowering logic with ~1,185 lines of per-feature integration tests that hardcode exhaustive `known: <gpio>, ...` error strings.
6. **Hardcoded runtime features & dependencies (`cargo.rs` & `model.rs`):**
   `PeripheralDecl` has no `runtime_feature`, `dependencies`, or `requires_runtime` fields. `espforge-emit/src/codegen/cargo.rs` has `if board.uses_rmt()` hardcoded instead of collecting features from lowered peripherals.
7. **Mandatory raw-handle templates (`espforge-schema/src/peripheral.rs`):**
   `parse_codegen_runtime` requires `raw_type` and `raw` on every peripheral, even when a pool peripheral (like `<pcnt>` or `<rmt>`) has no usable pinless raw handle.

---

## 2. Target SolidCraft Architecture

Following SolidCraft principles (`research/17-solidcraft.txt`, `research/17-apply-solidcraft-principles.md`):

1. **Parse, don't validate (two-stage schema resolution):**
   `espforge-schema` parses all KDL sources into unlinked ASTs first, attaches `PeripheralDecl`s to `# peripherals` elements, and **then** resolves `driver` manifests against the composed capability registry (`provides`). Zero bus-name switches in `driver.rs`.
2. **Single source of truth for peripheral semantics (`PeripheralDecl`):**
   Every bus/peripheral rule—chip presence gate, silicon-block exclusivity, slot pools, synthesized device-binding attributes, per-bus uniqueness rules, runtime Cargo features, and crate dependencies—lives once on `PeripheralDecl` in `peripherals.kdl`.
3. **Class-blind lowering (`espforge-elements/src/lower.rs`):**
   `lower.rs` contains zero peripheral or device tag literals (`"i2c"`, `"spi"`, `"uart"`, `"rmt"`, `"ledc"`, `"pcnt"`). It enforces structural graph invariants (`claim_pin`, `claim_peripheral`, declared-GPIO vs. resource-pin clash, `unique_per_bus` parameter check, `BusMode` consistency, `modes_are_exclusive` check).
4. **Driver-owned pins for pooled peripherals:**
   A pooled peripheral (`ledc`, `pcnt`, `rmt`) only allocates its slot (`timer`, `channel`, `unit`) in `ResourceBinding`. Unless the peripheral's own hardware constructor takes a pin (like `LEDC`'s `Ledc::channel(number, pin)`), pins (`pin`, `pin_a`, `pin_b`) belong on the `driver` manifest's normal `pin` declarations—supporting 0, 1, or N pins of any direction (`input`, `output`, `bidirectional`, `open_drain`).
5. **Uniform chip capability queries (`espforge-elements/src/chips.rs`):**
   Replace per-peripheral helper functions (`has_rmt`, `has_ledc`, `has_pcnt`) with `chips::supports_block(chip, block_symbol)` (backed by `esp-metadata-generated`'s `soc_has_*`) and `chips::slot_table(chip, table_name) -> Option<&'static [u8]>` / `Option<SlotTable>`.
6. **Shrink-only boundary enforcement (`espforge/tests/boundaries.rs`):**
   Assert via workspace tests that `lower.rs`, `driver.rs`, `peripheral.rs`, `peripherals/recipe.rs`, `devices/recipe.rs`, and `cargo.rs` contain zero newly added class-specific branches.

---

## 3. Data Contracts & Schema Extensions

### 3.1 `PeripheralDecl` Additions (`espforge-schema/src/peripheral.rs`)

Extend `PeripheralDecl` and `peripherals.kdl` with six declarative fields (all optional with safe defaults so existing `i2c`, `spi`, and `ledc` entries continue to parse unchanged):

```rust
pub struct PeripheralDecl {
    // ... existing fields ...

    /// Whether the peripheral claims `self.peripheral` exclusively (`true` for
    /// `i2c`, `spi`, `uart`, `rmt`, `pcnt`; `false` for `ledc`, where multiple
    /// `<ledc>` timers share one `LEDC` block via `timer` slots).
    /// Default: `true` for Singleton, `false` for Pool when `unit=#true` slot exists,
    /// configurable explicitly via `exclusive #true|#false`.
    pub exclusive: bool,

    /// Optional `esp-metadata-generated` gate (e.g. `"soc_has_pcnt"`, `"soc_has_ledc"`,
    /// `"soc_has_rmt"`). Checked before claiming anything so absent silicon emits
    /// `PERIPHERAL_NOT_SUPPORTED` (`E0522` or overridden code).
    pub chip_gate: Option<String>,

    /// Optional `espforge-runtime` Cargo feature required when this peripheral is
    /// present on the board (e.g. `"rmt"`, `"pcnt"`). Collected generically by
    /// `Board::runtime_features()`.
    pub runtime_feature: Option<String>,

    /// External crates required when a user-supplied peripheral uses its own crate
    /// (same `Dependency` parser as `driver.rs`).
    pub dependencies: Vec<Dependency>,

    /// Minimum `espforge-runtime` SemVer requirement (`requires_runtime "^0.9.4"`),
    /// verified against `RUNTIME_VERSION` at schema/driver load.
    pub requires_runtime: Option<String>,

    /// What attributes, constructor holes, and lowering checks a `driver` manifest
    /// inherits when it declares `bus "<provides>"`.
    pub binding: BindingContract,
}
```

### 3.2 `BindingContract` (Replaces Hardcoded `driver.rs` & `devices/recipe.rs` Rules)

Declare how devices bind to a peripheral directly inside `peripherals.kdl`:

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindingContract {
    /// How `driver` manifests may configure `bus "<cap>" { ... }`:
    /// - `None`: no extra bus-level config block (`uart`, `pcnt`).
    /// - `Address`: I2C-style 7-bit address (`fixed`, `default`, `allowed`, `map "address"`).
    /// - `SpiConfig`: SPI-style `cs`, `mode`, `frequency`, `cs_polarity`, `cs_via`.
    /// - `Pool`: pooled slot (`slot`, optional `pin`, optional `values`).
    /// - `Rmt`: RMT-style (`direction`, `clk_divider`, `idle_level`, `carrier_hz`, `duty`).
    pub style: BindingStyle,

    /// Synthesized attributes added to every `driver` binding to this capability
    /// (e.g. `slot "channel" optional=#true` or `slot "unit" optional=#true`).
    pub device_attrs: Vec<BindingAttr>,

    /// Binding parameter that must be unique per peripheral instance (e.g. `Some("address")`
    /// with optional code `CONFLICT_I2C_ADDRESS`). Replaces hardcoded `check_i2c_addresses`.
    pub unique_param: Option<(String, Option<DiagCode>, String)>,

    /// At most one device may bind to each instance of this peripheral (`true` for `uart`).
    pub single_peer: bool,

    /// Bound devices must match the project's `Runtime` (`true` for `uart`, because
    /// `espforge-runtime` compiles one `UartDevice<Blocking|Async>` flavour per build).
    pub match_project_runtime: bool,

    /// All devices on one peripheral instance share one `BusMode` (`true` for `i2c`, `spi`,
    /// `rmt`, `pcnt`; `false` for `ledc` which is blocking-only).
    pub whole_block_mode: bool,

    /// A `bus` driver on this peripheral can initialize synchronously even if `async_only`
    /// (`false` for `i2c`/`spi`, `true` for `rmt` where `Rmt::into_async()` happens at boot).
    pub boot_async_ok: bool,
}
```

And in `CodegenRuntime` (`espforge-schema/src/peripheral.rs`):
- Make `raw_type: Option<String>` and `raw: Option<String>` optional (must be **both** `Some` or **both** `None`, enforced at parse time). When `None` (as for `pcnt`, `rmt`, and `ledc`), `emit/raw.rs` emits no unbound `Devices` field.

### 3.3 `peripherals.kdl` Syntax for `pcnt` (Target Shape)

Once Phases S0–S4 are complete, `pcnt` is declared cleanly in KDL without touching schema/lowering/emitter Rust code:

```kdl
peripheral "pcnt" {
    format_version 2
    provides "pcnt"
    kind "pool"
    exclusive #true
    chip_gate "soc_has_pcnt"
    runtime_feature "pcnt"
    ids "pcnt" fixed="pcnt0"
    peripheral fixed="PCNT"
    slot "unit" capability="pcnt" table="pcnt_units"
    diagnostics invalid_id="E0523" invalid_pin="E0525" invalid_frequency="E0524" noun="PCNT unit"

    binding {
        slot "unit"
        whole_block_mode #true
    }

    codegen {
        runtime "blocking" {
            constructor #"let {handle} = esp_hal::pcnt::Pcnt::new({peripheral});"#
            endpoint #"espforge_runtime::PcntUnit::U{bind:unit}({handle}.unit{bind:unit})"#
        }
        runtime "async" {
            constructor #"let {handle} = esp_hal::pcnt::Pcnt::new({peripheral});"#
            endpoint #"espforge_runtime::PcntUnit::U{bind:unit}({handle}.unit{bind:unit})"#
        }
        device {
            slot "unit"
        }
    }
}
```

And `driver "rotary_encoder"` in `espforge-schema/manifests/rotary_encoder.kdl`:

```kdl
driver "rotary_encoder" {
    format_version 2
    summary "Hardware quadrature rotary encoder over PCNT"
    category "input"

    bus "pcnt"

    pin "pin_a" direction="input" pull="up"
    pin "pin_b" direction="input" pull="up"

    codegen {
        feature "pcnt-encoder" // or directly in espforge-runtime with empty feature
        runtime "blocking" {
            type "espforge_runtime::RotaryEncoder"
            constructor "espforge_runtime::RotaryEncoder::new({bus_device}, {pin_a}, {pin_b})"
        }
        runtime "async" {
            type "espforge_runtime::RotaryEncoder"
            constructor "espforge_runtime::RotaryEncoder::new({bus_device}, {pin_a}, {pin_b})"
            awaits #false
        }
    }

    example "minimal" #"<rotary_encoder id="knob" bus="$pcnt0" pin_a="4" pin_b="5" />"#
    see_also "peripherals/pcnt"
}
```

Notice how `RotaryEncoder` declares its own `pin_a` and `pin_b` as standard driver `pin`s (`direction="input"`), while `bus "pcnt"` allocates `unit` (`0..3` or `0..7`) and passes `PcntUnit::U0(pcnt0_bus.unit0)` as `{bus_device}`—with **no** special-casing in `driver.rs`, `lower.rs`, or `devices/recipe.rs`.

---

## 4. Phased Implementation Plan (No Gaps, Each Phase Ends Green)

### Phase S0 — Decouple `lower.rs` Tests & Set Up Coupling Ratchets
**Goal:** Stop `lower.rs` tests from breaking whenever any tag is added, and establish automated boundary checks.

1. **Extract feature integration tests out of `espforge-elements/src/lower.rs`:**
   - Keep `espforge-elements/src/lower.rs` focused on the ~335 lines of lowering logic plus 5–10 core pipeline unit tests (order of sections, rollback invariants, duplicate id, reserved id).
   - Move the ~1,185 lines of tag-specific lowering tests into `espforge-elements/tests/`:
     - `espforge-elements/tests/lowering_peripherals.rs` (`i2c`, `spi`, `uart`, `rmt`, `ledc`, `reserve`, `gpio`, `wifi`)
     - `espforge-elements/tests/lowering_devices.rs` (`led`, `button`, `ssd1306`, `ili9341`, `scd4x`, `sht31`, `ws2812_rmt`, `hx711`, `compose`, `multi-transport`, `map "address"`)
     - `espforge-elements/tests/lowering_services.rs` (`wifi_station`, `http_client`, `https_client`, `ws_client`, `wss_client`, `ntp`)
2. **Fix brittle catalog-list assertions:**
   - In the `an_unknown_element_names_what_is_known` and `an_unknown_device_names_the_recipe_elements` tests, construct the expected list dynamically from `Session::bundled().known_tags(section)` (or assert that `<pwm>` is rejected with `DEVICE_UNSUPPORTED` and names `<led>`, `<ssd1306>`, etc. via `.contains(...)`), rather than hardcoding an exact comma-separated string of all 18 devices and 8 peripherals.
3. **Extend `espforge/tests/boundaries.rs`:**
   - Add a shrink-only ratchet tracking peripheral/bus class literals (`"i2c"`, `"spi"`, `"uart"`, `"rmt"`, `"ledc"`) in `lower.rs`, `devices/recipe.rs`, `peripherals/recipe.rs`, `espforge-schema/src/driver.rs`, `espforge-schema/src/peripheral.rs`, and `espforge-emit/src/codegen/cargo.rs`.
4. **Gate:** `just check-full` green; zero golden changes.

---

### Phase S1 — Uniform Chip Slot Tables, `exclusive`, `runtime_feature`, and Optional `raw`
**Goal:** Eliminate hardcoded `"ledc_timers" | "ledc_channels"`, `has_ledc`, and `uses_rmt()` across `chips.rs`, `peripheral.rs`, `peripherals/recipe.rs`, `model.rs`, and `cargo.rs`.

1. **Generalize `espforge-elements/src/chips.rs`:**
   - Replace ad-hoc `chip_slots` matching with a single public registry function:
     ```rust
     pub fn slot_table(chip: &str, table: &str) -> Option<Vec<u8>>
     pub fn slot_capability_gate(chip: &str, table: &str) -> Option<&'static str> // e.g. "soc_has_ledc"
     pub fn default_freq_khz(chip: &str, key: &str) -> Option<u32> // e.g. "rmt_base_khz" -> 80_000 | 32_000
     ```
   - Keep `has_peripheral(chip, name)` as the single source checking `soc_has_<name>` in `esp-metadata-generated`.
   - Remove `"ledc_timers" | "ledc_channels"` hardcoding from `espforge-schema/src/peripheral.rs::parse_slot`; validate slot table names against an exported `KNOWN_SLOT_TABLES: &[&str]` slice (or `chips` contract test).
2. **Add `exclusive`, `chip_gate`, `runtime_feature`, `dependencies`, `requires_runtime`, and optional `raw` to `PeripheralDecl` (`espforge-schema/src/peripheral.rs`):**
   - `parse_peripheral` parses:
     - `exclusive #true|#false` (default: `true` for `singleton`, `false` for `pool` when a `unit=#true` slot exists, `true` otherwise)
     - `chip_gate "soc_has_..."`
     - `runtime_feature "..."`
     - `dependency "..." { ... }` (reusing `driver::parse_dependency`)
     - `requires_runtime "..."` (validated via `semver::VersionReq::parse`)
     - `raw_type` / `raw` optional as a matched pair (`Some` + `Some` or `None` + `None`; mixing is a load error).
   - Update `espforge-schema/src/peripherals.kdl`:
     - On `ledc`: add `exclusive #false` and `chip_gate "soc_has_ledc"`.
     - Check `parse_codegen_runtime` tests.
3. **Update `espforge-elements/src/peripherals/recipe.rs`:**
   - Replace `if decl.kind != PeripheralKind::Pool` with `if decl.exclusive`.
   - Replace `if crate::chips::has_ledc(cx.chip())` with `decl.chip_gate.as_deref().is_some_and(|sym| crate::chips::has_chip_feature(cx.chip(), sym))` (checking `chip_config(chip).is_some_and(|c| c.contains(sym))`).
   - Replace `chip_slots` match with `crate::chips::slot_table(cx.chip(), &slot.table)`.
4. **Generic runtime features & peripheral dependencies (`model.rs` & `cargo.rs`):**
   - Store `runtime_feature: Option<String>` and `dependencies: Vec<espforge_schema::Dependency>` on `Resource` (`espforge-elements/src/resource.rs`).
   - Replace `Board::uses_rmt()` in `cargo.rs::runtime_dependency()` with `Board::runtime_features() -> Vec<&str>` (collecting `resource.runtime_feature` across `board.resources.buses()`, plus `"rmt"` while `rmt` remains hand-written—or directly from `Resource::rmt` setting `runtime_feature = Some("rmt".into())`).
   - Add `Board::all_dependencies()` merging `peripheral_dependencies()` and `driver_dependencies()` with the existing `DRIVER_DEPENDENCY_CONFLICT` deduplication.
5. **Update `espforge-emit/src/codegen/emit/raw.rs`:**
   - Skip `catalogue_raw` cleanly when `runtime.raw` / `runtime.raw_type` are `None` (returns `None`).
6. **Gate:** `just check-full` green; all 59 goldens byte-identical; `ledc` tests pass with zero `"ledc"` references left in `peripherals/recipe.rs` or `peripheral.rs`.

---

### Phase S2 — Two-Stage Schema Loading (Eliminate Bus Hardcoding in `driver.rs`)
**Goal:** Remove hardcoded `"i2c" | "spi" | "uart" | "rmt" | "ledc"` lists from `espforge-schema/src/driver.rs` by resolving `driver` manifests *after* peripherals are attached.

1. **Add `BindingContract` to `espforge-schema/src/peripheral.rs`:**
   - Parse `binding { ... }` inside `peripheral "<tag>"` in `peripherals.kdl`.
   - Update `espforge-schema/src/peripherals.kdl` to declare `binding` blocks for `i2c`, `spi`, and `ledc`:
     - `i2c`: `style "address"`, `unique_param "address" code="E0708"`, `whole_block_mode #true`
     - `spi`: `style "spi_config"`, `whole_block_mode #true`
     - `ledc`: `style "pool"`, `slot "channel"`, `pin "pin" direction="output"`, `param "duty" kind="u32" default="0" range="0..=100"`
   - For hand-written peripherals (`uart`, `rmt`), allow a `binding` block directly inside `element "uart"` / `element "rmt"` in `espf.schema.kdl` (or light `peripheral` metadata entries in `peripherals.kdl` if/until `uart`/`rmt` migrate). That way **every** bus provider (`provides "<cap>"`) publishes its `BindingContract` in `Schema`, with zero exceptions.
2. **Split `driver::parse_driver` into Parse + Resolve (`espforge-schema/src/driver.rs` & `lib.rs`):**
   - **Stage 1 (`parse_into`):** Parse `driver "<tag>"` into a `PendingDriver` stored on `Schema::pending_drivers` (checking local KDL syntax, `format_version 2`, `summary`, `example`, `pin`, `attr`, `dependency`, `requires_runtime`). Do **not** reject unknown bus names or synthesize bus attributes yet.
   - **Stage 2 (`driver::resolve_all(&mut schema, &mut errors)` inside `load_all` / `load_composed` after `peripheral::attach`):**
     - For each `PendingDriver` (and each `transport "<kind>"`):
       - Look up the capability provider(s) in `schema` where `provides == kind` (or `kind == "none"`).
       - If **zero** providers exist, emit `PERIPHERAL_UNKNOWN_CAPABILITY` / `SchemaError` naming `<kind>`.
       - If **multiple** peripheral definitions share `provides "<kind>"` (e.g. `i2c` and a future `soft_i2c`), require their `BindingStyle` to be compatible (or pick the matching `BindingContract` contract).
       - Synthesize bus attributes (`address`, `cs`, `mode`, `frequency`, `channel`, `pin`, `duty`, `unit`, etc.) directly from `BindingContract::device_attrs` instead of `match bus.kind.as_str()`.
       - Validate `CtorSpec` placeholders (`{address}`, `{cs_pin}`, `{bus_device}`, `{spi_device}`) against the resolved `BindingContract::style` instead of string-matching `"i2c"` / `"spi"` / `"none"`.
       - Validate `requires_runtime` against `env!("CARGO_PKG_VERSION")` (or a caller-passed runtime version in `load_composed_with_runtime`).
3. **Remove `PoolBus::ledc()` and `"ledc" | "rmt" | "i2c" | "spi" | "uart"` matches from `driver.rs` and `lib.rs`.**
4. **Gate:** `just check-full`, `cargo test -p espforge-elements --test manifests`, and `cargo test -p espforge --test boundaries` green; goldens unchanged.

---

### Phase S3 — Class-Blind `lower.rs` & `devices/recipe.rs`
**Goal:** Purge peripheral/bus class names (`"i2c"`, `"spi"`, `"uart"`, `"rmt"`, `"ledc"`) from `lower.rs` and `devices/recipe.rs`.

1. **Decouple `espforge-elements/src/lower.rs`:**
   - **Merge `check_bus_gpio_declarations` + `check_spi_cs_gpio_declarations` into `check_declared_gpio_clashes`:**
     - Iterate every lowered `Resource` (`resource.pins()`) and every `Device::Bus` binding pin (`device.transport.pins.values()`), checking whether any claimed pin matches a `GpioDecl` pin (which happens when a user writes `<gpio id="g" pin="9" />` *and* passes `cs="9"` or `sda="9"` directly instead of `cs="$g"`).
     - Note: Only direct bus/binding pins collide with unused `<gpio>` declarations—device auxiliary pins (`dc="$gpio4"`) claim *from* `<gpio>`, so they are excluded by checking `OwnerKind` (`!= OwnerKind::Device(...)` except `cs`? Wait: check existing behavior carefully! When `cs="$gpio9"` is used, `gpio` is claimed as `OwnerKind::Device` via `cs`, so `check_spi_cs_gpio_declarations` only runs on `<spi cs="9">` where `spi` owns `cs` directly on `Resource::pins()`, **not** on `ResourceBinding::pins`!).
     - Look how clean that distinction is: `check_bus_gpio_declarations` checks `resource.pins()` on every `Resource`! `check_spi_cs_gpio_declarations` was ONLY needed because `spi` had `cs` inside `resource.pins()` (`<spi cs="9" />`) and `check_bus_gpio_declarations` originally skipped `cs`! Simply letting `check_bus_gpio_declarations` check **all** `resource.pins()` (without skipping `"cs"` or special-casing `"rmt"`, since `<rmt>` has `pins.is_empty()`!) eliminates **both** `"rmt"` and `"spi"` checks in `lower.rs` in one stroke while preserving exact error wording!
   - **Replace `check_i2c_addresses` with `check_unique_binding_params`:**
     - Read `unique_param` from the bus `Resource`'s `BindingContract` (`unique_param = Some(("address", Some(codes::CONFLICT_I2C_ADDRESS), "i2c address conflict"))`).
     - Group lowered `Device::Bus` entries by `(bus_id, param_name, param_value)` and report duplicates using the contract's code and wording (`<{tag} id="{id}"> and <{other_tag} id="{other_id}"> both use {param_name} 0x{val:02X} on <{class} id="{bus_name}">`).
     - Zero `"i2c"` references remain in `lower.rs`.
   - **Fix `hold_runtime_resources`:**
     - Keep `"UART0"` (`Console::Uart`), `"FLASH"` (`ota.is_some()`), `"TIMG0.timer0"` + `"FROM_CPU_INTR0"` (`Runtime::Embassy`).
     - Also hold `"USB_DEVICE"` when `meta.console == Console::JtagSerial` (preventing `<reserve peripherals+="USB_DEVICE" />` collisions).
   - **Unify `BusMode` enforcement for `Device::Rmt` as well as `Device::Bus`:**
     - Ensure `Board::bus_mode(bus)` and `check_bus_modes` account for any `Device::Rmt` bound to `$rmt0` (or eliminate `Device::Rmt` in Phase S4).

2. **Decouple `espforge-elements/src/devices/recipe.rs`:**
   - Replace `match kind.as_str() { "i2c" | "spi" | "uart" | "rmt" | other => ... }` with dispatch over `BindingStyle` (from the resolved `Resource`'s `BindingContract`!).
   - Fix `pooled_binding`:
     - Check `if let Some(pin_attr) = &pool.pin` instead of requiring every pool peripheral to own a pin!
     - Respect `pool.pin_direction` (`Direction::Output` vs `Direction::Input` vs `Direction::Bidirectional`) instead of hardcoding `Direction::Output` / `PinUse::Output`.
     - If `pool.pin` is `None` (the `pcnt` case!), `pooled_binding` only allocates the `slot` (`unit` / `channel`) from `SlotPool` and reads `pool.values`, leaving all `pin`s (`pin`, `pin_a`, `pin_b`) to step 6's generic driver `pin "..."` lowering!
   - Enforce `single_peer` and `match_project_runtime` generically from `BindingContract` instead of inside `"uart" => { ... }`.
   - Replace `recipe.bus != "rmt"` in deferred-init checking with `!binding_contract.boot_async_ok`.

3. **Gate:** `just check-full` + `cargo test -p espforge --test boundaries` (confirming `"i2c"`, `"spi"`, `"uart"`, `"rmt"`, `"ledc"` counts drop to **0** in `lower.rs` and `devices/recipe.rs`!).

---

### Phase S4 — Clean Up `uart` and `rmt` Exceptions (No Special Cases Left)
**Goal:** Align `uart` and `rmt` with the generic `Resource` + `peripherals.kdl` architecture so adding `pcnt` isn't copying legacy `rmt` patterns.

1. **Migrate `rmt` into `peripherals.kdl` (closing the Phase 3 gap):**
   - Now that `peripherals.kdl` supports:
     - `exclusive #true` + `chip_gate "soc_has_rmt"` + `runtime_feature "rmt"`
     - Multiple capability-tagged `slot`s (`slot "channel" capability="tx" table="rmt_tx"`, `slot "channel" capability="rx" table="rmt_rx"`)
     - `default_from="rmt_base_khz"` on `param "frequency"`
     - Optional `raw_type` / `raw` (omitted, so unbound `<rmt>` emits no field)
   - Move `RmtTxChannel` / `RmtRxChannel` carrier-tick helper (`carrier_ticks`) into `espforge-runtime::hw::rmt` (e.g. `RmtTxChannel::with_carrier(...)`), so `peripherals.kdl` emits `espforge_runtime::RmtTxChannel::...` directly without needing `bus.rs::rmt_endpoint` or `emit/rmt.rs`!
   - Convert `<rmt_tx>` and `<rmt_rx>` from hand-written `espforge-elements/src/devices/rmt.rs` + `build.rs` into bundled `driver` manifests (`rmt_tx.kdl`, `rmt_rx.kdl`) over `bus "rmt"` (or thin `Device::Bus` entries), deleting `peripherals/rmt.rs`, `devices/rmt.rs`, `emit/rmt.rs`, `Device::Rmt`, `OwnerKind::Rmt`, and `"rmt"` from `build.rs::HAND_WRITTEN`.
   - *Verify:* `04.Communication/rmt_tx`, `rmt_tx_async`, `06.Displays/ws2812`, and `ws2812_async` produce semantically identical Rust (`equiv::same_rust`) and pass `cargo build` for RISC-V.

2. **Keep `uart` hand-written (per `revised-espforge-elements.md` kill criterion) OR bind cleanly via `BindingContract`:**
   - `uart` keeps `peripherals/uart.rs` (163 lines) because of its dual naming (`uart="UART1"` vs `id="uart1"`), `baud_rate != 0`, and `Framing` struct—**and** attaches a `BindingContract` (`single_peer=#true`, `match_project_runtime=#true`, `whole_block_mode=#false`) so `devices/recipe.rs` and `lower.rs` have **zero** `"uart"` special cases.
   - `emit/bus.rs::uart_device` and `emit/raw.rs::emit_uart` can stay or become `peripherals.kdl` templates if `Framing` maps cleanly; either way, **zero** new peripherals ever touch `uart` paths.

3. **Gate:** `just check-full`, `cargo test -p espforge --test boundaries`, and target compile tests on `rmt_tx`, `rmt_tx_async`, `ws2812`, `ws2812_async`, `uart_example`, `uart_example_async`.

---

### Phase S5 — Acceptance Test: Implement `pcnt` With Zero Compiler Churn
**Goal:** Prove the architecture by adding `pcnt`, `<pulse_counter>`, and `<rotary_encoder>` **without editing** `espforge-schema/src/*.rs`, `lower.rs`, `peripherals/recipe.rs`, `devices/recipe.rs`, `emit/`, or `cargo.rs`.

1. **Runtime (`espforge-runtime`):**
   - `espforge-runtime/Cargo.toml`: add `pcnt = []` feature.
   - `espforge-runtime/src/hw/pcnt.rs` (new, gated behind `#[cfg(feature = "pcnt")]`) + re-export in `src/lib.rs`:
     - `PcntUnit` enum (`U0`..`U3`, plus `#[cfg(esp32)]` `U4`..`U7`, wrapping `esp_hal::pcnt::unit::Unit<'static, N>`).
     - `PulseCounter` (`new(unit: PcntUnit, pin: InputPin, edge: Edge, filter_ns: u32)`, `count(&self) -> i16`, `clear(&self)`, `pause(&self)`, `resume(&self)`).
     - `RotaryEncoder` (`new(unit: PcntUnit, pin_a: InputPin, pin_b: InputPin, filter_ns: u32)`, configuring `channel0` + `channel1` quadrature decoding via `Input::peripheral_input()`, exposing `count(&self) -> i16`, `steps(&self) -> i16`, `clear(&self)`).
     - Note: `PcntUnit` holds owned `Unit<'static, N>` inside the struct (zero hidden `static`s, preserving `no_static_storage_in_runtime`!). Verify `PcntUnit: Send` on target builds so `AsyncMutex<RotaryEncoder>` works under Embassy.
2. **Chip table (`espforge-elements/src/chips.rs`):**
   - Add `"pcnt_units"` to `slot_table(chip, "pcnt_units")`:
     - `"esp32"` => `Some(vec![0, 1, 2, 3, 4, 5, 6, 7])`
     - `"esp32s2" | "esp32s3" | "esp32c6" | "esp32h2" | "esp32c5" | "esp32p4"` => `Some(vec![0, 1, 2, 3])`
     - `"esp32c2" | "esp32c3" | "esp32c61"` (and unknown) => `None` (gated by `soc_has_pcnt`).
3. **Pure KDL Declarations:**
   - `espforge-schema/src/espf.schema.kdl`: add `element "pcnt" section="peripherals"`.
   - `espforge-schema/src/peripherals.kdl`: add `peripheral "pcnt"` (as shown in §3.3).
   - `espforge-schema/manifests/pulse_counter.kdl` & `rotary_encoder.kdl` + register in `espforge-schema/src/manifests.rs`.
4. **Examples & Tests:**
   - Add `espforge-examples/src/examples/03.Analog/pcnt_encoder/` (or `03.Peripherals/pcnt_encoder/` on `esp32c6`, blocking + embassy).
   - Verify target compilation on **both** a PCNT chip (`riscv32imac-unknown-none-elf` with `esp32c6`) and a non-PCNT chip (`riscv32imc-unknown-none-elf` with `esp32c3`, verifying `<pcnt>` is refused with `PERIPHERAL_NOT_SUPPORTED` and `espforge-runtime` without `pcnt` feature stays clean).
5. **Kill Criterion for S5:**
   If adding `pcnt` requires editing **any** Rust file in `espforge-schema`, `espforge-elements` (other than the `"pcnt_units"` chip data row in `chips.rs`), or `espforge-emit`, stop and fix that missing generalization in S1–S3 before landing `pcnt`.

---

### Phase S6 — Open `peripheral "<tag>"` to User-Supplied Packages
**Goal:** Let users ship custom peripherals (`twai`, `i2s`, `soft_i2c`, `adc`) in `drivers/*.kdl`, `--driver-dir`, or fetched packages via `espforge driver add`.

1. **Allow `peripheral` blocks in composed project manifests (`espforge-elements/src/schema.rs` & `espforge-core/src/drivers.rs`):**
   - Extend `Session::compose` and `drivers::manifest_element_text` to accept files defining `peripheral "<tag>"` (with an inline `element` or unified `peripheral` block declaring `summary`, `attr`, `example`, `dependency`, `codegen`, `requires_runtime`), refusing duplicate tags across bundled + project tiers.
   - Ensure `drivers::used` records used peripherals in `.espforge/drivers.lock` alongside used drivers so `--offline` builds and `verify` cover them identically.
2. **Offline Acceptance Test (`testing/fixtures/`):**
   - Add a local fixture peripheral package (e.g., `testing/fixtures/peripherals/fx_can.kdl` + companion crate) and a driver binding `bus "can"` to it.
   - Run `espforge check`, `espforge driver add`, `espforge gen`, and `cargo build` with **zero** edits to `espforge`.

---

## 5. Edge Cases & Invariants Checklist ("No Gaps")

| Edge Case | How This Plan Handles It |
|---|---|
| **Two `<ledc>` timers share `LEDC`, while two `<pcnt>` / `<rmt>` blocks cannot share `PCNT`/`RMT`** | Controlled declaratively by `exclusive #false` (`ledc`) vs. `exclusive #true` (`pcnt`, `rmt`) on `PeripheralDecl`, completely independent of whether the peripheral declares `slot` pools. |
| **Driver `pin`s on pooled buses (0, 1, or 2+ pins; input vs. output)** | `BindingContract` only allocates the pool `slot` (plus an optional peripheral-owned `pin` where the bus itself builds the channel, as in `ledc`). Drivers declare their own `pin`s (`pin_a`, `pin_b`) via normal `driver` `pin` blocks with full direction/pull/open-drain checks. |
| **Pool peripherals with no raw unbound handle (`pcnt`, `rmt`)** | `raw_type` and `raw` are optional as a pair in `peripherals.kdl`. When absent, `emit/raw.rs` skips emitting an unbound field on `Devices`. |
| **Chip lacks the peripheral (`esp32c3` for `pcnt`, `esp32c2` for `rmt`, `esp32c5` for `ledc`)** | `chip_gate` (`soc_has_pcnt` / `soc_has_rmt` / `soc_has_ledc`) + `slot_table(chip, table)` runs before any claim; emits `PERIPHERAL_NOT_SUPPORTED` distinguishing "chip lacks silicon" from "unverified table". |
| **Runtime Cargo feature gating (`rmt`, `pcnt`)** | `PeripheralDecl::runtime_feature` emits into `Resource::runtime_feature`, collected generically by `Board::runtime_features()` in `cargo.rs`. Projects without `<pcnt>`/`<rmt>` never compile `esp_hal::{pcnt,rmt}`. |
| **Multi-transport drivers referencing a capability (`transport "i2c"`, `transport "spi"`)** | Resolved in Stage 2 (`driver::resolve_all`) after `peripheral::attach`, synthesizing union attributes and per-transport `CtorSpec` checks directly from each capability's `BindingContract`. |
| **Byte-identical goldens & legacy diagnostics** | `i2c`, `spi`, `uart`, `ledc`, `rmt` keep their existing `DiagCode` overrides (`E0504`–`E0532`, `E0708`, `E0912`–`E0913`) and existing wording; `equiv::same_rust` + all 59 golden checks verify zero unintended codegen drift. |
| **Workspace version & CI rules (`AGENTS.md`)** | Workspace stays at `0.9.4`; `.github/workflows/{ci,release}.yml` stay untouched. |

---

## 6. Verification Gate Matrix

Run after every phase:

| Gate | Command | Required Outcome |
|---|---|---|
| **Formatting & lints** | `just check-fast` | `rustfmt` clean; `clippy` 0 errors, no warning regressions |
| **Boundary ratchet** | `cargo test -p espforge --test boundaries` | Layer ladder intact; class literals in `lower.rs`, `driver.rs`, `devices/recipe.rs`, `peripherals/recipe.rs`, `cargo.rs` reach `0` |
| **Schema & manifests** | `cargo test -p espforge-schema` and `cargo test -p espforge-elements --test manifests` | All bundled manifests & KDL contracts load and validate |
| **All examples & tests** | `cargo test --workspace` | All workspace unit, property, boundary, and example `check` tests pass |
| **Target compilation** | `cargo check -p espforge-runtime --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 -F esp-println/{esp32c3,auto}`<br>`cargo check -p espforge-runtime --target riscv32imac-unknown-none-elf -F esp-hal/esp32c6 -F esp-println/{esp32c6,auto},pcnt`<br>(and each with `,embassy`) | Blocking + Embassy runtime builds pass on both `pcnt`-capable (`esp32c6`) and non-`pcnt` (`esp32c3`) chips |
| **Golden & compile gates** | `just check-full` + `cargo test -p espforge --test compile_fail -- --ignored` + `cargo test -p espforge --test offline_generation` | All golden projects match and compile on RISC-V |
```
