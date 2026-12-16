# Journey: a driver package

This walkthrough follows one driver that does not live in the bundled schema:
`testing/fixtures/drivers/accel.kdl` beside its crate
`testing/fixtures/fx-accel-driver`, used by
`testing/fixtures/local-driver/project.espf`.

The tag, the crate and the manifest's bytes are all recorded. A project can
use a bundled driver, a project driver or a fetched one, and can say which one
it used.

---

## 1. The spec

```espf
# espforge
  <project name="local_driver" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals
  <i2c id="i2c0" sda="6" scl="7" frequency="400kHz" />

# devices
  <fx_accel id="accel" bus="$i2c0" address="0x10" />

# services
```

`fx_accel` is not in `espf.schema.kdl`, `services.schema.kdl`,
`peripherals.kdl` or any bundled manifest. Without a driver manifest, lowering
says the tag is not an element.

---

## 2. The manifest

`testing/fixtures/drivers/accel.kdl` uses the v2 `driver` format:

```kdl
driver "fx_accel" {
    format_version 2
    summary "Fixture accelerometer from a project driver package"
    description "A two-byte identity sensor used to prove the package path end to end."
    category "sensor"

    dependency "espforge-driver-fx-accel" {
        path "../fx-accel-driver"
    }
    dependency "embedded-graphics" {
        version "0.8.1"
    }

    bus "i2c" {
        address fixed="0x10"
    }

    codegen {
        runtime "blocking" {
            type "espforge_driver_fx_accel::FxAccel"
            constructor "espforge_driver_fx_accel::FxAccel::new({bus_device}, {address})"
        }
    }

    attr "init" kind="choice" default="boot" {
        choices "boot" "deferred"
        help "boot builds the sensor before setup; deferred builds it when the app calls init()."
    }

    example "minimal" #"<fx_accel id="accel" bus="$i2c0" address="0x10" />"#
    see_also "peripherals/i2c"
}
```

The load-bearing parts are:

- `driver "fx_accel"` and `format_version 2` declare the tag and format. A v1
  `element`/`device_recipe` file is refused with a "removed v1 driver format"
  error.
- `dependency` names each crate the manifest uses. Exactly one of `version`,
  `path` or `git` (with a pinned `rev`) names the source. `espforge-drivers`
  has no feature for this driver; the generated project depends on
  `espforge-driver-fx-accel` directly.
- `bus "i2c"` with `address fixed="0x10"` synthesises `id`, `bus` and
  `address`, and fixes the address. Lowering checks the 7-bit range.
- `codegen` names the Rust type and constructor in typed templates. The
  endpoints are lowerer-supplied: blocking I2C gets
  `CriticalSectionDevice::new(i2c0_bus.cs_cell())`, and `{address}` becomes the
  decimal argument `16`.

---

## 3. Where the tag comes from

`espforge-core/src/drivers.rs` collects four tiers:

| Tier | Source | Where |
|---|---|---|
| project | `<spec dir>/drivers/*.kdl` | beside the `.espf` |
| directory | `--driver-dir <dir>` (repeatable) | explicit path |
| cache | locked cache entries only | `$XDG_CACHE_HOME/espforge/drivers/<tag>/<version>/driver.kdl` |
| bundled | `espforge-schema/manifests/*.kdl` | embedded in `espforge-schema` |

A tag declared twice is a schema error naming both files. Precedence is not a
shadowing rule: the schema composer refuses the duplicate instead of silently
changing what a tag means.

The cache is shared by every project on the machine and can hold several
versions of one tag. `collect` reads only the `cache_path` values recorded in
the project's lock, and refuses a `cache_path` outside the cache root.

`cargo run -p espforge -- check testing/fixtures/local-driver/project.espf
--driver-dir <dir>` composes the bundled schema with the directories you pass.
`<dir>` must contain `accel.kdl` and sit beside `fx-accel-driver`, because the
manifest's `path` resolves as `../fx-accel-driver`. The element reaches the
registry through the same `driver_recipes()` path as a bundled driver;
`espforge-elements/src/dynamic_attrs.rs` validates project-driver attributes
from the schema, so missing or invalid attribute errors use the same `Issue`
wording as bundled readers.

---

## 4. The generated Cargo.toml

Each driver dependency's relative `path` is resolved against the manifest that
declared it, then checked to stay inside the project or the manifest's parent
directory. The resolved canonical path is written as an absolute path:

```toml
espforge-driver-fx-accel = { path = "/…/testing/fixtures/fx-accel-driver" }
embedded-graphics = "0.8.1"
```

The fixture manifest names both dependencies, so both appear. There is no
`espforge-drivers` line because this driver has no feature in the umbrella
crate. A project that uses both a bundled driver and the fixture gets both
lines, and two devices from the fixture share the one package line.

A `path` dependency is the development form. The shareable forms are `version`
(a crates.io release) and `git` plus a pinned `rev`; each emits the dependency
line Cargo expects.

---

## 5. The lockfile

`gen` writes `.espforge/drivers.lock` beside the `.espf` — not in the build
output directory, which is disposable. For the fixture project the lock has
version 2 and, for example:

```json
{
  "version": 2,
  "drivers": {
    "fx_accel": {
      "kind": "local",
      "source": "testing/fixtures/drivers/accel.kdl",
      "manifest_sha256": "…",
      "dependencies": [
        { "package": "espforge-driver-fx-accel", "path": "../fx-accel-driver" },
        { "package": "embedded-graphics" }
      ],
      "crate": {
        "package": "espforge-driver-fx-accel",
        "path": "../fx-accel-driver"
      }
    }
  }
}
```

`crate` is kept from the v1 lock shape and names the implementing dependency;
`dependencies` lists every dependency the manifest declares. A fetched driver
also records `payload_sha256`, `cache_path` and its requested revision or
commit.

A later `check` or `gen` recomputes the hash of every manifest the project
uses and compares it with the lock:

- a changed manifest is `DRIVER_LOCK_STALE`, with expected and found hashes and
  `espforge driver update <tag>` as the fix;
- a manifest the existing lock does not mention is `DRIVER_LOCK_MISSING`, with
  `espforge driver add --local <manifest>` as the fix;
- no lock at all is the first generation, which records one.

`gen` merges entries into an existing lock: entries for drivers the current
spec does not use stay, so dropping an element for one run does not delete the
entry that makes its cached manifest readable again. The lock is about
espforge's inputs, not Rust resolution; the generated project's `Cargo.lock`
stays Cargo's business.

`gen` also prints each project driver it used:

```text
  driver: fx_accel -> /…/drivers/accel.kdl
```

---

## 6. Adding a driver

Run `espforge driver [FILE] <command>` from the project directory, or pass the
`.espf` or project directory before the command:

```sh
espforge driver add path/to/accel.kdl          # validate and copy into drivers/<tag>.kdl
espforge driver add --local path/to/accel.kdl  # validate and record in place
espforge driver add --dry-run path/to/accel.kdl
espforge driver list                           # tag, kind, crate, source, short hash
espforge driver update fx_accel                # re-hash a local driver, or re-fetch a remote one
espforge driver remove fx_accel --prune-cache  # forget it and delete an unused cache entry
espforge driver verify                         # re-hash the lock's drivers
espforge driver verify --refresh               # re-fetch recorded remote sources
```

`add` validates the manifest against the core schema before writing anything,
so a duplicate tag or a malformed manifest is refused with the schema's own
span. `gen`, `build` and `check` never fetch: they read `drivers/`,
`--driver-dir` and the cache. Only `driver add`, `driver update` and
`driver verify --refresh` reach a remote source.

Other `add` sources are an HTTPS gzipped tar archive (optionally pinned with
`--sha256`), `git+https://…#<rev>` (or `--rev`), and
`<tag>@<version> --registry https://…/index.json`. `file://` and `http://` need
`--allow-local-source` and are for fixtures.

---

## 7. The trust boundary

A manifest is executable input: its Rust type and constructor templates and
its dependency block are injected into generated code. The current checks are:

- manifests are parsed and validated before use; codegen templates are checked
  with `syn`, so unknown placeholders and malformed Rust are load errors;
- archive fetches are capped at 32 MiB download and 64 MiB / 4096 entries
  extracted, and refuse absolute paths, `..`, links and device nodes;
- Git fetches are pinned to a revision and run with prompts, hooks, system
  config and submodules disabled; the full commit is recorded;
- local dependency `path` values must stay inside the project or the manifest's
  parent directory;
- the lock records the manifest hash, the payload hash for fetched packages,
  and the exact source of every driver.

There is still no signature scheme. The checksum and lock protect a build
against a changed manifest; they do not prove who published it.

---

## 8. Build

The fixture manifest expects its crate at `../fx-accel-driver`, and the
fixture crate's `Cargo.toml` expects `espforge-runtime` at a repository
relative path. A working staged arrangement copies both and points the
crate's runtime path at the checkout:

```sh
tmp=$(mktemp -d)
mkdir -p "$tmp/src" "$tmp/drivers"
cp testing/fixtures/local-driver/project.espf "$tmp/src/"
cp -r testing/fixtures/local-driver/app "$tmp/src/app"
cp -r testing/fixtures/fx-accel-driver "$tmp/fx-accel-driver"
cp testing/fixtures/drivers/accel.kdl "$tmp/drivers/"
sed -i "s|../../../espforge-runtime|$PWD/espforge-runtime|" \
    "$tmp/fx-accel-driver/Cargo.toml"

espforge gen "$tmp/src/project.espf" \
    --driver-dir "$tmp/drivers" \
    --runtime-path "$PWD/espforge-runtime" --out "$tmp/build"
cd "$tmp/build" && cargo build --target riscv32imc-unknown-none-elf
```

The generated `src/generated.rs` names `espforge_driver_fx_accel::FxAccel` and
builds it as:

```rust
espforge_driver_fx_accel::FxAccel::new(
        espforge_runtime::embedded_hal_bus::i2c::CriticalSectionDevice::new(
            i2c0_bus.cs_cell(),
        ),
        16,
    )
    .map_err(|_| espforge_runtime::DeviceError {
        device: "accel",
        kind: espforge_runtime::DeviceErrorKind::Init,
    })?
```

The boot log names `accel` if the constructor fails.
