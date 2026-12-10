I don't have filesystem write access in this environment, so I've written the complete contents of `rewrite-solidcraft-ground-up.md` below, ready to save to the repository root.

---

```markdown
# Ground-Up Architecture: Pure SolidCraft Principles + KDL (Zero Golden Tests)

**Purpose:** Define what `espforge` looks like when designed from scratch around **SolidCraft**'s architectural principles (`research/17-solidcraft.txt`, `research/17-apply-solidcraft-principles.md`) and **Poteto**'s verification stack (`research/18-poteto.txt`), keeping **KDL** where declarative data shines—and **eliminating golden snapshot tests entirely**.

This is intentionally unconstrained by `0.9.4` backward-compatibility commitments: no byte-pinned golden projects, no legacy per-tag `E05xx`/`E06xx` wording preservation, no `unsafe { clone_unchecked() }` inheritance, and no split `espf.schema.kdl` + `peripherals.kdl` + `build.rs` machinery.

---

## 1. Core Architectural Commitments

| Principle | What It Means in `espforge` |
|---|---|
| **Strict Acyclic Layer Ladder (`L0`–`L5`)** | Enforced mechanically by `cargo xtask layers`. Lower layers never import higher layers or HAL crates; target crates stay pure leaves. |
| **Single Kernel Adapter Seam** | `espforge-runtime` is the **only** crate that constructs or names `esp_hal::*` peripherals, clocks, GPIO wrappers, or modes (save `main()`'s entry macro and `esp_hal::init`). Neither KDL manifests nor `espforge-emit` ever spell `esp_hal::*`. |
| **Move-by-Value Ownership (Zero `unsafe`)** | `main()` / `Devices::new` consumes `esp_hal::peripherals::Peripherals` via **Rust partial field moves**, never `unsafe { registry.peripherals.*.clone_unchecked() }`. Double-use of a pin or peripheral is impossible in both the IR *and* `rustc`. |
| **Parse, Don't Validate (`Contract` / `checked!`)** | Every built-in element and every KDL manifest lowers into one typed contract struct before resource arbitration runs. No stringly `BTreeMap` lookups with `.panic!()` / `.unwrap_or(0)` fallbacks. |
| **Crash-Safety (`L0`–`L4`)** | Hostile-input discipline: zero `unwrap()`, `expect()`, `panic!()`, or `unsafe` outside `#[cfg(test)]`. Every error is a structured `Result` or `Diagnostic`. |
| **KDL Where Data Belongs, Rust Where Contracts Belong** | Built-in elements are self-contained Rust `Contract` modules (`linkme`-registered); KDL is used strictly for **chip capability tables**, **build options**, and **external `driver` / `peripheral` packages** (`syn`-checked expressions only, never raw statements). |
| **Inert Inspection & Explicit Trust** | `espforge driver inspect` reads a third-party KDL package inertly, validates its `syn` ASTs and `requires_runtime` SemVer bound, and prints its crates + SHA-256 before writing anything to `drivers/` or `.espforge/drivers.lock`. |
| **Behavior & Compilation Gates Over Golden Snapshots** | Golden text diffs are deleted and replaced by semantic AST assertions, target compilation across capability archetypes, `compile_fail` tests, `proptest` hostile-input laws, deterministic simulation tests (DST), and `xtask` coverage gates. |

---

## 2. The Layer Ladder (`L0`–`L5` + Target Leaves)

```text
  L0  Pure Primitives & Contracts
      ├── espf                 (lossless line-oriented ESPF parser + value tree + exact spans)
      ├── espforge-diagnostics (Diagnostic, DiagCode, Span, Label, Fix, human + JSON renderers)
      └── espforge-schema      (KDL v2 loader, syn-checked Type/Path/Expr templates, SemVer reqs,
                                unified ElementContract & ChipCatalog models)

  L1  Semantic IR & Arbitration (Zero TokenStream, Zero HAL, Zero I/O)
      └── espforge-ir          (formerly espforge-elements: ResourceGraph with transactional rollback,
                                typed Peripheral/Device/Service contracts, capability graph, Board IR)

  L2  Orchestration & Trust Boundary
      └── espforge-core        (source discovery, env: substitution, inert package fetch/extract,
                                .espforge/drivers.lock verification, pipeline orchestration)

  L3  Backend Emitter (Pure IR -> Artifacts)
      └── espforge-emit        (single backend seam: Rust AST emitter, Cargo.toml TOML merge,
                                .cargo/toolchain/Wokwi/partitions backends, overlay layering)

  L4  User Interface
      └── espforge             (clap CLI, cliclack wizard, --format json / human terminal output)

  L5  Workspace Tooling
      └── xtask                (xtask layers, xtask coverage, xtask lints, xtask target-matrix)

  Target Crates (no_std, never depended on by L0–L5)
      ├── espforge-runtime     (HAL adapter seam: Bus/Pin/Timer/Channel/Net/OTA/Logger wrappers)
      └── espforge-drivers     (optional thin glue for crates with private typestates/builders)
```

### Key Boundary Rules (`cargo xtask layers`)
1. `L0` (`espf`, `espforge-diagnostics`, `espforge-schema`) depends on **nothing** above it.
2. `espforge-ir` (`L1`) has **zero** `quote`, `proc_macro2`, `syn`, `std::fs`, `ureq`, `espforge-drivers`, or `esp_hal` strings.
3. `espforge-emit` (`L3`) has **zero** dependency on `espforge-runtime` or `espforge-drivers`, and emits **zero** `unsafe` blocks.
4. Network/archive crates (`ureq`, `tar`, `flate2`) exist **only** in `espforge-core::fetch` and are unreachable from `check`, `gen`, or `build`.
5. Host library crates (`L0`–`L3`) ban `println!`, `eprintln!`, `std::process::exit`, `unwrap()`, `expect()`, and `panic!()`.

---

## 3. Where KDL Lives in the Mix (and Where It Stops)

A common trap is treating KDL as either "everything must be KDL" (forcing `peripherals.kdl` to hold raw `let` statements and `unsafe { clone_unchecked() }`) or "no KDL at all" (blocking third-party extensibility).

A clean SolidCraft split draws one sharp line:

### 3.1 What Uses **Rust `Contract` Modules** (Built-in Core Elements)
Built-in `# espforge` metadata (`project`, `chip`, `runtime`, `console`, `ota`, `logger`, `options`), core `# peripherals` (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `ledc`, `pcnt`, `wifi`, `reserve`), and core `# services` (`wifi_station`, `http_client`, `https_client`, `ws_client`, `wss_client`, `ntp`) are **built-in Rust modules implementing a single `ElementContract` trait**, registered via `linkme`:

* Each module owns **one** `#[derive(Deserialize)]` / typed `Params` struct (with doc comments acting as the schema help text, `deny_unknown_fields` behavior, and typed field coercion—replacing `build.rs`, `KNOWN_ATTRS`, `espf.schema.kdl`, `peripherals.kdl`, and `services.schema.kdl` splits).
* Lowering produces **exhaustive, strongly typed IR variants** or typed trait objects—eliminating `Resource::missing()` panics and stringly `resource.require_pin("tx")` / `resource.require_number("baud")` calls.
* Adding a built-in peripheral like `pcnt` or `twai` means writing **one** self-contained module implementing `PeripheralContract` (typed params, chip gate, slot table, `espforge-runtime` IR target)—zero edits to `lower.rs`, `driver.rs`, `cargo.rs`, or `build.rs`.

### 3.2 What Uses **KDL** (Declarative Data & External Extensions)

KDL is used in **three places** where declarative, inspectable data is strictly superior to Rust code:

#### 1. External Building-Block Packages (`driver "<tag>"` and `peripheral "<tag>"`, `format_version 2`)
Users and third-party packages extend `# devices` and `# peripherals` via `.kdl` manifests in `drivers/*.kdl`, `--driver-dir`, or fetched packages:

```kdl
// External peripheral package: declares capabilities, chip gate, slots, and
// a syn-checked constructor targeting espforge-runtime's public API only.
peripheral "twai" {
    format_version 2
    requires_runtime "^1.0.0"
    summary "Two-Wire Automotive Interface (CAN 2.0B)"
    provides "can"
    kind "singleton"
    exclusive #true
    chip_gate "twai"

    dependency "my-can-hal" { version "0.3.0" }

    id_rule prefix="twai" family="0..=1" instances="twai"
    pin "tx" direction="output"
    pin "rx" direction="input"
    attr "baud" kind="choice" default="500kbps" { choices "125kbps" "250kbps" "500kbps" "1Mbps" }

    codegen {
        runtime "blocking" {
            type "my_can_hal::CanBus"
            constructor "my_can_hal::CanBus::new({peripheral}, {tx}, {rx}, {baud})"
            endpoint "my_can_hal::CanBusEndpoint"
        }
    }

    example "minimal" #"<twai id="can0" tx="4" rx="5" baud="500kbps" />"#
}
```

And for drivers (`driver "<tag>"`), the same `format_version 2` KDL contract:
* Declares `bus "<capability>"` (matching **any** built-in or KDL-defined peripheral that declares `provides "<capability>"`—including `"none"`).
* Uses `syn`-checked `RustType`, `RustPath`, and `RustExpr` templates (`syntax.rs`)—**never** raw `let` statements, **never** `{{ }}` token splicing, **never** `esp_hal::*`, and **never** `unsafe`.
* Supports `pin`, `attr`, `map`, `then` steps (`rebind`, `fallible`, `awaits`), `compose` (one-level), `dependency` (with SemVer overlap & exclusive-mode guards), and `requires_runtime`.

> **Key rule:** KDL `codegen` templates name **calls and types**, never statements or raw `Peripherals` field expressions. `espforge-emit` constructs the call arguments cleanly from `Board` IR.

#### 2. Chip Capability Catalog (`espforge-schema/chips/*.kdl` or `chips.kdl`)
Instead of scattering chip tables across `chips.rs`, `wokwi.rs`, `doctor.rs`, and `peripherals/spi.rs`, store all verified silicon facts in **one KDL catalog** cross-checked against `esp-metadata-generated` at test time:

```kdl
chip "esp32c6" {
    target "riscv32imac-unknown-none-elf"
    arch "riscv"
    description "RISC-V single-core, Wi-Fi 6 + BLE 5 + 802.15.4"
    wokwi_board "board-esp32-c6-devkitc-1"
    usb_serial_jtag #true

    pins total=31 {
        flash 24 25 26 27 28 29 30
        strapping 4 5 8 9 15
    }

    blocks {
        i2c count=1
        spi instances="2"
        uart count=3
        wifi #true
        ledc timers=4 channels=6 max_duty_bits=14
        pcnt units=4
        rmt base_mhz=80 {
            tx 0 1
            rx 2 3
        }
    }
}
```

Every consumer (`doctor`, `wokwi`, `PinCaps`, `SlotPool`, chip instance checks) reads this one catalog. Adding a chip means adding one `chip "..."` KDL block.

#### 3. Build Options Graph (`espforge-schema/options.kdl`)
Keep the declarative `options { option "..." { requires ...; selection_group ...; compatible ... } }` KDL file, parsed into `OptionDef` and solved by the fixpoint resolver.

---

## 4. Eliminating `unsafe` and Leaky Abstractions in Codegen & Runtime

### 4.1 Partial Moves by Value (Zero `clone_unchecked()`)
Today, `<reserve>` already moves `registry.peripherals.I2S0` by value without `unsafe`, while every other peripheral/device emits `unsafe { registry.peripherals.GPIO6.clone_unchecked() }`.

In the ground-up design:
* `PeripheralRegistry` is eliminated; `Devices::new` and `Services::new` receive `peripherals` (or moved fields extracted by `main()` directly from `let p = esp_hal::init(...);`).
* **Boot devices** move `p.GPIO18`, `p.I2C0`, etc. directly into `espforge_runtime` constructors.
* **Deferred factories** move `p.GPIO4`, `p.GPIO5`, etc. into the generated `*Factory` struct directly as `espforge_runtime::RawPin<GPIO4>` (or `esp_hal::peripherals::GPIO4<'static>` wrapped by `espforge_runtime`).
* **Result:** Zero `unsafe` in `generated.rs` or `main.rs`. If lowering ever had a bug and assigned two devices to the same pin or controller, `rustc` itself rejects the generated project with `use of moved value`.

### 4.2 `espforge-runtime` as True Kernel Seam
`espforge-runtime` wraps every `esp_hal` idiom behind clean, constructor-level types so neither KDL manifests nor `espforge-emit` ever import `esp_hal::time::Rate`, `esp_hal::spi::Mode`, `esp_hal::gpio::OutputConfig`, `esp_hal::uart::Parity`, or `esp_hal::ledc::timer::Number`:

* `I2cBus::build_in(&storage, i2c, sda, scl, freq_khz)`
* `SpiBus::build_in(&storage, spi, sclk, mosi, miso, freq_khz, mode)` / `build_write_only_in(...)`
* `ConfiguredSpiDevice::new(bus, cs, khz, mode, polarity)`
* `LedcTimer::build_in(&storage, ledc, timer_index, freq_hz, duty_bits)` (or enum `LedcTimerId::T0..T3` without exposing `esp_hal::ledc::timer::Number`)
* `PwmChannel::build(timer, channel_id, pin, duty_pct)`
* `RmtBlock::new(rmt, freq_khz)` / `RmtTxChannel` / `RmtRxChannel`
* `PcntUnit::U0..U7` / `PulseCounter` / `RotaryEncoder`
* `OutputPin::new(pin, level)` / `InputPin::new(pin, pull)` / `Bidirectional::new(pin, pull)` / `OpenDrainPin::new(pin, level, pull)`

### 4.3 Uniform Diagnostics & Built-in `--format json`
* Retire per-tag legacy codes (`E0504`–`E0532`, `E0601`–`E0623`).
* Use one clean code table (`E01xx` syntax, `E02xx` core, `E03xx` options/attrs, `E05xx` peripherals/chips, `E07xx` resource conflicts, `E08xx` services/TLS, `E09xx` devices, `E12xx` substitutions).
* Expose `--format json` on `espforge check`, `espforge gen`, `espforge doctor`, and `espforge catalog` from day one so editors, CI, and AI agents never scrape terminal text.
* `espforge check` always executes the full in-memory generation (`espforge-emit::generate_from_board`)—never stopping short of overlays, `Cargo.extra.toml` merges, or dependency conflict checks.

---

## 5. Eliminating Golden Tests: The Replacement Verification Stack

### Why Golden Tests Are Removed
Checked-in golden directories (`tests/golden/*`) are brittle by nature:
1. They pin accidental formatting (`prettyplease` line breaks, comment text, whitespace) instead of behavioral correctness.
2. They turn every clean refactor (like purging `esp_hal` from KDL or replacing `clone_unchecked()` with partial moves) into massive cross-project diff noise.
3. They lock in legacy phrasing and version strings (`0.9.3` vs `0.9.4`) without actually proving the generated Rust compiles or behaves correctly.

### The 6-Gate Replacement Stack (Stronger Guarantees, Zero Snapshot Churn)

| Gate | What It Verifies | Replaces What Golden Tests Tried to Check |
|---|---|---|
| **1. Semantic AST & Manifest Assertions** (`espforge-emit` unit/integration tests) | Parse emitted Rust with `syn::parse_file`, TOML with `toml_edit`, JSON with `serde_json`. Assert **structural invariants** (e.g., exactly one `static __I2C0_STORAGE`, `Home` built before `Client`, `Device` wrapped in `AsyncMutex` on embassy, `unsafe` count == `0`, `Cargo.extra.toml` merge preserves user keys and restores managed ones, `equiv` compares behavior). | Replaces brittle full-file byte/text diffing while still catching missing fields, wrong initialization order, and duplicate statics. |
| **2. Archetype Target Compilation Matrix** (`cargo xtask target-matrix`) | Generate and `cargo build` (not just `check`!) a curated set of ~10–12 **capability archetypes** across RISC-V (`esp32c3`, `esp32c6`, `esp32h2`) and Xtensa (`esp32s3` when toolchain present): minimal blocking, embassy async + signal, multi-device I2C + boot/deferred, multi-speed SPI, UART sync/async, RMT/WS2812, LEDC multi-timer, PCNT quadrature, Wi-Fi + HTTP/HTTPS/NTP/OTA, `<reserve>`, and a local KDL external driver + external peripheral fixture. | Directly proves the emitted Rust + `Cargo.toml` + `build.rs` + `espforge-runtime` compile cleanly on real embedded targets. |
| **3. Negative `compile_fail` Suite** | Mutate generated projects and assert `rustc` rejects illegal usage (`!Send` across `.await`, mutated/moved peripheral double-use, blocking `app.rs` signature under embassy, missing `init()` on deferred device). | Proves safety invariants hold at the Rust type level, not just in `espforge check`. |
| **4. Hostile-Input & Algebraic Property Tests** (`proptest`) | Feed arbitrary UTF-8 into `espf::parse_espf`, `to_human`, `syntax::TypeTemplate`/`RustExpr`, `chips.kdl` / `driver` KDL parsers, and hostile tar archives into `fetch::extract_archive`. Assert panic-freedom, UTF-8 char-boundary span invariants, `env:NAME` span preservation, and SemVer `overlap`/`stricter` algebraic laws. | Catches parser panics, span corruption, and archive-traversal bugs across all inputs rather than 58 fixed examples. |
| **5. Deterministic Simulation Testing (DST) & Mock HAL Traces** | Run `espforge-runtime` services (`HttpClient`, `WsClient`, `NtpClient`, `Clock`, `Deferred`, `FilteredLogger`) and `espforge-drivers` (`Scd4x`, `Adxl345`, `Ws2812`) on host against deterministic cooperative schedulers, virtual clocks (across `2036`/`2038` rollovers), fault-injecting mock buses (`embedded-hal-mock`), and CS/mode ordering trace assertions (`[Configure, AssertCs, Transfer, DeassertCs]`). | Verifies real runtime behavior, lock fairness, error recovery, and hardware protocol timing—something golden text files can never test. |
| **6. Automated `xtask` Structural & Coverage Gates** | `cargo xtask layers` (enforces `L0`–`L5` DAG & zero `esp_hal` in `L0`–`L2`), `cargo xtask coverage` (every built-in element, KDL manifest, and chip entry has docs, valid examples, lowering tests, and zero dead code), `cargo xtask lints` (`clippy -D warnings`, `rustfmt --check`, `disallowed-types`/`macros` banning `unwrap`/`panic`/`println` in `L0`–`L4` and `std` in `runtime`). | Enforces every architectural rule mechanically in seconds on every commit. |

---

## 6. Side-by-Side Comparison: `espforge` `0.9.4` vs. SolidCraft Ground-Up

| Dimension | `espforge` `0.9.4` | SolidCraft Ground-Up + KDL |
|---|---|---|
| **Built-in peripherals** | Split across `espf.schema.kdl` + `peripherals.kdl` + `chips.rs` + `build.rs` + hand-written `uart`/`rmt`/`gpio`/`wifi` | Self-contained Rust `PeripheralContract` modules (`linkme`), typed `Params` struct, one source of truth |
| **Chip database** | Split across `chips.rs`, `wokwi.rs`, `doctor.rs`, `esp-metadata-generated` | Single `chips.kdl` catalog validated against `esp-metadata-generated` |
| **KDL usage** | Built-in `peripherals.kdl` contains raw `esp_hal` `let` statements + `unsafe`; `driver` manifests use `syn` | KDL reserved for `chips.kdl`, `options.kdl`, and external `driver`/`peripheral` manifests using `syn`-checked `espforge-runtime` calls only |
| **HAL isolation** | `esp_hal` referenced in `peripherals.kdl`, `espforge-emit`, and `espforge-runtime` | `esp_hal` isolated strictly inside `espforge-runtime` (plus `main()`'s init/timer entry) |
| **Peripheral ownership** | `unsafe { registry.peripherals.*.clone_unchecked() }` | Partial moves by value out of `Peripherals` (zero `unsafe`) |
| **Attribute validation** | `build.rs` `Attrs` (8 hand-written) + `dynamic_attrs::coerce` (recipes) + `core.rs` hand-parser | Unified typed `Contract` parsing (`serde`/typed `Params` on built-ins; schema-driven coercion for KDL manifests) |
| **Error handling** | `panic!`/`expect!` in `Resource::missing` and emitters; legacy per-tag `E05xx` messages | Zero `panic!`/`unwrap()` in `L0`–`L4`; uniform `DiagCode`s + `--format json` + `Fix` edits |
| **Test strategy** | 59 byte-pinned golden directories (`UPDATE_GOLDENS=1`) | Zero goldens: `syn`/TOML/JSON semantic assertions + target archetype builds + `compile_fail` + `proptest` + DST + `xtask` gates |

---

## 7. Phased Implementation Plan

If building the rewrite incrementally inside a fresh workspace (or replacing crates layer by layer):

### Phase 0 — Tooling & Gates (`xtask`, `L0`, `L5`)
* Set up workspace `[workspace.lints]` (`deny` `unwrap_used`, `expect_used`, `panic`, `dbg_macro`, `todo`, `unused_imports`; `no_std` `clippy.toml` on runtime crates).
* Implement `xtask layers`, `xtask coverage`, and `xtask target-matrix` from commit 1.
* Implement `espforge-diagnostics` (with JSON + human snippet rendering) and `espf` (with `val_span` preserved across `env:NAME` substitution and `proptest` span guarantees).

### Phase 1 — True Kernel Adapter (`espforge-runtime`)
* Define the pure `espforge-runtime` hardware and service surface (`I2cBus`, `SpiBus`, `ConfiguredSpiDevice`, `UartDevice`, `LedcTimer`, `PwmChannel`, `RmtTxChannel`, `RmtRxChannel`, `PcntUnit`, `WifiStation`, `HttpClient`, `HttpsClient` fail-closed TLS, `NtpClient`, `Ota`, `FilteredLogger`, `Deferred`/`AsyncDeferred`).
* Accept owned `esp_hal::peripherals::*` values directly (zero internal `static`s, zero `clone_unchecked`).
* Build host DST + mock-HAL test suites (`espforge-runtime/tests/dst.rs`) before writing any code emitter.

### Phase 2 — Unified KDL Chip & Manifest Loader (`espforge-schema`)
* Implement `chips.kdl` + `options.kdl` loaders and cross-check `chips.kdl` against `esp-metadata-generated`.
* Implement `format_version 2` KDL manifest loader for **both** `driver "<tag>"` and `peripheral "<tag>"` using `syntax.rs` (`syn`-parsed `RustType`, `RustPath`, `RustExpr` only—explicitly rejecting statements, `unsafe`, and `esp_hal::` paths).
* Enforce `requires_runtime` SemVer checks and SemVer `dependency` compatibility (`requirement.rs`).

### Phase 3 — Typed Contracts & Pure IR (`espforge-ir`)
* Implement `ResourceGraph` (transactional `checkpoint`/`rollback`, chip-table slot pools, runtime-held reservations including `UART0`, `USB_DEVICE`, `FLASH`, `TIMG0.timer0`, `FROM_CPU_INTR0`).
* Implement built-in `ElementContract` modules for `# espforge`, `# peripherals` (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `ledc`, `pcnt`, `wifi`, `reserve`), `# devices` (`led`, `button`), and `# services` (`wifi_station`, `http_client`, `https_client`, `ws_client`, `wss_client`, `ntp`).
* Implement the generic KDL-backed `ManifestPeripheral` and `ManifestDriver` adapters resolving `bus "<capability>"` against any `provides "<capability>"` provider.

### Phase 4 — Partial-Move Emitter & Orchestration (`espforge-emit`, `espforge-core`)
* Write `espforge-emit` to emit `generated.rs`, `main.rs`, `lib.rs`, `build.rs`, `Cargo.toml` (with `Cargo.extra.toml` TOML merge), `.cargo/`, `rust-toolchain.toml`, `partitions.csv`, `diagram.json`, and `wokwi.toml`.
* Emit partial-move peripheral extraction (`let p = esp_hal::init(...);`) with zero `unsafe`.
* Write `espforge-core` with full in-memory `check` (`check == gen minus disk`), `substitutions.env` resolution, and inert `fetch` + `.espforge/drivers.lock` management.
* Verify with **semantic AST assertions + archetype compilation matrix + `compile_fail`** (zero golden directories).

### Phase 5 — CLI, Introspection & Package Trust (`espforge`)
* Implement `examples`, `new`, `check [--format json]`, `gen`, `build`, `doctor [--format json]`, `catalog [--json]`, `explain`, and `driver {inspect, add, list, update, remove, verify}`.
* Wire `xtask coverage` to verify every registered element, KDL manifest, and example compiles and passes `check`.
```
