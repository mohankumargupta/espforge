# Plan: Radical rewrite of `espforge`

**Status:** planning only. No code has been moved or changed yet.
**Reference:** `radical-rewrite.md` (ArtCraft `L0 -> L4` layering + Andrew Kelley data-oriented design + the concrete cuts from `radical-rewrite-2.md`..`4.md`).
**Reference tree:** `old/` is read-only. Every work item may read `old/` to confirm behaviour, but no work item may edit, move, generate into, or run a mutating command inside `old/`.

---

## 1. Goal

Build a new `espforge` from the ground up at the repository root with a much smaller, flatter, one-way compiler:

- **One shared data model (`L0`)** used from the first parse result to the last emitted byte. No relay of mirror structs (`ParsedNode -> Object -> ValidatedAttrs -> graph -> IR -> EmitPlan -> EmitParts -> Generated`).
- **Strict one-way layers `L0 -> L1 -> L2 -> L3 -> L4`** checked mechanically.
- **Flat data-oriented types** (`StrId(u32)`, `u64` pin masks, `u8` slot masks, flat index arenas, stack-copied `Arbiter`), no `BTreeMap<String, ...>` inside the board, no `Box<dyn Element>`, no `linkme`, no function-pointer file plans.
- **No heavy parser/codegen ecosystems**: no `syn`, `quote`, `proc-macro2`, `prettyplease`, `winnow`, `kdl`, `linkme`, `anyhow`. Generated Rust is written directly with a buffered writer. Bundled schemas/chips/manifests are baked at build time into `const` tables, so bundled data is never KDL-parsed at runtime.
- **Small workspace**: five product crates plus one dev-only `xtask` crate.
- **No user-facing regression** on `.espf`, driver manifests, generated project API, CLI, JSON output, diagnostics, or file layout (details in section 2).

### Success criteria (hard)

1. `cargo xtask layers` passes: layer imports, forbidden crates, and `std::fs`/`process`/`env`/network isolation are enforced.
2. `cargo xtask ci` passes: format, clippy, workspace tests, layer checks, golden outputs, JSON schema fixture checks.
3. The full compatibility corpus in section 6 passes against the new implementation:
   - all 34 examples,
   - all 18 bundled manifests plus external fixture manifests/peripherals,
   - the diagnostic/negative corpus,
   - CLI transcript fixtures,
   - generated projects compile for the supported chip/runtime matrix.
4. `grep`/scan of `L0`-`L2` finds none of: `std::fs`, `std::process`, `std::env`, `std::net`, `syn`, `quote`, `proc_macro2`, `prettyplease`, `winnow`, `linkme`, `anyhow`, `clap`, `ureq`, `flate2`, `tar`.
5. The `espforge-core` runtime has no runtime dependency on `kdl`, `esp-metadata-generated`, `serde`, `toml`, or `include_dir` (build-time only where needed).
6. `espforge check` / `espforge gen` do not parse any bundled KDL file at runtime. Measure and record old vs new startup and check/gen time; report measured numbers only.
7. `old/` is byte-identical to its starting state (`git diff -- old` empty). `.github/workflows/` is untouched. Workspace version stays `0.9.7`. Package name stays `espforge` so the existing release/CI commands continue to resolve.

### Non-goals (not part of this rewrite)

- No new `.espf` features, new peripherals, new drivers, or changed manifest semantics.
- No GUI, no interactive editor, no command/undo framework (`CommandSpec` ceremony from CAD apps does not fit a batch compiler).
- No new CI workflow. `--format json` schema stays `1`.
- `mcp` / automation surface is an optional follow-up phase (section 10), not a cutover requirement.
- Rewriting `espforge-runtime` / `espforge-drivers` behaviour. They are migrated to the new layout, with dead code and duplicated helpers removed, but their generated-code contract stays compatible.

---

## 2. Compatibility contract

The rewrite changes **how** the compiler is built, not **what** users write or receive. Freeze this contract in Phase 0 and test it in every phase.

### 2.1 Must stay identical

| Surface | Contract |
|---|---|
| `.espf` input | Grammar from `docs/003-espf-file-format.md`: four required sections, self-closing tags, multiline tags, block comments, inline `//` comments, `key="v"`, `key+="v"`, `a.b="v"`, `env:NAME` substitutions, `$id` references. |
| Driver manifests | All KDL v2 features currently supported: `format_version 2`, v1 rejection, `bus`, `transport`, `pin`, `attr` kinds, `compose`, `dependency` sources/features/exclusive modes, `codegen` type/constructor/endpoint/maps/steps/fallible/rebind/awaits/feature, `example`, `see_also`, `summary`, `description`, `category`. |
| External peripherals | `peripherals.kdl`-style external manifest support and local `drivers/*.kdl` loading. |
| Generated files and paths | Same file set and paths: `Cargo.toml`, `build.rs`, `README.txt`, `rust-toolchain.toml`, `.cargo/config.toml`, `.cargo/esp-config.toml`, `src/lib.rs`, `src/generated.rs`, `src/bin/main.rs`, copied `src/app.rs`, `.espforge/source.espf.txt`, optional `diagram.json`, `wokwi.toml`, `partitions.csv`, plus custom assets (`chip.json`, `chip.wasm`, `chip/`). |
| Generated API | `Context`, `Devices`, `Services`, `device!`, `component!` alias, `service!`, `signal!`, `ctx.ota`, `ctx.logger`, `ctx.delay`, boot/deferred `init()`, async mutex guards, service config/storage types, `DeviceError`. |
| Generated code semantics | Same hardware setup, peripheral/slot allocation, bus sharing, dependency features, Cargo features, Wokwi placeholder expansion, overlay precedence, stale optional output pruning. |
| CLI | `examples`, `new`, `check`, `gen`, `build`, `driver add|list|update|remove|verify`, `doctor`; all existing flags (`--example`, `--chip`, `--runtime`, `--name`, `--console`, `--option`, `-D`, `--out`, `--release`, `--runtime-path`, `--format json`, etc.); exit codes `0` success, `1` user input, `2` internal/IO; `note:` / `warning:` reporting. |
| JSON output | `schema: 1` envelope shape and keys for `check`, `gen`, `build`, `examples`, `doctor`, failures, diagnostics (`code`, `severity`, `message`, `labels` with byte spans, `help`, `suggestions`), `files` with SHA-256. Pinned by the schema-1 fixture copied into the new tests. |
| Diagnostics | All existing codes (`E0101`..`E1301`), severities, byte spans, and the pinned messages/ordering in the old diagnostic corpus. |
| Driver lock / packaging | `.espforge/drivers.lock` read/write and verification, `.espforge` cache, local/archive/git/registry driver sources, offline generation. |
| Examples | Same keys (`01.Basics/blink` etc.), categories, names, titles, chips/runtimes metadata, files. |
| Target leaves | `espforge-runtime` and `espforge-drivers` public APIs and Cargo features used by generated projects. |

### 2.2 Intentional changes (allowed, must be documented)

1. **Internal architecture** is replaced wholesale. The old crates `espf`, `espforge-diagnostics`, `espforge-ir`, `espforge-schema`, `espforge-elements`, `espforge-emit`, `espforge-core`, `espforge-examples` cease to exist.
2. **Generated text formatting** may differ because emission is a direct `fmt::Write` writer, not `quote! -> syn -> prettyplease`. Generated code must stay valid Rust with the same public API and semantics. Old byte-exact goldens are not the oracle; Phase 0 defines the semantic oracle (section 6). New goldens are approved once and then pinned.
3. **Generated `build.rs` is trimmed** to the linker argument (`cargo:rustc-link-arg=-Tlinkall.x`) and any minimal required build-script line. Friendly linker/PATH checks move into `espforge build` and `espforge doctor`. A user who runs `cargo build` directly inside `build/` loses the old helper text, not the build.
4. **No runtime parsing of bundled catalogue**: bundled `.kdl` files remain editable authoring inputs in `data/`, compiled to `const` tables by `build.rs`.
5. **Dead/duplicate runtime helpers may be removed** (`Wifi`, `NetworkInterface`, duplicate DNS/URL/TLS helpers) only after confirming no generated code, example, or documented API uses them. Any removed public API is listed in the rewrite report/CHANGELOG.
6. **Package manager error types** change from `Result<_, String>` to a concrete enum; user-visible strings stay the same where tests pin them.

---

## 3. Target architecture

### 3.1 Design rules

1. **`L0` is the only vocabulary.** Every stage reads/writes `L0` types directly. An intermediate struct that only mirrors another struct is a bug.
2. **One direction only.** `L0` depends on nothing. `L1` uses `L0`. `L2` uses `L0`+`L1`. `L3` uses `L0`-`L2`. `L4` uses `L3` results. Nothing below `L3` does I/O or process/network work.
3. **Concrete control flow.** One exhaustive `match` for element dispatch; linear code for file emission; no `dyn` trait objects, no distributed slices, no file-plan function pointers.
4. **Validate external input once at the boundary.** Schema validation and manifest checks happen in `L1`/`L2`; the compiler does not build a runtime reflection layer to re-validate its own workspace types.
5. **Flat data in hot paths.** Fixed-size bitmasks and copyable state for arbitration; interned strings; no red-black trees inside `L0`.
6. **Rules live in one owner.** A fact is resolved once in lowering and sealed; emission reads the sealed value. Emission never re-runs lowering rules.
7. **Only real boundaries become crates.** Compiler layers are modules inside one `espforge-core` crate, enforced by `xtask layers`, not seven Cargo manifests.

### 3.2 Workspace layout

```text
/                              # new workspace root (old/ stays untouched)
├── Cargo.toml                 # workspace: 5 product crates + xtask dev crate
├── Cargo.lock
├── AGENTS.md                  # new root rules (keep version, never edit workflows)
├── README.md
├── CHANGELOG.md
├── plan-radical-rewrite.md
├── dist-workspace.toml        # keep package `espforge` distributable
├── justfile                   # developer gates (optional convenience)
├── examples/                  # copied/cleaned from old/espforge-examples, embedded at build time
│   └── 01.Basics/blink/{example.espf.txt, app/rust/app.rs, diagram.json, example.toml}
├── docs/                      # rewritten docs 001-003 + architecture notes
├── crates/
│   ├── espforge-core/         # compiler: L0 + L1 + L2 + L3 modules
│   │   ├── Cargo.toml
│   │   ├── build.rs           # generates const chip/schema/manifest/example tables into OUT_DIR
│   │   ├── build/             # build-time generator (std only + shared pure scanners)
│   │   ├── data/              # authoring sources: espf.schema.kdl, services.kdl, peripherals.kdl,
│   │   │                      # chips.kdl, manifests/*.kdl  (copied from old as reference data)
│   │   ├── src/
│   │   │   ├── lib.rs         # re-exports L3 API only
│   │   │   ├── l0/            # pure ingredients
│   │   │   ├── l1/            # formats + baked catalogue + diag render
│   │   │   ├── l2/            # lower + emit (zero I/O, zero network)
│   │   │   └── l3/            # session/workspace I/O, overlays, lock, build/new/doctor engine
│   │   └── tests/             # layer tests, compatibility, property/regression tests
│   ├── espforge-pkg/          # package trust/fetch isolation (only crate linking network/archive)
│   ├── espforge/              # CLI (L4 binary)
│   ├── espforge-runtime/      # no_std target leaf
│   └── espforge-drivers/      # no_std target leaf
└── xtask/                     # dev-only: layers / ci / compat helpers (zero runtime deps)
```

Why five product crates:

| Crate | Reason it is a real boundary |
|---|---|
| `espforge-core` | Host compiler; one library so layers can share `pub(crate)` types without re-export chains. |
| `espforge-pkg` | Network/archive/fetch trust boundary; only this crate links `ureq`, `flate2`, `tar`. |
| `espforge` | CLI/binary boundary; only this crate links `clap`/`cliclack`. |
| `espforge-runtime` | `no_std` firmware support compiled for ESP targets. |
| `espforge-drivers` | `no_std` driver glue compiled for ESP targets. |
| `xtask` | Dev-only tooling; not published, not depended on by product crates. |

### 3.3 Layer rules and dependency budget

`L0`-`L2` are modules inside `espforge-core`. `xtask layers` scans `crates/espforge-core/src/l0|l1|l2|l3/**/*.rs` and every crate manifest.

| Layer | May use | Must not use |
|---|---|---|
| `L0` | `core`/`std` collections, `fmt`, `alloc`-free data types (`Vec` allowed for arenas), no project crates | any `L1`/`L2`/`L3` path; `std::fs`, `std::process`, `std::env`, `std::net`, `std::io`; any external crate |
| `L1` | `L0`; own KDL/ESPF scanners; `semver` (dependency requirements only); `annotate-snippets` only in `l1/diag_render` | `L2`/`L3`; `std::fs`/`process`/`env`/`net`; `kdl`, `winnow`, `syn`, `quote`, `prettyplease`, `linkme`, `anyhow` |
| `L2` | `L0`, `L1`; pure std (`collections`, `fmt`, `string`) | `L3`; `std::fs`/`process`/`env`/`net`; `serde*`, `toml*`, `sha2`, `esp-metadata-generated`, `clap`, `ureq`, `flate2`, `tar` |
| `L3` | `L0`-`L2`; `std::fs`/`process`/`env`/`path`; `sha2`; `toml_edit` (the only TOML engine); examples table generated by build.rs | `ureq`/`flate2`/`tar` (must go through `espforge-pkg`); `espforge-pkg`; `clap`; `serde`/`serde_json` in production |
| `L4` (`espforge`) | `espforge-core` L3 API, `espforge-pkg` for `driver`; `clap`, `cliclack`; tiny hand-written JSON writer | compiler internals (`l0`/`l1`/`l2` private modules); filesystem logic that belongs in L3 |
| `espforge-pkg` | `espforge-core` public lock/manifest types; `ureq`, `flate2`, `tar`, `sha2` | `espforge` CLI, `espforge-runtime`, `espforge-drivers` |
| Target leaves | `esp-hal`/target deps as in `old/`, their own feature gates | any compiler crate; never open the IR |

Production dependency budget for `espforge-core`:

| Scope | Allowed production deps | Allowed build deps | Allowed dev deps |
|---|---|---|---|
| `espforge-core` | `semver`, `annotate-snippets`, `sha2`, `toml_edit` (`semver` only in L1/L2; `annotate-snippets` only in `l1/diag_render`; `sha2`/`toml_edit` only in L3) | `esp-metadata-generated` (build-script feature only) | `proptest`, `tempfile`, `serde_json` (for test fixture validation only) |

Explicitly banned from the whole new workspace's production dependency graph: `syn`, `quote`, `proc-macro2`, `prettyplease`, `winnow`, `kdl`, `toml` (only `toml_edit`), `serde`/`serde_json` in production, `linkme`, `anyhow`, `include_dir`. Generated/production crates keep their existing target deps.

### 3.4 `L0` — pure ingredients (module `l0/`)

Deliverable: every later layer speaks these types; no duplicate mirror structs.

```rust
// l0/ids.rs
#[repr(transparent)] pub struct StrId(pub u32);
#[repr(transparent)] pub struct NodeId(pub u32); // index into Board.nodes
#[derive(Copy, Clone)] pub struct Span { pub start: u32, pub end: u32 }
#[derive(Copy, Clone)] pub struct Slice { pub start: u32, pub len: u32 }

pub struct StringTable {
    static_blob: &'static [u8],       // generated bundled text
    static_offsets: &'static [u32],   // N+1 offsets
    dynamic: Vec<u8>,                 // runtime-interned (external drivers, values)
    dynamic_offsets: Vec<u32>,
}
```

- `StrId` equality is integer equality. Bundled tables use pre-interned `StrId`s from generated `const`s; runtime strings are appended after the static range. One `StringTable` per board/session.
- `l0/pins.rs`: `Pin(u8)`, `PinMask(u64)` (all current chips <= 62 pins), `SlotMask(u8)`, `PinUse` packed `u8`, `Direction`, `PinMode { direction, open_drain }`, `PinTarget::{Chip(Pin), Provider { node: NodeId, pin: StrId }, Deferred}`, `PinLine { target, mode, optional, level: u8, pull: u8 }`. All `Copy` except `PinLine` is also `Copy`.
- `l0/chip.rs`: `ChipDef` fixed-size `Copy` (`description: StrId`, `wokwi_board: StrId`, `target: StrId`, `is_xtensa: bool`, `pin_count: u8`, `input_only: u64`, `flash: u64`, `strapping: u64`, `i2c_count`, `spi_count`, `uart_count`, `ledc_timers`, `ledc_channels`, `ledc_max_duty_bits`, `pcnt_units`, `rmt_tx: u64`, `rmt_rx: u64`, `rmt_base_mhz: u16`). `PinCaps`-style lists are bitmasks only.
- `l0/board.rs`: flat arenas owned by one `Board`:
  - `Board { strings, meta, options, nodes: Vec<Node>, bindings: Vec<Binding>, pins: Vec<PinEntry>, params: Vec<Param>, slots: Vec<SlotEntry>, reserves: Vec<ReserveDecl> }`.
  - `Node { id: StrId, tag: StrId, stage: InitStage, init: Init, provides: Slice, bindings: Slice, pins: Slice, params: Slice, slots: Slice }`.
  - `Binding { provider: NodeId, capability: StrId, slots: Slice, pins: Slice, params: Slice }`.
  - `Param { key: StrId, value: Scalar }`; `Scalar::{Int(u64), Text(StrId), Flag(bool), Enum(StrId), Bytes(Slice)}` (bytes, if kept, live in a board byte arena; verify whether any shipped feature needs `Bytes` before keeping it).
  - `PinEntry { role: StrId, line: PinLine }`; `SlotEntry { name: StrId, capability: StrId, mask: SlotMask }`; `SlotValue { name: StrId, slot: u8 }`; `ReserveDecl { id: StrId, peripherals: Slice, pins: Vec<u8> }` (pins fit in `u64`/bytes; use arena slice).
  - `Meta { name: StrId, description: Option<StrId>, chip: StrId }`.
  - `Options` is fixed-size: `flags: u32` for boolean options (`unstable-hal`, `alloc`, `embassy`, `wifi`, `ota`, `probe-rs`, `stack-smashing-protection`, `wokwi`, `keep-zig-source`, `logger`, `defaults`, etc.) plus packed enum fields (`runtime: u8`, `console: u8`, `flash_size: u8`, `ota_rollback: bool`, `logger_level: u8`, `logger_drivers: u8`, `logger_network: u8`, `logger_hal: u8`). No `BTreeMap<String, OptValue>`.
  - Accessors are structure-only (`node.param(key)`, `binding.slot(name)`, `node.pin(role)`), no meaning and no defaulting.
  - A deterministic debug dump (`Board::dump_text`) replaces ad-hoc debug inspection; tests compare dumps.
- `l0/diag.rs`: `DiagCode`, `Severity`, `Label { span, text }`, `Fix`/`Edit`, `Diagnostic`, `Warning`; concrete error enums live next to their layer (`ParseError`, `LowerError`, `EmitError`, `ProjectError`, `PkgError`) and map to exit classes (`User` = 1, `Internal` = 2). No type-erased errors, no `downcast_ref`.
- `l0/consts.rs`: `InitStage`, `Init`, `ValueKind`, `RuntimeKind`, `ConsoleKind`, `FlashSize`, log levels, binding style/recipe kind discriminants as packed `u8` enums.

Invariants/tests: `size_of::<ChipDef>() <= 64`; no `String`, `BTreeMap`, `Box`, `dyn`, or `Rc` fields in `Board`/`Node`/`Binding`/`ChipDef` (enforced by a type-shape test or a compile-time marker test); `StrId` table round-trip; deterministic board dump.

### 3.5 `L1` — formats and catalogue (module `l1/`)

- **`l1/espf/parse.rs`**: one hand-written `&[u8]` scanner (~200-400 lines) matching `docs/003` exactly. Output is a flat AST: `Ast { sections: [SectionSlice; 4], nodes: Vec<AstNode>, attrs: Vec<AstAttr>, junk: Vec<Span>, structure_errors: Vec<Diagnostic> }`; attribute keys/values are `Span`s into the source; no `winnow`, no `Object` tree. Emits `E0101`-`E0105` with exact old spans/order. Property tests ported from `old/espf/tests/properties.rs`.
- **`l1/espf/subst.rs`**: pure substitution pass over AST attributes. Input is the parsed AST plus a value lookup provided by L3 (`substitutions.env` + process environment); output is resolved attribute values in a side table keyed by attr index, preserving original spans. Single pass; `env:NAME` invalid/undefined errors `E1201`-`E1203` point at the original value span. The AST is never rewritten into a nested object model.
- **`l1/kdl_read.rs`**: own minimal KDL v2 reader used at build time and for user-supplied `.kdl` files. Supports nodes/properties/children, quoted/raw strings, ints, booleans, `#true/#false`, comments, duplicate-node errors. No `kdl` crate. Hostile-input tests.
- **`l1/template.rs`**: brace/hole scanner (~60-150 lines) validating `codegen` templates without `syn`: balanced `{}`/`{{`/`}}`, closed hole set (`bus_device`/`spi_device`, `address`, `cs_pin`, pins, mapped attrs, known derived names), constructor is a plain path/call, no turbofish, bus hole appears exactly once and first on bus devices, `{address}` conditions, no repeated hole, step rules, `rebind`/`fallible`/`awaits` shapes, map type/expr rules. Ports all negative `driver/tests/{template,codegen,compile}.rs` cases conceptually; rustc remains the final check that generated Rust is valid.
- **`l1/schema.rs`**: flattened, const-friendly definitions shared by bundled and external data:
  - `ElementDef`, `AttrDef { kind, required, default, range, choices: DefRange }`, `OptionDef`, `RecipeDef`, `ServiceRecipeDef`, `DriverDef`, `TransportDef`, `RuntimeCodegenDef`, `FieldDef`, `SlotDef`, `PeripheralDef`, `BindingDef`, `DiagnosticDef`, `DependencyDef`, `ComposeDef`, `ExampleDef`, `SeeAlso`.
  - All names are `StrId`; sublists are `IdxRange` into flat arenas. Bundled arenas are `&'static [T]` generated by `build.rs`; a session with external manifests appends entries to per-run `Vec<T>` arenas of the **same** types (no owned mirror types). Accessors hide the static-vs-owned split.
  - `SchemaView<'a>` = bundled const schema + optional run-local extension; lookups by `StrId`, no global mutable `OnceLock<Schema>` shared across projects.
- **`l1/chips.rs` + build data**: `build.rs` parses `data/chips.kdl` and queries `esp-metadata-generated` at build time to generate the full `ChipDef` table and assert agreement (port `the_tables_agree_with_esp_metadata`). The runtime crate has zero `esp-metadata-generated` dependency. Unsupported/no-verified-table chips keep their current handling.
- **`l1/catalogue.rs` + build data**: `build.rs` parses `data/{espf.schema.kdl, services.kdl, peripherals.kdl, manifests/*.kdl}` using the same pure KDL reader and emits `OUT_DIR/bundled.rs` const tables + string blob. No bundled file parsing at runtime. The authoring `.kdl` files remain the source of truth for content and examples.
- **External manifests**: `l1/driver_parse.rs` parses user `.kdl` at runtime into the same `DriverDef`/`PeripheralDef` arenas; validates all old rules (v1 rejection, `example` required, compose checks, dependency sources, codegen template checks, `semver` requirement parsing/overlap helper). `strange`/duplicate/unknown nodes produce errors with file/offset context.
- **`l1/examples.rs`**: `build.rs` scans root `examples/` and its small `example.toml` metadata (`chips`, `runtimes`) with a fixed-shape scanner (no `toml` crate), generating a const example catalogue with embedded files (`include_bytes!`/`include_str!`). No `include_dir`.
- **`l1/diag_render.rs`**: renders `Diagnostic`/`Warning` to terminal snippets and structured data. One snippet engine (`annotate-snippets` allowed only here). Port transcript formatting (color/`NO_COLOR`, caret spans, multiline labels, summary line).
- **L1 tests**: all schema `example` fragments parse; all manifest examples parse; v1 rejection; property tests; build-time generator determinism (two runs produce identical bytes); bundled schema introspection matches old catalogue counts/lists.

### 3.6 `L2` — pure compiler engine (module `l2/`)

Zero disk, zero network, zero process/env, zero external parser/codegen crates. All output is `Vec<Artifact>` in memory.

#### Lowering (`l2/lower/`)

- **`arbiter.rs`**: stack-allocated fixed state:
  ```rust
  #[derive(Clone, Copy)]
  struct Arbiter {
      pins: u64,                    // claimed pin bitset
      pin_use: [PinUse; 64],        // owner kind/ref for messages
      peripherals: [u16; 32],       // 0 = free, else packed owner
      slots: [u8; 8],               // per-class slot bitmasks (LEDC, PCNT, RMT TX/RX)
      held: u32,                    // runtime-held flags (UART0, USB, FLASH, TIMG0, interrupt)
  }
  ```
  Transaction checkpoint = copy of `Arbiter` + current arena lengths + string table length; rollback restores all. No `Undo` journal enum, no heap allocation per checkpoint.
- **`core.rs`**: `# espforge` reading (`project`, `chip`, `runtime`, `console`, `ota`, `logger`, `options`), CLI override application with `note:` generation, option resolution (`Options` flags/enums, derived `embassy`/`wifi`/`ota`/`logger_*`, `requires`, selection groups, chip compatibility, console availability, nightly/tool checks). Preserve error codes/messages (`E0201`..`E0212`, `E0301`..`E0317`).
- **`dispatch.rs`**: one exhaustive dispatch:
  ```rust
  match tag {
      "gpio" => peripherals::gpio(...),
      "uart" => peripherals::uart(...),
      "wifi" => peripherals::wifi(...),
      "reserve" => peripherals::reserve(...),
      "wifi_station" => services::wifi_station(...),
      _ if def.recipe.is_some() => devices::pin_recipe(...),
      _ if def.driver.is_some() => devices::driver_recipe(...),
      _ if def.service_recipe.is_some() => services::recipe(...),
      _ if def.peripheral.is_some() => peripherals::recipe(...),
      _ => unknown_element_diagnostic(...),
  }
  ```
  No `Element` trait, no `linkme`, no `Box<dyn Element>`, no `Session.elements` map. Unknown tags list known tags per section from the schema.
- **`peripherals/`**: `gpio`, `i2c`, `spi`, `uart`, `ledc`, `pcnt`, `rmt`, `wifi`, `reserve`, plus the data-driven `peripheral` recipe interpreter. Exact old validation: singleton/pool claims, id families/fixed/any, chip gates, pin caps (`input_only`, `flash`, `strapping` warning, not-on-chip), runtime-held peripherals, frequency/params/ranges, slot tables and pool exhaustion, `reserve` chip peripheral names/pins.
- **`devices/`**: pin recipe (`led`, `button`), driver recipe (bus-bound i2c/spi/uart and busless `bus "none"` pins), compose expansion (`<parent>_<tag>`, one level), transport selection for multi-transport manifests, attribute coercion by schema kind (`ident`, `str`, `pin`, `pin_or_ref`, `freq`, `hex`, `u32`, `bool`, `choice`, `ref`, `list` including `+=`), defaults, required checks, pin direction checks, `init=deferred`, `endpoint`, `awaits`, `then`, `fallible`, `rebind`, maps (`type`, `expr`, `address`), features and exclusive-mode dependency resolution per bus mode.
- **`services/`**: `wifi_station` + service recipe interpreter (`http_client`, `https_client`, `ws_client`, `wss_client`, `ntp`). Network provider reference resolution by capability (`provides "network"`), embassy-only requirement, buffer minimums, heap bytes, storage/config/args/fields/const fields, insecure warning `W0804`, reserved identifiers.
- **`validate.rs`**: checks folded into lowering where they belong, with exact codes/spans/order:
  - pin conflict/wiring/direction (`E0701`..`E0707`), peripheral conflict (`E0704`), i2c address uniqueness (`E0708`), bus/gpio declaration check, runtime holds (`E0709`);
  - duplicate ids / generated identifier collision (`E0317`, reserved ids `E0623`/`E0807`/`E0908`), invalid ids;
  - bus mode conflict (`E0909`), exclusive driver crate mode conflict (`E0911`), dependency source/semver conflict (`E0914`);
  - unknown refs/capabilities (`E0901`, `E0902`, `E0526`, `E0801`), unsupported tags (`E0501`/`E0606`/`E0806`/`E0905`).
  - Preserve old early-stop phases where diagnostics corpus pins them (e.g. stop before devices on peripheral errors).
- **`seal.rs`**:
  - Directly build `Board` during lowering (`Vec` arenas + `StringTable`); no `graph.rs` mirror structs, no `seal` 1:1 translation.
  - Lowering-only sidecars (`exclusive_crates`, manifest source labels, gpio declarations, bus mode state) live in `LowerCx` and are dropped at seal.
  - Kahn topological sort over provider-before-consumer edges (`Binding.provider`), stable tie-break by source order; services after hardware; reserves carried separately. Verify order against old goldens.
  - Freeze diagnostics/warnings separately from `Board`; no spans in `Board`.

#### Emission (`l2/emit/`)

- **`writer.rs`**: `CodeWriter` over `fmt::Write` into one `String`: indentation, `line`, `block`, newline normalization, escaping helpers; hand-written JSON/TOML/CSV line helpers where needed. No `serde_json`, no `quote!`.
- **`rust.rs`**: writes `src/generated.rs`, `src/lib.rs`, `src/bin/main.rs`, `build.rs` directly in one linear pass:
  - `Context`, `Devices`, `Services`, macros (`device!`, `component!`, `service!`, `signal!`), runtime/logger setup, main entry (`blocking`/`embassy`), `AsyncMutex` wrapping, `Deferred` factories, service statics/storage/heap, logger filters.
  - Pin/peripheral moves by value: generated code destructures `Peripherals` (`let Peripherals { GPIO18, .. } = peripherals;`) and moves handles once; zero `unsafe`, zero `clone_unchecked()` in generated projects. (Early Phase 4 compile spike confirms this on every chip family; see risk R2.)
  - `build.rs` is minimal (`cargo:rustc-link-arg=-Tlinkall.x` and nothing else unless a compile case proves it required).
- **`templates.rs`**: renders driver/peripheral codegen templates from const schema data: resolves holes against the sealed board (bus handle, address expression/map, CS pin, pin wrappers by direction, mapped `type`/`expr` entries, derived names), emits constructor call, `.map_err(...)?` when fallible, `then` steps (awaits/fallible/rebind), deferred factory body, async `await` placement. No `syn`/`quote`/`prettyplease`; all interpolation goes directly into `CodeWriter`.
- **`manifest.rs`**: `Cargo.toml` written directly (package name normalization, edition, profiles, dependencies: `esp-hal` chip feature, runtime dependency path/published, service/driver crate deps with per-mode/exclusive feature sets, `espforge-drivers` feature mapping, `Cargo.extra.toml` handoff metadata, source path resolution). No `toml`/`toml_edit` in L2; base manifest is in-memory text.
- **`config.rs`**: `.cargo/config.toml`, `.cargo/esp-config.toml` (logger/ESP_LOG env), `rust-toolchain.toml`.
- **`diagram.rs`**: base `diagram.json`, `wokwi.toml`, `partitions.csv` (OTA layouts).
- **`deps.rs`**: pure dependency collection/merge from `Board` + schema + mode (`features`, `default_features`, `async_features`, `modes_are_exclusive`), `PeripheralDependencies` removed; Cargo source paths resolved later in L3? Relative `path` needs source dir; keep `Dependency` with path string in Board/schema and render base manifest in L3? Resolution: L2 returns dependency entries; `manifest.rs` accepts an optional source-dir string passed as data (no I/O) so L2 stays pure.
- **`mod.rs`**: one linear `generate(board, schema, opts, input) -> Result<GeneratedBase, EmitError>` that pushes the base files in fixed order. No `FilePlan`, `PlannedFile`, `BuildContext`, function pointers, or 8 wrapper functions. `GeneratedBase { artifacts: Vec<Artifact>, warnings }`; sorted deterministically. Concrete `EmitError` enum; internal invariant failures produce `E1301` diagnostic.
- **No `EmitPlan`/`EmitParts`**: emitter walks `board.nodes` once per file/section it needs, reading sealed node/binding data and schema recipes directly.
- **Emitter tests**: exact base file set per option combination (`wokwi` on/off, `<ota />` on/off, logger modes, blocking/embassy); output JSON/TOML validity (test-only parsers allowed); no `unsafe`/`clone_unchecked`/`EmitPlan`; compile representative generated projects; golden outputs.

### 3.7 `L3` — session, workspace I/O, build/new/doctor (module `l3/`)

- **`source.rs`**: `Source` discovery exactly as old: FILE / directory's single `.espf`/`.espf.txt` / embedded example / `--example`; `src/app.rs` then `app/rust/app.rs`; overlay file list (`OVERLAY_FILES`), root `esp-config.toml` alias, `chip/` tree with `keep-zig-source`; runtime source resolution (`--runtime-path` / `ESPFORGE_RUNTIME_PATH`, absolute dir validation); same error strings.
- **`substitutions.rs`**: reads `substitutions.env` beside the spec lazily (only when an `env:` value exists) + process env (env wins); feeds L1 `subst`; error codes/messages.
- **`drivers.rs`**: collect `drivers/*.kdl` beside the spec, parse via L1 external loader, collect used drivers/manifests, read/write `.espforge/drivers.lock`, verify digests, refusal on mismatch, lock `add`/`update`/`remove` support. Preserve legacy lock reading if old tests expect it; remove v1 migration scaffolding only if compatibility tests allow.
- **`overlays.rs`**: merge user overlay files over `GeneratedBase`:
  - direct overrides: `.cargo/*`, `rust-toolchain.toml`, `wokwi.toml`, `chip.json/wasm`, `chip/**`;
  - `Cargo.extra.toml` merged into generated `Cargo.toml` with `toml_edit` (the only TOML dependency), warnings when a managed key is changed, source path resolution relative to the spec;
  - `diagram.json` placeholders (`{{ board }}`, `{{ serialMonitor }}`, `{{ <id>.pin }}` etc.) filled from the board, same error/warning semantics;
  - `partitions.csv` precedence; `README.txt` content; stale optional output list (`diagram.json`, `partitions.csv`, `wokwi.toml`) pruning on write.
- **`prepare.rs`**: one shared `prepare(source, overrides, manifests)` used by `check`, `gen`, `build`: source -> substitutions -> parse -> external schema view -> options/overrides -> lower -> emit base + overlays. Returns `Prepared { summary, notes, warnings, generated, source }`; no duplicated check vs gen sequences.
- **`write.rs`**: write generated artifacts/assets into `out/` (default `build`), copy `src/app.rs`, `.espforge/source.espf.txt`, `README.txt`; prune stale optional outputs; compute SHA-256 per written file; concrete IO error enum; no `anyhow`.
- **`project.rs`**: public engine API: `check`, `generate`, `generate_from_example`, `new`, `Summary`, `Written`, `WrittenFile`, `CheckReport`, `ProjectError { User(String) | Diagnostics(Diagnostics) | Internal(String) | Io(...) }` with one exit-class mapping.
- **`build.rs` (module, not generated)**: run `cargo build` in out dir, release/target args; preflight and error interpretation for missing target/linker/toolchain (replacing generated `build.rs` `linker_be_nice`), preserve streaming output and exit classification.
- **`new.rs`**: example scaffolding logic: directory absent/empty check, write spec/app/diagram/`.gitignore`/`substitutions.env`, chip/runtime notes, same messages. Prompting stays in L4 (`cliclack`).
- **`doctor_engine.rs`**: checks host tools/targets/chips; returns structured rows; rendering/prompts in L4.
- **`espforge-pkg`**: move `old/espforge-pkg` behind the new core lock/manifest types:
  - local file, `.tar.gz`, pinned git `git+...#<rev>`, registry index exact version; cache under `.espforge` cache; SHA-256 lock entries; `add`, `add_spec`, `update`, `verify_cache`, `remove`; isolated network/archive crates; concrete `PkgError` (replace `Result<_, String>`); preserve offline `gen/check/build` (core never calls pkg except CLI `driver` commands).
- **L3 tests**: source discovery/overlay unit tests ported; check/gen write/prune/digest tests; lock and pkg tests including hostile archives; offline invariant test; no network in `gen/check/build`.

### 3.8 `L4` — CLI (crate `espforge`)

- **`main.rs`**: clap command tree and flags matching old help text (`after_help`, arg descriptions, conflicts, defaults), `--version`, no-command help/usage, exit code mapping.
- **`commands/`**: one thin adapter per command: `examples`, `new`, `check`, `gen`, `build`, `driver`, `doctor`. Commands call `espforge_core` (and `espforge_pkg` only in `driver`); they never parse `.espf`, read overlays, or write files themselves.
- **`report.rs`**: human terminal reports and error formatting, `note:`/`warning:` lines, check success line, next-step hints; uses L1 `diag_render`.
- **`json.rs`**: hand-written JSON envelope writer (small `Json` value/string-escape helper; no `serde_json` in production) producing schema-1 output: `check`, `gen`, `build`, `examples`, `doctor`, failures (`ok: false`, `error` or `diagnostics`), cancelled `new` envelope, `files` with digests, diagnostic labels/help/suggestions. Structural equality with copied fixture; `serde_json` is dev-only for fixture validation.
- **`failure.rs`**: maps `ProjectError`/`PkgError`/usage errors to exit codes and JSON error envelope; no logic.
- **L4 tests**: CLI transcript fixtures (human + JSON), usage-error shapes, exit classes, interactive `new` non-interactive flags, `driver` command paths.

### 3.9 Target leaves

- `crates/espforge-runtime`: port `old/espforge-runtime` preserving public API, feature gates (`embassy`, `wifi`, `http-client`, `https-client`, `ws-client`, `wss-client`, `ntp`, `ota`, `rmt`, `pcnt`, ...), storage patterns, `no_std` and clippy denies, host compile support. Remove dead `Wifi`/`NetworkInterface` and deduplicate `resolve_ipv4`, `parse_authority_url`, `open_tls`. Keep DST tests.
- `crates/espforge-drivers`: port existing modules/features/tags (`ssd1306`, `ili9341`, `scd4x`, `adxl345`, `ws2812`, ...) and manifests contract; keep DST tests.
- Generated Cargo dependency/feature mapping must match the new crate features; `--runtime-path` local path works.

### 3.10 Old reference map

| New area | Read in `old/` as reference |
|---|---|
| `l0/` | `old/espforge-ir/src/*` (types to flatten/replace, not copy), `old/architecture/internal/espforge-ir/*` |
| `l1/espf` | `old/espf/src/parser.rs`, `context.rs`, `diag.rs`, `old/espf/tests/properties.rs` |
| `l1/schema` & catalogue | `old/espforge-schema/src/*`, `manifests/*.kdl`, `chips.kdl`, `espf.schema.kdl`, `services.schema.kdl`, `peripherals.kdl` |
| `l2/lower` | `old/espforge-elements/src/*`, `old/espforge-schema/src/{check.rs,capability.rs}` |
| `l2/emit` | `old/espforge-emit/src/*`, `old/espforge-ir/src/*` |
| `l3/` | `old/espforge-core/src/*`, `old/espforge-emit/src/project.rs`, `old/espforge-diagnostics/*` |
| `espforge-pkg` | `old/espforge-pkg/src/*`, `old/espforge-pkg/tests/*` |
| CLI | `old/espforge/src/*`, `old/espforge/tests/*` |
| Runtime/drivers/examples | `old/espforge-runtime`, `old/espforge-drivers`, `old/espforge-examples`, `old/testing/*` |
| Contract docs | `old/README.md`, `old/docs/*`, `old/CHANGELOG.md` |

---

## 4. Phase overview

Phases are sequential unless marked parallel. Every phase ends with a gate; do not start the next phase's integration work until the gate passes.

| Phase | Name | Main output | Gate |
|---|---|---|---|
| 0 | Baseline, oracle, scaffold | Contract + compatibility harness + empty workspace + `xtask layers` | Harness captures old behaviour; layers check runs; `old/` clean |
| 1 | `L0` pure ingredients | Flat board model, IDs, masks, chips, options, diagnostics | Layout/invariant tests pass; no forbidden types/deps |
| 2 | `L1` formats + baked catalogue | ESPF scanner, KDL reader, template scanner, build-time tables, diag render | Corpus parse/template tests pass; zero runtime bundled KDL parse |
| 3 | `L2` lowering | Stack `Arbiter`, direct `Board` lowering, topo sort | Lowering parity vs old corpus; in-memory only |
| 4 | `L2` emission | Direct writer emitter, no quote/syn/EmitPlan/FilePlan | Emitted file set + generated compile cell pass; no unsafe |
| 5 | `L3` session I/O + `espforge-pkg` | check/gen/build/new/lock/overlays/doctor engine, package trust | Engine tests + pkg tests + offline invariant pass |
| 6 | `L4` CLI | Thin binary, JSON schema 1, transcripts | CLI transcript + JSON schema tests pass |
| 7 | Target leaves | New runtime/drivers crates cleanups | Host + target checks pass; generated cells compile |
| 8 | Full parity, examples, docs, hardening | All 34 examples, compile matrix, perf report, docs | Full compatibility report + final gates; cutover checklist |
| 9 (optional) | Automation/MCP stretch | Optional MCP/CLI automation over L3/L4 | Not required for cutover |

---

## 5. Detailed phases and work items

Each work item has an ID, a concrete deliverable, and a check. Keep items small enough to review and revert independently. Old reference paths are in section 3.10.

### Phase 0 — Baseline, compatibility oracle, scaffold

**Goal:** make the rewrite measurable and safe before replacing any behaviour. Freeze the old tree and build a repeatable comparison harness.

**Deliverables**
- `docs/rewrite/compatibility.md`: completed contract from section 2, including the list of intentional changes.
- Captured corpus and oracle scripts (`xtask compat` or `tools/compat/`): old binary run from a temp target directory, never mutating `old/`.
- New workspace skeleton at root with empty product crates and `xtask layers`/`xtask ci`.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P0.1 | Freeze `old/` | Add a rule/check that no script writes under `old/`; build the old oracle with `CARGO_TARGET_DIR=/tmp/espforge-old-target cargo build --locked --manifest-path old/Cargo.toml` (or run existing old binary from a temp copy). Verify `git diff -- old` empty after setup. |
| P0.2 | Extract contract | Copy `old/docs/001`-`003`, README, JSON schema fixture, diagnostic code table into `docs/rewrite/` notes; list exact examples, manifests, chips, runtime matrix, generated file set, CLI flags/exit codes, locked API names. |
| P0.3 | Build corpus | Scripts that run old for: all 34 examples (`check --format json`, `gen --format json`), every fixture manifest/peripheral, negative/compile_fail cases, CLI transcripts, JSON fixtures, and `check/gen/build` error cases. Store normalised expected results under `compat/expected/` (or generate from old on demand in the harness). |
| P0.4 | Semantic oracle | Define how generated projects are compared without byte goldens: path list equality, JSON/TOML/CSV structural equality, generated Rust compiles with the same app archetypes (`src/app.rs` blocking/embassy, deferred init, services, overrides), and API/feature checks. Record approved formatting differences. |
| P0.5 | Scaffold workspace | Create root `Cargo.toml` (edition 2024, version `0.9.7`, package `espforge` name preserved), five crates (`espforge-core`, `espforge-pkg`, `espforge`, `espforge-runtime`, `espforge-drivers`), `xtask`, `examples/`, `AGENTS.md` (version/workflow rules), `docs/`, `.gitignore` (`/target`). Empty crates compile. |
| P0.6 | Layer checker | Implement `xtask layers` scanning module paths/imports/manifests for section 3.3 rules + forbidden-crate list; add a `cargo test` wrapper test so `cargo test --workspace` enforces it. Add `xtask ci` skeleton (fmt, clippy, test, layers). |
| P0.7 | CI contract check | Confirm existing root `.github/workflows` commands still have targets: `cargo test --workspace`, package `espforge`, ignored test `golden_projects` path; keep workflows untouched and report any mismatch to the user. |

**Exit gate**
- `xtask layers` and `xtask ci` scaffold run; empty workspace builds.
- Compatibility corpus captured and runnable against old.
- `old/` unchanged; `.github/workflows/` unchanged; version `0.9.7`.

---

### Phase 1 — `L0` pure ingredients

**Goal:** define the shared flat vocabulary once and make it impossible to drift or bloat.

**Deliverables**
- `crates/espforge-core/src/l0/{lib,ids,pins,chip,board,options,diag,consts}.rs`.
- Layout/invariant tests.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P1.1 | `StringTable` + IDs | `StrId`, `NodeId`, `Span`, `Slice`; static bundled text + dynamic interning; intern/lookup/equality tests; deterministic ordering. |
| P1.2 | Pins/slots | `Pin`, `PinMask(u64)`, `SlotMask(u8)`, `PinUse`, `Direction`, `PinMode`, `PinTarget`, `PinLine`; bitmask helpers (`contains`, `insert`, iteration) with tests for pins 0..62. |
| P1.3 | `ChipDef` | Fixed-size `Copy` chip struct with all fields needed by lowering/emission; pin caps as masks; size assertion (`<= 64` bytes) and no heap fields. |
| P1.4 | `Board` arenas | `Board`, `Meta`, `Options`, `Node`, `Binding`, `Param`/`Scalar`, `PinEntry`, `SlotEntry`, `SlotValue`, `ReserveDecl`; slice/accessor helpers; `Options` fixed flags+enums; no `String`/`BTreeMap`/`Box` fields. |
| P1.5 | Diagnostics/errors | `DiagCode`, `Severity`, `Label`, `Fix`, `Edit`, `Diagnostic`, `Warning`; `ExitClass` mapping; layer error enums (`ParseError`, `LowerError`, `EmitError`, `ProjectError`, `PkgError`) declared with this crate. |
| P1.6 | Invariants + dump | Tests: no forbidden types in board/chip (source/type shape), deterministic `Board::dump_text`, `size_of` budgets, `StrId` stability; add `xtask layers` coverage for `l0`. |

**Exit gate**
- L0 unit tests + layout invariants pass.
- `xtask layers` reports zero violations for `l0`.
- No external dependencies used by `l0`.

---

### Phase 2 — `L1` formats, baked catalogue, diagnostics

**Goal:** read all inputs and know all definitions without any heavyweight parser or runtime bundled parsing.

**Deliverables**
- `l1/espf/{parse,subst}.rs`, `l1/kdl_read.rs`, `l1/template.rs`, `l1/{schema,chips,catalogue,driver_parse,examples,diag_render}.rs`.
- `crates/espforge-core/data/` authoring KDL files and `build.rs`/`build/` generator.
- Build-time generated const tables (`OUT_DIR/bundled.rs`).

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P2.1 | ESPF scanner | Hand-written byte scanner; flat `Ast`; all syntax/structure diagnostics `E0101`-`E0105` with old spans/order; port property tests and grammar edge cases (CRLF, multiline tags, block comments, quotes, trailing comments). |
| P2.2 | Substitution pass | Pure AST-level `env:NAME` resolution with lookup callback; original spans preserved; `E1201`-`E1203`; no nested `Object` model; tests for file/env precedence and single-pass rule. |
| P2.3 | KDL v2 reader | Own reader for all constructs used by bundled + external KDL; clear error type; hostile input tests; parser matches bundled files. |
| P2.4 | Template scanner | Validate `type`/`constructor`/`endpoint`/maps/steps/hole rules without `syn`; reject all old negative cases (unknown hole, repeated hole, missing bus device, wrong placement, `{address}` on wrong bus, turbofish, non-call constructor, v1 fields); tests ported. |
| P2.5 | Schema arena types | Const-friendly flat arenas/`IdxRange` definitions for elements, options, recipes, drivers, transports, peripherals, bindings, examples; `SchemaView` bundled + run-local external extension using the same types; lookups by `StrId`. |
| P2.6 | Chip generator | `build.rs` parses `data/chips.kdl` + queries `esp-metadata-generated`; emits `ChipDef` table; asserts agreement with esp-metadata; runtime has no esp-metadata dep. |
| P2.7 | Catalogue generator | `build.rs` parses all schema files + 18 manifests via pure scanner; emits const tables/string blob; deterministic output; runtime never parses bundled KDL. Copy/clean authoring data from old reference (old untouched). |
| P2.8 | External manifest loader | Runtime `.kdl` parser produces `DriverDef`/`PeripheralDef` into run-local arenas; full old validation (v1 rejection, example required, compose, transports, deps, semver overlap helper); error messages/spans parity. |
| P2.9 | Example embedding | Root `examples/` tree + metadata scanner at build time; const `Example` catalogue with embedded files; no `include_dir`/`toml`. Port `find`/`resolve_name`/catalogue tests. |
| P2.10 | Diagnostic renderer | Terminal snippet renderer with old formatting; color/`NO_COLOR`; multi-file labels; golden transcript tests. |
| P2.11 | L1 gate tests | All schema/manifest examples parse; property tests; startup benchmark shows no bundled KDL parse; dependency scan confirms no `winnow`/`kdl`/`syn` etc. |

**Exit gate**
- Every old schema example fragment, manifest example fragment, hostile KDL/property case, and template negative test passes.
- Generated tables are byte-identical across two build-script runs.
- `l1` modules pass `xtask layers`; production dependencies match the budget.

---

### Phase 3 — `L2` lowering engine

**Goal:** turn parsed source + schema into a sealed flat `Board` in memory with diagnostic parity.

**Deliverables**
- `l2/{arbiter,core,dispatch,validate,seal}.rs`, `l2/peripherals/*`, `l2/devices/*`, `l2/services/*`.
- Lowering test suite + old-parity fixtures.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P3.1 | `Arbiter` | Fixed stack struct with pin/peripheral/slot/hold masks and packed owner info; checkpoint/rollback copy; unit tests for claim/release/rollback/conflict messages; no heap per claim. |
| P3.2 | Core/options lowering | `# espforge` parse into `Meta`/`Options`; CLI overrides (`--chip`, `--runtime`, `--name`, `--console`, `--option`) with notes; derived options; requires/groups/chip compat/console errors `E0201`..`E0317`; debug/error parity. |
| P3.3 | Dispatch | Single exhaustive match + recipe doors; section membership check; unknown-tag diagnostics with known list; per-element transaction rollback; reserved-id checks. |
| P3.4 | Peripherals | `gpio`, `i2c`, `spi`, `uart`, `ledc`, `pcnt`, `rmt`, `wifi`, `reserve` + peripheral recipe interpreter; chip gates, pin caps, id families, frequency/range diagnostics, holds (UART0/USB/FLASH/TIMG0/interrupt), slot pools, reserve silicon/pins. |
| P3.5 | Devices | `led`/`button` pin recipe; driver recipe for i2c/spi/uart/none; attribute coercion all kinds incl list (`+=`); defaults/required; pin directions/open-drain; compose expansion; multi-transport selection + bus attr union; maps; deferred/async step rules; dependency feature resolution per bus mode/exclusive crate. |
| P3.6 | Services | `wifi_station` + service recipe interpreter; network capability refs; embassy-only; buffer mins/ranges; heap/storage/const fields/config/args; insecure warning; reserved ids. |
| P3.7 | Cross-checks | Pin/wiring/direction/peripheral/address uniqueness (`E0701`-`E0709`), bus/gpio declaration check, bus mode conflict (`E0909`), exclusive driver mode conflict (`E0911`), dependency source/semver conflict (`E0914`), reserved/duplicate ids (`E0317`, `E0623`/`E0807`/`E0908`), unknown refs/capabilities (`E0901`/`E0902`/`E0526`/`E0801`). Preserve diagnostic order and early-stop phases pinned by the corpus. |
| P3.8 | Seal + sort | Direct `Board` build (no mirror graph); Kahn topo sort stable; reserves; drop spans/sidecars; board dump; no spans in `Board`. Verify sort order matches old generated node order. |
| P3.9 | Lowering tests | Port `old/espforge-elements/src/lower/tests/*`, `espforge-schema` check tests, `manifests.rs`; add parity test runner over corpus comparing Board dump, diagnostics code/span/message/help/order; property tests for pin/slot arbitration. |

**Exit gate**
- Lowering corpus parity passes for all examples, fixtures, and negative cases.
- `l2` has no `std::fs`/`process`/`env`/`net` and no forbidden crates (`xtask layers`).
- No mirror structs remain between AST and `Board`.

---

### Phase 4 — `L2` emission (direct writer)

**Goal:** write every generated file directly from sealed board + schema, with no token AST round-trip and no plan/function-pointer dispatch.

**Deliverables**
- `l2/emit/{writer,rust,templates,manifest,config,diagram,deps,mod}.rs`.
- Emitter tests + first generated-project compile cells + new goldens.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P4.0 | Peripheral-move compile spike | Confirm the required generated pattern for moving `esp_hal::Peripherals` handles by value works for blocking+embassy and for I2C/SPI/UART/RMT/LEDC/PCNT/WiFi on representative chips (e.g. esp32c3, esp32s3, esp32c6, esp32, esp32h2). Record the exact pattern in `docs/rewrite/peripheral-moves.md`. If a chip API blocks a pure destructure, define the minimal runtime helper before writing the full emitter. |
| P4.1 | `CodeWriter` | Indentation/block writer over `fmt::Write`; JSON/TOML/CSV escape/line helpers; snapshot/formatting tests; deterministic newline/ending. |
| P4.2 | Rust file emitter | `src/generated.rs`, `src/lib.rs`, `src/bin/main.rs`, `build.rs` written directly: Context/Devices/Services, macros, logger, delay, main (blocking/embassy), bus handles/storage, device fields/factories, async mutexes, service statics/storage/config/heap. No `quote!`/`syn`/`prettyplease`; `build.rs` trimmed to linker line. |
| P4.3 | Template renderer | Render const driver/peripheral templates from board data: hole resolution, pin wrapper selection, address maps/exprs, `.map_err`/`then`/awaits/fallible/rebind, deferred body. Compile tests for representative drivers (ssd1306, sht31, ili9341, scd4x, hx711, rmt_tx, pwm_led, rotary_encoder, wifi/ntp). |
| P4.4 | Cargo manifest writer | Write `Cargo.toml` directly: crate name, edition, profiles, chip feature, runtime path/published, driver deps per mode/exclusive features, `espforge-drivers` features, source-dir relative path resolution passed as pure data. No `toml`/`toml_edit` in L2. |
| P4.5 | Config/toolchain/build.rs | `.cargo/config.toml`, `.cargo/esp-config.toml` (ESP_LOG/logger env), `rust-toolchain.toml`; trimmed `build.rs`. |
| P4.6 | Simulator/partitions | `diagram.json` base, `wokwi.toml`, `partitions.csv` for OTA layouts; placeholder material handed to L3 overlay. |
| P4.7 | Linear generate | `generate(...) -> GeneratedBase` linear file list (no `FilePlan`/`BuildContext`/fn pointers); sorted artifacts; concrete `EmitError` + `E1301` internal diagnostics; optional-file conditions (`wokwi`, `ota`) directly in code. |
| P4.8 | Emitter tests + goldens | Exact file set per option cell; test-only parse checks for JSON/TOML; scan generated Rust for `unsafe`/`clone_unchecked`; compile cells for empty project, blink, i2c_multi, uart, spi; regenerate new goldens and approve them once under `tests/golden/`; record old-vs-new diffs in the compatibility report. |

**Exit gate**
- Base file set matches old for all option combinations.
- Representative generated projects compile with blocking and embassy.
- No `quote`/`syn`/`prettyplease`/`EmitPlan`/`EmitParts`/`FilePlan` in `espforge-core`.
- Generated Rust has zero `unsafe`/`clone_unchecked`.

---

### Phase 5 — `L3` session/workspace I/O + `espforge-pkg`

**Goal:** restore all filesystem/process behaviour and package trust on top of the in-memory engine, with one shared preparation path.

**Deliverables**
- `l3/{source,substitutions,drivers,overlays,prepare,write,project,build,new,doctor_engine}.rs`.
- `crates/espforge-pkg` implementation and tests.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P5.1 | Source discovery | Port `old/espforge-core/src/source.rs` tests and behaviour: file/dir/example resolution, app.rs fallback, overlays list + `esp-config.toml` alias + `chip/` tree, runtime path checks; exact error messages. |
| P5.2 | Substitutions I/O | Read `substitutions.env` lazily + process env; feed L1; error/warning parity; tests from `old/espforge-core/src/substitutions.rs` and pipeline tests. |
| P5.3 | Drivers + lock | Collect/parse local `drivers/*.kdl`; used-driver calculation; `.espforge/drivers.lock` read/write/verify; mismatch refusal; legacy lock handling; tests ported from `old/espforge-core/src/drivers.rs`. |
| P5.4 | Overlays | Apply overlay files over `GeneratedBase`: direct overrides, `Cargo.extra.toml` merge via `toml_edit` with managed-key warnings, diagram placeholder expansion, partitions precedence, binary assets, README; port `old/espforge-emit/src/codegen/overlay.rs` and `project.rs` tests. |
| P5.5 | Shared prepare | One `prepare()` used by check/gen/build; no duplicated sequences; notes/warnings; summary; `generate`, `check`, `generate_source` aliases removed unless needed for API compatibility. |
| P5.6 | Write + digest | Write artifacts/assets; copy `src/app.rs`; `.espforge/source.espf.txt`; prune stale optional outputs; SHA-256 list; IO error enum; tests for overwrite/prune/read-only failures. |
| P5.7 | Project API + errors | `ProjectError` concrete enum, exit classes; `CheckReport`, `Written`, `WrittenFile`, `Summary`; internal vs user error separation; no `anyhow`/downcast. |
| P5.8 | Build engine | `cargo build` wrapper with release/target args; preflight/interpretation for missing target/linker/toolchain replacing generated `linker_be_nice`; streaming and exit codes; tests with fake cargo where needed + real compile cell. |
| P5.9 | New engine | Scaffold from example: dir validation, files, `.gitignore`, `substitutions.env`, notes; port `old/espforge/src/commands/new.rs` logic tests (prompts remain L4). |
| P5.10 | Doctor engine | Host/toolchain/chip readiness rows; port `old/espforge/src/commands/doctor.rs` checks; structured output ready for L4. |
| P5.11 | `espforge-pkg` | Port fetch/add/update/verify/remove with cache/sha256/tar.gz/git/registry; concrete `PkgError`; hostile archive/checksum tests; no network calls from core; dependency guard verifies only pkg links `ureq`/`flate2`/`tar`. |

**Exit gate**
- L3 unit/port tests pass; check/gen/build work end-to-end in memory + scratch dirs.
- Offline test proves `check`/`gen`/`build` never touch the network.
- Only `espforge-pkg` links network/archive crates; only `driver` command calls pkg.
- `l3` may use I/O; `L0`-`L2` still have none.

---

### Phase 6 — `L4` CLI

**Goal:** restore the exact command-line surface as a thin adapter.

**Deliverables**
- `crates/espforge/src/{main,report,json,failure}.rs`, `commands/*`.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P6.1 | Clap surface | Commands/subcommands/flags/help text/after-help/conflicts/defaults matching old; no-command help/usage; `--version` `0.9.7`. |
| P6.2 | Command adapters | `examples`, `new` (incl. cliclack prompts and non-interactive flag path), `check`, `gen`, `build`, `driver`, `doctor`; thin calls into core/pkg; overrides/notes; human reports + next steps. |
| P6.3 | JSON writer + envelopes | Hand-written JSON writer (escape/format) and schema-1 envelopes matching old keys/types; diagnostic labels/help/suggestions; files digests; failure/cancelled envelopes; pretty output shape. |
| P6.4 | Failure/exit mapping | Usage vs user diagnostics vs internal/IO -> exit 0/1/2; one-line `❌` messages; JSON error vs diagnostics selection. |
| P6.5 | Transcript + schema tests | Port CLI transcript tests and JSON fixture checks; `serde_json` dev-only; exact structural comparison against copied schema-1 fixture; interactive prompt tests via scripted input if existing tests do this. |

**Exit gate**
- CLI transcript corpus passes.
- JSON output validates against schema-1 fixture for every command and failure class.
- `espforge` crate has no compiler logic; layers test passes for CLI imports.

---

### Phase 7 — Target leaves (`espforge-runtime`, `espforge-drivers`)

**Goal:** migrate target crates and remove dead/duplicate runtime code without breaking generated projects.

**Deliverables**
- `crates/espforge-runtime`, `crates/espforge-drivers`, updated emitted feature/path mapping, DST tests.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P7.1 | Runtime port | Copy/refactor reference runtime into new crate; preserve public API, storage types (`*_in` constructors), feature gates, `no_std`/clippy denies, host compilation; port unit/DST tests. |
| P7.2 | Runtime cleanup | Remove dead `Wifi`/`NetworkInterface` after caller audit; deduplicate `resolve_ipv4`, `parse_authority_url`, extract `open_tls`; keep errors/behaviour; add/adjust tests. |
| P7.3 | Driver port | Port modules/features/tags and manifest expectations; DST tests; verify every bundled manifest `feature`/`type`/`constructor` path resolves against new crates. |
| P7.4 | Feature wiring | Emitter-generated Cargo features/paths match new runtime/drivers; `--runtime-path` and `ESPFORGE_RUNTIME_PATH` work; compile generated projects against local path and published-style config. |
| P7.5 | Target checks | Port `just check-target` commands (riscv32imc/esp32c3, riscv32imac/esp32c6, blocking+embassy), plus drivers crate; run host workspace tests. |

**Exit gate**
- Runtime/drivers host tests and DST pass.
- Target checks pass for the old chip matrix (blocking/embassy).
- Representative generated projects compile against new target crates.

---

### Phase 8 — Full parity, examples, performance, docs, cutover

**Goal:** prove the rewrite against the whole corpus and ship it cleanly.

**Deliverables**
- Root `examples/` complete; compatibility report; performance measurements; rewritten README/docs; final gates; cutover checklist.

**Work items**

| ID | Work item | Deliverable / check |
|---|---|---|
| P8.1 | Examples migration | Copy all 34 examples from old reference into root `examples/` (spec, app, diagram, metadata, chip assets); remove outdated `# components` appendix from helloworld; verify keys/categories/titles/chips/runtimes/files match old; `espforge examples --format json` parity. |
| P8.2 | Full compatibility sweep | Run old oracle vs new over every example × supported chips/runtimes, external fixture drivers/peripherals, all negative cases, CLI transcripts, JSON cases. Triage every diff into: formatting-only (approved), bug in new (fix), intentional change (document). |
| P8.3 | Full compile matrix | Compile generated projects for all examples where practical plus archetype cells across chip families (RISC-V/Xtensa), blocking/embassy, boot/deferred, services, OTA, devices, compose, multi-transport. Fix any emitter/template/runtime issues. |
| P8.4 | Performance + quality measurements | Measure old vs new `check`/`gen` wall time and startup on a fixed corpus (e.g. helloworld, blink, i2c_multi, wifi_station × 20 runs); report medians only (no unmeasured speed claims). Record generated project size/feature correctness. Report line-count reduction. |
| P8.5 | Documentation rewrite | Update `README.md`, `docs/001`-`003` to new paths/architecture; add `docs/rewrite/architecture.md` (L0-L4 map, dependency rules, data model, how to add a peripheral/driver); keep user-facing instructions accurate; update `CHANGELOG.md` with rewrite note (no version bump); root `AGENTS.md` rules. |
| P8.6 | Hardening checks | Run `xtask ci`: fmt, clippy `-D warnings`, workspace tests, layer checks, dead-code/panic-budget/emit-invariant checks ported where meaningful, ignored compile cells; ensure no TODO/unimplemented/dbg macros; ensure `old/` clean and workflows untouched. |
| P8.7 | Cutover checklist | Confirm section 9 checklist; tag/PR summary lists intentional changes; `old/` remains untouched as reference (final removal/archival is a separate user decision). |

**Exit gate**
- Full compatibility report has no unexplained failures.
- All hard success criteria in section 1 are met and measured.
- `cargo xtask ci` green; docs updated; old/workflows/version constraints respected.

---

### Phase 9 — Optional stretch (post-cutover)

- `espforge mcp` (or equivalent automation surface) as a thin L4 adapter over the L3 engine and schema-1 JSON shapes.
- Optional removal of `annotate-snippets` if the hand renderer is complete and transcript-parity tests pass.
- Optional additional layers split into crates only if a layer's production code exceeds ~2-3k lines and a real external consumer appears. Do not split preemptively.

---

## 6. Verification and compatibility harness

### 6.1 Corpus

- **Inputs:** 34 examples, 18 bundled manifests, external fixtures (`old/testing/fixtures/...`), all schema `example` fragments, synthetic edge cases.
- **Chips/runtimes:** like `old/CHANGELOG`/example metadata: chips with supported tables and each example's `chips` list; blocking and embassy where valid; `--chip` overrides tested on one example per architecture.
- **Negative cases:** old compile_fail/diagnostic tests, malformed ESPF, malformed/unknown/v1 KDL, template rejections, conflict codes, option errors, substitution errors, package checksum/tamper cases.
- **CLI cases:** help/usage, check/gen/build overrides, notes/warnings, JSON success/failure, examples/new/driver/doctor shapes.

### 6.2 Comparison layers

1. **In-memory lowering parity:** compare old vs new: diagnostics (code, severity, message, label spans/text, help, suggestions, order), warnings, and a canonical board/plan dump. Old run through its public APIs or CLI; no edits to old.
2. **Generation parity:** file path sets and content semantics. Formatting differences in generated Rust are reviewed once; JSON/TOML/CSV outputs compared structurally where possible.
3. **Compile parity:** generated projects from both implementations compile with the same app archetypes (blocking, embassy, deferred init, services, extra dependencies, overlays).
4. **CLI/JSON parity:** transcripts and schema-1 envelopes; stable hash fields checked for shape, not exact generated-content digest when formatting differs.
5. **Behavioural runtime tests:** host DST tests for runtime/drivers; target checks; optional Wokwi/pytest hardware tests remain manual (port/keep under `testing/` if useful, not part of host CI).

### 6.3 Golden policy

- Old byte goldens are reference-only, not pass criteria.
- New goldens are generated once in Phase 4/8 after semantic review and committed under `crates/espforge-core/tests/golden/` (and CLI transcripts under `crates/espforge/tests/`). Any change after that needs an explicit diff review.

---

## 7. Quality gates and commands

Use these gates at each phase (adjust names to the final layout):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask layers
cargo xtask ci                     # fmt + clippy + tests + layers + fixtures
cargo xtask compat                 # old-vs-new corpus report
cargo test -p espforge --test golden_projects -- --ignored   # compile matrix (workflow-compatible name)
```

Target checks for target leaves (port from `old/justfile`):

```sh
cargo check -p espforge-runtime -p espforge-drivers --target riscv32imc-unknown-none-elf -F esp-hal/esp32c3 ...
cargo check -p espforge-runtime -p espforge-drivers --target riscv32imac-unknown-none-elf -F esp-hal/esp32c6 ...
# plus embassy variants and Xtensa representative check when toolchain available
```

Keep fast checks dependency-free/in-memory; keep generated-project compiles in the ignored/slow suite and run representative cells at every phase gate.

---

## 8. Risks and mitigations

| ID | Risk | Mitigation |
|---|---|---|
| R1 | Direct emitter formatting causes goldens/compile regressions | Semantic oracle + compile archetypes; approve new goldens once; run compile cells from Phase 4 onward. |
| R2 | Moving `Peripherals` by value does not fit every esp-hal type/chip | P4.0 spike before full emitter; compile cells per chip family; add minimal runtime helper in target leaf if needed, never `unsafe`/`clone_unchecked` in generated code. |
| R3 | Own KDL parser differs from `kdl` v6 on edge cases | Corpus over all bundled/external/fixture manifests + hostile/property tests; keep diagnostic parity; reject v1 fields exactly. |
| R4 | Template validation without `syn` misses malformed Rust | Closed hole/brace/shape scanner + all old negative cases + generated compile matrix; rustc remains final validator. |
| R5 | Diagnostic ordering/messages drift | Capture old corpus in Phase 0; compare code/span/message/order in every lowering/CLI gate; preserve early-stop phases. |
| R6 | Layer leakage during migration | `xtask layers` in `cargo test --workspace` and `xtask ci`; dependency budget test fails on forbidden crates or I/O imports. |
| R7 | Build-time generated const tables diverge from esp-metadata / authoring KDL | Build-time assertions (chips agree with esp-metadata), deterministic generation test, catalogue count/name checks vs old. |
| R8 | Network/archive crates leak into core/CLI | Only `espforge-pkg` allows `ureq`/`flate2`/`tar`; only `driver` command calls pkg; offline test. |
| R9 | New crate/package layout breaks existing CI/release assumptions | Keep package name `espforge`, version `0.9.7`, ignored test `golden_projects`, dist config; never edit `.github/workflows`; verify commands from old workflow resolve. |
| R10 | Old tree accidentally modified by oracle runs/builds | Run oracle with temp `CARGO_TARGET_DIR` or a temp copy; `--locked` and no writes; final check `git diff -- old` empty. |
| R11 | Overlays (`Cargo.extra.toml`) subtle merge differences | Keep `toml_edit` in L3 only; port all overlay tests and managed-key warning behaviour; compare generated manifests structurally. |
| R12 | Scope creep / new features during rewrite | No new features by default; record any discovery as follow-up, not part of rewrite. |

---

## 9. Definition of done and cutover checklist

The rewrite is complete when all of these are true:

- [x] New workspace at root builds with five product crates + `xtask`; old crates are no longer used by the build.
- [x] `cargo xtask layers` and `cargo xtask ci` pass.
- [x] No forbidden production dependencies (`syn`, `quote`, `proc-macro2`, `prettyplease`, `winnow`, `kdl`, `toml` (only `toml_edit` in L3), `linkme`, `anyhow`, `serde`/`serde_json` production, `include_dir`).
- [x] `L0`-`L2` contain no `std::fs`/`process`/`env`/`net`, no duplicate mirror IR, no `Box<dyn>`/`linkme`/`FilePlan`/`EmitPlan`.
- [x] Bundled schemas/chips/manifests are const tables generated at build time; runtime never parses bundled KDL; measured check/gen startup recorded.
- [x] All 34 examples, 18 manifests, external fixtures, negative corpus, CLI transcripts, and schema-1 JSON fixtures pass compatibility checks.
- [x] Generated projects compile across supported chip/runtime cells; no `unsafe`/`clone_unchecked` in generated Rust; trimmed `build.rs`. (33 cells compiled; 28 `esp32s3` cells skipped on this host because the Xtensa target is not installed. See `docs/rewrite/cutover.md` section 3.)
- [x] Runtime/drivers host + target checks pass; dead/duplicate helpers removed and documented.
- [x] Performance and line-count measurements recorded (no unmeasured claims).
- [x] README, docs 001-003, architecture docs, CHANGELOG note, root `AGENTS.md` updated.
- [x] Version remains `0.9.7`; `.github/workflows/` untouched; `old/` byte-identical (`git diff -- old` empty).
- [x] Compatibility report lists every intentional difference (formatting, trimmed `build.rs`, removed dead runtime APIs, error-type changes) with rationale.

---

## 10. Out of scope / follow-ups

- New devices/peripherals/services or new `.espf`/manifest features.
- Removing `old/` itself: it stays untouched as the frozen reference; deletion/archival is a separate user decision after cutover.
- Interactive GUI/editor and command/undo systems.
- MCP/automation server (optional Phase 9).
- Replacing `annotate-snippets` or `toml_edit` unless later evidence shows a clear win.
