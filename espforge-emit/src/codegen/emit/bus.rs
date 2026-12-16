//! Shared emission helpers for bus construction and endpoints.
//!
//! A catalogue class is built from its `peripherals.kdl` `codegen` templates
//! ([`super::templates`]); a hand-written class (UART) keeps its own builder
//! below. The helpers here (`gpio`, `peripheral_access`, `rate`, ...) are the
//! nouns both paths share.

use crate::codegen::values::{self, ExecRuntime};
use crate::naming;
use espforge_ir::{Binding, Board, Node, NodeId};
use espforge_schema::{Codegen, CodegenMode, CodegenRuntime, Runtime, Schema};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

use super::EmitCx;

/// The provider node for `provider`, when it is a `class` peripheral.
fn resource_of<'a>(board: &'a Board, provider: &NodeId, class: &str) -> Option<&'a Node> {
    board
        .node(provider)
        .filter(|resource| resource.tag == class)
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

fn codegen_for<'a>(schema: &'a Schema, resource: &Node) -> Option<&'a Codegen> {
    schema
        .element(&resource.tag)?
        .peripheral
        .as_ref()?
        .codegen
        .as_ref()
}

/// The provider node, when its class declares emission templates.
fn codegen_resource<'a>(schema: &Schema, board: &'a Board, provider: &NodeId) -> Option<&'a Node> {
    board
        .node(provider)
        .filter(|resource| codegen_for(schema, resource).is_some())
}

/// The catalogue block for the mode this bus resolves to.
///
/// `None` (with the reason recorded on `cx`) when the class declares no
/// templates or none for the resolved mode: a lowered board and a catalogue
/// that disagree are an emitter bug, not a user error.
fn codegen_runtime<'a>(
    cx: &mut EmitCx,
    schema: &'a Schema,
    resource: &Node,
    bus_mode: ExecRuntime,
) -> Option<&'a CodegenRuntime> {
    let wanted = match bus_mode {
        ExecRuntime::Blocking => CodegenMode::Blocking,
        ExecRuntime::Async => CodegenMode::Async,
    };
    let Some(codegen) = codegen_for(schema, resource) else {
        cx.bug(format!(
            "`<{}>` declares no `codegen` templates to emit from",
            resource.tag.as_str()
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
                resource.tag.as_str(),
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
    schema: &Schema,
    resource: &Node,
    runtime: &CodegenRuntime,
) {
    let handle = format_ident!("{}_bus", naming::rust_ident(resource.id.as_str()));
    // A pooled class (LEDC's timers) shares one controller block, so the
    // `static` and the `let` that builds it are emitted on first use and
    // deduplicated by their rendered text: the second `<ledc>` adds nothing.
    if let Some(template) = &runtime.shared_storage {
        let Some(item) = super::templates::render(resource, schema, None, template, cx.claims())
        else {
            cx.bug(format!(
                "the `shared_storage` template for `<{}>` does not fit",
                resource.tag.as_str()
            ));
            return;
        };
        if cx.first(&item.to_string()) {
            cx.module_item(item);
        }
    }
    if let Some(template) = &runtime.shared_prelude {
        let Some(statement) =
            super::templates::render(resource, schema, None, template, cx.claims())
        else {
            cx.bug(format!(
                "the `shared_prelude` template for `<{}>` does not fit",
                resource.tag.as_str()
            ));
            return;
        };
        if cx.first(&statement.to_string()) {
            cx.device_prelude(statement);
        }
    }
    let Some(constructor) = runtime.constructors.iter().find_map(|template| {
        super::templates::render(resource, schema, None, template, cx.claims())
    }) else {
        cx.bug(format!(
            "no `constructor` template for `<{}>` fits its pins",
            resource.tag.as_str()
        ));
        return;
    };
    if cx.device_once(&handle.to_string(), constructor)
        && let Some(storage) = &runtime.storage
    {
        let Some(item) = super::templates::render(resource, schema, None, storage, cx.claims())
        else {
            cx.bug(format!(
                "the `storage` template for `<{}>` does not fit",
                resource.tag.as_str()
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
    schema: &Schema,
    board: &Board,
    transport: &Binding,
) -> Option<TokenStream> {
    let Some(resource) = codegen_resource(schema, board, &transport.provider) else {
        cx.bug(format!(
            "`<{}>` declares no `codegen` templates to emit from",
            transport.capability.as_str()
        ));
        return None;
    };
    let mode = match values::node_exec_mode(schema, &resource.tag, &resource.params) {
        Ok(mode) => mode,
        Err(message) => {
            cx.bug(message);
            return None;
        }
    };
    let runtime = codegen_runtime(cx, schema, resource, mode)?;
    build_catalogue_bus(cx, schema, resource, runtime);
    for template in &runtime.endpoints {
        if let Some((name, wanted)) = &template.when
            && transport.text(name) != Some(wanted.as_str())
        {
            continue;
        }
        if let Some(endpoint) = super::templates::render(
            resource,
            schema,
            Some(transport),
            &template.template,
            cx.claims(),
        ) {
            return Some(endpoint);
        }
    }
    cx.bug(format!(
        "no `endpoint` template for `<{}>` matches its binding",
        resource.tag.as_str()
    ));
    None
}

/// The raw handle a bus no device binds exposes, from its class's templates.
///
/// `None` when the class emits elsewhere, or when the raw template needs
/// something the resource lacks (a raw `<spi>` without `cs` has no handle), so
/// no construction is emitted that nothing would use.
pub(crate) fn catalogue_raw(
    cx: &mut EmitCx,
    schema: &Schema,
    board: &Board,
    resource: &Node,
) -> Option<(TokenStream, TokenStream)> {
    codegen_resource(schema, board, &resource.id)?;
    let mode = match values::node_exec_mode(schema, &resource.tag, &resource.params) {
        Ok(mode) => mode,
        Err(message) => {
            cx.bug(message);
            return None;
        }
    };
    let runtime = codegen_runtime(cx, schema, resource, mode)?;
    let value =
        super::templates::render(resource, schema, None, runtime.raw.as_deref()?, cx.claims())?;
    let ty = super::templates::render(
        resource,
        schema,
        None,
        runtime.raw_type.as_deref()?,
        cx.claims(),
    )?;
    build_catalogue_bus(cx, schema, resource, runtime);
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
pub(crate) fn uart_device(
    cx: &mut EmitCx,
    schema: &Schema,
    board: &Board,
    provider: &NodeId,
) -> TokenStream {
    let Some(resource) = resource_of(board, provider, "uart") else {
        return quote! {};
    };

    let handle = format_ident!("{}_bus", naming::rust_ident(resource.id.as_str()));
    let runtime = runtime_type(cx.runtime());
    let bus_ty = quote! { espforge_runtime::UartDevice<#runtime> };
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
        return quote! {};
    };
    let peripheral_tokens = peripheral_access(cx, peripheral);
    let (Some(tx_pin), Some(rx_pin)) = (tx.pin(), rx.pin()) else {
        cx.bug(format!(
            "`<{}>` has an unresolved UART pin",
            resource.tag.as_str()
        ));
        return quote! {};
    };
    let tx_tokens = gpio(cx, tx_pin.0);
    let rx_tokens = gpio(cx, rx_pin.0);
    let baud = int(baud);
    let Ok(parity_token) = values::token(schema, &resource.tag, false, &resource.params, "parity")
    else {
        cx.bug(format!("`<{}>` records no UART parity", resource.tag));
        return quote! {};
    };
    let Ok(stop_token) = values::token(schema, &resource.tag, false, &resource.params, "stop_bits")
    else {
        cx.bug(format!("`<{}>` records no UART stop bits", resource.tag));
        return quote! {};
    };
    let parity = match parity_token {
        "none" => quote! { espforge_runtime::Parity::None },
        "even" => quote! { espforge_runtime::Parity::Even },
        "odd" => quote! { espforge_runtime::Parity::Odd },
        other => {
            cx.bug(format!("`<{}>` parity `{other}` is unknown", resource.tag));
            return quote! {};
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
            return quote! {};
        }
    };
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
