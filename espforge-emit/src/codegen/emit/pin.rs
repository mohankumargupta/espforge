//! The pin-device tier's emitted field: one runtime type per recipe.
//!
//! Lowering already read the recipe, claimed the pin and recorded the
//! direction-specific flag; this is the one place that turns that record into
//! a `Devices` field. The tag never appears here.

use espforge_ir::model::{PinDevice, PinDeviceKind};
use espforge_ir::{Board, Runtime};
use espforge_schema::RustPath;
use quote::{format_ident, quote};

use super::EmitCx;

/// Add one pin device's field and initialiser to `cx`.
pub(super) fn emit(device: &PinDevice, board: &Board, cx: &mut EmitCx) {
    let name = format_ident!("{}", device.id.rust_name());
    let gpio = super::bus::gpio(cx, device.pin.pin().0);
    let Ok(runtime) = RustPath::parse(&device.runtime) else {
        cx.bug(format!(
            "pin device `<{}>` has a runtime that is not a Rust path",
            device.tag
        ));
        return;
    };
    let flag = match device.kind {
        PinDeviceKind::Output { active_low } => active_low,
        PinDeviceKind::Input { pull_up } => pull_up,
    };
    let init = quote! {
        #runtime::new(
            #gpio,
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
