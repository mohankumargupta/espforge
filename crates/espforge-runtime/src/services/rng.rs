//! `EspRng`: `esp-hal`'s RNG, wrapped as the `rand_core` 0.6 traits.
//!
//! Both TLS (`embedded-tls`'s cipher suites) and the WebSocket clients (the
//! handshake nonce and the per-frame client mask) need randomness. `esp-hal`
//! implements `RngCore` but not the `CryptoRng` marker, so the wrapper is what
//! supplies it. One definition here, so a protocol can be added without
//! copying the four forwarding methods again.

use rand_core::{CryptoRng, RngCore};

/// `esp-hal`'s RNG as a `rand_core` 0.6 source.
#[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
pub(crate) struct EspRng(esp_hal::rng::Rng);

#[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
impl EspRng {
    pub(crate) fn new() -> Self {
        Self(esp_hal::rng::Rng::new())
    }
}

/// Host shim: deterministic bytes so a simulated session can be replayed.
/// Never compiled for firmware.
#[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
pub(crate) struct EspRng {
    state: u64,
}

#[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
impl EspRng {
    pub(crate) fn new() -> Self {
        Self {
            state: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl RngCore for EspRng {
    #[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }

    #[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
    fn next_u32(&mut self) -> u32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state as u32
    }

    #[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
    fn next_u64(&mut self) -> u64 {
        ((self.0.random() as u64) << 32) | self.0.random() as u64
    }

    #[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
    fn next_u64(&mut self) -> u64 {
        let high = u64::from(self.next_u32());
        let low = u64::from(self.next_u32());
        (high << 32) | low
    }

    #[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.read(dest);
    }

    #[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for byte in dest {
            *byte = self.next_u32() as u8;
        }
    }

    #[cfg(any(target_arch = "riscv32", target_arch = "xtensa"))]
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest);
        Ok(())
    }

    #[cfg(not(any(target_arch = "riscv32", target_arch = "xtensa")))]
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl CryptoRng for EspRng {}
