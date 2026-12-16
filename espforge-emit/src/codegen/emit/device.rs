//! Driver devices: the bus-backed field and the busless one.
//!
//! Both are data: the type, the constructor and the arguments are strings the
//! schema itself supplied, so this file knows no part name. It owns the three
//! things that are emission rather than lowering: where the endpoint sits
//! among the constructor arguments, what a `then` step becomes, and how a
//! deferred factory rebuilds a control line from the peripheral it stored.

use std::collections::BTreeMap;

use crate::codegen::values::{self, ExecRuntime};
use crate::naming;
use espforge_ir::Board;
use espforge_ir::model::{Direction, Init, Node};
use espforge_schema::Runtime;
use espforge_schema::{RustExpr, Schema};

use crate::instantiate::{DriverPlan, EmitPlan, FactoryArg, Step};
use crate::substrate::esp_hal::EspHal;
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

use super::EmitCx;

/// Emit a driver with no bus.
///
/// The shape mirrors a [`BusDevice`]'s emission minus the endpoint: there is
/// no peripheral to build and no handle to pass, so every constructor
/// argument is the driver's own. A deferred device stores its raw pins and
/// rebuilds them in `init`, which is what makes `init="deferred"` legal for
/// a part that must be powered up before it is built.
pub(super) fn emit_pins(device: &Node, _board: &Board, plan: &EmitPlan, cx: &mut EmitCx) {
    let id = &device.id;
    let tag = &device.tag;
    let Some(driver_plan) = plan.driver(id.as_str()) else {
        cx.bug(format!("`<{tag}>` has no plan for `{}`", id.as_str()));
        return;
    };
    let name = format_ident!("{}", naming::rust_ident(id.as_str()));
    let ty = &driver_plan.ty;
    let new = &driver_plan.new;
    let args = constructor_args(cx, driver_plan, None);
    let device_name = Literal::string(id.as_str());
    let fail = fail_tokens(driver_plan, &device_name);
    let check = if driver_plan.fallible {
        quote! { #fail? }
    } else {
        quote! {}
    };

    if device.init == Init::Deferred {
        let factory = format_ident!("{}", naming::factory_name(id.as_str()));
        let mut fields = Vec::new();
        let mut pin_inits = Vec::new();
        let mut call_args = Vec::new();
        let values = BTreeMap::new();
        for arg in &driver_plan.factory_args {
            match arg {
                FactoryArg::Pin {
                    name,
                    optional,
                    direction,
                    level,
                    pull,
                    open_drain,
                } => {
                    let field = format_ident!("pin_{}", name);
                    let Some(pin) = device.pin(name).and_then(|pin| pin.pin()).map(|pin| pin.0)
                    else {
                        cx.bug(format!("deferred device `<{tag}>` has no pin `{name}`"));
                        continue;
                    };
                    let raw = super::bus::gpio(cx, pin);
                    let gpio = format_ident!("GPIO{}", pin);
                    let peripheral_ty = EspHal::peripheral(&gpio);
                    let field_ty = if *optional {
                        quote! { Option<#peripheral_ty> }
                    } else {
                        peripheral_ty
                    };
                    fields.push(quote! { #field: #field_ty });
                    pin_inits.push(if *optional {
                        quote! { #field: Some(#raw) }
                    } else {
                        quote! { #field: #raw }
                    });
                    call_args.push(if *optional {
                        let build =
                            line_from(*direction, *level, *pull, *open_drain, quote! { pin });
                        quote! { self.#field.map(|pin| #build) }
                    } else {
                        line_from(
                            *direction,
                            *level,
                            *pull,
                            *open_drain,
                            quote! { self.#field },
                        )
                    });
                }
                FactoryArg::Constant(expression) => {
                    let expression = expression.splice(&values);
                    call_args.push(quote! { #expression });
                }
            }
        }
        if let Some(index) = driver_plan.bus_index {
            call_args.insert(index, quote! { self.endpoint });
        }
        let construct = quote! { #new(#(#call_args),*) };
        let steps = driver_plan.steps.as_slice();
        let factory_body = if steps.is_empty() {
            if driver_plan.fallible {
                quote! { #construct #fail }
            } else {
                quote! { Ok(#construct) }
            }
        } else {
            let local = format_ident!("{}_device", name);
            let pins = rebuilt_pins(cx, device, driver_plan);
            let statements =
                step_statements(cx, steps, &quote! { #local }, true, &device_name, &pins);
            let constructed = if driver_plan.fallible {
                quote! { #construct #fail }
            } else {
                quote! { #construct }
            };
            quote! {
                #[allow(unused_mut)]
                let mut #local = #constructed;
                #(#statements)*
                Ok(#local)
            }
        };
        cx.module_item(quote! {
            /// Built during `Devices::new`, initialised after boot.
            pub struct #factory {
                #(#fields,)*
            }

            impl espforge_runtime::DeferredInit for #factory {
                type Device = #ty;

                fn init(self) -> Result<Self::Device, espforge_runtime::DeviceError> {
                    #factory_body
                }
            }
        });
        let factory_expr = quote! {
            #factory {
                #(#pin_inits,)*
            }
        };
        if cx.runtime() == Runtime::Embassy {
            cx.device_field(quote! {
                pub #name: espforge_runtime::AsyncMutex<
                    espforge_runtime::Deferred<#factory>,
                >,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::AsyncMutex::new(
                    espforge_runtime::Deferred::new(#factory_expr),
                ),
            });
        } else {
            cx.device_field(quote! {
                pub #name: espforge_runtime::Deferred<#factory>,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::Deferred::new(#factory_expr),
            });
        }
        return;
    }

    claim_pins(cx, device);
    let steps = driver_plan.steps.as_slice();
    let constructed = quote! { #new(#(#args),*) #check };
    let value = if steps.is_empty() {
        constructed
    } else {
        let local = format_ident!("{}_device", name);
        let statements = step_statements(
            cx,
            steps,
            &quote! { #local },
            false,
            &device_name,
            &BTreeMap::new(),
        );
        cx.device_prelude(quote! {
            #[allow(unused_mut)]
            let mut #local = #constructed;
            #(#statements)*
        });
        quote! { #local }
    };

    if cx.runtime() == Runtime::Embassy {
        cx.device_field(quote! {
            pub #name: espforge_runtime::AsyncMutex<#ty>,
        });
        cx.device_init(quote! {
            #name: espforge_runtime::AsyncMutex::new(#value),
        });
    } else {
        cx.device_field(quote! {
            pub #name: #ty,
        });
        cx.device_init(quote! {
            #name: #value,
        });
    }
}

/// Record the `Peripherals` fields a boot-time driver's arguments name.
///
/// A recipe's pin slots render as bare `GPIO<n>` locals (the schema's
/// `pin_template`), so every pin the recipe declares is a `Peripherals` field
/// moved into `Devices::new`, exactly like a bus's.
fn claim_pins(cx: &mut EmitCx, device: &Node) {
    for pin in device.pins.values().filter_map(|pin| pin.pin()) {
        cx.claim(&format!("GPIO{}", pin.0));
    }
}

/// Emit a bus-backed driver.
pub(super) fn emit_bus(
    device: &Node,
    board: &Board,
    schema: &Schema,
    plan: &EmitPlan,
    cx: &mut EmitCx,
) {
    let id = &device.id;
    let tag = &device.tag;
    let Some(driver_plan) = plan.driver(id.as_str()) else {
        cx.bug(format!("`<{tag}>` has no plan for `{}`", id.as_str()));
        return;
    };
    let Some(transport) = device.bindings.first() else {
        cx.bug(format!("`<{tag}>` has no bus binding"));
        return;
    };
    let name = format_ident!("{}", naming::rust_ident(id.as_str()));
    let name_text = naming::rust_ident(id.as_str());
    // A dual-mode driver on an embassy project resolves its bus async; the
    // device then takes the async type and is always deferred.
    let async_bus = match values::node_exec_mode(schema, &device.tag, &device.params) {
        Ok(mode) => mode == ExecRuntime::Async,
        Err(message) => {
            cx.bug(message);
            return;
        }
    };
    let ty = if async_bus {
        driver_plan.async_ty.as_ref().unwrap_or(&driver_plan.ty)
    } else {
        &driver_plan.ty
    };
    let new = if async_bus {
        driver_plan.async_new.as_ref().unwrap_or(&driver_plan.new)
    } else {
        &driver_plan.new
    };
    let deferred = async_bus || device.init == Init::Deferred;

    // Build the bus and the device's own handle inside `Devices::new`, so
    // the bus exists exactly once and nothing is exposed through a
    // separate field the app could move out from under the device.
    //
    // The panel address is a constructor argument, not something the
    // endpoint rewrites: the driver's own `I2c` calls reach the address it
    // asks for, so a second part on the same bus is addressable too.
    let handle = match transport.capability.as_str() {
        // A UART port has one peer, so the device takes the whole port and
        // emission builds it once: lowering already refused a second bind.
        "uart" => super::bus::uart_device(cx, schema, board, &transport.provider),
        // Every catalogue class (i2c, spi, rmt, and whatever a package adds)
        // builds its bus and endpoint from its `codegen` templates.
        _ => {
            let Some(handle) = super::bus::catalogue_endpoint(cx, schema, board, transport) else {
                // The reason is already recorded on `cx`.
                return;
            };
            handle
        }
    };

    if driver_plan.passthrough {
        claim_pins(cx, device);
        if cx.runtime() == Runtime::Embassy {
            cx.device_field(quote! {
                pub #name: espforge_runtime::AsyncMutex<#ty>,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::AsyncMutex::new(#handle),
            });
        } else {
            cx.device_field(quote! {
                pub #name: #ty,
            });
            cx.device_init(quote! {
                #name: #handle,
            });
        }
        return;
    }

    // The endpoint is the constructor's first argument, unless the manifest
    // wrapped it (`I2CExpander::new({bus_device}, {address})`): then the
    // hole is filled here, where the bus finally exists.
    let args = constructor_args(cx, driver_plan, Some(&handle));

    // A device constructor is fallible, and the error carries the element
    // id so a boot log names the part that did not answer.
    //
    // A bundled driver returns `espforge_runtime::DeviceErrorKind` itself,
    // so the kind survives. A manifest-only driver names a foreign crate
    // whose error type espforge cannot even spell: the part is still named,
    // and the failure reports as `Init`, the only kind a constructor can
    // raise.
    let device_name = Literal::string(id.as_str());
    let fail = fail_tokens(driver_plan, &device_name);
    // The `?` that turns a constructor error into `Devices::new`'s.
    let check = if driver_plan.fallible {
        quote! { #fail? }
    } else {
        quote! {}
    };

    if deferred {
        // A deferred device stores a factory. The endpoint and its control
        // lines are built now; the driver constructor and its I/O run when
        // the app calls `init()`.
        let factory = format_ident!("{}", naming::factory_name(&name_text));
        let endpoint_text = schema
            .element(tag)
            .and_then(|element| {
                crate::instantiate::recipe_of(element, Some(transport.capability.as_str()))
            })
            .and_then(|recipe| {
                if async_bus {
                    recipe
                        .async_mode
                        .endpoint
                        .as_deref()
                        .or(recipe.endpoint.as_deref())
                } else {
                    recipe.endpoint.as_deref()
                }
            });
        let Some(endpoint_text) = endpoint_text else {
            cx.bug(format!(
                "deferred device `<{tag}>` has no `endpoint` in its driver recipe"
            ));
            return;
        };
        let Ok(endpoint_ty) = espforge_schema::RustType::parse(endpoint_text) else {
            cx.bug(format!(
                "deferred device `<{tag}>` has an endpoint that is not a Rust type"
            ));
            return;
        };

        // The factory stores the raw peripheral for each control line and
        // builds its `Output`/`Input`/`Bidirectional` in `init`. Building
        // the wrapper during `Devices::new` would drive reset, backlight
        // and CS lines at boot, before `app::setup` can power the part.
        let mut fields = vec![quote! { endpoint: #endpoint_ty }];
        let mut pin_inits = Vec::new();
        // A plain recipe passes the endpoint first; a wrapper recipe
        // splices it into the expression the manifest wrote, and the value
        // it splices is the field the factory stored.
        let values = bus_values(cx, &quote! { self.endpoint });
        let mut call_args = Vec::new();
        // `factory_args` carries both the pins a factory stores and the
        // constants it passes, in the manifest's order.
        for arg in driver_plan.factory_args.iter() {
            match arg {
                FactoryArg::Pin {
                    name,
                    optional,
                    direction,
                    level,
                    pull,
                    open_drain,
                } => {
                    let field = format_ident!("pin_{}", name);
                    let Some(pin) = device.pin(name).and_then(|pin| pin.pin()).map(|pin| pin.0)
                    else {
                        cx.bug(format!("deferred device `<{tag}>` has no pin `{name}`"));
                        continue;
                    };
                    let raw = super::bus::gpio(cx, pin);
                    let gpio = format_ident!("GPIO{}", pin);
                    let peripheral_ty = EspHal::peripheral(&gpio);
                    let field_ty = if *optional {
                        quote! { Option<#peripheral_ty> }
                    } else {
                        peripheral_ty
                    };
                    fields.push(quote! { #field: #field_ty });
                    pin_inits.push(if *optional {
                        quote! { #field: Some(#raw) }
                    } else {
                        quote! { #field: #raw }
                    });
                    call_args.push(if *optional {
                        let build =
                            line_from(*direction, *level, *pull, *open_drain, quote! { pin });
                        quote! { self.#field.map(|pin| #build) }
                    } else {
                        line_from(
                            *direction,
                            *level,
                            *pull,
                            *open_drain,
                            quote! { self.#field },
                        )
                    });
                }
                FactoryArg::Constant(expression) => {
                    let expression = expression.splice(&values);
                    call_args.push(quote! { #expression });
                }
            }
        }

        if let Some(index) = driver_plan.bus_index {
            call_args.insert(index, quote! { self.endpoint });
        }

        // An async constructor is awaited unless its manifest says it is a
        // plain `fn` (`awaits #false`); an infallible one is wrapped in
        // `Ok` so the factory keeps its `Result` shape either way.
        let construct = if async_bus && driver_plan.async_awaits {
            quote! { #new(#(#call_args),*).await }
        } else {
            quote! { #new(#(#call_args),*) }
        };
        let steps = if async_bus {
            driver_plan.async_steps.as_slice()
        } else {
            driver_plan.steps.as_slice()
        };
        let factory_body = if steps.is_empty() {
            if driver_plan.fallible {
                quote! { #construct #fail }
            } else {
                quote! { Ok(#construct) }
            }
        } else {
            let local = format_ident!("{}_device", name);
            let pins = rebuilt_pins(cx, device, driver_plan);
            let statements =
                step_statements(cx, steps, &quote! { #local }, true, &device_name, &pins);
            let constructed = if driver_plan.fallible {
                quote! { #construct #fail }
            } else {
                quote! { #construct }
            };
            quote! {
                #[allow(unused_mut)]
                let mut #local = #constructed;
                #(#statements)*
                Ok(#local)
            }
        };

        let factory_impl = if async_bus {
            quote! {
                impl espforge_runtime::AsyncDeferredInit for #factory {
                    type Device = #ty;

                    fn init(
                        self,
                    ) -> impl core::future::Future<
                        Output = Result<Self::Device, espforge_runtime::DeviceError>,
                    > {
                        async move {
                            #factory_body
                        }
                    }
                }
            }
        } else {
            quote! {
                impl espforge_runtime::DeferredInit for #factory {
                    type Device = #ty;

                    fn init(self) -> Result<Self::Device, espforge_runtime::DeviceError> {
                        #factory_body
                    }
                }
            }
        };

        cx.module_item(quote! {
            /// Built during `Devices::new`, initialised after boot.
            pub struct #factory {
                #(#fields,)*
            }

            #factory_impl
        });

        let factory_expr = quote! {
            #factory {
                endpoint: #handle,
                #(#pin_inits,)*
            }
        };

        // Every device on an embassy board shares one access shape, so
        // `device!` can always await a lock: an async bus (always
        // deferred) and a synchronous part on the same board differ only
        // in the deferred flavour stored inside the mutex.
        if async_bus {
            cx.device_field(quote! {
                pub #name: espforge_runtime::AsyncMutex<
                    espforge_runtime::AsyncDeferred<#factory>,
                >,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::AsyncMutex::new(
                    espforge_runtime::AsyncDeferred::new(#factory_expr),
                ),
            });
        } else if cx.runtime() == Runtime::Embassy {
            cx.device_field(quote! {
                pub #name: espforge_runtime::AsyncMutex<
                    espforge_runtime::Deferred<#factory>,
                >,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::AsyncMutex::new(
                    espforge_runtime::Deferred::new(#factory_expr),
                ),
            });
        } else {
            cx.device_field(quote! {
                pub #name: espforge_runtime::Deferred<#factory>,
            });
            cx.device_init(quote! {
                #name: espforge_runtime::Deferred::new(#factory_expr),
            });
        }
        return;
    }

    // A boot-time bus device names its control lines as bare `GPIO<n>` locals.
    claim_pins(cx, device);

    // A `then` step runs on the value the constructor returned, so the
    // device becomes a local in the prelude. A recipe with no steps keeps
    // the inline initialiser it always had.
    let steps = if async_bus {
        driver_plan.async_steps.as_slice()
    } else {
        driver_plan.steps.as_slice()
    };
    let constructed = quote! { #new(#(#args),*) #check };
    let value = if steps.is_empty() {
        constructed
    } else {
        let local = format_ident!("{}_device", name);
        let statements = step_statements(
            cx,
            steps,
            &quote! { #local },
            false,
            &device_name,
            &BTreeMap::new(),
        );
        cx.device_prelude(quote! {
            #[allow(unused_mut)]
            let mut #local = #constructed;
            #(#statements)*
        });
        quote! { #local }
    };

    if cx.runtime() == Runtime::Embassy {
        cx.device_field(quote! {
            pub #name: espforge_runtime::AsyncMutex<#ty>,
        });
        cx.device_init(quote! {
            #name: espforge_runtime::AsyncMutex::new(#value),
        });
    } else {
        cx.device_field(quote! {
            pub #name: #ty,
        });
        cx.device_init(quote! {
            #name: #value,
        });
    }
}

/// The `.map_err(..)` a fallible constructor needs, naming the device.
fn fail_tokens(plan: &DriverPlan, device: &Literal) -> TokenStream {
    if !plan.fallible {
        quote! {}
    } else if plan.external {
        quote! {
            .map_err(|_| espforge_runtime::DeviceError {
                device: #device,
                kind: espforge_runtime::DeviceErrorKind::Init,
            })
        }
    } else {
        quote! {
            .map_err(|kind| espforge_runtime::DeviceError { device: #device, kind })
        }
    }
}

/// The constructor's arguments, with the endpoint where the manifest put it.
///
/// A plain recipe passes the bus as its own argument at [`Driver::bus_index`].
/// A wrapper recipe (`I2CExpander::new({bus_device}, {address})`) carries the
/// hole inside its expression, and this is the one place that fills it.
fn constructor_args(
    cx: &mut EmitCx,
    plan: &DriverPlan,
    handle: Option<&TokenStream>,
) -> Vec<TokenStream> {
    let Some(handle) = handle else {
        // A busless device has no endpoint: every argument is its own, and
        // the schema has already refused a `{bus_device}` on one.
        return plan
            .args
            .iter()
            .map(|arg| {
                let arg = arg.splice(&BTreeMap::new());
                quote! { #arg }
            })
            .collect();
    };
    let values = bus_values(cx, handle);
    let mut args: Vec<TokenStream> = plan
        .args
        .iter()
        .map(|arg| {
            let arg = arg.splice(&values);
            quote! { #arg }
        })
        .collect();
    if let Some(index) = plan.bus_index {
        args.insert(index, quote! { #handle });
    }
    args
}

/// The endpoint under the names a constructor argument may hole out.
fn bus_values(cx: &mut EmitCx, handle: &TokenStream) -> BTreeMap<String, RustExpr> {
    let endpoint = match RustExpr::parse(&handle.to_string()) {
        Ok(endpoint) => endpoint,
        Err(_) => {
            cx.bug(format!(
                "the bus handle `{handle}` is not a Rust expression"
            ));
            return BTreeMap::new();
        }
    };
    BTreeMap::from([
        ("bus_device".to_string(), endpoint.clone()),
        ("spi_device".to_string(), endpoint),
    ])
}

/// The control lines a deferred factory's `then` steps rebuild.
///
/// Lowering leaves the pin holes in `Step::factory` as sentinels: only
/// emission knows the local the device was built into. This fills them with
/// the line the factory builds from the peripheral it stored.
fn rebuilt_pins(cx: &mut EmitCx, device: &Node, plan: &DriverPlan) -> BTreeMap<String, RustExpr> {
    let mut values = BTreeMap::new();
    for arg in &plan.factory_args {
        let FactoryArg::Pin {
            name,
            optional,
            direction,
            level,
            pull,
            open_drain,
        } = arg
        else {
            continue;
        };
        let expression = match device.pin(name) {
            Some(_) => {
                let field = format_ident!("pin_{}", name);
                let build = line_from(
                    *direction,
                    *level,
                    *pull,
                    *open_drain,
                    quote! { self.#field },
                );
                let line = if *optional {
                    quote! { self.#field.map(|pin| #build) }
                } else {
                    build
                };
                match RustExpr::parse(&line.to_string()) {
                    Ok(expression) => expression,
                    Err(_) => {
                        cx.bug(format!("the rebuilt pin `{line}` is not a Rust expression"));
                        RustExpr::none()
                    }
                }
            }
            None => RustExpr::none(),
        };
        for name in [name.clone(), format!("{}_pin", name)] {
            values.insert(name, expression.clone());
        }
    }
    values
}

/// The statements a `then` step contributes, in the manifest's order.
///
/// Each one names the device: a failing step is that device's `Init` error,
/// so a half-initialised value never reaches app code, exactly as a failing
/// constructor does not. A `rebind #true` step replaces the local with what
/// the call returned, so a typestate `init(self)` becomes the stored value;
/// a `fallible #false` step has no error to map.
fn step_statements(
    cx: &mut EmitCx,
    steps: &[Step],
    receiver: &TokenStream,
    deferred: bool,
    device: &Literal,
    pins: &BTreeMap<String, RustExpr>,
) -> Vec<TokenStream> {
    if steps.is_empty() {
        return Vec::new();
    }
    let receiver = match RustExpr::parse(&receiver.to_string()) {
        Ok(receiver) => receiver,
        Err(_) => {
            cx.bug(format!(
                "the device local `{receiver}` is not a Rust expression"
            ));
            return Vec::new();
        }
    };
    let mut values = pins.clone();
    values.insert(espforge_schema::STEP_RECEIVER.to_string(), receiver.clone());
    steps
        .iter()
        .map(|step| {
            let call = if deferred { &step.factory } else { &step.boot };
            let call = call.splice(&values);
            let awaited = if step.awaits {
                quote! { .await }
            } else {
                quote! {}
            };
            let check = if step.fallible {
                quote! {
                    .map_err(|_| espforge_runtime::DeviceError {
                        device: #device,
                        kind: espforge_runtime::DeviceErrorKind::Init,
                    })?
                }
            } else {
                quote! {}
            };
            if step.rebind {
                quote! {
                    #[allow(unused_mut)]
                    let mut #receiver = #call #awaited #check;
                }
            } else {
                quote! { #call #awaited #check; }
            }
        })
        .collect()
}

/// The control line a deferred factory or a `then` step builds from the
/// peripheral that was stored.
fn line_from(
    direction: Direction,
    level: Option<&'static str>,
    pull: Option<&'static str>,
    open_drain: bool,
    pin: TokenStream,
) -> TokenStream {
    let level = match level.and_then(|token| values::level_variant(token).ok()) {
        Some("High") => quote! { espforge_runtime::Level::High },
        _ => quote! { espforge_runtime::Level::Low },
    };
    let pull = match pull.and_then(|token| values::pull_variant(token).ok()) {
        Some("Up") => quote! { espforge_runtime::Pull::Up },
        Some("Down") => quote! { espforge_runtime::Pull::Down },
        _ => quote! { espforge_runtime::Pull::None },
    };
    line_build(direction, open_drain, &level, &pull, pin)
}

/// Build one deferred control line from the raw peripheral the factory stored.
///
/// The line is not driven during `Devices::new`; this expression runs inside
/// `Factory::init`, after `app::setup` had its chance to power the part.
fn line_build(
    direction: Direction,
    open_drain: bool,
    level: &TokenStream,
    pull: &TokenStream,
    pin: TokenStream,
) -> TokenStream {
    match direction {
        Direction::Output => quote! {
            espforge_runtime::output_pin(#pin, #level)
        },
        Direction::Input => quote! {
            espforge_runtime::input_pin(#pin, #pull)
        },
        // An open-drain slot is a bidirectional claim, but the wrapper the
        // driver receives differs: one that releases for high, not drives.
        Direction::Bidirectional if open_drain => quote! {
            espforge_runtime::OpenDrainPin::new(#pin, #level, #pull)
        },
        Direction::Bidirectional => quote! {
            espforge_runtime::Bidirectional::new(#pin, #pull)
        },
    }
}
