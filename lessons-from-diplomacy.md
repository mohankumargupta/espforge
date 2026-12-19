
# Lessons from Diplomacy for `espforge`

[Diplomacy](https://github.com/chipsalliance/diplomacy) (from Rocket Chip /
Chipyard) is a hardware parameter-negotiation framework. Instead of emitting
hardware in one pass as modules are constructed, it splits hardware generation
into **two explicit phases**:

1. **Negotiation (Topology + Parameter Settlement):** Nodes are wired together
   with directed edges. Parameters flow **upward** (consumers → providers) and
   **downward** (providers → consumers) until every edge settles on concrete,
   validated parameters.
2. **Emission:** Each node reads only its own settled edge parameters and emits
   output mechanically—no node reaches back into the global schema or re-guesses
   what its neighbors asked for.

Even though Diplomacy comes from Chisel/RTL generation, it solves the exact
structural tension inside `espforge`'s `l2` lowering and emission.

---

## 1. Why `espforge` already has a hidden Diplomacy problem

In `crates/espforge-core/src/l2/dispatch.rs`, lowering currently runs
**top-down in one pass**:

```text
# peripherals  ──►  # devices  ──►  # services  ──►  assemble_board  ──►  l2/emit
```

The trouble is that hardware parameters in `espforge` do **not** flow in one
direction:

- When `<i2c id="i2c0">` lowers in `# peripherals`, it does **not** yet know
  whether it should be built as `I2cBus` (blocking) or `AsyncI2cBus` (embassy).
  That depends on the devices bound to it later (`BlockingOnly` vs `AsyncOnly`
  vs `DualMode` in `l2/records.rs::BusModeState`).
- When `<rmt id="rmt0">` or `<ledc id="pwm_leds">` lowers, it knows what slots
  and source clock the chip has (`80 MHz` vs `32 MHz` on `esp32h2`), while the
  devices bound to it decide which slots are requested (`channel="0"` vs
  auto-allocated).
- When `<spi id="spi2">` lowers, it sets a default `(frequency, mode)`. Later,
  `<adxl345>` overrides both while a driver without `spi_config` inherits the
  bus's defaults (`l2/devices/recipe.rs::bind_device`).
- When `<wifi>` and `<https_client>` lower, they force project-wide requirements
  upward onto `main.rs` and `Cargo.toml` (`embassy`, `alloc`, `unstable-hal`,
  `heap_bytes = 98304` in `l2/emit/rust.rs::heap_line`).

Because `espforge` lowers sequentially before all of those facts exist, the
codebase has to patch them up afterward across several disconnected passes:
- `l2/dispatch.rs`: `check_unique_binding_params`, `check_bus_modes`,
  `check_exclusive_driver_modes`, `check_driver_dependencies`,
  `cx.resolve_bus_modes()`.
- `l2/emit/`: re-reads `Schema` and re-queries `node_exec_mode`, `heap_line`,
  `driver_features`, `runtime_features`, `service_features`, and `deps::merge`.

That split is the friction. Diplomacy gives a clean name and structure to what
is actually happening.

---

## 2. How Diplomacy's two directions map to `espforge`

In Diplomacy, every edge between a **provider** (source) and a **consumer**
(sink) carries two parameter flows:

- **Upward parameters (`uFn`: consumer → provider):** *"Here is what I require
  or constrain."*
- **Downward parameters (`dFn`: provider → consumer):** *"Here is what was
  allocated and resolved for you."*

Here is how every major subsystem in `espforge` maps onto that model:

| Edge | Upward (`consumer → provider`) | Resolution at Provider / Root | Downward (`provider → consumer`) |
|---|---|---|---|
| **Device → Bus (`i2c`, `spi`, `uart`)** | `RuntimeSupport` (`BlockingOnly` / `AsyncOnly` / `DualMode`), `address` claim, SPI `(khz, mode)` override, crate `exclusive_crates` mode | Reject mixed `BlockingOnly` + `AsyncOnly` (`E0909`); reject duplicate I2C address (`E0708`); resolve one `BusMode` given project `Runtime` | Concrete `BusMode` (`Blocking` or `Async`), default `(khz, mode)`, bus endpoint type, resolved crate dependency features |
| **Device → Pool (`ledc`, `pcnt`, `rmt`)** | Explicit slot request (`channel="0"`) or auto-allocate, `RuntimeSupport`, `direction` (`tx`/`rx`) | Allocate from `ChipDef` slot mask; reject missing/conflicting slots (`E0912`/`E0913`, `E0527`/`E0528`); resolve whole-block mode (for `rmt`) | Assigned slot number (`channel=0`, `unit=1`), source clock (`80_000` vs `32_000 kHz`), concrete endpoint template |
| **Service → Network (`wifi_station`)** | Capability requirement (`"network"`), `requires_embassy` | Verify provider implements `"network"` and runtime is `embassy` | Stack handle (`{provider}.stack()`), concrete `BusMode` |
| **All nodes → Project Root (`# espforge`)** | `wifi` radio presence, `ota`, `heap_bytes`, runtime features (`pcnt`, `rmt`, `http-client`), crate `Dependency` entries, exclusive crate modes | Resolve project `Options` (`embassy`, `alloc`, `wifi`, `ota`), max `heap_bytes`, merged Cargo `Dependencies` (`E0914`, `E0911`), held peripherals (`UART0`, `FLASH`, `TIMG0`) | Resolved `ProjectConfig` + ready-to-emit `Cargo.toml` / `main.rs` parameters |

Notice how cleanly `check_bus_modes` + `resolve_bus_modes` + `driver_features` +
`deps::merge` unify under this lens:

1. A device pushes its `RuntimeSupport` and its crate's `Dependency` (with
   both blocking and async features) **upward** to its bus edge.
2. The bus settles on one `BusMode`.
3. The bus pushes that settled `BusMode` **downward** to every attached device,
   which immediately determines the device's `Type`, `Constructor`, `Endpoint`,
   `Init`, and exact active Cargo features—once, before `emit` ever runs.

---

## 3. Turning `ResolvedBoard` into a Diplomacy-style Assembly Point

You do **not** need Diplomacy's Scala runtime (`LazyModule`, lazy thunks, or
`NexusNode` inheritance). `espforge` has a small, acyclic graph (`peripherals` ←
`devices` ← `services` → project root), so two simple, eager Rust passes in `l2`
give you all the benefits with none of the machinery:

### Phase 1: Wire + Negotiate → `ResolvedBoard`

Inside `l2`, build `ResolvedBoard` in three short sub-steps:

1. **Lower nodes & claim silicon (`peripherals`, `devices`, `services`, `reserves`):**
   - Validate attributes against schema/manifests (`dynamic_attrs::coerce`).
   - Claim exclusive pins, physical peripherals, and runtime holds (`UART0`,
     `FLASH`, `TIMG0.timer0`, `FROM_CPU_INTR0`) with transactional rollback.
   - Build directed edges (`Device → Bus`, `Service → NetworkProvider`,
     `Node → ProjectRoot`).

2. **Settle upward/downward parameters across edges:**
   - **Upward:** Gather each bus's mode votes (`BlockingOnly` / `AsyncOnly` /
     `DualMode`), slot requests, unique address claims, required `heap_bytes`,
     and crate `Dependency` mode constraints.
   - **Resolve & check:**
     - Settle each bus's `BusMode` (`E0909` on conflict).
     - Allocate pool slots (`E0912`/`E0913`, `E0527`/`E0528`).
     - Check unique binding params (`E0708`), exclusive crate modes (`E0911`),
       and dependency source compatibility (`E0914`).
     - Settle project root facts (`max_heap_bytes`, `Options`, `MergedDependencies`).
   - **Downward:** Push settled `BusMode`, allocated slot numbers, inherited bus
     `(khz, mode)`, and resolved codegen/feature plans back onto each node in
     topological order.

3. **Result (`ResolvedBoard`):**
   `ResolvedBoard` lives in `l2/board/` and carries the settled project facts:
   `config: ProjectConfig`, `dependencies: MergedDependencies`,
   `runtime_features`, `driver_features`, `service_features`,
   `max_heap_bytes`, the flat node/binding/pin/slot arenas and the cloned
   `elements` catalogue. Emission reads those fields and `board.element(tag)`.

### Phase 2: Mechanical Emission (`l2/emit`)

- `l2/emit` takes `&ResolvedBoard` alone—**no `&Schema` parameter**; `xtask
  layers` enforces zero `Schema` references under `l2/emit/`.
- `rust.rs` prints `Devices`, `Services`, `Reserved*`, and `main()` directly
  from `ResolvedBoard` and its `element(tag)` catalogue.
- `manifest.rs` prints `Cargo.toml` from `ResolvedBoard.dependencies` and the
  `runtime_features` / `driver_features` / `service_features` vectors.
- `espforge check` runs Phase 1 (`ResolvedBoard`) + lock verification, overlay
  and app checks, and stops.

---

## 4. What NOT to copy from Diplomacy

Diplomacy is designed for arbitrary multi-hop SoC crossbars where modules don't
know how many inputs/outputs they have or whether an upstream bus is 32-bit or
64-bit until elaboration runs. That generality comes with costs `espforge` does
not need:

1. **No lazy evaluation / reflection:** Diplomacy relies on Scala lazy `val`s
   firing in unspecified order during elaboration, which can produce confusing
   cyclic or initialization errors. Keep `espforge`'s Phase 1 as explicit,
   sequential Rust functions over `Vec`s so diagnostics keep exact byte spans.
2. **No general fixpoint solver:** `espforge`'s hardware graph has a fixed
   depth (`peripherals` → `devices` → `services`). One upward sweep + one
   downward sweep settles everything without iteration.
3. **No arbitrary multi-node adapter chains:** You don't need `Node` traits or
   `NexusNode` abstractions; plain Rust structs (`BusEdge`, `SlotRequest`,
   `ResolvedBoard`) are simpler to read and debug.

---

## 5. Summary

Diplomacy's key insight for `espforge` is simple: **hardware wiring is two-way
parameter negotiation, not one-way lowering.**

Making that negotiation explicit—*collect upward demands → settle buses/slots/root
→ push downward resolved values into `ResolvedBoard`*—gives `espforge` a clean
Assembly Point where `check` stops, `Schema` stops being needed, and `emit`
becomes pure formatting.
