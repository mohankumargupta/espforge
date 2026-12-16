//! The `esp_hal` spellings emission is allowed to name.
//!
//! Every peripheral template, pin constructor and device type in the
//! catalogue names `espforge_runtime::*`, so a HAL upgrade reaches one crate.
//! Two things cannot be re-exported that way, because the generated file
//! itself must spell them: the type of a handle moved out of `Peripherals`,
//! and the entry point that installs the runtime's scheduler.
//!
//! Both live here, behind one struct. A second backend (`esp-idf`) restates
//! this file; it does not edit `rust.rs` or `device.rs`. The trait is not
//! written yet: see `research/22-substrate-seam.md` for the trigger.

use espforge_schema::Runtime;
use proc_macro2::{Ident, TokenStream};

/// The HAL a generated project boots on.
///
/// A plain struct with associated functions: the names are all this module
/// holds, and no state crosses the seam.
pub(crate) struct EspHal;

impl EspHal {
    /// The type of one handle moved out of `Peripherals`.
    ///
    /// This is the claim-parameter type of `Devices::new`, a `<reserve>`
    /// field, and the raw half a deferred factory stores: one spelling, so a
    /// project cannot claim a pin into two incompatible types.
    pub(crate) fn peripheral(handle: &Ident) -> TokenStream {
        quote::quote! { esp_hal::peripherals::#handle<'static> }
    }

    /// The boot call, bound to `binding`: `let peripherals = esp_hal::init(..)`.
    ///
    /// Called for its side effects even when nothing is moved, which is why
    /// the caller chooses the binding name (`_peripherals` when unused).
    pub(crate) fn init(binding: &Ident) -> TokenStream {
        quote::quote! { let #binding = esp_hal::init(esp_hal::Config::default()); }
    }

    /// The single destructuring line that moves the named handles out of
    /// `Peripherals`, so a double move is `error[E0382]`.
    pub(crate) fn split(moved: &[Ident]) -> TokenStream {
        quote::quote! {
            let esp_hal::peripherals::Peripherals { #(#moved,)* .. } = peripherals;
        }
    }

    /// The entry point: blocking `main`, or the RTOS scheduler's `main`.
    pub(crate) fn main_attribute(runtime: Runtime) -> TokenStream {
        match runtime {
            Runtime::Blocking => quote::quote! { #[esp_hal::main] },
            Runtime::Embassy => quote::quote! { #[esp_rtos::main] },
        }
    }

    /// The scheduler timer import, embassy only.
    pub(crate) fn scheduler_import() -> TokenStream {
        quote::quote! { use esp_hal::timer::timg::TimerGroup; }
    }

    /// The scheduler's timer, taken from the `Peripherals` that `main()` moved.
    pub(crate) fn scheduler_start() -> TokenStream {
        quote::quote! {
            let timg0 = TimerGroup::new(TIMG0);
            esp_rtos::start(timg0.timer0, FROM_CPU_INTR0);
        }
    }

    /// A one-second wait for a boot that cannot continue.
    ///
    /// Used by the two failure arms that have no `Result` to return: a failed
    /// `Ota::new` and a failed `Devices::new`. The device is named in the log
    /// line before it, so the wait is short enough to read and long enough not
    /// to flood the console.
    pub(crate) fn halt() -> TokenStream {
        quote::quote! { esp_hal::delay::Delay::new().delay_millis(1_000); }
    }
}
