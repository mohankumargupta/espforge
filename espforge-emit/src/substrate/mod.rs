//! What a generated project still asks of the silicon layer.
//!
//! The peripheral catalogue and `espforge-runtime` own every bus, pin and
//! device spelling, so this module is small on purpose: only the entry point
//! and the handle type a claim parameter takes are the HAL's. Phase 7 of
//! `plan-orthogonal-rewrite.md` counts them once and writes down the seam in
//! `research/22-substrate-seam.md`.

pub(crate) mod esp_hal;
