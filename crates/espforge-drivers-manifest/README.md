# espforge-drivers-manifest

A data-only crate that embeds the bundled driver manifests as raw KDL text. It
has no dependencies and does no parsing or validation. The compiler's build
script reads the raw text and bakes it into the schema.

## Reading order

1. `build.rs` — walks `manifests/*.kdl` in sorted file-stem order and writes
   `OUT_DIR/manifests.rs` with a `MANIFESTS` table of `(tag, manifest_text)`.
2. `src/lib.rs` — includes the generated file. This is the whole public API:
   the `MANIFESTS` slice.
3. `manifests/ssd1306.kdl` — a small I2C driver manifest to learn the format.
4. `manifests/pwm_led.kdl` — a manifest with explicit slots and a `bus` recipe.
5. `manifests/ws2812_rmt.kdl` — a larger manifest with multiple attributes.
6. `docs/002-external-driver-manifest.md` — the manifest format reference.
7. `crates/espforge-core/build.rs` and `crates/espforge-core/src/l1/driver_parse.rs`
   — where the text is parsed, validated and baked into the compiler schema.

## How it fits

```text
manifests/*.kdl
  -> this crate's build.rs embeds them as raw text
  -> espforge-core/build.rs parses and validates them at build time
  -> l1/driver_parse.rs and l1/schema.rs expose them as schema elements
  -> l2 lowers them and l2/emit generates Rust
```

No runtime KDL parse happens for bundled manifests. A project's own driver
manifests are parsed at runtime by `espforge-core`.

## Manifests in this crate

There are 22 bundled manifests: `ads111x`, `adxl345`, `bh1750`, `bme680`,
`dht22`, `ds3231`, `hx711`, `ili9341`, `mhz19b`, `nxp74hc595`,
`pulse_counter`, `pwm_led`, `rmt_rx`, `rmt_tx`, `rotary_encoder`, `scd4x`,
`sgp30`, `sht31`, `sht4x`, `ssd1306`, `tm1637` and `ws2812_rmt`.

## Adding a manifest

1. Add `manifests/<tag>.kdl` with `format_version 2`, examples, attrs, bus and
   codegen blocks.
2. Run `cargo test -p espforge-core` and `cargo test --workspace`.
3. Run `cargo xtask layers`.

The crate has no unit tests of its own. Its manifests are exercised by the
compiler's schema and emission tests and by the example compile gate.

## Related crates

- `crates/espforge-core/README.md` — the compiler that consumes these manifests.
- `crates/espforge-drivers/README.md` — the Rust driver modules for drivers that
  need custom code.
