Looking at the current codebase, **Phases 1–4 of `plans-next-steps.md` are already implemented** (as reflected in `lessons-zephyr-terraform.md` under `## Implemented state`), along with `tls_policy "unverified-only"` from Phase 5 (`crates/espforge-core/src/l2/services/recipe.rs`).

Here is what makes the most sense to do next, in order.

---

### 1. Run the full target & compile gates (not just host tests)

`cargo xtask ci` / `cargo test --workspace` skips `#[ignore]` tests, and `just check-target` only checks `espforge-runtime` and `espforge-drivers` with default features (not `wifi`, `http-client`, `https-client`, `ws-client`, `wss-client`, `ntp`, `ota`, `rmt`, `pcnt`, or `espforge-drivers` feature flags).

Run the end-to-end compile gate to verify all 34 examples and external peripheral packages actually compile for your installed targets:

```sh
just check-full
# or directly:
cargo test -p espforge --test compile_examples -- --ignored
```

Also verify packaging and local toolchain status:
```sh
cargo run -p espforge -- doctor
cargo package --list -p espforge-core
```

---

### 2. Clean up leftover repo & dead-code hygiene

A few small things are out of sync after the `ResolvedBoard` rewrite:

1. **Remove unused `CHIP_STR_BLOB` / `CHIP_STR_OFFSETS`:**
   - `crates/espforge-core/build.rs` still interns `description`, `wokwi_board`, and `target` into `CHIP_STR_BLOB` and `CHIP_STR_OFFSETS`, and `crates/espforge-core/src/l1/catalogue.rs` exposes `chip_string_blob()` / `chip_string_offsets()`, even though `crates/espforge-core/src/l1/chips.rs` reads `CHIP_DESCRIPTIONS`, `CHIP_WOKWI_BOARDS`, and `CHIP_TARGETS` directly. (`ResolvedBoard` uses `StringTable` in `l2/board/mod.rs`.)
2. **Remove dead `"semver"` references in `xtask/src/layers.rs`:**
   - `l1/deps.rs::requirement` replaced the `semver` crate, so `"semver"` in `KNOWN_EXTERNALS`, `check_layer_source`, and `check_manifests` is dead allowance.
3. **Sync or prune root docs/checklists:**
   - `plans-next-steps.md` still has all `- [ ]` boxes unchecked for Phases 0–4 even though Phases 1–4 are done.
   - `CHANGELOG.md` top heading still says `## 0.9.5 (unreleased)` while `Cargo.toml` is `0.9.10`.
   - Decide whether to keep or remove the root exploration notes (`lessons-*.md`, `next-steps.md`, `plans-next-steps.md`) before committing/releasing.
   - Keep `AGENTS.md` in mind: **do not** bump the version in `Cargo.toml` or edit `README.md`.

---

### 3. Decide: stop refactoring here, or pick a concrete next feature

Per `plans-next-steps.md`, **don't do Phase 5 as pure cleanup**. Wait until you actually add a new peripheral, driver capability, or service:

* **Option A — Cut / ship the current `0.9.10` architecture** (recommended if `just check-full` is green):
  You already have the 4-checkpoint flow, strict offline `.espforge/drivers.lock` verification, `.espforge/generated-files` pruning, `--format json`, and `espforge mcp`. Update `CHANGELOG.md` and `plans-next-steps.md`, run `just check-full`, and you're in a solid releasable state.

* **Option B — Add a new on-chip peripheral (`adc`, `i2s`, or `twai`)**:
  Right now those require `<reserve>` + raw `esp-hal` in `src/app.rs`. Follow Phase 5 of `plans-next-steps.md`: write a small typed Rust handler in `crates/espforge-core/src/l2/peripherals/` instead of extending `data/peripherals.kdl` with new DSL hooks.

* **Option C — Close one of the external-driver manifest gaps (`docs/002-external-driver-manifest.md` §10)**:
  - **Turbofish / struct-literal constructors** (e.g., `Type::<Model>::new(...)` — `tm1637.kdl` explicitly notes this workaround today).
  - **CS-less SPI** (`cs_via "none"` for SPI-driven NeoPixels/APA102).
  - **Interrupt pins** (`pin "..." irq=#true` with generated async edge-wait helpers).

* **Option D — Real TLS certificate verification (`https_client` / `wss_client`)**:
  Currently fail-closed (`E0808` unless `insecure="true"` is set) because `crates/espforge-runtime/src/services/tls.rs` uses `UnsecureProvider` with no trust store.

* **Option E — Finish `EmitPlan` materialization in `ResolvedBoard`** *(only if `l2/emit` gets in your way)*:
  `l2/emit/mod.rs` no longer takes `&Schema`, and `xtask layers` enforces that, though `ResolvedBoard` still clones `elements: Vec<Element>` so `l2/emit/templates.rs` can run `resolve_driver` / `render_catalogue` at emit time. Unless you're modifying emission frequently, there is no urgent payoff in rewriting that boundary right now.

**Immediate concrete next step:** run `just check-full` (or `cargo xtask ci` + `cargo test -p espforge --test compile_examples -- --ignored`) and `cargo run -p espforge -- doctor` to confirm everything compiles cleanly end-to-end before touching anything else.
