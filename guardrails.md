Your codebase already has several strong habits in place—stage stubs (`parse`, `resolve`, `emit`), `proptest`, `insta` snapshots, conformance tests, and strict `esp-generate` target baselines (`mem_forget`, `large_stack_frames`, `stack-size-threshold = 1024`).

However, right now **none of the architectural invariants from `prompts/001-blink-part1.txt` or `docs/001-espf-format.md` are mechanically enforced** in `Cargo.toml`, `clippy.toml`, or `AGENTS.md`. As you move into Stage 2 (`resolve.rs`) and Stage 3 (`emit.rs`), AI agents left without hard guardrails tend to leak strings across stages, introduce non-determinism via `HashMap`, slap `#[allow(...)]` on warnings, pull in heavy dependencies (painful on an 8GB RPi 4), and sneak in `.unwrap()` or unchecked indexing.

Below is a concrete, layered guardrail system tailored specifically to **espforge**.

---

### 1. Workspace Lint Rules (`Cargo.toml` + `crates/espforge-core/Cargo.toml`)

Put lints in `[workspace.lints]` at the root `Cargo.toml` (leaving standalone `esp-generate/*` crates unaffected) and inherit them in `crates/espforge-core/Cargo.toml` (and any future `espforge-cli` crate) with `[lints] workspace = true`.

```toml
# Root Cargo.toml
[workspace.lints.rust]
unsafe_code = "forbid"
unreachable_pub = "deny"
missing_debug_implementations = "deny"
unused_must_use = "deny"
rust_2018_idioms = { level = "deny", priority = -1 }

[workspace.lints.clippy]
# --- 1. Prevent agents from silently bypassing lints ---
allow_attributes = "deny"
allow_attributes_without_reason = "deny"

# --- 2. Total / panic-free compiler frontend ---
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
unreachable = "deny"
indexing_slicing = "deny"
string_slice = "deny"
panic_in_result_fn = "deny"
unwrap_in_result = "deny"

# --- 3. No swallowed errors or debug leftovers ---
let_underscore_must_use = "deny"
unused_result_ok = "deny"
map_err_ignore = "deny"
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"

# --- 4. Lasting types & exhaustive compiler logic ---
wildcard_enum_match_arm = "deny"
struct_excessive_bools = "deny"
fn_params_excessive_bools = "deny"
large_enum_variant = "deny"
large_types_passed_by_value = "deny"
redundant_clone = "deny"
str_to_string = "deny"
cast_possible_truncation = "deny"
cast_sign_loss = "deny"
cast_possible_wrap = "deny"
```

**Why these specific rules matter for *this* codebase:**
* **`allow_attributes` + `allow_attributes_without_reason`**: This is the #1 anti-cheating rule for AI agents. Agents cannot write `#[allow(clippy::...)]` to silence a problem—they must use `#[expect(..., reason = "...")]`, which documents the justification and automatically becomes a compile error if the exception becomes stale.
* **`wildcard_enum_match_arm = "deny"`**: Essential for a multi-stage compiler. When you later add a new `SectionKind`, `Chip`, `Runtime`, `DiagnosticCode`, or peripheral/device variant, `_ => ...` arms silently hide bugs. Denying wildcards forces exhaustive handling everywhere.
* **`indexing_slicing` + `string_slice`**: In `crates/espforge-core/src/parse/parser.rs`, the existing code already has three places relying on implicit bounds invariants (`source[span.clone()]`, `found[kind_index(kind)]`, `bytes[start - 1]` / `bytes[end]`). Denying these forces checked `.get(...)` or typed struct fields instead of hoping invariants never drift.
* **`struct_excessive_bools` / `fn_params_excessive_bools`**: Stops agents from modelling hardware/runtime states as boolean soup (`is_output: bool, is_pullup: bool, is_embassy: bool`) instead of explicit `enum`s (`Direction::Input | Output`, `Runtime::Blocking | Embassy`).
* **`print_stdout` / `print_stderr`**: Forces `espforge-core` to stay a pure library that returns structured `Diagnostic`s and artifacts rather than printing directly to the terminal. (A future `espforge-cli` crate can override just those two lints.)

*(Note on avoiding `clippy::pedantic = "deny"` wholesale: turning on all of `pedantic` causes agents to burn context fighting style churn like `missing_errors_doc` or `module_name_repetitions`. Picking high-signal lints individually is far more effective.)*

---

### 2. Custom Compiler Policy via `clippy.toml`

Add a `clippy.toml` at the workspace root. Clippy's `disallowed-types` and `disallowed-methods` let you encode **project architecture directly into compiler errors** with custom explanations:

```toml
# Workspace root clippy.toml
msrv = "1.100"
max-struct-bools = 1
max-fn-params-bools = 1

# Exempt #[test] / #[cfg(test)] from panic/slicing lints
allow-unwrap-in-tests = true
allow-expect-in-tests = true
allow-panic-in-tests = true
allow-indexing-slicing-in-tests = true

# Enforce deterministic codegen & diagnostic ordering
disallowed-types = [
  { path = "std::collections::HashMap", reason = "HashMap iteration order is randomized; use BTreeMap or Vec to keep diagnostics and emitted Rust code deterministic." },
  { path = "std::collections::HashSet", reason = "HashSet iteration order is randomized; use BTreeSet or Vec to keep diagnostics and emitted Rust code deterministic." },
]

# Enforce pure functional core (espforge-core) / explicit I/O boundaries
disallowed-methods = [
  { path = "std::env::var", reason = "Do not read process env inside compiler stages; pass an explicit EnvSource/map into resolve for determinism and testability." },
  { path = "std::env::var_os", reason = "Do not read process env inside compiler stages; pass an explicit EnvSource/map into resolve." },
  { path = "std::env::vars", reason = "Do not read process env inside compiler stages; pass an explicit EnvSource/map into resolve." },
  { path = "std::fs::read", reason = "Keep espforge-core pure; pass source text in and return emitted file structs out." },
  { path = "std::fs::read_to_string", reason = "Keep espforge-core pure; pass source text in and return emitted file structs out." },
  { path = "std::fs::write", reason = "Keep espforge-core pure; return emitted file structs and write them in the CLI layer." },
  { path = "std::process::Command::new", reason = "Compiler frontend/codegen crates must not spawn subprocesses." },
]
```

**Important `cargo clippy --all-targets` caveat:**
Clippy's `allow-*-in-tests` flags only exempt `#[test]` functions and `#[cfg(test)]` modules—**not** top-level helper functions in integration test files like `crates/espforge-core/tests/stage1.rs` (`example()`, `parse_example()`, `assert_spans()`). You have two clean options:
1. Keep integration test helpers clean or put a single `#![expect(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::string_slice, clippy::disallowed_methods, reason = "integration test harness")]` at the top of `tests/*.rs`, **or**
2. Put panic/slicing/disallowed-method lints in `src/lib.rs` instead of `Cargo.toml` so they strictly govern production code while `tests/*.rs` remains concise. (Keeping them in `Cargo.toml` + `#![expect(..., reason = "test harness")]` in `tests/*.rs` is slightly stronger because it automatically protects every future crate in the workspace.)

---

### 3. Architectural Guardrails for Stage 2 (`resolve`) & Stage 3 (`emit`)

Right now, `parse::Diagnostic` lives inside `crates/espforge-core/src/parse/diagnostic.rs` and `resolve.rs` / `emit.rs` are empty. Before an agent writes Stage 2, lock down these structural boundaries:

1. **Unidirectional "Parse, Don't Validate" Pipeline**:
   - `parse` (`RawProject`): syntax only, raw strings, lossless spans.
   - `resolve` (`ResolvedProject`): consumes `RawProject` + an explicit `EnvSource` (for single-pass `env:NAME` substitution), validates against the tag catalogue, resolves `$id` references to typed handles/indices, parses pin numbers/frequencies/I2C addresses/enums into domain newtypes (`Pin`, `FrequencyHz`, `I2cAddress`, `Chip`, `Runtime`), and enforces value-shape rules (`=` vs `+=`, no scalar+object collisions).
   - `emit`: takes `&ResolvedProject` **only** (never `RawProject` or raw attribute strings) and returns `Vec<EmittedFile>` **infallibly**. If `emit` ever needs to parse `"400kHz"` or `"$gpio2"`, Stage 2 has a gap.
2. **Promote `Diagnostic` + Introduce a `DiagnosticCode` Enum**:
   - Move `diagnostic.rs` from `parse::diagnostic` to `crate::diagnostic` now, and replace `pub code: &'static str` with a `DiagnosticCode` enum (`E0101`..`E0106`, `E0201`, `E0311`..`E0316`, etc.) so codes cannot be typoed, duplicated, or fall out of sync with `docs/001-espf-format.md`.
3. **Single Source of Truth for the Tag Catalogue**:
   - `docs/001-catalogue-tags-espf.md` is currently `todo!()`. Do not let an agent duplicate tag/attribute definitions across `resolve.rs`, `emit.rs`, and docs. Require a declarative schema/catalogue table in `espforge-core` (and a test that verifies every tag in `examples/**/*.espf.txt` and `docs/001-catalogue-tags-espf.md` matches it).
4. **Centralize Span Slicing**:
   - Move `clamp_span` / `line_span_at` into a tiny `SourceSpan` / `SourceFile` helper module so downstream stages never slice `&str` directly.

---

### 4. Supply-Chain, Snapshot & Build-Time Gates (`justfile` + `deny.toml`)

On an 8GB Raspberry Pi 4, an agent casually adding `serde` (with `derive`), `regex`, `thiserror`, or `miette` slows every incremental build.

1. **Tighten `justfile` `check` recipe**:
   ```makefile
   check:
       cargo fmt --check
       cargo clippy --all-targets -- -D warnings
       INSTA_UPDATE=no cargo test -- --test-threads=1
   ```
   Making `INSTA_UPDATE=no` the default in `check` ensures an agent cannot quietly run `INSTA_UPDATE=always` to rewrite failing snapshots.
2. **Add a `cargo-deny` (`deny.toml`) or dependency check**:
   - Ban duplicate crate versions and require explicit approval for any proc-macro or heavy dependency.
3. **End-to-End Stage 3 Verification Recipe**:
   - Add a `check-generated` (or similar) `justfile` recipe once Stage 3 exists that emits `examples/01.Basics/minimal` and `examples/01.Basics/blink` and runs `cargo clippy -- -D warnings` inside the generated project (using the same `.clippy.toml` `stack-size-threshold = 1024`, `clippy::mem_forget`, and `clippy::large_stack_frames` rules from `esp-generate/*`).
   - Add an `insta` golden-file snapshot test for every `examples/**/*.espf.txt` emitted Rust output + a `proptest` asserting determinism (emitting twice yields identical bytes).

---

### 5. Behavioral Contract in `AGENTS.md`

Compiler lints catch local mistakes, while `AGENTS.md` catches architectural drift. Expand `AGENTS.md` with clear, non-negotiable rules:

```markdown
## Architecture & Design Rules
- **Stage separation**: `parse` produces `RawProject` (untyped, lossless); `resolve` produces `ResolvedProject` (typed IR, validated references, resolved `env:` substitutions); `emit` takes `&ResolvedProject` and generates files infallibly and deterministically.
- **Keep `espforge-core` pure**: no filesystem, process env, stdout/stderr, or subprocess calls inside `espforge-core`.
- **Single source of truth**: diagnostic codes live in one `DiagnosticCode` enum matching `docs/001-espf-format.md`; tag/attribute schemas live in one catalogue definition.
- **Invalid states unrepresentable**: model choices and state machines as `enum`s and domain newtypes, not `bool` flags or raw `String`s passed between stages.
- **No silent lint suppressions**: `#[allow(...)]` is forbidden; use `#[expect(..., reason = "...")]` only when unavoidable.
- **No unapproved dependencies**: keep `espforge-core` limited to `winnow` and `annotate-snippets` (no `serde`, `regex`, `thiserror`, or proc-macro crates without explicit approval—compile speed on ARM64 matters).
- **Snapshot integrity**: never run `INSTA_UPDATE=always` or `cargo insta accept` unless explicitly instructed. Every diagnostic code and every `examples/` project must have tests.
```

### Summary of Immediate Next Steps
1. Fix the 3 existing indexing/slicing spots in `crates/espforge-core/src/parse/parser.rs` (lines 75, 125/139, 395–397) and add `[workspace.lints]` + `clippy.toml`.
2. Promote `Diagnostic` out of `parse/` into `crate::diagnostic` with a `DiagnosticCode` enum before implementing Stage 2.
3. Update `justfile` (`INSTA_UPDATE=no` inside `check`) and `AGENTS.md` with the architectural rules above.
