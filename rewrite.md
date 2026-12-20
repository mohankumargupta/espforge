I have reviewed the full codebase you pasted alongside your `rewrite.md` pipeline and `esp-hal v1.0+` reference table.

The picture is very clear: **everything outside `crates/espforge-core` is worth keeping**, while **`crates/espforge-core` (`l0`–`l2`) is where all the unnecessary machinery lives**.

---

## 1. What to Keep vs. What to Delete

### Keep (no rewrite needed, or minor surgical updates)
* **`crates/espforge/` (L4 CLI + `mcp.rs`)** and its contract tests (`cli_transcripts.rs`, `json_output.rs`, `json_schema.rs`, `mcp.rs`, `offline_generation.rs`, `compile_examples.rs`) — thin adapters over `espforge_core` public functions (`resolve_source`, `project::check`, `project::generate_with`, `new::*`, `doctor_engine::*`, `examples::*`).
* **`crates/espforge-pkg/`** — archive/git/registry fetch and cache verification.
* **`crates/espforge-drivers-manifest/`** — data-only `manifests/*.kdl` crate (22 driver manifests).
* **`crates/espforge-drivers/` & `crates/espforge-runtime/`** — the per-instance `*Storage` pattern (`I2cBusStorage`, `SpiBusStorage`, `LedcTimerStorage`, `HttpClientStorage`, `OtaStorage`) and `clippy.toml` no-heap/no-static rules are solid. *(Only `hw/adc.rs` needs a minor adjustment if you move to multi-channel `<adc_channel>`).*
* **`crates/espforge-core/src/l3/`** (source discovery, `overlays.rs`, `write.rs` with `.espforge/generated-files` pruning, `drivers.rs` lockfile, `new.rs`, `doctor_engine.rs`, `substitutions.rs`) — keep these, just point them at the new `ResolvedBoard<'a>`.

### Delete (inside `crates/espforge-core/`)
Over ~8,000 lines of `l0`/`l1`/`l2` exist only to move data between redundant representations:
1. **`l1/schema.rs` + `data/espf.schema.kdl` + `data/peripherals.kdl` + `data/services.schema.kdl` + `build.rs` `emit_schema`:** Currently `build.rs` generates `LazyLock<Schema>` with hundreds of heap `String`s and `Vec`s at startup for built-in elements (`led`, `button`, `i2c`, `spi`, `ledc`, `pcnt`, `rmt`, `http_client`, etc.). Built-in hardware and services are finite—replacing KDL meta-recipes with direct `match item.tag` lowering eliminates `l1/schema.rs`, `l2/peripherals/recipe.rs`, `l2/services/recipe.rs`, `l2/dynamic_attrs.rs`, and `l2/wording.rs`.
2. **`l0/ids.rs` (`StringTable`, `StrId`, `NodeId`, `Slice`) + `l2/board/assemble.rs`:** `assemble_board` builds `DraftNode`s, interns strings into `StringTable::empty()`, packs 8 parallel `Vec` arenas, and then executes `board.elements = schema.elements.clone()` (cloning all 47 `Element` structs onto every board) so `l2/emit/templates.rs` can reverse-engineer what each node means.
3. **`l1/espf/parse.rs` (`Ast`):** Allocates `HashMap<String, Vec<ParsedNode<'a>>>` and `HashMap<String, usize>` (`header_offsets`) for a fixed 4-section document.
4. **`l2/core.rs` + `l2/options.rs` (`CoreSettings` + `BTreeMap<String, Resolved>` + `provenance: BTreeMap<String, Priority>`):** Replaced by `ResolvedConfig<'a>` with direct fields and a `u16` bitmask.

---

## 2. Exact Deltas Between the Old Repo and Your `esp-hal v1.0+` Reference Table

Before writing the new `espforge-core`, note where the **34 existing `examples/`** and **`espforge-runtime`** differ from your new Reference Table so you decide deliberately how to bridge them:

| Family | Old Repo (`examples/` & `l2`) | New Reference Table (`esp-hal v1.0+`) | Impact on Rewrite |
|---|---|---|---|
| **LED / Button** | `<led id="red_led" pin="18" />` (or `gpio="$gpio18"`) | Table row: `<led>` in `# devices`. *(Note: Fix #6 says `$id` in `# peripherals`)* | Keep `pin="18"` directly on `<led>`/`<button>` (matches `rewrite.md` & `examples/01.Basics/blink`). |
| **I²C Raw** | Unbound `<i2c id="i2c0" ... />` in `# peripherals` auto-exposed on `Devices` (`i2c_example`) | Explicit `<i2c_controller id="bus" bus="$i2c0" />` in `# devices` | Either add `Device::I2cController` and update `i2c_example` / `i2c_scanner`, or expose unbound buses if no device binds to them. |
| **SPI Raw** | `cs="9"` directly on `<spi id="spi2" ... cs="9" />` in `# peripherals` (`spi_example`) | `<spi_device id="chip" bus="$spi2" cs="$cs9" mode="0" frequency="100kHz" />` in `# devices` | Move raw CS device to `Device::SpiDevice`. Update `spi_example` / `spi_example_async`. |
| **UART** | `<uart id="uart1" uart="UART1" ... />` in `# peripherals`, exposed directly (`uart_example`) | `port="UART1"` in `# peripherals` + `<uart_device id="serial" bus="$uart1" />` in `# devices` | Accept `port` (defaulting from `id` like `uart1` → `UART1` if omitted), add `Device::UartDevice`. |
| **ADC** | `<adc id="adc1" pin="4" attenuation="11db" />` all in `# peripherals` (`adc_read`); `AdcInput` owns 1 unit + 1 pin | `# peripherals` holds unit + pins; `# devices` has `<adc_channel id="pot" bus="$adc1" gpio="$a4" attenuation="11db" />` | `espforge-runtime/src/hw/adc.rs` currently constructs `Adc::new(unit, config)` per `<adc>`. To support multiple `<adc_channel>`s on `ADC1`, `Devices::new` must call `adc1_config.enable_pin(...)` for all channels before `Adc::new(ADC1, adc1_config)`. |
| **LEDC (PWM)** | `<ledc id="pwm_leds" frequency="24kHz" resolution="8bit" />` + `<pwm_led id="status" bus="$pwm_leds" pin="4" duty="25" />` (`pwm_fade`) | `<pwm_led id="status" bus="$pwm_leds" timer="Timer0" channel="Channel0" gpio="$p4" duty="25" />` | Make `timer` and `channel` optional (auto-incrementing from bitmasks if omitted, validating explicitly if provided). |
| **PCNT / RMT** | `<pcnt id="pcnt0" />` + `<rotary_encoder ... pin_a="5" pin_b="6" />`; `<rmt id="rmt0" />` + `<rmt_tx ... pin="4" channel="0" />` | Explicit `unit="Unit0"` / `channel="Channel0"` and `$pin` refs | Auto-allocate next free bit in `pcnt_units: u8` / `rmt_channels: u8` when `unit`/`channel` is omitted; allow both raw pin numbers and `$id` pin aliases. |

Also note two crate/feature facts visible in `crates/espforge-core/src/l2/emit/manifest.rs` and `crates/espforge-runtime/Cargo.toml`:
* Your old repo already targets `esp-hal = "~1.2.2"`, `esp-rtos = "0.4.0"`, `esp-radio = "1.0.0-beta.1"`, `esp-println = "0.18.0"`, and `esp-bootloader-esp-idf = "0.6.0"`. Keep those exact crates and version pins in the new `emit/manifest.rs` so `examples/` continue to compile against `espforge-runtime` without touching target crates.
* `offline_generation.rs` and `compile_examples.rs` test **external `peripheral "<tag>"` packages** (`fx_link.kdl`) in addition to external `driver "<tag>"` packages (`accel.kdl`). Decide upfront if you still want external `peripheral` packages or only external `driver` packages (keeping `fx_link` means keeping a lightweight `PeripheralDef` alongside `DriverDef`, otherwise you can drop external peripheral packages and simplify further).

---

## 3. Concrete Target Architecture for the New `espforge-core`

Here is the clean module layout that replaces `l0`, `l1`, `l2`, and `l3` inside `crates/espforge-core/src/`:

```text
crates/espforge-core/
├── build.rs                 # Validates data/chips.kdl vs esp-metadata-generated;
│                            # emits static CHIPS: &[Chip], BUNDLED_DRIVERS: &[DriverDef],
│                            # and CATEGORIES_STATIC: &[Category] into .rodata
└── src/
    ├── lib.rs               # Public API for espforge CLI, mcp, and espforge-pkg
    ├── chips.rs             # `Chip` struct (all Copy, bitmasks for pins/adc1/adc2/rmt/ledc/pcnt)
    ├── diag.rs              # `Diagnostic`, `DiagCode`, `codes`, `Span(u32, u32)`, `to_human`
    ├── parse.rs             # Zero-copy `Scanner<'a>` + `Item<'a>` + reused scratch `Vec<Attr<'a>>`
    │                        # + precomputed `line_starts` + `env:NAME` resolution
    ├── drivers.rs           # `DriverDef` lookup: project/cache KDL (`kdl_read.rs`) + `.rodata` BUNDLED_DRIVERS
    ├── board.rs             # `ResolvedConfig<'a>`, `ResolvedBoard<'a>`, `Bus<'a>`, `Device<'a>`, `Service<'a>`
    │                        # + Pass 1 / Pass 2 + O(1) `Checkpoint` rollback + `claim_pin`
    ├── emit/
    │   ├── mod.rs           # `generate(&ResolvedBoard<'a>, runtime_path, source_dir)`
    │   ├── rust.rs          # Direct formatting of `generated.rs`, `lib.rs`, `main.rs`, `build.rs`
    │   ├── manifest.rs      # `Cargo.toml` + `Cargo` dependency source/version conflict merge
    │   ├── config.rs        # `.cargo/config.toml`, `.cargo/esp-config.toml`, `rust-toolchain.toml`
    │   └── diagram.rs       # `diagram.json`, `wokwi.toml`, `partitions.csv`
    └── workspace/           # Existing L3 I/O modules, adapted to `&ResolvedBoard<'a>`:
        ├── source.rs, overlays.rs, write.rs, lock.rs (old drivers.rs),
        ├── substitutions.rs, answers.rs, project.rs, build.rs, new.rs,
        └── doctor_engine.rs, examples.rs, json.rs
```

### How the Hard Invariants from the Old Tests Survive Without the Bloat

1. **Transactional Rollback (`l2/tests/invariants.rs`) with Zero `Undo` Allocations:**
   In `board.rs`, `Checkpoint` is just a `Copy` tuple of primitive counters and bitmasks:
   ```rust
   #[derive(Clone, Copy)]
   struct Checkpoint {
       used_pins: u64,
       held_periphs: u32,
       ledc_timers: u8,
       ledc_channels: u8,
       pcnt_units: u8,
       rmt_channels: u8,
       buses_len: usize,
       devices_len: usize,
       services_len: usize,
       warnings_len: usize,
       idents_len: usize,
   }
   ```
   If an element fails mid-way (e.g., `i2c` claims `sda` then fails on `scl`), `board.rollback(cp)` restores the masks and `.truncate()`s the vectors in O(1)—replacing `ResourceGraph`'s `BTreeMap` + `Vec<Undo>`.

2. **Pin & Direction Conflict Diagnostics (`pin_owners: [Option<PinClaim<'a>>; 64]`):**
   Store a fixed 64-slot stack/inline array on `ResolvedBoard<'a>`:
   ```rust
   #[derive(Clone, Copy)]
   pub struct PinClaim<'a> {
       pub tag: &'a str,
       pub id: &'a str,
       pub dir: PinDir,
       pub span: Span,
   }
   ```
   Every `claim_pin` checks: `pin < chip.pins` → `chip.flash` → `chip.input_only` → `chip.strapping` (push warning) → `used_pins & (1 << pin)` (reads `pin_owners[pin]` to emit the exact `<existing>` vs `<incoming>` diagnostic with spans).

3. **Zero-Copy `env:NAME` Substitutions (`substitutions.env` + process env):**
   Keep `Scanner<'a>` strictly zero-copy over `&'a str`. Only when an attribute value starts with `"env:"` does an optional `SubstResolver` resolve it into a small `bump`/`Vec<String>` owned by `ResolvedBoard` (or `Cow<'a, str>` on `Attr<'a>`). Projects with no `env:` markers allocate zero `String`s.

4. **Honest `espforge check` (`small-improvements.md` #2):**
   In the old repo, `project::check()` ran the entire `emit::generate()` and threw away the strings. In the rewrite, validate `app.rs` presence, `drivers.lock`, and `overlays` (`Cargo.extra.toml` TOML parse + `diagram.json` `{{ ... }}` placeholders) directly against `&ResolvedBoard<'a>` without running `emit/rust.rs` or `emit/manifest.rs`.

5. **Compile-Time `.rodata` Drivers (`build.rs`):**
   Keep `kdl_read.rs` + `driver_parse.rs` as **build-time** (for `espforge-drivers-manifest::MANIFESTS` → static `DriverDef` array in `OUT_DIR/bundled.rs`) and **runtime fallback** only when the user project has `drivers/*.kdl`, `-D <dir>`, or cached `.espforge/drivers.lock` entries. Zero KDL parsing happens for standard projects.

---

## 4. Recommended Rewrite Order (Test-Driven Against Existing Suite)

You already have a golden test harness in `crates/espforge/tests/` and `examples/`. Use it as your verification rail as you replace `espforge-core` from the inside out:

1. **Step 1 — `diag.rs` + `chips.rs` + `build.rs`:**
   Emit `static CHIPS: &[Chip]` (no `StrId`, no `StringTable`, no `Schema`) and `CATEGORIES_STATIC` from `build.rs`, keeping `validate_chips_against_metadata`. Verify all chip metadata checks pass.
2. **Step 2 — `parse.rs` (`Scanner<'a>`):**
   Implement `Scanner::next_item(&mut self)` handling `====` blocks, `# section`, multi-line `<tag ... />`, `//` inline comments, dotted keys, `+=`, and `line_starts` spans. Port the parser tests from `crates/espforge-core/tests/l1_catalogue.rs`.
3. **Step 3 — `board.rs` (Pass 1 + Pass 2 for built-ins):**
   Implement `ResolvedConfig<'a>`, `ResolvedBoard::build`, `claim_pin`, runtime holds (`UART0`/`USB_DEVICE`/`FLASH`/`TIMG0.timer0`/`FROM_CPU_INTR0`), and built-in hardware/services (`gpio` alias table if kept, `led`, `button`, `i2c`, `spi`, `uart`, `adc`, `ledc`, `pcnt`, `rmt`, `reserve`, `wifi`, `wifi_station`, `http_client`, `https_client`, `ws_client`, `wss_client`, `ntp`).
   *Decision to lock in here:* settle the Reference Table deltas (Section 2 above—auto-allocated `port`/`timer`/`channel` defaults, and whether unbound `<i2c>`/`<spi>`/`<uart>` remain usable without `<i2c_controller>`/`<spi_device>`/`<uart_device>` or if you're updating the examples).
4. **Step 4 — `drivers.rs` + static `BUNDLED_DRIVERS`:**
   Emit `BUNDLED_DRIVERS: &[DriverDef]` in `build.rs` from `espforge-drivers-manifest::MANIFESTS`, and support `drivers/*.kdl` / `-D` / cache loading in `ResolvedBoard::lower_device`.
5. **Step 5 — `emit/` (`rust.rs`, `manifest.rs`, `config.rs`, `diagram.rs`):**
   Write the direct `&ResolvedBoard<'a>` emitters, matching the `espforge-runtime` / `espforge-drivers` signatures (`*_in`, `*Storage`, `AsyncMutex`, `Deferred`, `FilteredLogger`, `Ota`).
6. **Step 6 — Reconnect `workspace/` (`l3`) and run the existing gate:**
   Wire `source.rs`, `overlays.rs`, `write.rs`, `lock.rs`, `project.rs` to the new `ResolvedBoard<'a>`, then run:
   * `cargo test -p espforge` (`cli_transcripts`, `examples`, `json_output`, `json_schema`, `mcp`, `offline_generation`)
   * `cargo test -p espforge --test compile_examples -- --ignored` (full target compile gate across all 34 examples)
   * `cargo xtask layers` (updated for the flat `espforge-core` module structure).

If you'd like, we can lock down the exact Reference Table decisions (e.g. `adc_channel` multi-pin vs `adc`, raw controller devices vs unbound peripherals, and external `peripheral` packages) and start drafting `chips.rs`, `parse.rs`, and `board.rs` right away.
