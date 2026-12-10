//! The pin-device tier's emitted field: one runtime type per recipe.
//!
//! Lowering already read the recipe, claimed the pin and recorded the
//! direction-specific flag; this is the one place that turns that record into
//! a `Devices` field. The tag never appears here.

use espforge_elements::model::{PinDevice, PinDeviceKind};
use espforge_elements::{Board, Runtime};
use quote::{format_ident, quote};

use super::EmitCx;

/// Add one pin device's field and initialiser to `cx`.
pub(super) fn emit(device: &PinDevice, board: &Board, cx: &mut EmitCx) {
    let name = format_ident!("{}", device.id.rust_name());
    let gpio = format_ident!("GPIO{}", device.pin.pin().0);
    let runtime = &device.runtime;
    let flag = match device.kind {
        PinDeviceKind::Output { active_low } => active_low,
        PinDeviceKind::Input { pull_up } => pull_up,
    };
    let init = quote! {
        #runtime::new(
            unsafe { registry.peripherals.#gpio.clone_unchecked() },
            #flag,
        )
    };

    // One accessor for every device: on an embassy board the container is
    // an `AsyncMutex`, so `device!` can always call `.lock().await`.
    if board.meta.runtime == Runtime::Embassy {
        cx.field(quote! { pub #name: espforge_runtime::AsyncMutex<#runtime>, });
        cx.init(quote! {
            #name: espforge_runtime::AsyncMutex::new(
                #init,
            ),
        });
    } else {
        cx.field(quote! { pub #name: #runtime, });
        cx.init(quote! { #name: #init, });
    }
}
