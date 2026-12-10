//! Direct handles for buses that no device drives.
//!
//! A bus with no driver is still useful at runtime: an I2C scanner sweeps a
//! controller, a UART example echoes lines, and an SPI example talks to a
//! generic slave. Those buses become fields on `Devices` under the bus id, so
//! the app uses `device!(ctx, i2c0)` and no intermediate element is needed.
//!
//! The bus is a [`Resource`](crate::resource::Resource): this module dispatches
//! once on its `class`, and each class's builder below reads its named pins and
//! values from the same resource.

use quote::{format_ident, quote};

use crate::bus_emit::{
    gpio, i2c_types, int, parity, peripheral_access, rate, runtime_type, spi_mode, spi_types,
    stop_bits,
};
use crate::element::EmitCx;
use crate::model::{Board, BusDevice, BusId, BusMode, Runtime};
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
        match resource.class() {
            "i2c" => emit_i2c(cx, board, slot, resource),
            "spi" => {
                let Some(cs) = resource.pin("cs") else {
                    continue;
                };
                emit_spi(cx, board, slot, resource, cs.pin().0);
            }
            "uart" => emit_uart(cx, board, resource),
            // `<rmt>` with no channel is intentionally field-less: `Rmt` is a
            // bucket of unconfigured channel creators and cannot own a pin, so
            // a raw handle would expose nothing usable. Raw pulse access is
            // always an `<rmt_tx>`/`<rmt_rx>` channel (or a `bus "rmt"`
            // driver), never `<rmt>` itself.
            _ => continue,
        }
    }
}

fn emit_i2c(cx: &mut EmitCx, board: &Board, bus: BusId, resource: &Resource) {
    let mode = board.bus_mode(bus);
    let id = resource.id();
    let name = format_ident!("{}", id.rust_name());
    let handle = format_ident!("{}_bus", id.rust_name());
    let storage = format_ident!("__{}_STORAGE", id.rust_name().to_uppercase());
    let (storage_ty, bus_ty, _) = i2c_types(mode);
    let peripheral = peripheral_access(resource.require_peripheral());
    let sda = gpio(resource.require_pin("sda").pin().0);
    let scl = gpio(resource.require_pin("scl").pin().0);
    let rate = rate(resource.khz());
    let inserted = cx.device_once(
        &handle.to_string(),
        quote! {
            let #handle: #bus_ty = #bus_ty::build_in(
                &#storage,
                #peripheral,
                #sda,
                #scl,
                espforge_runtime::I2cConfig { frequency: #rate },
            )
            .expect("I2C bus configuration failed");
        },
    );
    if inserted {
        cx.module_item(quote! {
            static #storage: #storage_ty = #storage_ty::new();
        });
    }
    if board.meta.runtime == Runtime::Embassy {
        cx.device_field(quote! { pub #name: espforge_runtime::AsyncMutex<#bus_ty>, });
        cx.device_init(quote! { #name: espforge_runtime::AsyncMutex::new(#handle), });
    } else {
        cx.device_field(quote! { pub #name: #bus_ty, });
        cx.device_init(quote! { #name: #handle, });
    }
}

fn emit_spi(cx: &mut EmitCx, board: &Board, bus: BusId, resource: &Resource, cs: u8) {
    let id = resource.id();
    let name = format_ident!("{}", id.rust_name());
    let handle = format_ident!("{}_bus", id.rust_name());
    let storage = format_ident!("__{}_STORAGE", id.rust_name().to_uppercase());
    let bus_mode = board.bus_mode(bus);
    let (storage_ty, bus_ty, _) = spi_types(bus_mode);
    let peripheral = peripheral_access(resource.require_peripheral());
    let sclk = gpio(resource.require_pin("sclk").pin().0);
    let mosi = gpio(resource.require_pin("mosi").pin().0);
    let rate = rate(resource.khz());
    let mode_tokens = spi_mode(resource.require_number("mode") as u8);
    let build = match resource.pin("miso") {
        Some(miso) => {
            let miso = gpio(miso.pin().0);
            quote! {
                let #handle: #bus_ty = #bus_ty::build_in(
                    &#storage,
                    #peripheral,
                    #sclk,
                    #mosi,
                    #miso,
                    espforge_runtime::SpiConfig { frequency: #rate, mode: #mode_tokens },
                )
                .expect("SPI bus configuration failed");
            }
        }
        None => quote! {
            let #handle: #bus_ty = #bus_ty::build_write_only_in(
                &#storage,
                #peripheral,
                #sclk,
                #mosi,
                espforge_runtime::SpiConfig { frequency: #rate, mode: #mode_tokens },
            )
            .expect("SPI bus configuration failed");
        },
    };
    if cx.device_once(&handle.to_string(), build) {
        cx.module_item(quote! {
            static #storage: #storage_ty = #storage_ty::new();
        });
    }

    // A raw `<spi cs="...">` handle is the same configured endpoint a device
    // gets: the bus's own clock and mode, and an active-low select. One SPI
    // device type per mode means an example and a driver never speak different
    // shapes.
    let cs = gpio(cs);
    let (device_ty, endpoint) = match bus_mode {
        BusMode::Blocking => (
            quote! { espforge_runtime::ConfiguredSpiDevice },
            quote! {
                espforge_runtime::ConfiguredSpiDevice::new(
                    #handle,
                    esp_hal::gpio::Output::new(
                        #cs,
                        esp_hal::gpio::Level::High,
                        esp_hal::gpio::OutputConfig::default(),
                    ),
                    espforge_runtime::Delay::new(),
                    espforge_runtime::SpiConfig { frequency: #rate, mode: #mode_tokens },
                    espforge_runtime::CsPolarity::ActiveLow,
                )
            },
        ),
        BusMode::Async => (
            quote! { espforge_runtime::ConfiguredAsyncSpiDevice },
            quote! {
                espforge_runtime::ConfiguredAsyncSpiDevice::new(
                    #handle,
                    esp_hal::gpio::Output::new(
                        #cs,
                        esp_hal::gpio::Level::High,
                        esp_hal::gpio::OutputConfig::default(),
                    ),
                    espforge_runtime::Delay::new(),
                    espforge_runtime::SpiConfig { frequency: #rate, mode: #mode_tokens },
                    espforge_runtime::CsPolarity::ActiveLow,
                )
            },
        ),
    };
    if board.meta.runtime == Runtime::Embassy {
        cx.device_field(quote! { pub #name: espforge_runtime::AsyncMutex<#device_ty>, });
        cx.device_init(quote! { #name: espforge_runtime::AsyncMutex::new(#endpoint), });
    } else {
        cx.device_field(quote! { pub #name: #device_ty, });
        cx.device_init(quote! { #name: #endpoint, });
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
