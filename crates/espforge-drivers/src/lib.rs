//! espforge-drivers: device drivers for generated firmware projects.
//!
//! Drivers wrap third-party crates and expose the types and operations app
//! code uses, so a generated project never names the vendor crate directly.
//! They depend on [`espforge_runtime`] for the bus handles and delays the
//! generated `Components` struct hands out.
//!
//! Target-only in practice, but the crate compiles on the host too (the
//! esp-hal parts live behind one cfg), so `cargo build`/`cargo test` on the
//! workspace work.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_types,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_types,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]

/// Every bundled tag, in sorted manifest-stem order.
///
/// `sht31`, `sht4x`, `ads111x`, `bme680`, `mhz19b`, `hx711`, `dht22`,
/// `tm1637`, `rmt_tx`, `rmt_rx`, `bh1750`, `ds3231`, `nxp74hc595` and
/// `sgp30` are manifest only: they name their published crates directly, so
/// they have no feature and no module below.
pub const TAGS: &[&str] = &[
    "ads111x",
    "adxl345",
    "bh1750",
    "bme680",
    "dht22",
    "ds3231",
    "hx711",
    "ili9341",
    "mhz19b",
    "nxp74hc595",
    "pulse_counter",
    "pwm_led",
    "rmt_rx",
    "rmt_tx",
    "rotary_encoder",
    "scd4x",
    "sgp30",
    "sht31",
    "sht4x",
    "ssd1306",
    "tm1637",
    "ws2812_rmt",
];

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ssd1306"
))]
pub mod ssd1306;

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ssd1306"
))]
pub use ssd1306::*;

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ili9341"
))]
pub mod ili9341;

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ili9341"
))]
pub use ili9341::*;

#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    all(
        any(target_arch = "riscv32", target_arch = "xtensa"),
        feature = "scd4x"
    )
))]
pub mod scd4x;

#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    all(
        any(target_arch = "riscv32", target_arch = "xtensa"),
        feature = "scd4x"
    )
))]
pub use scd4x::*;

#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    all(
        any(target_arch = "riscv32", target_arch = "xtensa"),
        feature = "adxl345"
    )
))]
pub mod adxl345;

#[cfg(any(
    not(any(target_arch = "riscv32", target_arch = "xtensa")),
    all(
        any(target_arch = "riscv32", target_arch = "xtensa"),
        feature = "adxl345"
    )
))]
pub use adxl345::*;

/// The pure WS2812 timing table is always available so its host tests run;
/// the channel wrappers inside are target- and feature-gated.
/// The LEDC PWM output (`pwm_led`): the channel and its timer storage live in
/// `espforge-runtime`, and this re-export keeps the manifest's type path in the
/// driver crate like every other bundled tag.
#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "pwm-led"
))]
pub use espforge_runtime::PwmChannel;

/// The PCNT pulse counter and quadrature encoder (`pulse_counter`,
/// `rotary_encoder`): the unit enum and both wrappers live in
/// `espforge-runtime`, and this re-export keeps the manifests' type paths in
/// the driver crate like every other bundled tag.
#[cfg(all(any(target_arch = "riscv32", target_arch = "xtensa"), feature = "pcnt"))]
pub use espforge_runtime::{PcntUnit, PulseCounter, RotaryEncoder};

pub mod ws2812;

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ws2812-rmt"
))]
pub use ws2812::Ws2812Rmt;

#[cfg(all(
    any(target_arch = "riscv32", target_arch = "xtensa"),
    feature = "ws2812-rmt-async"
))]
pub use ws2812::AsyncWs2812Rmt;
