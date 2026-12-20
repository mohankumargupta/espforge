# espforge-runtime

The `no_std` runtime support library linked into generated firmware projects.
The generated `main` builds a `Context` with a logger and delay, and the user's
`app.rs` uses runtime types and handles. App code never names `esp-hal`
directly.

The crate also builds on the host so workspace tests can run. All `esp-hal`
code sits behind one target cfg; host tests exercise the target-free pieces.

## Start with these docs

- `crates/espforge-core/README.md` — how generated code is produced.
- `docs/004-journey-blink.md` — the blink example and the `Context` flow.

## Reading order

### 1. The public surface

1. `src/lib.rs` — read the crate docs first, especially "Per-instance storage".
   Then read the shared types in this order: `Logger`, `DeviceError`,
   `DeviceErrorKind`, `Delay`, `Led`, `Button`, `Bidirectional`, `OpenDrainPin`,
   `IrqPin`. The rest of the file is module wiring and re-exports.
2. `src/hw/config.rs` — the names generated code and driver manifests use
   instead of `esp-hal` types (`Level`, `Pull`, `SpiMode`, `Frequency`, pin
   constructors). Read this before the bus modules.

### 2. Target-free pieces

These compile and are tested on the host:

3. `src/clock.rs` — wall time, the `Clock` anchor and the NTP era.
4. `src/deferred.rs` — `Deferred` and `AsyncDeferred`, used when a device must
   be initialized after `app::setup`.
5. `src/logger.rs` — `FilteredLogger` and `FilterRule`, the logger configured by
   `<logger>`.

### 3. Hardware modules

Read `src/lib.rs`'s `hw` module body next to these files. Start with the shared
buses, then the feature-gated peripherals, then the radio and OTA support.

6. `src/hw/i2c.rs`, `src/hw/spi.rs`, `src/hw/uart.rs` — bus ownership, storage
   and shared access.
7. `src/hw/ledc.rs` — PWM channels and timer storage.
8. `src/hw/rmt.rs` — raw RMT channels (`<rmt>`, `<rmt_tx>`, `<rmt_rx>`).
9. `src/hw/pcnt.rs` — hardware pulse counters and quadrature encoders.
10. `src/hw/adc.rs` — on-chip ADC inputs.
11. `src/hw/wifi.rs` — the Wi-Fi station over `esp-radio` and `embassy-net`.
12. `src/hw/ota.rs` — dual-slot A/B OTA updates.

### 4. Network services

Nothing in `services/` names a pin or peripheral. Start at the module index,
then read the target-free protocol pieces, then each client.

13. `src/services/mod.rs` — the feature gates and re-exports.
14. `src/services/net.rs`, `url.rs`, `ws_proto.rs` — shared address lookup, URL
    parsing and WebSocket vocabulary. These are host-testable.
15. `src/services/rng.rs`, `tls.rs` — shared RNG and TLS helpers.
16. `src/services/http_client.rs` — outgoing HTTP/1.1 client.
17. `src/services/https_client.rs` — outgoing HTTPS client over TLS 1.3.
18. `src/services/ws_client.rs` and `wss_client.rs` — WebSocket clients.
19. `src/services/ntp.rs` — SNTP time sync.

## Features and target gates

The generated project selects features; nothing is always on except the core
runtime surface.

| Feature | Adds |
| --- | --- |
| `embassy` | Async delay, async buses and embassy support. |
| `wifi` | Wi-Fi station. Implies `embassy`. |
| `http-client` | HTTP client. Implies `wifi`. |
| `https-client` | HTTPS client. Implies `http-client`. |
| `ws-client` | WebSocket client. Implies `wifi`. |
| `wss-client` | Secure WebSocket client. Implies `ws-client`. |
| `ntp` | SNTP client. Implies `wifi`. |
| `ota` | A/B OTA updater. |
| `rmt`, `pcnt`, `adc` | Raw RMT, pulse counter and ADC peripherals. |

Target-only code uses `#[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]`.
When you add a type or feature, add the feature gate and a host test where the
code is target-free.

## Tests

- `tests/dst.rs` — deterministic simulation tests over mock streams, with manual
  future polling and explicit clock values.
- Unit tests live beside some modules (for example `clock.rs`, `logger.rs`).
- Run `cargo test -p espforge-runtime`.
- Target checks are in the `justfile` (`check-target`), across RISC-V chips and
  blocking/embassy feature sets.

## Read next

- `crates/espforge-drivers/README.md` — the device drivers built on this runtime.
- `crates/espforge-core/src/l2/emit/rust.rs` — the generated code that calls
  these types.
