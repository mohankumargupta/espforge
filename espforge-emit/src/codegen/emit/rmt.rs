//! Raw RMT channel fields: `<rmt_tx>` and `<rmt_rx>`.
//!
//! A channel is an endpoint, not a driver, so it gets no `Driver` record: it
//! moves one configured channel out of the `<rmt>` block and stores the
//! runtime wrapper the channel's direction names.

use espforge_elements::model::{RmtChannelDevice, RmtDirection};
use espforge_elements::{Board, Runtime};
use quote::{format_ident, quote};

use super::EmitCx;

/// Add one raw channel's field and initialiser to `cx`.
pub(super) fn emit(device: &RmtChannelDevice, board: &Board, cx: &mut EmitCx) {
    let name = format_ident!("{}", device.id.rust_name());
    let endpoint = super::bus::rmt_channel(cx, board, device);
    let asynchronous = board.meta.runtime == Runtime::Embassy;
    let ty = match (device.transport.direction(), asynchronous) {
        (RmtDirection::Tx, false) => quote! { espforge_runtime::BlockingRmtTxEndpoint },
        (RmtDirection::Tx, true) => quote! { espforge_runtime::AsyncRmtTxEndpoint },
        (RmtDirection::Rx, false) => quote! { espforge_runtime::BlockingRmtRxEndpoint },
        (RmtDirection::Rx, true) => quote! { espforge_runtime::AsyncRmtRxEndpoint },
    };
    if asynchronous {
        cx.device_field(quote! { pub #name: espforge_runtime::AsyncMutex<#ty>, });
        cx.device_init(quote! { #name: espforge_runtime::AsyncMutex::new(#endpoint), });
    } else {
        cx.device_field(quote! { pub #name: #ty, });
        cx.device_init(quote! { #name: #endpoint, });
    }
}
