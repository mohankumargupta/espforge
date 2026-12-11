//! Shared emission helpers for bus construction and endpoints.
//!
//! A catalogue class is built from its `peripherals.kdl` `codegen` templates
//! ([`super::templates`]); a hand-written class (UART, RMT) keeps its own
//! builder below. The helpers here (`gpio`, `peripheral_access`, `rate`, ...)
//! are the nouns both paths share.

use espforge_elements::model::{Parity, StopBits};
use espforge_elements::{
    Board, BusId, BusMode, Resource, ResourceBinding, RmtChannelDevice, RmtDirection, RmtLevel,
    Runtime,
};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

use super::EmitCx;

/// The resource `bus`, when it is a `class` peripheral.
fn resource_of<'a>(board: &'a Board, bus: BusId, class: &str) -> Option<&'a Resource> {
    board
        .resources
        .bus(bus)
        .filter(|resource| resource.class() == class)
}

/// The esp-hal driver-mode type for the project's runtime.
///
/// Only a device that is inherently tied to the scheduler (a UART read that
/// awaits) uses this; a bus's mode comes from [`Board::bus_mode`].
pub(crate) fn runtime_type(runtime: Runtime) -> TokenStream {
    match runtime {
        Runtime::Blocking => quote! { espforge_runtime::Blocking },
        Runtime::Embassy => quote! { espforge_runtime::Async },
    }
}

/// The `GPIO<pin>` local `Devices::new` destructures out of `Peripherals`.
pub(crate) fn gpio(cx: &mut EmitCx, pin: u8) -> TokenStream {
    let gpio = format_ident!("GPIO{}", pin);
    cx.claim(&gpio.to_string());
    quote! { #gpio }
}

/// The `<name>` local `Devices::new` destructures out of `Peripherals`.
pub(crate) fn peripheral_access(cx: &mut EmitCx, name: &str) -> TokenStream {
    let peripheral = format_ident!("{}", name);
    cx.claim(&peripheral.to_string());
    quote! { #peripheral }
}

/// An integer literal spelled as the templates spell it: no type suffix.
pub(crate) fn int(value: u32) -> Literal {
    Literal::u32_unsuffixed(value)
}

/// `espforge_runtime::Frequency::from_khz(<khz>)`.
pub(crate) fn rate(khz: u32) -> TokenStream {
    let khz = int(khz);
    quote! { espforge_runtime::Frequency::from_khz(#khz) }
}

pub(crate) fn parity(value: Parity) -> TokenStream {
    match value {
        Parity::None => quote! { espforge_runtime::Parity::None },
        Parity::Even => quote! { espforge_runtime::Parity::Even },
        Parity::Odd => quote! { espforge_runtime::Parity::Odd },
    }
}

pub(crate) fn stop_bits(value: StopBits) -> TokenStream {
    match value {
        StopBits::One => quote! { espforge_runtime::StopBits::_1 },
        StopBits::Two => quote! { espforge_runtime::StopBits::_2 },
    }
}

/// The resource `bus`, when its class declares emission templates.
fn codegen_resource<'a>(board: &'a Board, bus: BusId) -> Option<&'a Resource> {
    board
        .resources
        .bus(bus)
        .filter(|resource| resource.codegen.is_some())
}

/// The catalogue block for the mode this bus resolves to.
///
/// `None` (with the reason recorded on `cx`) when the class declares no
/// templates or none for the resolved mode: a lowered board and a catalogue
/// that disagree are an emitter bug, not a user error.
fn codegen_runtime<'a>(
    cx: &mut EmitCx,
    resource: &'a Resource,
    bus_mode: BusMode,
) -> Option<&'a espforge_schema::CodegenRuntime> {
    let wanted = match bus_mode {
        BusMode::Blocking => espforge_schema::CodegenMode::Blocking,
        BusMode::Async => espforge_schema::CodegenMode::Async,
    };
    let Some(codegen) = resource.codegen.as_ref() else {
        cx.bug(format!(
            "`<{}>` declares no `codegen` templates to emit from",
            resource.class()
        ));
        return None;
    };
    match codegen
        .runtimes
        .iter()
        .find(|runtime| runtime.mode == wanted)
    {
        Some(runtime) => Some(runtime),
        None => {
            cx.bug(format!(
                "`<{}>` has no `{}` codegen block",
                resource.class(),
                wanted.word()
            ));
            None
        }
    }
}

/// Build the bus through its catalogue constructor, once per project, and emit
/// the `static` storage it borrows.
///
/// The constructors are tried in catalogue order and the first whose holes all
/// resolve wins: a full-duplex SPI bus names `{pin:miso}` and is skipped when
/// the element omitted it, leaving the write-only spelling.
fn build_catalogue_bus(
    cx: &mut EmitCx,
    resource: &Resource,
    runtime: &espforge_schema::CodegenRuntime,
) {
    let handle = format_ident!("{}_bus", resource.id().rust_name());
    // A pooled class (LEDC's timers) shares one controller block, so the
    // `static` and the `let` that builds it are emitted on first use and
    // deduplicated by their rendered text: the second `<ledc>` adds nothing.
    if let Some(template) = &runtime.shared_storage {
        let Some(item) = super::templates::render(resource, None, template, cx.claims()) else {
            cx.bug(format!(
                "the `shared_storage` template for `<{}>` does not fit",
                resource.class()
            ));
            return;
        };
        if cx.first(&item.to_string()) {
            cx.module_item(item);
        }
    }
    if let Some(template) = &runtime.shared_prelude {
        let Some(statement) = super::templates::render(resource, None, template, cx.claims())
        else {
            cx.bug(format!(
                "the `shared_prelude` template for `<{}>` does not fit",
                resource.class()
            ));
            return;
        };
        if cx.first(&statement.to_string()) {
            cx.device_prelude(statement);
        }
    }
    let Some(constructor) = runtime
        .constructors
        .iter()
        .find_map(|template| super::templates::render(resource, None, template, cx.claims()))
    else {
        cx.bug(format!(
            "no `constructor` template for `<{}>` fits its pins",
            resource.class()
        ));
        return;
    };
    if cx.device_once(&handle.to_string(), constructor)
        && let Some(storage) = &runtime.storage
    {
        let Some(item) = super::templates::render(resource, None, storage, cx.claims()) else {
            cx.bug(format!(
                "the `storage` template for `<{}>` does not fit",
                resource.class()
            ));
            return;
        };
        cx.module_item(item);
    }
}

/// The endpoint a bound device receives, from its class's templates.
///
/// `None` for a class that emits from its own module (UART, RMT); every
/// catalogue class is built here, so the device walk needs no class arm.
pub(crate) fn catalogue_endpoint(
    cx: &mut EmitCx,
    board: &Board,
    transport: &ResourceBinding,
) -> Option<TokenStream> {
    let Some(resource) = codegen_resource(board, transport.bus()) else {
        cx.bug(format!(
            "`<{}>` declares no `codegen` templates to emit from",
            transport.class()
        ));
        return None;
    };
    let runtime = codegen_runtime(cx, resource, board.bus_mode(transport.bus()))?;
    build_catalogue_bus(cx, resource, runtime);
    match super::templates::render(resource, Some(transport), &runtime.endpoint, cx.claims()) {
        Some(endpoint) => Some(endpoint),
        None => {
            cx.bug(format!(
                "the `endpoint` template for `<{}>` names a value its binding does not carry",
                resource.class()
            ));
            None
        }
    }
}

/// The raw handle a bus no device binds exposes, from its class's templates.
///
/// `None` when the class emits elsewhere, or when the raw template needs
/// something the resource lacks (a raw `<spi>` without `cs` has no handle), so
/// no construction is emitted that nothing would use.
pub(crate) fn catalogue_raw(
    cx: &mut EmitCx,
    board: &Board,
    bus: BusId,
    resource: &Resource,
) -> Option<(TokenStream, TokenStream)> {
    codegen_resource(board, bus)?;
    let runtime = codegen_runtime(cx, resource, board.bus_mode(bus))?;
    let value = super::templates::render(resource, None, runtime.raw.as_deref()?, cx.claims())?;
    let ty = super::templates::render(resource, None, runtime.raw_type.as_deref()?, cx.claims())?;
    build_catalogue_bus(cx, resource, runtime);
    Some((ty, value))
}

/// Build a UART port once, inside `Devices::new`, and return the endpoint the
/// device's constructor takes.
///
/// A `<uart>` that no device binds keeps its `UartDevice` field
/// (`raw.rs`); a bound one is built here instead, because the device owns
/// the port. Lowering guarantees the port has at most one device, so this
/// builder runs once and nothing shares a `Uart`.
///
/// The port's driver mode follows the project runtime, exactly like the raw
/// field: `espforge-runtime` compiles one `UartDevice` flavour per build.
pub(crate) fn uart_device(cx: &mut EmitCx, board: &Board, bus: BusId) -> TokenStream {
    let Some(resource) = resource_of(board, bus, "uart") else {
        return quote! {};
    };

    let handle = format_ident!("{}_bus", resource.id().rust_name());
    let runtime = runtime_type(board.meta.runtime);
    let bus_ty = quote! { espforge_runtime::UartDevice<#runtime> };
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
        return quote! {};
    };
    let peripheral_tokens = peripheral_access(cx, peripheral);
    let tx_tokens = gpio(cx, tx.pin().0);
    let rx_tokens = gpio(cx, rx.pin().0);
    let baud = int(baud);
    let Some(framing) = resource.framing().copied() else {
        cx.bug(format!("`<{}>` records no UART framing", resource.class()));
        return quote! {};
    };
    let parity = parity(framing.parity);
    let stop_bits = stop_bits(framing.stop_bits);
    cx.device_once(
        &handle.to_string(),
        quote! {
            let #handle: #bus_ty = espforge_runtime::UartDevice::build(
                #peripheral_tokens,
                #tx_tokens,
                #rx_tokens,
                espforge_runtime::UartConfig {
                    baudrate: #baud,
                    data_bits: espforge_runtime::DataBits::_8,
                    parity: #parity,
                    stop_bits: #stop_bits,
                },
            )
            .expect("UART configuration failed");
        },
    );
    quote! { #handle }
}

/// Build the RMT block once per `<rmt>` and move one configured channel out
/// of it, wrapped in the runtime endpoint the element declares.
///
/// **Invariants.** `#handle` is a local inside `Devices::new`, never a
/// `Devices` field: each channel builder moves one `channelN` field out, and
/// nothing touches the whole `Rmt` afterwards. `device_once` runs before the
/// first move, so the `let` that creates the block precedes every channel.
/// Do not debug-print, borrow wholesale, or return `#handle`.
pub(crate) fn rmt_channel(
    cx: &mut EmitCx,
    board: &Board,
    device: &RmtChannelDevice,
) -> TokenStream {
    rmt_endpoint(cx, board, &device.transport)
}

/// Build an RMT endpoint for a `bus "rmt"` driver.
///
/// Shares [`rmt_endpoint`] with the raw channel path, so both move one channel
/// out of one block and neither can grow a second `Rmt::new`.
pub(crate) fn rmt_device(
    cx: &mut EmitCx,
    board: &Board,
    transport: &ResourceBinding,
) -> TokenStream {
    rmt_endpoint(cx, board, transport)
}

fn rmt_endpoint(cx: &mut EmitCx, board: &Board, transport: &ResourceBinding) -> TokenStream {
    let bus = transport.bus();
    let Some(resource) = resource_of(board, bus, "rmt") else {
        return quote! {};
    };

    let mode = board.bus_mode(bus);
    let handle = format_ident!("{}_bus", resource.id().rust_name());
    let (Some(peripheral), Some(khz)) = (resource.peripheral(), resource.khz()) else {
        cx.bug(format!(
            "`<{}>` is missing the RMT block's peripheral or clock",
            resource.class()
        ));
        return quote! {};
    };
    let peripheral = peripheral_access(cx, peripheral);
    let rate = rate(khz);
    let clock = int(khz);
    let into_async = match mode {
        BusMode::Blocking => quote! {},
        BusMode::Async => quote! { .into_async() },
    };
    cx.device_once(
        &handle.to_string(),
        quote! {
            let #handle = espforge_runtime::Rmt::new(#peripheral, #rate)
                .expect("RMT configuration failed") #into_async;
        },
    );

    let recorded = (
        transport.channel(),
        transport.pin("pin"),
        transport.clk_divider(),
    );
    let (Some(channel), Some(pin), Some(clk_divider)) = recorded else {
        cx.bug(format!(
            "`<{}>` channel binding is missing its channel, pin or divider",
            resource.class()
        ));
        return quote! {};
    };
    let channel = format_ident!("channel{channel}");
    let pin = gpio(cx, pin.pin().0);
    let divider = Literal::u8_unsuffixed(clk_divider);
    let direction = transport.direction();
    let config = match direction {
        RmtDirection::Tx => {
            let level = match transport.idle_level() {
                RmtLevel::Low => quote! { espforge_runtime::Level::Low },
                RmtLevel::High => quote! { espforge_runtime::Level::High },
            };
            let mut config = quote! {
                espforge_runtime::TxChannelConfig::default()
                    .with_clk_divider(#divider)
                    .with_idle_output(true)
                    .with_idle_output_level(#level)
            };
            if let Some(carrier) = transport.carrier() {
                let Some((high, low)) = espforge_elements::pool::carrier_ticks(
                    khz,
                    clk_divider,
                    carrier.hz,
                    carrier.duty,
                ) else {
                    cx.bug(format!(
                        "`<{}>` has a carrier timing lowering did not validate",
                        resource.class()
                    ));
                    return quote! {};
                };
                let high = Literal::u16_unsuffixed(high);
                let low = Literal::u16_unsuffixed(low);
                config = quote! {
                    #config
                        .with_carrier_modulation(true)
                        .with_carrier_high(#high)
                        .with_carrier_low(#low)
                        .with_carrier_level(espforge_runtime::Level::Low)
                };
            }
            quote! {
                espforge_runtime::TxChannelCreator::configure_tx(#handle.#channel, &#config)
                    .expect("RMT TX channel configuration failed")
                    .with_pin(#pin)
            }
        }
        RmtDirection::Rx => quote! {
            espforge_runtime::RxChannelCreator::configure_rx(
                #handle.#channel,
                &espforge_runtime::RxChannelConfig::default().with_clk_divider(#divider),
            )
            .expect("RMT RX channel configuration failed")
            .with_pin(#pin)
        },
    };
    match direction {
        RmtDirection::Tx => quote! {
            espforge_runtime::RmtTxChannel::with_clock(#config, #clock, #divider)
        },
        RmtDirection::Rx => quote! {
            espforge_runtime::RmtRxChannel::new(#config)
        },
    }
}
