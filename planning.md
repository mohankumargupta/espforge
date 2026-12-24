# espforge planning notes

## What you are working towards

`espforge` is a small compiler that turns a declarative `.espf.txt` file into a
working `no_std` Rust firmware crate for an ESP32-C3.

The pipeline is three stages inside `espforge-core`:

1. **`parse` -> `RawProject`** (done): syntax only. Lossless spans, duplicate
   keys preserved, no semantic checks. Diagnostic codes `E0101`–`E0106`.
2. **`resolve` -> `ResolveOutcome { project: ResolvedProject, warnings, notes }`**
   (empty stub): consumes `RawProject` + chip/schema data (planned KDL) +
   explicit `EnvSource`. Validates tags, types, `$id` references, silicon
   rules, GPIO conflicts. Resolves `env:NAME`. Output is pure hardware/config
   meaning, with no `esp-hal` or `espforge-runtime` symbols.
3. **`emit` -> generated crate** (empty stub): takes only `&ResolvedProject`,
   copies `src/app.rs`, and writes `Cargo.toml`, `.cargo/config.toml`,
   `src/lib.rs`, `src/generated.rs`, `src/bin/main.rs`. Templates come from the
   `esp-generate/` baselines, not from the `esp-generate` tool.

`roughplan.md` says the same thing at a high level, with two open choices:
where templates live, and whether to use `minijinja2`.

---

## Current state (verified)

- Stage 1 parser, AST, `diagnostic` module, `source` helpers: implemented.
- Tests exist: `stage1.rs`, `properties.rs`, `snapshots.rs`, `conformance.rs`.
- Workspace lints and `clippy.toml` guardrails: already added.
- `resolve.rs` and `emit.rs`: doc comments only.
- `examples/` has six projects, each with `example.espf.txt` and `src/app.rs`.
- `esp-generate/` has four baseline crates: `minimal`, `embassy`, `wifi`, `max`.
- No `.kdl` files exist anywhere in the repo.
- `docs/001-catalogue-tags-espf.md` is `todo!()`.

---

## Inconsistencies

### 1. `roughplan.md` vs the repo

| Plan says | Repo says |
|---|---|
| `blink.espf.txt` | Actual files are `examples/.../example.espf.txt`; there is no `blink.espf.txt`. |
| `emit (eg. main,generated.rs)` | Emit must also produce `Cargo.toml`, `.cargo/config.toml`, `lib.rs`, and copy `app.rs` (see journey doc). |
| "maybe use templating like minijinja2" | `docs/099-architectural-invariants.md` limits `espforge-core` to `winnow`, `annotate-snippets`, `kdl` and forbids unapproved deps. `minijinja2` is an unapproved heavy dependency for an 8 GB Pi. |
| "choose template from esp-generate directory" | `esp-generate/` contains complete crates, not template files. `templates/` does not exist yet. |
| Only names `RawProject`, `ResolvedProject`, `emit` | Missing `Diagnostic`, `ResolveOutcome`, `EnvSource`, `EmittedFile`, `ChipId`, `Runtime`, etc. |

Decision needed: use plain string builders / `include_str!` template files in
`espforge-core`, or approve `minijinja`. The existing invariants point to no
template engine.

### 2. File names for chip/schema data

- `prompts/002-kdl-usage.txt` says `chips.kdl` and `core.schema.kdl`.
- `docs/099-journey-from-espf-to-generated.md` says `chips.kdl` and `schema.kdl`.
- `docs/099-architectural-invariants.md` says `kdl` is allowed but it is not in
  `crates/espforge-core/Cargo.toml` yet.
- No KDL files exist.

Pick one name (`core.schema.kdl`) and one location, then add `kdl` to
`Cargo.toml`.

### 3. GPIO syntax (resolved)

Rule: GPIOs are always named directly as `gpioN` (for example `gpio6`).
- GPIO attributes only accept `gpioN` names. Bare numbers and `$` references to
  GPIOs are not valid.
- `$` references are only for buses, devices, and services.
- A `<gpio id="gpioN" ... />` element is optional and only declares the GPIO's
  direction and options.

This rule is now applied to the format doc, journey doc, schema prompt, and
all tests.

### 4. Peripheral attribute inconsistencies in examples

- `examples/06.Displays/ssd1306/example.espf.txt` has
  `<i2c id="i2c0" bus="i2c0" ... />`. `bus` is not in the format doc or schema.
  `prompts/002-kdl-usage.txt` already flags this as "reconcile".
- All GPIO attributes now use `gpioN` names and `kind="gpio"` everywhere.
- Frequency units vary: `400kHz`, `40000kHz`, `40MHz`, default `1MHz`.
  Need one accepted grammar (for example integer + `kHz`/`MHz`) and one
  canonical default.
- `ssh` example has `size="128x64"`; no schema entry exists for `ssd1306`.

### 5. `core.schema.kdl` scope is incomplete

`prompts/002-kdl-usage.txt` says "10 tags" in `# peripherals`, but only shows
`i2c`, `spi`, `uart` (and omits `gpio`, `wifi`, `reserve`). The format doc
lists `gpio`, `i2c`, `spi`, `uart`, `wifi`. The `http_client` example also uses
`<wifi id="radio" />`, `<wifi_station>`, and `<http_client>`, which have no
schema definition anywhere.

`docs/001-espf-format.md` says `# espforge` can contain `<console>`, `<ota>`,
`<logger>`, `<options>`, but the schema prompt only defines `<console>`.

### 6. Generated API does not match `examples/*/src/app.rs`

The example apps already use an `espforge` runtime API that is not specified or
emitted because `emit.rs` is empty:

- `blink`: `let logger = ctx.logger;` and `ctx.delay.delay_ms(1000);` —
  moving `Logger` and `Delay` out of `&mut Context` requires them to be `Copy`
  or the app must borrow them.
- `ssd1306`: `let delay = ctx.delay;` has the same move problem.
- `http_client` and `blink_async` receive `ctx: &'static Context` (shared), but
  `device!` / `service!` must return mutable access to devices/services.
  The journey doc defines `device!` as `&mut $ctx.devices.$name`, which cannot
  work through `&'static Context`.
- `blink_async`: `let mut led = device!(ctx, red_led);` expected `Toggle` on a
  mutable handle. The macro surface differs between blocking and embassy.
- `blink` has a `Logger` and `Delay`, `minimal` has `Context` too, but the
  esp-generate baseline has no `Context`, `Logger`, `Delay`, or macros.
  So either emit these into `lib.rs` (journey doc) or create an
  `espforge-runtime` crate. This choice affects `emit` only.

### 7. Runtime / console defaults differ

- `esp-generate/minimal/src/bin/main.rs` uses `esp_log::init_usb!` (USB-Serial-JTAG).
- `docs/099-journey` emits `esp_log::init_uart!(peripherals)` and says
  `Console::Uart` is the default, and Stage 2 reserves `UART0`.
- `prompts/002-kdl-usage.txt` sets `console` default to `uart`, choices `uart`
  and `jtag-serial`.

Pick the default console and align the schema, journey doc, and emitted
`main.rs`.

### 8. Diagnostic codes are only Stage 1

- `DiagnosticCode` has only `E0101`–`E0106`.
- `docs/001-espf-format.md` references `E0201`, `E0311`–`E0316`, etc.
- `docs/099-journey` references `E0609` and warning `W0520`.
- `docs/001-catalogue-tags-espf.md` is `todo!()`.

Stage 2 needs its codes defined and documented before implementation so codes
do not drift.

### 9. Stale docs and guardrails

- `guardrails.md` describes `Diagnostic` still living in `parse/diagnostic.rs`
  and lists three indexing spots in `parser.rs`. Both are already fixed: the
  module is `crate::diagnostic` with a `DiagnosticCode` enum, and slicing goes
  through `crate::source`.
- `guardrails.md` proposes expanding `AGENTS.md`; current `AGENTS.md` only has
  environment rules.
- `docs/001-espf-format.md` refers to `espf.ebnf` and `format.espf.txt` at the
  repo root. Neither exists.
- `docs/001-espf-format.md` points to `../README.md` for `substitutions.env`
  rules and git-ignore guidance. `README.md` is empty.
- `prompts/001-blink-part1.txt`, `prompts/001-blink-part1-freebuff.txt`, and
  `prompts/freebuff/001-blink-part1.txt` are near-duplicates. Keep one.
- Generated/example `app.rs` files use `#[allow(unused_variables)]`, but the
  workspace policy forbids `#[allow]` and requires `#[expect(..., reason)]`.

### 10. Small parser/doc checks

- Parser currently accepts `#services` (zero hspace). That matches the EBNF in
  the format doc, but the prose says "`#`, optional spaces or tabs" — okay, just
  keep tests and docs aligned.
- `SectionBuilder` accepts unknown sections during the line loop and only
  reports them in `finish`. That means a later E0101 can mask an earlier E0105.
  Docs say syntax errors stop at the first syntax error and structure errors
  are collected; this ordering should be stated explicitly.

---

## Concrete next step

**Lock the shared vocabulary before writing Stage 2.** Do not start
`resolve.rs` until the schema and examples agree.

1. Decide one frequency grammar and remove the `bus="i2c0"` attribute from the
   `i2c` example (or add it to the schema).
2. Rename the schema file to `core.schema.kdl`, create `chips.kdl` (start with
   `esp32c3` GPIO count, flash range, input-only and strapping GPIOs) and
   `core.schema.kdl` covering all tags used by the six examples. Fill in
   `docs/001-catalogue-tags-espf.md` from the same data.
3. Add `kdl = { version = "6.7", default-features = false, features = ["span"] }`
   to `espforge-core` and write a cheap loader test that parses the KDL files
   and checks every element/attribute in `examples/**/*.espf.txt` exists in the
   schema.
4. Then start `resolve.rs` with `ResolvedProject`, domain types (`ChipId`,
   `Runtime`, `Gpio`, `FrequencyHz`), `EnvSource`, and the Stage 2
   `DiagnosticCode` variants for schema/value errors.

Exit criteria for this step: every example's tag/attribute names and value
shapes match the catalogue, the format doc and prompts agree, and a schema
loader test passes. `emit.rs` stays empty until that is true.

After that, the next milestone is `resolve` for `minimal` + `blink` only,
producing `ResolvedProject` with no Rust symbols, followed by `emit` matching
`esp-generate/minimal` and `esp-generate/embassy`.
