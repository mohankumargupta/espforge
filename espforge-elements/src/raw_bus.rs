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

use quote::{format_ident, quote};

use crate::bus_emit::{gpio, int, parity, peripheral_access, runtime_type, stop_bits};
use crate::element::EmitCx;
use crate::model::{Board, BusDevice, BusId, Runtime};
use crate::resource::Resource;

/// Emit a raw handle for every bus that no device binds to.
pub fn emit_raw_buses(board: &Board, cx: &mut EmitCx) {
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
        if let Some((ty, value)) = crate::bus_emit::catalogue_raw(cx, board, slot, resource) {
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
    ty: proc_macro2::TokenStream,
    value: proc_macro2::TokenStream,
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
    let peripheral = peripheral_access(resource.require_peripheral());
    let tx = gpio(resource.require_pin("tx").pin().0);
    let rx = gpio(resource.require_pin("rx").pin().0);
    let baud = int(resource.require_number("baud"));
    let framing = resource
        .framing()
        .copied()
        .expect("a uart resource records its framing");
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
                data_bits: esp_hal::uart::DataBits::_8,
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
