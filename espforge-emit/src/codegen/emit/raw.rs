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

use espforge_elements::{Board, BusDevice, BusId, Resource, Runtime};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::EmitCx;
use super::bus::{gpio, int, parity, peripheral_access, runtime_type, stop_bits};

/// Emit a raw handle for every bus that no device binds to.
pub(super) fn emit_raw_buses(board: &Board, cx: &mut EmitCx) {
    let bound: Vec<BusId> = board
        .devices
        .iter()
        .filter_map(|device| device.as_bus().map(BusDevice::bus))
        .collect();
    for (index, resource) in board.resources.buses().iter().enumerate() {
        let slot = BusId(index);
        if bound.contains(&slot) {
            continue;
        }
        if let Some((ty, value)) = super::bus::catalogue_raw(cx, board, slot, resource) {
            emit_handle(cx, board, resource, ty, value);
            continue;
        }
        if resource.class() == "uart" {
            emit_uart(cx, board, resource);
        }
        // `<rmt>` with no channel is intentionally field-less: `Rmt` is a
        // bucket of unconfigured channel creators and cannot own a pin, so a
        // raw handle would expose nothing usable. Raw pulse access is always an
        // `<rmt_tx>`/`<rmt_rx>` channel (or a `bus "rmt"` driver), never
        // `<rmt>` itself.
    }
}

/// One catalogue handle as a `Devices` field, wrapped on an embassy board.
fn emit_handle(
    cx: &mut EmitCx,
    board: &Board,
    resource: &Resource,
    ty: TokenStream,
    value: TokenStream,
) {
    let name = format_ident!("{}", resource.id().rust_name());
    if board.meta.runtime == Runtime::Embassy {
        cx.device_field(quote! { pub #name: espforge_runtime::AsyncMutex<#ty>, });
        cx.device_init(quote! { #name: espforge_runtime::AsyncMutex::new(#value), });
    } else {
        cx.device_field(quote! { pub #name: #ty, });
        cx.device_init(quote! { #name: #value, });
    }
}

fn emit_uart(cx: &mut EmitCx, board: &Board, resource: &Resource) {
    let name = format_ident!("{}", resource.id().rust_name());
    let recorded = (
        resource.peripheral(),
        resource.pin("tx"),
        resource.pin("rx"),
        resource.number("baud"),
    );
    let (Some(peripheral), Some(tx), Some(rx), Some(baud)) = recorded else {
        cx.bug(format!(
            "`<{}>` is missing a value the UART builder reads",
            resource.class()
        ));
        return;
    };
    let peripheral = peripheral_access(cx, peripheral);
    let tx = gpio(cx, tx.pin().0);
    let rx = gpio(cx, rx.pin().0);
    let baud = int(baud);
    let Some(framing) = resource.framing().copied() else {
        cx.bug(format!("`<{}>` records no UART framing", resource.class()));
        return;
    };
    let parity = parity(framing.parity);
    let stop_bits = stop_bits(framing.stop_bits);
    let runtime = runtime_type(board.meta.runtime);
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
