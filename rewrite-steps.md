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

## Next steps (from `rewrite.md`)

1. Keep old and new code side by side while rewriting.
2. Add `src/parse.rs` (`Scanner<'a>`, `Item<'a>`, zero-copy). Port tests from
   `tests/l1_parse.rs`.
3. Add `src/board.rs` (`ResolvedConfig<'a>`, `ResolvedBoard<'a>`, `Bus`,
   `Device`, `Service`, `claim_pin`, `Checkpoint` rollback).
4. Add `src/drivers.rs` and emit `BUNDLED_DRIVERS` in `build.rs` from
   `espforge-drivers-manifest::MANIFESTS`.
5. Add `src/emit/` (`rust.rs`, `manifest.rs`, `config.rs`, `diagram.rs`).
6. Move `l3` modules to `src/workspace/` and point them at
   `ResolvedBoard<'a>`. Change `lib.rs` exports to the new modules.
7. Delete `src/l0/`, `src/l1/`, `src/l2/`, old tests, and
   `data/espf.schema.kdl`, `data/peripherals.kdl`, `data/services.schema.kdl`.
   Move the build helpers out of `l1`.
