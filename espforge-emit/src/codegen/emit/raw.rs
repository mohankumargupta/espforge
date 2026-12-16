//! Direct handles for buses that no device drives.
//!
//! A bus with no driver is still useful at runtime: an I2C scanner sweeps a
//! controller, a UART example echoes lines, and an SPI example talks to a
//! generic slave. Those buses become fields on `Devices` under the bus id, so
//! the app uses `device!(ctx, i2c0)` and no intermediate element is needed.
//!
//! A catalogue class exposes the handle its `codegen` templates describe; a
//! hand-written class (UART) emits its own. The walk itself knows no class
//! name, so a packaged peripheral gets a raw handle without touching this file.

use crate::codegen::values;
use crate::naming;
use espforge_ir::{Board, Node};
use espforge_schema::Runtime;
use espforge_schema::Schema;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::EmitCx;
use super::bus::{gpio, int, peripheral_access, runtime_type};

/// Emit a raw handle for one bus that no device binds to.
pub(super) fn emit_raw_bus(board: &Board, schema: &Schema, resource: &Node, cx: &mut EmitCx) {
    if let Some((ty, value)) = super::bus::catalogue_raw(cx, schema, board, resource) {
        emit_handle(cx, board, resource, ty, value);
        return;
    }
    if resource.tag == "uart" {
        emit_uart(cx, schema, board, resource);
    }
}

/// One catalogue handle as a `Devices` field, wrapped on an embassy board.
fn emit_handle(
    cx: &mut EmitCx,
    _board: &Board,
    resource: &Node,
    ty: TokenStream,
    value: TokenStream,
) {
    let name = format_ident!("{}", naming::rust_ident(resource.id.as_str()));
    if cx.runtime() == Runtime::Embassy {
        cx.device_field(quote! { pub #name: espforge_runtime::AsyncMutex<#ty>, });
        cx.device_init(quote! { #name: espforge_runtime::AsyncMutex::new(#value), });
    } else {
        cx.device_field(quote! { pub #name: #ty, });
        cx.device_init(quote! { #name: #value, });
    }
}

fn emit_uart(cx: &mut EmitCx, schema: &Schema, _board: &Board, resource: &Node) {
    let name = format_ident!("{}", naming::rust_ident(resource.id.as_str()));
    let recorded = (
        resource.text("peripheral"),
        resource.pin("tx"),
        resource.pin("rx"),
        resource.number("baud"),
    );
    let (Some(peripheral), Some(tx), Some(rx), Some(baud)) = recorded else {
        cx.bug(format!(
            "`<{}>` is missing a value the UART builder reads",
            resource.tag.as_str()
        ));
        return;
    };
    let peripheral = peripheral_access(cx, peripheral);
    let (Some(tx), Some(rx)) = (tx.pin(), rx.pin()) else {
        cx.bug(format!(
            "`<{}>` has an unresolved UART pin",
            resource.tag.as_str()
        ));
        return;
    };
    let tx = gpio(cx, tx.0);
    let rx = gpio(cx, rx.0);
    let baud = int(baud);
    let Ok(parity_token) = values::token(schema, &resource.tag, false, &resource.params, "parity")
    else {
        cx.bug(format!("`<{}>` records no UART parity", resource.tag));
        return;
    };
    let Ok(stop_token) = values::token(schema, &resource.tag, false, &resource.params, "stop_bits")
    else {
        cx.bug(format!("`<{}>` records no UART stop bits", resource.tag));
        return;
    };
    let parity = match parity_token {
        "none" => quote! { espforge_runtime::Parity::None },
        "even" => quote! { espforge_runtime::Parity::Even },
        "odd" => quote! { espforge_runtime::Parity::Odd },
        other => {
            cx.bug(format!("`<{}>` parity `{other}` is unknown", resource.tag));
            return;
        }
    };
    let stop_bits = match stop_token {
        "1" => quote! { espforge_runtime::StopBits::_1 },
        "2" => quote! { espforge_runtime::StopBits::_2 },
        other => {
            cx.bug(format!(
                "`<{}>` stop bits `{other}` is unknown",
                resource.tag
            ));
            return;
        }
    };
    let runtime = runtime_type(cx.runtime());
    let init = quote! {
        espforge_runtime::UartDevice::build(
            #peripheral,
            #tx,
            #rx,
            espforge_runtime::UartConfig {
                baudrate: #baud,
                data_bits: espforge_runtime::DataBits::_8,
                parity: #parity,
                stop_bits: #stop_bits,
            },
        )
        .expect("UART configuration failed")
    };
    // No second, exclusive lock: `UartDevice::lock` is what `device!` awaits,
    // and the port serialises each operation itself.
    cx.device_field(quote! {
        pub #name: espforge_runtime::UartDevice<#runtime>,
    });
    cx.device_init(quote! { #name: #init, });
}
