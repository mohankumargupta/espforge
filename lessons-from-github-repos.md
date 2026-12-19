# Lessons from GitHub repos for `espforge`

This note matches `lessons-zephyr-terraform.md` and `next-steps.md`.
It gives a short view on the `ResolvedBoard` plan and lists GitHub
projects that solve parts of the same problem.

## My view

The two notes agree, and the code agrees with them. The core problem is
real, not a feeling.

- The current path is `records → seal → untyped Board → validate → emit`.
  `records.rs` (1472 lines) and `seal.rs` (804 lines) already hold the
  typed model. Then `seal` erases it. Then `validate` (200 lines) checks
  for drift and raises `E1301`. Then `emit` rebuilds meaning from
  `Schema` again.
- This is a second description of the same facts. The same pattern
  appears in small places too. `SLOT_TABLES` is defined twice. `ChipDef`
  has a 64-byte cap. Adding a manifest means editing hardcoded counts in
  4 test files. The assembly point fixes the big case. The small cases
  need their own cleanup.
- The notes are right on the boundaries. Keep KDL for external drivers.
  Keep small Rust handlers for on-chip peripherals. Keep the offline
  wall. Keep `src/app.rs` opaque.
- Do not do a second rewrite. The `records.rs` types are most of
  `ResolvedBoard` already. A safer order is:
  1. Make the `records` types public as `ResolvedBoard`.
  2. Switch `emit` to read them. Delete the `Schema` lookups one by one.
  3. Delete `seal`, `validate`, `build_capabilities`, and the EAV
     `Board`.

  `l0::Board` is used in `l2/emit/*` and in a few `l3/*` files. Check
  each reader during step 2.

## GitHub projects to draw from

No single project does the exact same thing. The shape you want is the
sum of a few good examples.

| Project | What to take from it |
|---|---|
| [Zephyr devicetree: `dtlib` / `edtlib`](https://github.com/zephyrproject-rtos/zephyr/blob/main/scripts/dts/python-devicetree/src/devicetree/edtlib.py) | The `EDT` is the single resolved graph. Emit reads it only. Good code to read for how a binding schema and a board merge into one typed tree. |
| [chipsalliance/diplomacy](https://github.com/chipsalliance/diplomacy) and [rocket-chip Diplomacy docs](https://github.com/chipsalliance/rocket-chip/blob/master/docs/src/diplomacy/adder_tutorial.md) | Two-phase elaboration. Phase 1 builds the node graph. Phase 2 negotiates parameters (bus width, mode, addresses) across the graph, then emits. The closest model to "one dependency/bus graph, one `ResolvedBoard`". |
| [rtic-rs/rtic](https://github.com/rtic-rs/rtic) | A small declarative surface, then parse → analyze (resource ceilings, priorities) → codegen, where codegen is mechanical. Also shows how to check resource claims before Rust is emitted. |
| [SystemRDL/systemrdl-compiler](https://github.com/SystemRDL/systemrdl-compiler) and [SystemRDL/PeakRDL](https://github.com/SystemRDL/PeakRDL) | A compiler front-end that produces one "elaborated register model". Generators and plugins consume only that model. The strongest example of "emit never re-reads the schema". |
| [esp-rs/esp-hal `esp-metadata`](https://github.com/esp-rs/esp-hal/tree/main/esp-metadata) | Same chip family. TOML metadata → one typed `Device` struct → `quote!` codegen → `esp-metadata-generated`. It has a `--check` mode for drift and a cache for the devtool. Good model for typed chip data and for checking generated output. |
| [embassy-rs/stm32-data](https://github.com/embassy-rs/stm32-data) and [embassy-rs/chiptool](https://github.com/embassy-rs/chiptool) | Data-driven chip data (YAML/SVD) → generator → Rust. `chiptool` is an `svd2rust` fork with transforms in the pipeline. Good for the data boundary and for keeping generation separate from data. |
| [rust-embedded/svd2rust](https://github.com/rust-embedded/svd2rust) | A long-lived Rust codegen with a clean model → emit split. Useful for small emitter patterns. |
| [NixOS module system (`lib/modules.nix`)](https://github.com/NixOS/nixpkgs/blob/master/lib/modules.nix) and [nickel-lang/nickel](https://github.com/nickel-lang/nickel) | Typed options, declaration/definition merge, and one final checked value. Maps to `CoreSettings` and the override story: stop turning typed settings into strings and back into `Options`. |
| [esp-rs/esp-generate](https://github.com/esp-rs/esp-generate) | Template generation for ESP32 Rust projects. Limited overlap, but a useful comparison for project scaffolding and options. |

## Where to start

- Read `diplomacy` for "one negotiation graph before emission".
- Read `systemrdl-compiler` and `edtlib` for "the typed resolved model is
  the only input to codegen".

Both match the `ResolvedBoard` plan in the other two notes directly.
