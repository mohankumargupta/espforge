//! The bundled driver manifests, embedded beside the schema that reads them.
//!
//! A driver's `.kdl` file is the whole of its specification: its attrs, its
//! `syn`-checked codegen templates and its dependency. They live in this crate
//! rather than in `espforge-drivers` so that the host crates composing the
//! schema (`espforge-elements`) do not depend on a target driver crate;
//! `espforge-drivers` stays a `no_std` crate of driver glue.
//!
//! The label is the path a user can open. `espforge-elements` composes these
//! with the core schema at run time. A new bundled driver is one file plus an
//! entry in [`DRIVER_MANIFESTS`].

/// Every bundled driver manifest, `(label, text)`, in schema order.
pub const DRIVER_MANIFESTS: &[(&str, &str)] = &[
    (
        "espforge-schema/manifests/ssd1306.kdl",
        include_str!("../manifests/ssd1306.kdl"),
    ),
    (
        "espforge-schema/manifests/pwm_led.kdl",
        include_str!("../manifests/pwm_led.kdl"),
    ),
    (
        "espforge-schema/manifests/ili9341.kdl",
        include_str!("../manifests/ili9341.kdl"),
    ),
    (
        "espforge-schema/manifests/scd4x.kdl",
        include_str!("../manifests/scd4x.kdl"),
    ),
    (
        "espforge-schema/manifests/adxl345.kdl",
        include_str!("../manifests/adxl345.kdl"),
    ),
    (
        "espforge-schema/manifests/sht31.kdl",
        include_str!("../manifests/sht31.kdl"),
    ),
    (
        "espforge-schema/manifests/sht4x.kdl",
        include_str!("../manifests/sht4x.kdl"),
    ),
    (
        "espforge-schema/manifests/ads111x.kdl",
        include_str!("../manifests/ads111x.kdl"),
    ),
    (
        "espforge-schema/manifests/bme680.kdl",
        include_str!("../manifests/bme680.kdl"),
    ),
    (
        "espforge-schema/manifests/mhz19b.kdl",
        include_str!("../manifests/mhz19b.kdl"),
    ),
    (
        "espforge-schema/manifests/hx711.kdl",
        include_str!("../manifests/hx711.kdl"),
    ),
    (
        "espforge-schema/manifests/dht22.kdl",
        include_str!("../manifests/dht22.kdl"),
    ),
    (
        "espforge-schema/manifests/tm1637.kdl",
        include_str!("../manifests/tm1637.kdl"),
    ),
    (
        "espforge-schema/manifests/rmt_tx.kdl",
        include_str!("../manifests/rmt_tx.kdl"),
    ),
    (
        "espforge-schema/manifests/rmt_rx.kdl",
        include_str!("../manifests/rmt_rx.kdl"),
    ),
    (
        "espforge-schema/manifests/ws2812_rmt.kdl",
        include_str!("../manifests/ws2812_rmt.kdl"),
    ),
    (
        "espforge-schema/manifests/pulse_counter.kdl",
        include_str!("../manifests/pulse_counter.kdl"),
    ),
    (
        "espforge-schema/manifests/rotary_encoder.kdl",
        include_str!("../manifests/rotary_encoder.kdl"),
    ),
];
