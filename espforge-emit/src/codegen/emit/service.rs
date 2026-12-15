//! Service fields: the Wi-Fi station and every `service_recipe` client.
//!
//! A service is built into a local in `Services::new` before it is moved into
//! the struct, so a client can borrow its provider (`home.stack()`) without an
//! intermediate field.

use espforge_ir::services::wifi_station::{Password, WifiStationService};
use espforge_ir::{Board, Ident, ProtocolService};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::EmitCx;
use crate::instantiate::EmitPlan;

/// Add one `<wifi_station>` field, its storage static and its startup call.
pub(super) fn emit_wifi(service: &WifiStationService, _board: &Board, cx: &mut EmitCx) {
    let name = format_ident!("{}", service.id.rust_name());
    let ssid = &service.ssid;
    let password = password_tokens(&service.password);

    // The station's own stack-resource pool, at module scope: two stations
    // must not share one `StaticCell`.
    let storage = format_ident!("__{}_STORAGE", service.id.rust_name().to_uppercase());
    cx.module_item(quote! {
        static #storage: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();
    });
    // A station is a service provider: `Services::new` builds it into a
    // local first, so its clients can call `home.stack()`, then moves the
    // local into the struct.
    cx.service_prelude(quote! {
        let #name = espforge_runtime::WifiStation::new(
            espforge_runtime::WifiConfig {
                ssid: #ssid,
                password: #password,
            },
            &#storage,
        );
    });
    cx.service_field(quote! {
        pub #name: espforge_runtime::WifiStation,
    });
    cx.service_init(quote! {
        #name,
    });

    // The radio needs the scheduler and the heap, so it starts from main
    // after `esp_rtos::start` and after `Services::new` built it.
    let services = cx.main().services.clone();
    let spawner = cx.main().spawner.clone();
    let wifi = format_ident!("WIFI");
    cx.boot_claim(&wifi.to_string());
    cx.startup(quote! {
        #services
            .#name
            .start(#wifi, &#spawner)
            .expect("wifi start failed");
    });
}

/// The password as the generated Rust writes it.
fn password_tokens(password: &Password) -> TokenStream {
    match password {
        Password::Open => quote! { "" },
        Password::Literal(text) => quote! { #text },
    }
}

/// Add one `service_recipe` service's field and initialiser to `cx`.
pub(super) fn emit_protocol(
    service: &ProtocolService,
    _board: &Board,
    plan: &EmitPlan,
    cx: &mut EmitCx,
) {
    let name = format_ident!("{}", service.id.rust_name());
    let Some(plan) = plan.service(&service.id.raw) else {
        cx.bug(format!(
            "`<{}>` has no plan for `{}`",
            service.tag, service.id.raw
        ));
        return;
    };
    let ty = &plan.ty;
    let new = &plan.new;
    // A service with mutable state gets its own generated `static`, passed
    // as the constructor's first argument (and a comma, only when present).
    let storage = plan.storage.as_ref().map(|ty| {
        let name = format_ident!("__{}_STORAGE", service.id.rust_name().to_uppercase());
        cx.module_item(quote! {
            static #name: #ty = #ty::new();
        });
        quote! { &#name, }
    });
    let stack = network_stack(&service.network);
    let extra: Vec<&espforge_schema::RustExpr> = plan.extra_args.iter().collect();

    let init = match &plan.config {
        Some(config) => {
            let fields: Vec<TokenStream> = plan
                .config_fields
                .iter()
                .map(|(field, expr)| {
                    let field = format_ident!("{field}");
                    quote! { #field: #expr, }
                })
                .collect();
            quote! {
                #new(
                    #storage
                    #stack,
                    #config {
                        #(#fields)*
                    },
                    #(#extra),*
                )
            }
        }
        None => quote! {
            #new(#storage #stack, #(#extra),*)
        },
    };

    cx.service_field(quote! {
        pub #name: #ty,
    });
    // Build into a local first: a client borrows its provider
    // (`home.stack()`) and a struct literal evaluates its fields in source
    // order, so moving the provider before the client is constructed
    // would borrow a moved value.
    cx.service_prelude(quote! {
        let #name = #init;
    });
    cx.service_init(quote! {
        #name: #name,
    });
}

/// `<network>.stack()` — the embassy-net stack a service's `network=`
/// reference names. The provider (`<wifi_station>`) built a local with that
/// name in `Services::new`, so no separate provider field is involved.
fn network_stack(network: &Ident) -> TokenStream {
    let name = format_ident!("{}", network.rust_name());
    quote! { #name.stack() }
}
