# espforge-core rewrite steps

This file records what was done so far and what comes next.

## Step 1: `chips.rs`, `build.rs`, and `lib.rs`

### Goal

Put the chip list into `.rodata` as a static `CHIPS: &[Chip]`. Remove the
old `StringTable` / `StrId` / `Schema` path for chips.

### What changed

**`crates/espforge-core/src/chips.rs`** (written first)

- Defines `Chip`. All fields are `Copy`: strings are `&'static str`, pin and
  channel sets are `u64` bitmasks, counts are `u8`, `rmt_base_mhz` is `u16`.
- Has small `const` helpers: `has_pin`, `is_flash_pin`, `is_input_only`,
  `is_strapping`.
- `pub mod generated` includes `OUT_DIR/chips.rs`.
- Re-exports `CHIPS`, `NOT_YET_SUPPORTED`, and `SUPPORTED_CHIPS`.
- Adds `find(name)` and `is_supported(name)` over the statics.

**`crates/espforge-core/build.rs`** (was empty)

It runs before the crate compiles. It does four things:

1. Includes old helper files from `l1` with `#[path]`:
   - `src/l1/chips_model.rs` (KDL to `ChipInfo`)
   - `src/l1/kdl_read.rs` (KDL parser)
   - `src/l1/error.rs` (used by `kdl_read`)
   - `src/l1/deps.rs` (needed by `kdl_read`, not used for chips)
2. Reads `data/chips.kdl` and parses it with `chips_model::load`.
3. Checks it against `esp-metadata-generated` in
   `validate_chips_against_metadata`:
   - every metadata chip has a block,
   - `pins`, `input_only`, `flash`, and `strapping` match metadata,
   - ADC units and pin lists match metadata,
   - ADC pins are in range and are not repeated,
   - LEDC channel count matches metadata.
   A mismatch panics, so bad chip data cannot be compiled in.
4. Writes `OUT_DIR/chips.rs` with:
   - `CHIPS: &[Chip]`
   - `SUPPORTED_CHIPS: &[&str]` (all metadata chips)
   - `NOT_YET_SUPPORTED: &[&str]` (`esp32p4`)

   Values come from `chips.kdl` (name, description, Wokwi board, pins, RMT,
   LEDC, PCNT, ADC) and from `esp-metadata-generated` (target, Xtensa flag,
   Wi-Fi flag, USB-JTAG flag, instance counts). Pin lists become `u64`
   bitmasks with `mask()`. Missing blocks become `0`.

**`crates/espforge-core/src/lib.rs`**

- Added `pub mod chips;` so the module is compiled.

### Flow

```
data/chips.kdl  ──build.rs──►  OUT_DIR/chips.rs  ──include!──►  chips::generated
                                                                     │
                                                            chips::CHIPS etc.
```

### Check result

`cargo check -p espforge-core` ran `build.rs` and wrote `OUT_DIR/chips.rs`
with 11 chips. The crate then failed to compile because old
`src/l1/catalogue.rs` still includes the old `OUT_DIR/bundled.rs`, which the
new `build.rs` does not write. That error is from old code.

### Open item

Old `l1`/`l2` code still uses `l0` and `l1` in about 250 places. Do not delete
them yet. See the order below.

When `l1` is removed, `build.rs` must stop pointing at `l1` files. Either move
`chips_model.rs`, `kdl_read.rs`, `deps.rs`, and `error.rs` to a new
`crates/espforge-core/build/` folder now, or move them during the final
cleanup.

## Structural cleanup: remove `l0`/`l1`/`l2`/`l3` directories

Done in one pass. Behavior is unchanged; the old code was moved and its
imports were updated. This does **not** yet do the deeper schema-free
redesign in `rewrite.md` (see "Still open" below).

### New layout

- `src/l0/*` moved to the crate root:
  `chip.rs`, `consts.rs`, `diag.rs`, `ids.rs`, `options.rs`, `pins.rs`.
- `src/l1/*` moved to the crate root:
  `catalogue.rs`, `chips_model.rs`, `deps.rs`, `diag_render.rs`,
  `driver_parse.rs`, `error.rs`, `examples.rs`, `examples_scan.rs`,
  `kdl_read.rs`, `schema.rs`, `template.rs`, and `parse/` (was `espf/`).
- Old `l1/chips.rs` accessors were merged into the new `chips.rs`. The old
  `ChipDef` table and `ChipDef` struct stay for now so current callers keep
  working. Both `Chip` (new) and `ChipDef` (old) exist side by side.
- `src/l2/` moved to `src/compiler/`.
- `src/l3/` moved to `src/workspace/`.
- `src/lib.rs` now declares the flat modules and exports the same workspace
  API as before.
- All `crate::l0::` / `crate::l1::` imports became `crate::`, `l2` became
  `compiler`, `l3` became `workspace`, and `l1::espf` became `parse`.
  The same changes were made in `crates/espforge-core/tests`,
  `crates/espforge/tests`, and `crates/espforge-pkg`.

### `build.rs`

- Uses the moved helper files at their new paths and declares `ids` and
  `diag` for the build script.
- Writes both outputs:
  - `OUT_DIR/bundled.rs`: driver tags, `BUNDLED_SCHEMA`, examples
    (`CATEGORIES_STATIC` now points at `crate::examples`), and the old
    `CHIP_*` tables used by the old accessors.
  - `OUT_DIR/chips.rs`: the new `CHIPS` table plus `SUPPORTED_CHIPS` and
    `NOT_YET_SUPPORTED`.
- `chips_model.rs`: fixed `include_str!` path to `../data/chips.kdl`.

### Other fixes

- `src/examples.rs`: re-exports `check_chip` and `offered_chips` so the CLI
  import `espforge_core::examples::offered_chips` still works.
- `compiler/board/mod.rs` test: `include_str!` path now points to
  `../../chip.rs`.
- `tests/l1_catalogue.rs`: imports `parse as espf`.
- `xtask/src/layers.rs`: the old layer-directory test was replaced by a check
  that the flat modules exist. The layer scanner now finds no `l0`..`l3`
  directories and reports OK.

### Checks

- `cargo check --workspace --all-targets` passes (only two unused-dependency
  warnings in `espforge-runtime`).
- `cargo run -q -p xtask -- layers` prints `layers: ok`.
- Tests were not run.

## Still open (from `rewrite.md`)

These parts of the target design are not done yet:

1. Replace the old schema/`StrId`/`StringTable` lowering with the direct
   `ResolvedConfig<'a>` / `ResolvedBoard<'a>` design (`parse.rs` scanner,
   `board.rs` with `claim_pin` and `Checkpoint`, `drivers.rs` from
   `BUNDLED_DRIVERS`).
2. Emit `BUNDLED_DRIVERS` and `CATEGORIES_STATIC` as true `.rodata` tables and
   remove `l1/schema.rs`-based meta-recipes.
3. Move `compiler/emit` to `src/emit/` and `compiler/board` to `src/board.rs`.
4. Remove `data/espf.schema.kdl`, `data/peripherals.kdl`,
   `data/services.schema.kdl` and the `ChipDef`/`CHIP_DEFS` duplicate once
   callers use only the new `Chip` table.
5. Delete `build.rs` dependency on the old schema parser and build the
   reference-table compatibility changes (ADC channels, raw I2C/SPI/UART
   devices, optional timer/channel/unit allocation).
