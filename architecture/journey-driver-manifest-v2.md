# Journey: the v2 driver manifest

A driver is a `driver "<tag>"` file with `format_version 2`. It names its
crates and its Rust in a typed `codegen` block, and it can live in the project,
the `--driver-dir`, the fetched cache or the bundled schema.

The old `element` + `device_recipe` form was removed in `0.9.5`; a v1 file now
fails with a "removed v1 driver format" error that names the offending node and
points at [`docs/002`](../docs/002-external-driver-manifest.md).

---

## 1. A bundled driver

`espforge-schema/manifests/ssd1306.kdl` is embedded through
`espforge_schema::DRIVER_MANIFESTS`:

```kdl
driver "ssd1306" {
    format_version 2
    summary "SSD1306 monochrome OLED display (0.96\" / 1.3\")"
    category "display"

    dependency "embedded-graphics" { version "0.8.1" }

    bus "i2c" {
        address allowed="0x08..=0x77"
    }

    codegen {
        feature "ssd1306"
        runtime "blocking" {
            type "espforge_drivers::Ssd1306Display<{size}>"
            constructor "espforge_drivers::Ssd1306Display::new({bus_device}, {address}, {size}, {rotation})"
            endpoint "espforge_drivers::I2cEndpoint"
        }
        runtime "async" {
            feature "ssd1306-async"
            type "espforge_drivers::AsyncSsd1306Display<{size}>"
            constructor "espforge_drivers::AsyncSsd1306Display::new({bus_device}, {address}, {size}, {rotation})"
            endpoint "espforge_drivers::AsyncI2cEndpoint"
        }
        map "size" {
            "128x64" { type "espforge_drivers::Oled128x64" }
            "128x32" { type "espforge_drivers::Oled128x32" }
        }
        map "rotation" {
            "0" { expr "espforge_drivers::DisplayRotation::Rotate0" }
            "90" { expr "espforge_drivers::DisplayRotation::Rotate90" }
            "180" { expr "espforge_drivers::DisplayRotation::Rotate180" }
            "270" { expr "espforge_drivers::DisplayRotation::Rotate270" }
        }
    }

    attr "size" kind="choice" default="128x64" { choices "128x64" "128x32" }
    attr "rotation" kind="choice" default="0" { choices "0" "90" "180" "270" }
    attr "init" kind="choice" default="boot" {
        choices "boot" "deferred"
    }
    example "minimal" #"<ssd1306 id="oled" bus="$i2c0" address="0x3C" />"#
    see_also "peripherals/i2c"
}
```

`id` and `bus` are synthesised. `bus "i2c"` synthesises `address` (fixed or
allowed range); `bus "spi"` synthesises `cs`, plus `mode`/`frequency` when it
declares them. A `pin` declares an element attribute of the same name. A
driver with more than one bus uses `transport "<kind>"` blocks instead of a
top-level `bus`/`codegen` pair, and `compose "..."` can declare a companion
chip on the same bus.

## 2. Typed codegen

No manifest contains raw Rust. `codegen.type` is parsed as a `syn::Type` and
`codegen.constructor` as a call expression; map values are parsed as a type or
an expression. Before parsing, each `{hole}` is replaced by a sentinel
identifier, so a manifest author cannot escape the typed check. `runtime`
blocks also accept `endpoint` (a Rust type with no placeholder), `feature`,
`awaits #false` for an async constructor that is synchronous, and `then { call
"..." }` steps. A `then` step names a method on the newly built value, may use
only holes the constructor already takes, and supports `fallible`, `awaits` and
`rebind` flags.

The closed placeholder set is:

- every `attr` name with a `map` (a mapped I2C address also uses `{address}`);
- every `pin` name, written `{dc}` or `{dc_pin}`;
- `{bus_device}` or `{spi_device}`, exactly once;
- `{address}` on an I2C driver that needs one;
- `{cs_pin}` on an SPI driver that takes the select explicitly.

The emitter writes a pin from a fixed template. A manifest chooses
`direction`, `default_level="low"` or `"high"` and `optional=#true`; it cannot
choose the Rust. The v2 parser refuses an unknown placeholder, a malformed
type, a placeholder inside a string literal, a duplicate argument, a pin that
is not a constructor argument, and blocking/async constructors with different
argument shapes.

A constructor argument may also be an expression the manifest already knows.
Each argument is parsed in order: a `{hole}` is a slot the element fills, and
any other call argument is an expression passed through verbatim —
`ads111x::Ads111xConfig::default()`, `&bme680::Configuration::default()`, `20`.
Fixed arguments keep the position the manifest gave them, for boot and deferred
emission alike. `{bus_device}` may be its own argument wherever the manifest
writes it, or sit inside a wrapper argument; only `{bus_device}`,
`{spi_device}` and `{address}` may appear inside an expression.

`endpoint` is a Rust *type*, not a path: it names the type the generated bus
helper or factory stores, so a manifest-only driver can name the real thing
(`espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice<'static,
esp_hal::i2c::master::I2c<'static, esp_hal::Blocking>>`). It takes no
placeholder; only `type` and `constructor` are templates.

A crate whose `new()` returns the device rather than a `Result` says so with
`codegen { fallible #false }`. Emission then assigns the device directly and a
deferred factory wraps it in `Ok(..)`; `.map_err(..)` is written only for a
fallible constructor. The flag needs an external crate — a bundled driver
returns `DeviceErrorKind`, so pairing `fallible #false` with a bundled
`feature` is refused.

## 3. Dependencies

```kdl
dependency "espforge-driver-fx-accel" {
    path "../fx-accel-driver"
}
dependency "embedded-graphics" {
    version "0.8.1"
    default_features #false
    features "..."
}
```

Exactly one of `version`, `path` or `git` names the source; `git` requires a
pinned `rev`. Every dependency is emitted to `Cargo.toml`, deduplicated by
package. Two manifests naming one package from different sources are refused
with `DRIVER_DEPENDENCY_CONFLICT` and both paths. A bundled driver keeps its
`codegen.feature`; an external driver names at least one `dependency`.

`default_features #false` is honoured verbatim. A crate whose blocking and async
APIs are different Cargo features — `bmi323-driver` puts async on by default
and `blocking` behind an opt-in — describes both halves:

```kdl
dependency "bmi323-driver" {
    version "0.2.0"
    features "blocking"            # the blocking half
    default_features #false        # ...which is the opt-in one here
    async_features "async"         # the async half
    async_default_features #true   # async is the crate's default
    modes_are_exclusive #true      # the two must not both be on
}
```

`features`/`default_features` describe the blocking mode and
`async_features`/`async_default_features` the async one. Which applies is the
*board's* decision, resolved from the device's bus, not the manifest's. For an
exclusive crate the async set replaces the blocking one, because Cargo
features are additive; for any other crate the async features are added. Two
devices of one exclusive crate in different modes are refused at lowering as
`E0911` ("driver mode conflict"), naming both devices, the crate and both
modes.

## 4. Fetching and the cache

`espforge driver add` accepts:

- a path: validated and copied into `drivers/<tag>.kdl`, or recorded in place
  with `--local`;
- `https://…tar.gz`: downloaded with a 32 MiB cap, optionally pinned with
  `--sha256`, and extracted with a 4096-entry / 64 MiB cap. Absolute paths,
  `..`, symlinks, hardlinks and device nodes are refused before extraction;
- `git+https://…#<rev>`: the `git` binary with no prompt, no system config, no
  hooks and no submodules; the full commit SHA is recorded;
- `<tag>@<version> --registry https://…/index.json`: an exact version from a
  static index (`{"schema":1,"drivers":{…}}`).

A fetched package is installed at
`$XDG_CACHE_HOME/espforge/drivers/<tag>/<version>/`:

```text
driver.kdl
crate/…
source.json
```

`source.json` records the kind, original source, requested revision and commit.
`.espforge/drivers.lock` sits beside the `.espf` and uses version 2:

```json
{
  "version": 2,
  "drivers": {
    "fx_accel": {
      "kind": "git",
      "source": "https://example.invalid/fx-accel",
      "requested": "v0.1.0",
      "commit": "…",
      "manifest_sha256": "…",
      "payload_sha256": "…",
      "dependencies": [{ "package": "espforge-driver-fx-accel", "path": "crate" }],
      "cache_path": "…/driver.kdl"
    }
  }
}
```

`espforge driver verify` re-hashes the manifest and payload against the lock;
`--refresh` re-fetches the recorded source. `remove --prune-cache` deletes the
removed driver's cache directory when no remaining lock entry refers to it.

`check`, `gen` and `build` never fetch: they read `drivers/`, `--driver-dir`
and only the cache entries the lock records. Only `add`, `update` and
`verify --refresh` reach a source.

## 5. Removal

`espforge driver migrate <file>` used to rewrite a v1 `element` manifest as a v2
`driver` file: pins became `pin` declarations, `needs_address` became
`bus "i2c"`, `crate`/`expose` became `dependency` blocks, and the v1
`type`/`new`/`arg` data became `codegen`. The command, the writer behind it and
the v1 parser were removed in `0.9.5`, so the migration is now a hand rewrite.

The shape to write instead, for the fixture driver that walkthrough used, is
`testing/fixtures/drivers/accel.kdl`:

```kdl
driver "fx_accel" {
    format_version 2
    summary "Fixture accelerometer from a project driver package"
    category "sensor"

    dependency "espforge-driver-fx-accel" { path "../fx-accel-driver" }
    dependency "embedded-graphics" { version "0.8.1" }

    bus "i2c" { address fixed="0x10" }

    codegen {
        runtime "blocking" {
            type "espforge_driver_fx_accel::FxAccel"
            constructor "espforge_driver_fx_accel::FxAccel::new({bus_device}, {address})"
        }
    }

    attr "init" kind="choice" default="boot" {
        choices "boot" "deferred"
    }

    example "minimal" #"<fx_accel id="accel" bus="$i2c0" address="0x10" />"#
    see_also "peripherals/i2c"
}
```

`id`, `bus` and `address` are synthesised by the manifest, so the manifest
never declares them. `endpoint` is required for an async bus driver; a deferred
bus device needs it too so its factory knows what to store, while a busless
deferred device needs none. The live fixture is
`testing/fixtures/drivers/accel.kdl`;
[docs/002](../docs/002-external-driver-manifest.md) is the reference for every
node.

The frozen v1 file at `testing/fixtures/schema-v1/` and the v1/v2 equivalence
test that lived in `espforge-elements/tests/manifests.rs` are deleted. There is
no compatibility path: a project that still holds a v1 `element` file must be
rewritten.

## 6. What stays out of KDL

`codegen` names one constructor call, its typed holes and fixed arguments, and
optional `then` method calls. It is not a general Rust macro language.

1. **Struct-literal constructors.** `ws2812-rs` builds its driver as
   `WS2812SPI { led: spi }`. A struct literal has no `new` path, so the
   constructor rule — a call on a plain path — refuses it. A dedicated driver
   crate with a one-line constructor is the answer, not a template that can
   spell a literal.
2. **A device with no chip select on SPI.** `cs_via "pin_or_ref"` is the only
   accepted form, and a SPI driver still needs a select. A part that drives the
   bus with no select at all belongs with `provides` (expanders, muxes,
   multi-peer buses), not with a driver. A busless driver uses `bus "none"`.
3. **Crates whose bus type or bounds are not public** (`stts22h-rs`,
   `bmi323-driver`, and similar) still need small glue in `espforge-drivers`,
   because neither `type` nor `endpoint` can name the hidden field type.
   `then` steps with `rebind #true` cover ordinary init sequences and typestate
   transitions; `compose` covers one-level companion chips.

The manifest's job ends where a value must be *computed*: it names a
constructor, the constants that constructor takes, and the element attributes
that fill its slots — it does not assemble several arbitrary values into a
device.
