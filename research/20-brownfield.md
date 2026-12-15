**Yes, most existing peripherals can be rewritten**, though not all of them belong in the same mechanism—and **if you built `espforge` from scratch using SolidCraft principles, you would land in a noticeably different place** on four major boundaries (primarily around where `esp_hal` lives, how codegen templates work, and how `Resource` / `Peripherals` ownership is typed).

Much of the current shape in `planperipherals.md` exists because the project is refactoring a brownfield codebase under a strict **"keep the 59 golden projects byte-identical"** constraint, rather than designing from a clean sheet.

---

### 1. Could Existing Peripherals Be Rewritten?

Looking at the 8 peripherals in `espforge-schema/src/espf.schema.kdl`:

| Peripheral | Current Status | Can It Be Rewritten? |
|---|---|---|
| **`i2c`, `spi`, `ledc`** | Already migrated to `espforge-schema/src/peripherals.kdl` + `peripherals/recipe.rs`. | **Already rewritten** as data, though their `codegen` strings still embed raw `esp_hal` statements rather than `espforge-runtime` wrappers. |
| **`rmt`** | Hand-written (`peripherals/rmt.rs`, `devices/rmt.rs`, `emit/rmt.rs`, `emit/bus.rs::rmt_endpoint`). | **Yes.** Moving `carrier_ticks` into `espforge-runtime::hw::rmt` and generalizing `SlotPool` + `BindingContract` (Phase S4 of `simplify-adding-peripherals.md`) lets `<rmt>`, `<rmt_tx>`, and `<rmt_rx>` move cleanly into `peripherals.kdl` and driver manifests. |
| **`uart`** | Hand-written (`peripherals/uart.rs`, `emit/bus.rs::uart_device`, `emit/raw.rs::emit_uart`). | **Possible, but awkward in KDL.** Rewriting it into `peripherals.kdl` would require encoding dual naming (`id="uart1"` vs `uart="UART1"`), per-chip range strings (`UART0..UART1`), `baud_rate != 0`, and `Framing` (`Parity`, `StopBits`). `planperipherals.md` deliberately kept it hand-written under its kill criterion. |
| **`gpio`, `wifi`, `reserve`** | Hand-written (`peripherals/{gpio,wifi,reserve}.rs`). | **Should not be catalog-driven.** `<gpio>` is just a pin-alias declaration (emits nothing); `<wifi>` wires into `esp_rtos`, heap sizing, and `main()` radio startup; `<reserve>` is the raw-silicon escape hatch generating `Reserved*` structs. |

Also worth noting: `espforge-elements/build.rs` still lists `"led"` in `HAND_WRITTEN` and generates `led::Attrs`, even though `devices/pin.rs` already validates `<led>` through `dynamic_attrs::coerce`. That is leftover scaffolding that could be cleaned up immediately.

---

### 2. SolidCraft from Scratch: Where You Would Land in the **Same** Place

Several parts of `espforge` already align closely with SolidCraft (`research/17-solidcraft.txt`):

1. **The Acyclic Layer Ladder:** `L0` (`espf`, `espforge-diagnostics`, `espforge-schema`) → `L1` (`espforge-elements` pure IR) → `L2` (`espforge-core`) → `L3` (`espforge-emit`) → `L4` (`espforge` CLI), with `espforge-runtime` / `espforge-drivers` as target-only leaves.
2. **Parse, Don't Validate (`checked!`):** `dynamic_attrs::coerce` returning `ValidatedAttrs`, `ClaimedPin` having a private constructor so invalid pins are unrepresentable on `Board`, and `ResourceGraph::checkpoint`/`rollback`.
3. **Strict Domain Separation (Ubiquitous Language):** Keeping `# peripherals` (silicon), `# devices` (external parts), and `# services` (software stacks) separate, and keeping KDL declarative without loops or branching.
4. **Inert Package Trust Boundary:** Content-addressed SHA-256 verification in `.espforge/drivers.lock` (`espforge driver add/verify`) before code generation touches external manifests.

---

### 3. Where SolidCraft from Scratch Would Land in a **Different** Place

If you started from SolidCraft principles on day one—without 59 legacy goldens and legacy `E05xx` wording to preserve byte-for-byte—five architectural choices would look very different:

#### A. `esp_hal` Would Live Strictly Behind One Kernel Adapter (`espforge-runtime`)
* **Today:** `esp_hal` leaks into **two** places above the runtime: `espforge-emit` (`TimerGroup`, `uart::Parity`, `rmt::Rmt`) and `espforge-schema/src/peripherals.kdl` (`esp_hal::time::Rate::from_khz`, `esp_hal::spi::Mode`, `esp_hal::gpio::Output::new`, `esp_hal::ledc::timer::Number`).
* **SolidCraft from scratch:** Just as SolidCraft isolates `truck`/`solidcore` behind a single `crates/kernel` seam, **all** `esp_hal` types and constructors would stay inside `espforge-runtime`. `peripherals.kdl` and `espforge-emit` would only ever call `espforge_runtime::*` builders (e.g. `espforge_runtime::SpiBus::build_in(..., khz, mode)` instead of `esp_hal::time::Rate::from_khz(...)`). Swapping HALs (e.g., to `esp-idf-hal` or a host simulator) would only touch the adapter.

#### B. Move-by-Value Ownership Instead of `unsafe { clone_unchecked() }`
* **Today:** `espforge-emit/src/codegen/emit/templates.rs` emits `unsafe { registry.peripherals.GPIO6.clone_unchecked() }` for every bus and pin—relying on `ResourceGraph` externally to make the `unsafe` sound. Meanwhile, `<reserve>` (`codegen/rust.rs`) proves `esp_hal::peripherals::Peripherals` already allows partial moves by value (`registry.peripherals.I2S0`) with zero `unsafe`.
* **SolidCraft from scratch (*"no unsafe outside tests"*):** `Devices::new` / `main()` would consume `Peripherals` by value using Rust partial moves rather than `&mut PeripheralRegistry` + `clone_unchecked()`. Double-claiming a pin or peripheral would be impossible even in the emitted Rust compiler output, not just in `ResourceGraph`.

#### C. One Typed Contract Per Peripheral Instead of Stringly `BTreeMap`s + Unchecked KDL Statements
* **Today:**
  * `driver.rs` (`format_version 2`) parses `type`, `constructor`, and `endpoint` through `syn` (`syntax.rs`) and forbids raw statements or `unsafe`.
  * By contrast, `espforge-schema/src/peripherals.kdl` + `emit/templates.rs` uses **raw statement strings** (`let {handle}: ... = ...;`) with `{hole}` string replacement and `text.parse::<TokenStream>()` at emit time—with **no `syn` check at schema load** (`validate_codegen` only checks `{hole}` names).
  * And in `espforge-elements/src/resource.rs`, `Resource` replaced the closed `Bus` enum with string-keyed `BTreeMap<String, ClaimedPin>` and `BTreeMap<String, ResourceParam>`, using `.require_pin("tx")` / `.require_number("baud")` that call `debug_assert!` + `panic!` (`Resource::missing`) if a key is missing.
* **SolidCraft from scratch:**
  * You would **not** split one peripheral across `espf.schema.kdl` (vocabulary) + `peripherals.kdl` (mechanism) + `chips.rs` (tables) + `build.rs` (for the remaining hand-written ones).
  * Built-in peripherals would follow SolidCraft's command registry (`docs/book/src/dev/schemas.md`): each peripheral is **one self-contained Rust module** implementing a `Peripheral` trait with a typed `Params` struct (auto-generating its schema and JSON Schema docs via `schemars` / doc comments, and validated once through `checked!`), registered via `linkme`—eliminating `build.rs`, eliminating the `espf.schema.kdl` vs `peripherals.kdl` split, eliminating `Resource::missing` panics, and keeping Rust's exhaustive type safety without a central `Bus` enum!
  * KDL manifests would stay reserved strictly for **external user-supplied packages** (using `syn`-checked `RustType`/`RustPath`/`RustExpr` like `driver.rs`, never raw `let` statements or `unsafe`).

#### D. Uniform Diagnostic Codes and Messages (No Per-Tag Legacy Debt)
* **Today:** Each legacy peripheral has its own `DiagCode` range (`E0504`–`E0506` for I2C, `E0507`–`E0510` for SPI, `E0511`–`E0513` for UART, `E0530`–`E0532` for RMT) and bespoke sentence structures (`"the id must be spi2"` vs `"esp32c3 has 1 I2C controller, so use i2c0"` vs `"UART2 does not exist on esp32c3: it has UART0..UART1"`). That legacy wording is the main reason `uart` couldn't fit `peripherals.kdl` and why `spi` needed `limit="offered"`.
* **SolidCraft from scratch:** One generic diagnostic family (`PERIPHERAL_*`) with uniform wording and structured `--json` diagnostics + `Fix` edits from day one. Without per-tag legacy phrasing to preserve, `i2c`, `spi`, `uart`, `rmt`, and `ledc` would share identical ID/instance/error formatting.

#### E. Zero `panic!` / `expect!` in Lowering & Emission Crates
* **Today:** Lowering and emission still contain internal `panic!`/`expect!` calls (`Resource::missing`, `devices/recipe.rs`, `peripherals/recipe.rs`, `emit/bus.rs`, `emit/templates.rs`).
* **SolidCraft from scratch:** Every crate below the binary (`L0`–`L3`) treats all schema/input/template errors as `Result<_, Error>` / `Diagnostic`, enforcing `clippy::unwrap_used` / `panic` bans across host library crates just as `aggressive-codebase-gardening.md` proposed for `espforge-runtime`.

---

### Summary

| Dimension | Current `espforge` Trajectory (`planperipherals.md`) | SolidCraft from Scratch |
|---|---|---|
| **Goal** | Minimize churn while preserving 59 byte-identical goldens and legacy `E05xx` messages | Clean architectural boundaries, zero `unsafe`/panics, single source of truth |
| **Built-in peripherals** | Split across `espf.schema.kdl` + `peripherals.kdl` (with raw `esp_hal` templates) + `chips.rs` + hand-written `uart`/`rmt`/`gpio`/`wifi` | Self-contained Rust modules implementing one `Peripheral` contract trait (typed `Params`, auto-derived schema, `linkme`-registered), calling `espforge-runtime` only |
| **HAL boundary** | `esp_hal` types appear in `.kdl` manifests and `espforge-emit` | `esp_hal` isolated inside `espforge-runtime` (and `main.rs` entry point) |
| **Ownership in generated code** | `unsafe { clone_unchecked() }` backed by `ResourceGraph` | Partial moves by value out of `Peripherals` (Rust compiler enforces uniqueness too) |
| **KDL role** | Used for both built-in buses (`peripherals.kdl`) and drivers (`manifests/*.kdl`) | Used only for declarative external packages (`syn`-checked expressions, no raw statements) |

**Practical takeaway:** Don't throw away the current path to rewrite everything from scratch—the existing `espf`, `ResourceGraph`, `dynamic_attrs::coerce`, and `driver.rs` (`syntax.rs`) foundations are already very strong. Finishing `planperipherals.md` (`S3` → `S2'` → `S5`) gets you class-blind lowering and `pcnt` cheaply; the highest-value SolidCraft upgrades to take *after* that are **(1)** moving `esp_hal` calls out of `peripherals.kdl` into `espforge-runtime` builders so `.kdl` templates can be `syn`-checked like `driver.rs`, and **(2)** retiring `unsafe { clone_unchecked() }` in favor of partial moves.
