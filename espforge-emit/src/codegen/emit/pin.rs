//! The pin-device tier's emitted field: one runtime type per recipe.
//!
//! Lowering already read the recipe, claimed the pin and recorded the
//! direction-specific flag; this is the one place that turns that record into
//! a `Devices` field. The tag never appears here.

use espforge_ir::{Board, Node};
use espforge_schema::Runtime;
use espforge_schema::RustPath;
use quote::{format_ident, quote};

use super::EmitCx;
use crate::naming;

/// Add one pin device's field and initialiser to `cx`.
pub(super) fn emit(device: &Node, _board: &Board, cx: &mut EmitCx) {
    let name = format_ident!("{}", naming::rust_ident(device.id.as_str()));
    let Some(pin) = device.pin("pin").and_then(|line| line.pin()) else {
        cx.bug(format!(
            "pin device `<{}>` has no resolved chip pin",
            device.tag
        ));
        return;
    };
    let gpio = super::bus::gpio(cx, pin.0);
    let Some(runtime_text) = device.text("runtime") else {
        cx.bug(format!("pin device `<{}>` has no runtime path", device.tag));
        return;
    };
    let Ok(runtime) = RustPath::parse(runtime_text) else {
        cx.bug(format!(
            "pin device `<{}>` has a runtime that is not a Rust path",
            device.tag
        ));
        return;
    };
    let flag = match device.pin("pin").map(|line| line.direction()) {
        Some(espforge_ir::Direction::Input) => device.flag("pull_up"),
        _ => device.flag("active_low"),
    };
    let init = quote! {
        #runtime::new(
            #gpio,
            #flag,
        )
    };

    // One accessor for every device: on an embassy board the container is
    // an `AsyncMutex`, so `device!` can always call `.lock().await`.
    if cx.runtime() == Runtime::Embassy {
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
