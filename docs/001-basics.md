# Basics: from an `.espf` file to a running app

This page is the first-project guide. It explains the two files you write — the
hardware spec and `src/app.rs` — how they connect, and the commands that turn
them into a flashable `no_std` Rust crate for an ESP32.

For the full syntax of the spec, see
[003-espf-file-format.md](003-espf-file-format.md). For writing your own
driver, see [002-external-driver-manifest.md](002-external-driver-manifest.md).

---

## 1. The mental model

`espforge` is a generator, not a runtime. You describe the board and the
behaviour; it writes a normal Cargo project that uses `esp-hal` (and optionally
embassy) directly.

```text
  YOU OWN                                ESPFORGE OWNS
  ───────                                ─────────────
  my-app.espf          ──┐
  src/app.rs           ──┼──► parse ─► check ─► lower ─► emit ──► build/
  substitutions.env    ──┤
  drivers/*.kdl        ──┤
  overlay files        ──┘
```

| You write | `espforge` writes |
|---|---|
| `my-app.espf` — chip, buses, devices, services | `build/Cargo.toml`, `build/build.rs` |
| `src/app.rs` — `setup` and `forever` | `build/src/generated.rs` — the devices and services |
| `substitutions.env` — values for `env:NAME` | `build/src/lib.rs` — `Context`, `device!` |
| `drivers/*.kdl` — local driver manifests | `build/src/bin/main.rs` — the entry point |
| `Cargo.extra.toml`, `diagram.json`, `partitions.csv`, `rust-toolchain.toml`, `.cargo/*.toml` | `build/src/app.rs` — a verbatim copy of yours |

`build/` is disposable. It is rewritten on every `espforge gen` or
`espforge build`, so an edit there is lost. Edit the spec, your app, or an
overlay instead.

A minimal project is two files:

```text
blink/
├── blink.espf           # the hardware
├── src/
│   └── app.rs           # the behaviour
└── build/               # generated; safe to delete
```

`espforge` finds the spec when given a directory, or when the current directory
holds exactly one `.espf`/`.espf.txt`. App logic is looked up at `src/app.rs`
first, then `app/rust/app.rs`.

---

## 2. Start from an example

Check that the host toolchain is ready:

```sh
espforge doctor
```

List the bundled examples, then scaffold one. With no flags, `new` asks for a
category, an example, a chip and a directory; with all three of `--example`,
`--chip` and `--dir` it never prompts:

```sh
espforge examples
espforge new --example blink --chip esp32c3 --dir blink
```

```text
new: created 'blink.espf' (esp32c3) in blink
  next: cd blink && espforge build
```

The directory must be absent or empty. `new` writes the spec, `src/app.rs`,
any `diagram.json` the example carries, a `.gitignore` for secrets, and a
commented `substitutions.env`. A chip the example was not built for is allowed;
the command prints a `note:` saying so.

`espforge gen --example blink --out <dir>` skips the project layout and writes
only the generated crate, which is handy in scripts.

---

## 3. The spec file

Here is the whole blink spec:

```xml
====================
BLINK EXAMPLE
====================

# espforge
  <project name="blink" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals

# devices
  <led id="red_led" pin="18" />

# services
```

The file has four sections. **All four `#` headers are required**, even when a
section is empty, and each may appear only once. Elements are self-closing tags
with `key="value"` attributes (a tag may span several lines); references use
`$id`. The complete grammar, comments, multi-line tags and diagnostics are in
[003-espf-file-format.md](003-espf-file-format.md).

| Section | Holds | Examples |
|---|---|---|
| `# espforge` | Project-wide settings | `<project>`, `<chip>`, `<runtime>`, `<console>`, `<logger>`, `<options>`, `<ota>` |
| `# peripherals` | The chip blocks you use | `<gpio>`, `<i2c>`, `<spi>`, `<uart>`, `<rmt>`, `<wifi>` |
| `# devices` | Drivers for parts on those buses | `<led>`, `<button>`, `<sht31>`, `<ssd1306>`, … |
| `# services` | Software on top of the hardware | `<wifi_station>`, `<http_client>`, `<ntp>`, … |

### 3.1 `# espforge`

| Element | required | Notes |
|---|---|---|
| `<project name="..." />` | yes | Becomes the crate name: lowercased, other characters become `_`. |
| `<chip type="esp32c3" />` | yes | Any chip `espforge` supports. |
| `<runtime type="blocking" />` | yes | `blocking` or `embassy`. |
| `<console type="uart" />` | no | `uart` (default) or `jtag-serial` on chips with USB-Serial-JTAG. |
| `<logger level="info" />` | no | Per-subsystem filtering; without it, `ESP_LOG` is read at runtime. |
| `<options defaults="true" />` | no | Fill unspecified build options from their defaults. |
| `<ota />` | no | A/B updates; adds `ctx.ota`. |

### 3.2 `# peripherals`

You declare only the blocks the project uses. Each gets an `id` that devices
refer to:

| Tag | Required attributes | Optional |
|---|---|---|
| `<gpio>` | `id`, `pin` | `direction` (`output`, `input`, `bidirectional`) |
| `<i2c>` | `id`, `sda`, `scl` | `frequency` (default `100kHz`) |
| `<spi>` | `id`, `sclk`, `mosi` | `miso`, `mode` (`0`–`3`), `frequency` (default 1 MHz), `cs` for raw-bus use |
| `<uart>` | `id`, `tx`, `rx` | `uart` (e.g. `UART1`), `baud_rate` (default `115200`), `parity`, `stop_bits` |
| `<rmt>` | `id` | `frequency` |
| `<wifi>` | `id` | — |

```xml
# peripherals
  <i2c id="i2c0" sda="6" scl="7" frequency="400kHz" />
```

The `id` of a bus is not free-form: `i2c0`, `spi2`, `uart1` name the esp-hal
peripheral that gets built.

### 3.3 `# devices`

A device is a driver for a specific part. It binds to a bus with `bus="$id"` and
carries its own `address` (I²C) or `cs` (SPI):

```xml
# devices
  <ssd1306 id="oled" bus="$i2c0" address="0x3C" size="128x64" />
```

`<led>` and `<button>` need no bus:

```xml
  <led id="red_led" pin="7" />
  <button id="button" pin="9" pull_up="true" />
```

The available device tags and their attributes come from driver manifests in
crates/espforge-core/data/manifests/ and compiled into `espforge`, plus any `drivers/*.kdl` beside your spec. Every
manifest carries examples, and `espforge driver list` shows the drivers a
project has recorded. Writing a manifest is covered in
[002-external-driver-manifest.md](002-external-driver-manifest.md).

### 3.4 `# services`

Services are software, not hardware. They refer to devices or peripherals, and
network clients refer to a service that provides a network:

```xml
# peripherals
  <wifi id="radio" />

# services
  <wifi_station id="home" wifi="$radio"
      ssid="env:WIFI_SSID" password="env:WIFI_PASSWORD" />
  <ntp id="ntp" network="$home" />
```

Network services need `<runtime type="embassy" />`: a blocking project cannot
have a radio.

### 3.5 Values worth knowing

* **Pin numbers** are bare GPIO numbers (`pin="18"`) or `$<gpio>` references
  (`dc="$gpio4"`), which are also checked against the `<gpio>`'s direction.
* **`env:NAME`** in any attribute value is replaced before validation, from
  `substitutions.env` beside the spec or the process environment (the
  environment wins). The scaffolded `.gitignore` keeps that file out of git.
* **`init="deferred"`** (on drivers that offer it) moves construction out of
  boot and into your app; see §5.

---

## 4. The app file

`src/app.rs` is ordinary Rust. It must define `setup` and `forever`, and it
receives a `Context`:

```rust
pub struct Context {
    pub logger: espforge_runtime::Logger,
    pub delay: espforge_runtime::Delay,
    pub devices: Devices,
    pub services: Services,
    // pub ota: espforge_runtime::Ota,   // only with <ota />
}
```

`Devices` and `Services` are generated structs with one field per element `id`.

### 4.1 Blocking

```rust
use crate::Context;

pub fn setup(ctx: &mut Context) {
    ctx.logger.info("blink example");
}

pub fn forever(ctx: &mut Context) {
    let led = device!(ctx, red_led);
    led.toggle();
    ctx.delay.delay_ms(1000);
}
```

The generated `main` builds the devices, calls `setup` exactly once, then calls
`forever` in an infinite loop. `device!(ctx, id)` hands out `&mut` access to
`ctx.devices.id` (the `component!` alias is kept for old code).

### 4.2 Embassy (async)

```rust
use crate::{device, Context};
use embassy_executor::Spawner;

pub async fn setup(ctx: &'static Context, _spawner: Spawner) {
    ctx.logger.info("blink async example");
}

pub async fn forever(ctx: &'static Context) {
    let mut led = device!(ctx, red_led);
    led.toggle();
    ctx.delay.delay_ms(1000).await;
}
```

The generated entry point uses `#[esp_rtos::main]`, awaits `setup(ctx, spawner)`,
then awaits `forever` in a loop. Here `device!` awaits the device's `AsyncMutex`
and yields a guard, so the guard may be held across an `await`:

```rust
let mut led = device!(ctx, red_led);
```

`setup` receives the embassy `Spawner`. Spawn background tasks from there; the
generated `crate::signal!` macro declares a cross-task signal:

```rust
crate::signal!(BUTTON_PRESSED);

#[embassy_executor::task]
async fn button_task(ctx: &'static Context) {
    loop {
        device!(ctx, button).wait_for_pressed().await;
        BUTTON_PRESSED.signal(());
    }
}

pub async fn setup(ctx: &'static Context, spawner: Spawner) {
    spawner.spawn(button_task(ctx).unwrap());
}
```

### 4.3 Logging and timing

`ctx.logger` has `error`, `warn` and `info`; they take a `format_args!` when you
need interpolation:

```rust
ctx.logger.info(format_args!("CO2 {} ppm", measurement.co2_ppm));
```

`ctx.delay` is `espforge_runtime::Delay`:

```rust
ctx.delay.delay_ms(1000);          // blocking
ctx.delay.delay_ms(1000).await;    // embassy
```

### 4.4 Services

Reach a service with `service!(ctx, id)`:

```rust
let wifi = service!(ctx, home);
```

A service is not a device: it lives in `ctx.services`, and `service!` always
returns a shared reference.

---

## 5. Boot versus deferred devices

A driver is constructed either when the board boots, in `Devices::new`, or
later, when your app calls `init()`.

| | `init="boot"` (default) | `init="deferred"` |
|---|---|---|
| Built in | `Devices::new`, before `setup` | on the first `device!(ctx, id).init()` |
| `Devices` field | the driver itself | `espforge_runtime::Deferred<Factory>` |
| Failure | `Devices::new` returns `DeviceError`; `main` logs it and stops | your app handles the `Result` |
| Async drivers | not possible | required |

Why defer? A device can be probed after boot so a missing sensor becomes a
logged warning instead of a dead board, and an async driver has no synchronous
place to run its constructor before the executor starts.

A deferred device from the `i2c_multi` example, in blocking code:

```rust
pub fn setup(ctx: &mut Context) {
    match device!(ctx, air).init() {
        Ok(air) => {
            if let Err(error) = air.start() {
                ctx.logger.warn(format_args!("SCD4x start failed: {error:?}"));
            }
        }
        Err(error) => ctx.logger.warn(format_args!("SCD4x absent: {error}")),
    }
}

pub fn forever(ctx: &mut Context) {
    match device!(ctx, air).init() {
        Ok(air) => match air.read() {
            Ok(measurement) => ctx.logger.info(format_args!(
                "CO2 {} ppm", measurement.co2_ppm
            )),
            Err(error) => ctx.logger.warn(format_args!("read failed: {error:?}")),
        },
        Err(error) => ctx.logger.warn(format_args!("init failed: {error}")),
    }

    ctx.delay.delay_ms(5000);
}
```

The first `init()` constructs the device; later calls return the same slot, so
the loop reads rather than rebuilding it. On an embassy board the call is
`device!(ctx, air).init().await`. Every failure is a `DeviceError` carrying the
device's `id`, so a log line names the part that did not answer.

`init="deferred"` is offered by drivers whose manifest declares it; a manifest
opts in with a normal `init` attribute, as described in
[002-external-driver-manifest.md](002-external-driver-manifest.md) §4.

---

## 6. The build loop

```sh
cd blink

espforge check      # validate, write nothing
espforge gen        # write build/ only
espforge build      # write build/ and run cargo build
espforge build --release
```

| Command | Reads | Writes | Compiles |
|---|---|---|---|
| `espforge check` | spec, app logic, overlays, driver lock | nothing | no |
| `espforge gen` | same | `build/` | no |
| `espforge build` | same | `build/` | yes, `cargo build` |

A passing `check` is not a promise that `build` succeeds — it stops before
generation — and its success line says so:

```text
check: './blink.espf' is valid; `espforge build` verifies the generated project
```

`gen` reports where it wrote the crate and what to do next:

```text
gen: wrote 'blink' to /tmp/espf-doc-blink
  next: espforge build
```

`--out <dir>` (default `build`) changes the output directory. The spec is the
source of truth, but flags override it for one run — `--chip`, `--runtime`,
`--name`, `--console`, `--option name=value`, `-D <driver-dir>` — and a `note:`
is printed when an override changes something. `--example` replaces the spec
argument with a bundled example.

### 6.1 Scripted output

`check`, `gen`, `build`, `doctor` and `examples` take `--format json` and write
one envelope to stdout instead of the terminal report:

```sh
espforge check --example blink --format json
espforge gen --example blink --out /tmp/blink --format json | jq '.files[].path'
```

The exit code is unchanged (0 success, 1 the input is at fault, 2 espforge or
the OS), so a script can branch on the status and still read the details. The
envelope is `{ "schema": 1, "command": …, "ok": … }` plus:

| Key | On | What it is |
|---|---|---|
| `project` | `check`, `gen`, `build` | `name`, `chip`, `runtime` after overrides |
| `diagnostics` | `check`, `gen` | `code`, `severity`, `message`, `labels` (each with a byte `span`), `help`, `suggestions` |
| `warnings` | `check`, `gen`, `build` | the `note:` / `warning:` lines, as strings |
| `files` | `gen`, `build` | `path` and SHA-256 of every written file |
| `checks`, `chips` | `doctor` | the environment checks and the per-chip readiness rows |
| `examples` | `examples` | `key`, `category`, `name`, `title` |
| `error` | any failure | the one line a human would have seen |

A failing run carries `"ok": false` and either `diagnostics` (located) or
`error` (one line). The shape is versioned and pinned by
[`crates/espforge/tests/fixtures/json/schema-1.json`](../crates/espforge/tests/fixtures/json/schema-1.json).

Everything generated is ordinary Cargo:

```text
build/
├── Cargo.toml
├── build.rs
├── README.txt
├── rust-toolchain.toml
├── diagram.json / wokwi.toml
├── .cargo/{config.toml, esp-config.toml}
├── .espforge/source.espf.txt
└── src/
    ├── app.rs          # copied from your project
    ├── generated.rs    # buses, devices, services
    ├── lib.rs          # Context, device!, service!, signal!
    └── bin/main.rs     # entry point
```

If a build cannot find a target, linker or flashing tool, run `espforge doctor`:
it checks the host Rust toolchain and the installed targets.

---

## 7. Optional files and overlays

Drop these beside the spec and they are applied on the next build:

| File | Effect |
|---|---|
| `substitutions.env` | `KEY=VALUE` values for `env:NAME`; never copied into `build/`. |
| `drivers/*.kdl` | Local driver manifests, read from `drivers/` beside the spec. |
| `Cargo.extra.toml` | Extra dependencies, patches, lints, profiles. **Put crates you add yourself here**: `build/Cargo.toml` is generated. |
| `partitions.csv` | Custom flash partition table, passed to `espflash`. |
| `rust-toolchain.toml` | Custom channel/targets. |
| `.cargo/config.toml` | Custom runner and rustflags. |
| `.cargo/esp-config.toml` (or `./esp-config.toml`) | `ESP_LOG` and `[env]` settings. |
| `diagram.json` / `wokwi.toml` | Custom Wokwi circuit and configuration; placeholders such as `{{ <id>.pin }}` are filled from the board. |

The lockfile `.espforge/drivers.lock` records the driver manifests a project
uses; `espforge driver add|list|update|remove|verify` manage it, and generation
refuses a manifest that no longer matches the lock.

---

## 8. When something is wrong

Diagnostics point at the file and line. A typo in an attribute:

```text
error: unknown attribute
  --> broken.espf:10:31
   |
10 |   <sht31 id="air" bus="$i2c0" adress="0x44" />
   |                               ^^^^^^ <sht31 id="air"> unknown attribute `adress`; expected one of: id, bus, address, init, delay

❌ Found 1 problem(s) in 'broken.espf'; fix them and re-run.
```

| Symptom | Usually means |
|---|---|
| `E0104`, a missing section | One of the four `#` headers is absent. All four are required, even empty. |
| Unknown tag or attribute | A typo, or a driver that is not installed. The error lists the valid names. |
| `E0103`, section twice | Merge the two blocks; the first one is kept. |
| `missing .../src/app.rs` | The app file is not beside the spec. Move it to `src/app.rs` or `app/rust/app.rs`. |
| `build` fails with ``no field `x` on `Devices` `` | The app uses an `id` the spec does not declare. Field names are the element ids. |
| `build` fails with a signature mismatch in `app.rs` | The file is written for the other runtime. Blocking is `fn setup(&mut Context)`; embassy is `async fn setup(&'static Context, Spawner)`. |
| `new` refuses the directory | It must be absent or empty. |
| `build` cannot find the target or linker | Host toolchain, not the project. Run `espforge doctor` and install what it lists. |

`check` catches the spec and the files around it; Cargo errors are the only
place that some problems (a wrong method on a driver, a missing crate) appear.
Reading `build/src/generated.rs` is the fastest way to see what your spec
actually became.

---

## 9. Where to go next

* [003-espf-file-format.md](003-espf-file-format.md) — every syntax rule,
  comments, multi-line tags, `env:` substitution and diagnostics.
* [002-external-driver-manifest.md](002-external-driver-manifest.md) — write a
  `.kdl` manifest for a part that has no bundled driver.
* `espforge examples` — the full catalogue; `espforge new` copies one as an
  editable project.
* [`architecture/journey-blink.md`](../architecture/journey-blink.md) and the
  other journey documents — what the generated crate does internally.
* [`README.md`](../README.md) — install, `doctor`, Wokwi and the project layout.
