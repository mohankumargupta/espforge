//! Generated Rust sources: `generated.rs`, `lib.rs`, `main.rs` and `build.rs`.

use std::collections::BTreeSet;

use crate::l0::consts::{Init, RuntimeKind};
use crate::l1::schema::{AttrKind, Element, ServiceRecipe};
use crate::l2::board::{Binding, Node, ResolvedBoard};

use super::config::{log_filters, logger_config, ota_on, wifi_on};
use super::templates::{
    self, EmitResult, RawArg, ResolvedDriver, ResolvedStep, board_text, bug, build_constructor,
    codegen_for, codegen_runtime, crate_name, factory_name, fail_tokens, fill_fixed, is_device,
    is_embassy, is_peripheral, is_service, node_exec_mode, node_param_flag, node_param_number,
    node_param_text, node_pin, render_bus, reserve_type_name, resolve_driver, rust_ident, spelling,
    step_fail, substitute_sentinels,
};
use super::writer::rust_string;

/// The four Rust files emitted from the board.
pub struct RustOutput {
    pub generated: String,
    pub lib: String,
    pub main: String,
    pub build: String,
}

#[derive(Default)]
struct Parts {
    module_items: Vec<String>,
    device_fields: Vec<String>,
    device_inits: Vec<String>,
    service_fields: Vec<String>,
    service_inits: Vec<String>,
    service_prelude: Vec<String>,
    startup: Vec<String>,
    device_prelude: Vec<String>,
    claims: BTreeSet<String>,
    boot: BTreeSet<String>,
}

struct Cx<'a> {
    board: &'a ResolvedBoard,
    parts: Parts,
    seen: BTreeSet<String>,
    once: BTreeSet<String>,
}

type BusState = (
    Vec<String>,
    Vec<String>,
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
);

impl<'a> Cx<'a> {
    fn new(board: &'a ResolvedBoard) -> Self {
        Self {
            board,
            parts: Parts::default(),
            seen: BTreeSet::new(),
            once: BTreeSet::new(),
        }
    }

    fn claim_peripheral(&mut self, name: &str) -> String {
        self.parts.claims.insert(name.to_string());
        name.to_string()
    }

    fn claim_gpio(&mut self, pin: u8) -> String {
        let name = format!("GPIO{pin}");
        self.parts.claims.insert(name.clone());
        name
    }

    fn claim_pins(&mut self, node: &Node) {
        let pins: Vec<u8> = node
            .pins(self.board)
            .iter()
            .filter_map(|entry| entry.line.pin().map(|pin| pin.0))
            .collect();
        for pin in pins {
            self.claim_gpio(pin);
        }
    }

    fn bus_state(&mut self) -> BusState {
        (
            std::mem::take(&mut self.parts.module_items),
            std::mem::take(&mut self.parts.device_prelude),
            std::mem::take(&mut self.seen),
            std::mem::take(&mut self.once),
            std::mem::take(&mut self.parts.claims),
        )
    }

    fn restore_bus_state(
        &mut self,
        module_items: Vec<String>,
        device_prelude: Vec<String>,
        seen: BTreeSet<String>,
        once: BTreeSet<String>,
        claims: BTreeSet<String>,
    ) {
        self.parts.module_items = module_items;
        self.parts.device_prelude = device_prelude;
        self.seen = seen;
        self.once = once;
        self.parts.claims = claims;
    }

    fn catalogue_endpoint(&mut self, binding: &Binding) -> EmitResult<String> {
        let provider = binding.provider;
        let resource = self
            .board
            .node(provider)
            .ok_or_else(|| bug("a binding names a missing provider node"))?;
        let tag = board_text(self.board, resource.tag);
        let element = self
            .board
            .element(tag)
            .ok_or_else(|| bug(format!("the provider `<{tag}>` is not in the schema")))?;
        if codegen_for(element).is_none() {
            return Err(bug(format!(
                "`<{tag}>` declares no `codegen` templates to emit from"
            )));
        }
        let asynchronous = node_exec_mode(self.board, resource)?;
        let runtime = codegen_runtime(element, asynchronous)?;
        let (mut module_items, mut device_prelude, mut seen, mut once, mut claims) =
            self.bus_state();
        render_bus(
            self.board,
            resource,
            runtime,
            &mut claims,
            &mut module_items,
            &mut device_prelude,
            &mut seen,
            &mut once,
        )?;
        self.restore_bus_state(module_items, device_prelude, seen, once, claims);
        for template in &runtime.endpoints {
            if let Some((name, wanted)) = &template.when
                && templates::binding_param_text(self.board, binding, name).as_deref()
                    != Some(wanted.as_str())
            {
                continue;
            }
            if let Some(endpoint) = templates::render_catalogue(
                self.board,
                resource,
                Some(binding),
                &template.template,
                &mut self.parts.claims,
            ) {
                return Ok(endpoint);
            }
        }
        Err(bug(format!(
            "no `endpoint` template for `<{tag}>` matches its binding"
        )))
    }

    fn catalogue_raw(&mut self, resource: &Node) -> EmitResult<Option<(String, String)>> {
        let tag = board_text(self.board, resource.tag);
        let Some(element) = self.board.element(tag) else {
            return Ok(None);
        };
        if codegen_for(element).is_none() {
            return Ok(None);
        }
        let asynchronous = node_exec_mode(self.board, resource)?;
        let runtime = codegen_runtime(element, asynchronous)?;
        let Some(raw) = runtime.raw.as_deref() else {
            return Ok(None);
        };
        let Some(value) =
            templates::render_catalogue(self.board, resource, None, raw, &mut self.parts.claims)
        else {
            return Ok(None);
        };
        let Some(raw_type) = runtime.raw_type.as_deref() else {
            return Ok(None);
        };
        let ty = templates::render_catalogue(
            self.board,
            resource,
            None,
            raw_type,
            &mut self.parts.claims,
        )
        .ok_or_else(|| {
            bug(format!(
                "the `raw_type` template for `<{tag}>` does not fit"
            ))
        })?;
        let (mut module_items, mut device_prelude, mut seen, mut once, mut claims) =
            self.bus_state();
        render_bus(
            self.board,
            resource,
            runtime,
            &mut claims,
            &mut module_items,
            &mut device_prelude,
            &mut seen,
            &mut once,
        )?;
        self.restore_bus_state(module_items, device_prelude, seen, once, claims);
        Ok(Some((ty, value)))
    }

    fn uart_device(&mut self, resource: &Node) -> EmitResult<String> {
        let id = board_text(self.board, resource.id);
        let handle = format!("{}_bus", rust_ident(id));
        let runtime = templates::runtime_type(self.board);
        let peripheral = node_param_text(self.board, resource, "peripheral")
            .ok_or_else(|| bug("a `<uart>` is missing its peripheral"))?;
        let peripheral = self.claim_peripheral(&peripheral);
        let tx = node_pin(self.board, resource, "tx")
            .and_then(|line| line.pin())
            .map(|pin| pin.0)
            .ok_or_else(|| bug("a `<uart>` has no resolved TX pin"))?;
        let rx = node_pin(self.board, resource, "rx")
            .and_then(|line| line.pin())
            .map(|pin| pin.0)
            .ok_or_else(|| bug("a `<uart>` has no resolved RX pin"))?;
        let tx = self.claim_gpio(tx);
        let rx = self.claim_gpio(rx);
        let baud = node_param_number(self.board, resource, "baud")
            .ok_or_else(|| bug("a `<uart>` records no baud rate"))?;
        let parity_token = node_param_text(self.board, resource, "parity")
            .ok_or_else(|| bug("a `<uart>` records no parity"))?;
        let stop_token = node_param_text(self.board, resource, "stop_bits")
            .ok_or_else(|| bug("a `<uart>` records no stop bits"))?;
        let parity = match parity_token.as_str() {
            "none" => "espforge_runtime::Parity::None",
            "even" => "espforge_runtime::Parity::Even",
            "odd" => "espforge_runtime::Parity::Odd",
            other => return Err(bug(format!("parity `{other}` is unknown"))),
        };
        let stop_bits = match stop_token.as_str() {
            "1" => "espforge_runtime::StopBits::_1",
            "2" => "espforge_runtime::StopBits::_2",
            other => return Err(bug(format!("stop bits `{other}` is unknown"))),
        };
        let statement = format!(
            "let {handle}: espforge_runtime::UartDevice<{runtime}> = espforge_runtime::UartDevice::build({peripheral}, {tx}, {rx}, espforge_runtime::UartConfig {{ baudrate: {baud}, data_bits: espforge_runtime::DataBits::_8, parity: {parity}, stop_bits: {stop_bits} }}).expect(\"UART configuration failed\");"
        );
        if self.once.insert(handle.clone()) {
            self.parts.device_prelude.push(statement);
        }
        Ok(handle)
    }

    fn emit_uart_raw(&mut self, resource: &Node) -> EmitResult<()> {
        let id = board_text(self.board, resource.id);
        let name = rust_ident(id);
        let runtime = templates::runtime_type(self.board);
        let peripheral = node_param_text(self.board, resource, "peripheral")
            .ok_or_else(|| bug("a `<uart>` is missing its peripheral"))?;
        let peripheral = self.claim_peripheral(&peripheral);
        let tx = node_pin(self.board, resource, "tx")
            .and_then(|line| line.pin())
            .map(|pin| pin.0)
            .ok_or_else(|| bug("a `<uart>` has no resolved TX pin"))?;
        let rx = node_pin(self.board, resource, "rx")
            .and_then(|line| line.pin())
            .map(|pin| pin.0)
            .ok_or_else(|| bug("a `<uart>` has no resolved RX pin"))?;
        let tx = self.claim_gpio(tx);
        let rx = self.claim_gpio(rx);
        let baud = node_param_number(self.board, resource, "baud")
            .ok_or_else(|| bug("a `<uart>` records no baud rate"))?;
        let parity_token = node_param_text(self.board, resource, "parity")
            .ok_or_else(|| bug("a `<uart>` records no parity"))?;
        let stop_token = node_param_text(self.board, resource, "stop_bits")
            .ok_or_else(|| bug("a `<uart>` records no stop bits"))?;
        let parity = match parity_token.as_str() {
            "none" => "espforge_runtime::Parity::None",
            "even" => "espforge_runtime::Parity::Even",
            "odd" => "espforge_runtime::Parity::Odd",
            other => return Err(bug(format!("parity `{other}` is unknown"))),
        };
        let stop_bits = match stop_token.as_str() {
            "1" => "espforge_runtime::StopBits::_1",
            "2" => "espforge_runtime::StopBits::_2",
            other => return Err(bug(format!("stop bits `{other}` is unknown"))),
        };
        let init = format!(
            "espforge_runtime::UartDevice::build({peripheral}, {tx}, {rx}, espforge_runtime::UartConfig {{ baudrate: {baud}, data_bits: espforge_runtime::DataBits::_8, parity: {parity}, stop_bits: {stop_bits} }}).expect(\"UART configuration failed\")"
        );
        self.parts.device_fields.push(format!(
            "pub {name}: espforge_runtime::UartDevice<{runtime}>,"
        ));
        self.parts.device_inits.push(format!("{name}: {init},"));
        Ok(())
    }

    fn emit_adc_raw(&mut self, resource: &Node) -> EmitResult<()> {
        let id = board_text(self.board, resource.id);
        let name = rust_ident(id);
        let peripheral = node_param_text(self.board, resource, "peripheral")
            .ok_or_else(|| bug("an `<adc>` is missing its peripheral"))?;
        let peripheral = self.claim_peripheral(&peripheral);
        let pin = node_pin(self.board, resource, "pin")
            .and_then(|line| line.pin())
            .map(|pin| pin.0)
            .ok_or_else(|| bug("an `<adc>` has no resolved pin"))?;
        let gpio = self.claim_gpio(pin);
        let attenuation = match node_param_text(self.board, resource, "attenuation").as_deref() {
            Some("0db") => "_0dB",
            Some("2.5db") => "_2p5dB",
            Some("6db") => "_6dB",
            Some("11db") => "_11dB",
            other => return Err(bug(format!("attenuation `{other:?}` is unknown"))),
        };
        let unit_ty = format!("esp_hal::peripherals::{peripheral}<'static>");
        let pin_ty = format!("esp_hal::peripherals::GPIO{pin}<'static>");
        if is_embassy(self.board) {
            let ty = format!("espforge_runtime::AsyncAdcInput<{unit_ty}, {pin_ty}>");
            self.parts
                .device_fields
                .push(format!("pub {name}: espforge_runtime::AsyncMutex<{ty}>,"));
            self.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AsyncMutex::new(espforge_runtime::AsyncAdcInput::new({peripheral}, {gpio}, espforge_runtime::Attenuation::{attenuation})),"
            ));
        } else {
            let ty = format!("espforge_runtime::AdcInput<{unit_ty}, {pin_ty}>");
            self.parts.device_fields.push(format!("pub {name}: {ty},"));
            self.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AdcInput::new({peripheral}, {gpio}, espforge_runtime::Attenuation::{attenuation}),"
            ));
        }
        Ok(())
    }

    fn emit_raw_bus(&mut self, resource: &Node) -> EmitResult<()> {
        if let Some((ty, value)) = self.catalogue_raw(resource)? {
            let id = board_text(self.board, resource.id);
            let name = rust_ident(id);
            if is_embassy(self.board) {
                self.parts
                    .device_fields
                    .push(format!("pub {name}: espforge_runtime::AsyncMutex<{ty}>,"));
                self.parts.device_inits.push(format!(
                    "{name}: espforge_runtime::AsyncMutex::new({value}),"
                ));
            } else {
                self.parts.device_fields.push(format!("pub {name}: {ty},"));
                self.parts.device_inits.push(format!("{name}: {value},"));
            }
            return Ok(());
        }
        match board_text(self.board, resource.tag) {
            "uart" => self.emit_uart_raw(resource)?,
            "adc" => self.emit_adc_raw(resource)?,
            _ => {}
        }
        Ok(())
    }
}

/// Emit all four Rust files.
pub fn generate(board: &ResolvedBoard) -> EmitResult<RustOutput> {
    let mut cx = Cx::new(board);
    let mut bound: BTreeSet<u32> = BTreeSet::new();
    for node in &board.nodes {
        if is_device(board, node)
            && let Some(binding) = node.bindings(board).first()
        {
            bound.insert(binding.provider.0);
        }
    }
    for (index, node) in board.nodes.iter().enumerate() {
        let tag = board_text(board, node.tag);
        if is_peripheral(board, node) {
            if tag != "gpio" && tag != "wifi" && !bound.contains(&(index as u32)) {
                cx.emit_raw_bus(node)?;
            }
            continue;
        }
        if is_device(board, node) {
            let element = board.element(tag);
            if element.and_then(|e| e.recipe.as_ref()).is_some() {
                emit_pin_device(&mut cx, node)?;
            } else if element.and_then(|e| e.driver.as_ref()).is_some()
                && !node.bindings(board).is_empty()
            {
                emit_bus_driver(&mut cx, node)?;
            } else if element.and_then(|e| e.driver.as_ref()).is_some() {
                emit_pins_driver(&mut cx, node)?;
            }
            continue;
        }
        if is_service(board, node) {
            if tag == "wifi_station" {
                emit_wifi(&mut cx, node)?;
            } else if board
                .element(tag)
                .and_then(|e| e.service_recipe.as_ref())
                .is_some()
            {
                emit_protocol(&mut cx, node)?;
            }
        }
    }
    let parts = cx.parts;
    let generated = render_generated(board, &parts)?;
    let lib = render_lib(board, &parts);
    let main = render_main(board, &parts)?;
    let build = render_build();
    Ok(RustOutput {
        generated,
        lib,
        main,
        build,
    })
}

fn emit_pin_device(cx: &mut Cx<'_>, node: &Node) -> EmitResult<()> {
    let id = board_text(cx.board, node.id);
    let name = rust_ident(id);
    let line = node_pin(cx.board, node, "pin")
        .copied()
        .ok_or_else(|| bug("a pin device has no resolved pin"))?;
    let pin = line
        .pin()
        .map(|pin| pin.0)
        .ok_or_else(|| bug("a pin device has no resolved chip pin"))?;
    let gpio = cx.claim_gpio(pin);
    let runtime = node_param_text(cx.board, node, "runtime")
        .ok_or_else(|| bug("a pin device has no runtime path"))?;
    let flag = if line.direction() == crate::l0::pins::Direction::Input {
        node_param_flag(cx.board, node, "pull_up")
    } else {
        node_param_flag(cx.board, node, "active_low")
    };
    let init = format!("{runtime}::new({gpio}, {flag})");
    if is_embassy(cx.board) {
        cx.parts.device_fields.push(format!(
            "pub {name}: espforge_runtime::AsyncMutex<{runtime}>,"
        ));
        cx.parts.device_inits.push(format!(
            "{name}: espforge_runtime::AsyncMutex::new({init}),"
        ));
    } else {
        cx.parts
            .device_fields
            .push(format!("pub {name}: {runtime},"));
        cx.parts.device_inits.push(format!("{name}: {init},"));
    }
    Ok(())
}

fn step_values_boot(driver: &ResolvedDriver<'_>) -> EmitResult<Vec<(String, String)>> {
    let mut values = Vec::new();
    for arg in &driver.args {
        match arg {
            RawArg::Address(expression) => values.push(("address".to_string(), expression.clone())),
            RawArg::Mapped { name, expression } => {
                values.push((name.clone(), expression.clone()));
            }
            RawArg::Pin(pin) => {
                let expression = pin.boot()?;
                values.push((pin.name.clone(), expression.clone()));
                values.push((format!("{}_pin", pin.name), expression));
            }
            RawArg::Bus | RawArg::Fixed(_) => {}
        }
    }
    Ok(values)
}

fn step_values_factory(driver: &ResolvedDriver<'_>) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for arg in &driver.args {
        match arg {
            RawArg::Address(expression) => values.push(("address".to_string(), expression.clone())),
            RawArg::Mapped { name, expression } => {
                values.push((name.clone(), expression.clone()));
            }
            RawArg::Pin(pin) => {
                let expression = pin.factory();
                values.push((pin.name.clone(), expression.clone()));
                values.push((format!("{}_pin", pin.name), expression));
            }
            RawArg::Bus | RawArg::Fixed(_) => {}
        }
    }
    values
}

fn render_steps(
    steps: &[ResolvedStep],
    receiver: &str,
    device_id: &str,
    mut values: Vec<(String, String)>,
) -> EmitResult<Vec<String>> {
    values.push(("receiver".to_string(), receiver.to_string()));
    let lookup = |name: &str| {
        values
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let mut out = Vec::new();
    for step in steps {
        let call = substitute_sentinels(&step.call, &lookup)?;
        let awaited = if step.awaits { ".await" } else { "" };
        let check = if step.fallible {
            format!("{}?", step_fail(device_id))
        } else {
            String::new()
        };
        if step.rebind {
            out.push(format!(
                "#[allow(unused_mut)]\nlet mut {receiver} = {call}{awaited}{check};"
            ));
        } else {
            out.push(format!("{call}{awaited}{check};"));
        }
    }
    Ok(out)
}

fn constructor_args(
    driver: &ResolvedDriver<'_>,
    bus: Option<&str>,
    factory: bool,
) -> EmitResult<Vec<String>> {
    let mut args = Vec::new();
    let address = driver.address.as_deref();
    for arg in &driver.args {
        match arg {
            RawArg::Bus => {
                if let Some(bus) = bus {
                    args.push(bus.to_string());
                } else {
                    args.push("self.endpoint".to_string());
                }
            }
            RawArg::Address(expression) => args.push(expression.clone()),
            RawArg::Mapped { expression, .. } => args.push(expression.clone()),
            RawArg::Fixed(text) => {
                let bus = if factory { Some("self.endpoint") } else { bus };
                args.push(fill_fixed(text, address, bus)?);
            }
            RawArg::Pin(pin) => {
                if factory {
                    args.push(pin.factory());
                } else {
                    args.push(pin.boot()?);
                }
            }
        }
    }
    Ok(args)
}

fn factory_fields(
    cx: &mut Cx<'_>,
    driver: &ResolvedDriver<'_>,
) -> EmitResult<(Vec<String>, Vec<String>)> {
    let mut fields = Vec::new();
    let mut inits = Vec::new();
    for arg in &driver.args {
        let RawArg::Pin(pin) = arg else {
            continue;
        };
        let Some(line) = pin.pin else {
            continue;
        };
        let number = line
            .pin()
            .map(|pin| pin.0)
            .ok_or_else(|| bug("a deferred pin has no resolved chip pin"))?;
        let raw = cx.claim_gpio(number);
        let ty = format!("esp_hal::peripherals::GPIO{number}<'static>");
        let field = format!("pin_{}", rust_ident(&pin.name));
        if pin.optional {
            fields.push(format!("{}: Option<{}>,", field, ty));
            inits.push(format!("{field}: Some({raw}),"));
        } else {
            fields.push(format!("{}: {},", field, ty));
            inits.push(format!("{field}: {raw},"));
        }
    }
    Ok((fields, inits))
}

fn emit_bus_driver(cx: &mut Cx<'_>, node: &Node) -> EmitResult<()> {
    let driver = resolve_driver(cx.board, node)?;
    let id = board_text(cx.board, node.id);
    let name = rust_ident(id);
    let async_bus = node_exec_mode(cx.board, node)?;
    let ty = if async_bus {
        driver.async_ty.clone().unwrap_or_else(|| driver.ty.clone())
    } else {
        driver.ty.clone()
    };
    let new = if async_bus {
        driver
            .async_new
            .clone()
            .unwrap_or_else(|| driver.new.clone())
    } else {
        driver.new.clone()
    };
    let literal = if async_bus {
        driver.async_new.is_some() && driver.async_literal
    } else {
        driver.literal
    };
    let steps = if async_bus {
        &driver.async_steps
    } else {
        &driver.steps
    };
    let deferred = async_bus || node.init == Init::Deferred;
    let binding = node
        .bindings(cx.board)
        .first()
        .copied()
        .ok_or_else(|| bug("a bus device has no binding"))?;
    let capability = board_text(cx.board, binding.capability);
    let handle = if capability == "uart" {
        let provider = cx
            .board
            .node(binding.provider)
            .ok_or_else(|| bug("a UART binding names a missing provider"))?;
        cx.uart_device(provider)?
    } else {
        cx.catalogue_endpoint(&binding)?
    };
    if driver.passthrough {
        cx.claim_pins(node);
        if is_embassy(cx.board) {
            cx.parts
                .device_fields
                .push(format!("pub {name}: espforge_runtime::AsyncMutex<{ty}>,"));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AsyncMutex::new({handle}),"
            ));
        } else {
            cx.parts.device_fields.push(format!("pub {name}: {ty},"));
            cx.parts.device_inits.push(format!("{name}: {handle},"));
        }
        return Ok(());
    }
    let fail = if driver.fallible {
        fail_tokens(id, driver.external)
    } else {
        String::new()
    };
    if deferred {
        let factory = factory_name(id);
        let endpoint_ty = templates::endpoint_type(cx.board, node, async_bus)?;
        let (pin_fields, pin_inits) = factory_fields(cx, &driver)?;
        let mut fields = vec![format!("endpoint: {endpoint_ty},")];
        fields.extend(pin_fields);
        let args = constructor_args(&driver, None, true)?;
        let mut construct = build_constructor(&new, literal, &args);
        if async_bus && driver.awaits {
            construct.push_str(".await");
        }
        let local = format!("{name}_device");
        let body = if steps.is_empty() {
            if driver.fallible {
                format!("{construct}{fail}")
            } else {
                format!("Ok({construct})")
            }
        } else {
            let initial = if driver.fallible {
                format!("{construct}{fail}?")
            } else {
                construct.clone()
            };
            let statements = render_steps(steps, &local, id, step_values_factory(&driver))?;
            format!(
                "#[allow(unused_mut)]\nlet mut {local} = {initial};\n{}\nOk({local})",
                statements.join("\n")
            )
        };
        let impl_text = if async_bus {
            format!(
                "/// Built during `Devices::new`, initialised after boot.\npub struct {factory} {{\n{}\n}}\n\nimpl espforge_runtime::AsyncDeferredInit for {factory} {{\n    type Device = {ty};\n\n    fn init(self) -> impl core::future::Future<Output = Result<Self::Device, espforge_runtime::DeviceError>> {{\n        async move {{\n{}\n        }}\n    }}\n}}",
                fields.join("\n"),
                indent(&body, 3)
            )
        } else {
            format!(
                "/// Built during `Devices::new`, initialised after boot.\npub struct {factory} {{\n{}\n}}\n\nimpl espforge_runtime::DeferredInit for {factory} {{\n    type Device = {ty};\n\n    fn init(self) -> Result<Self::Device, espforge_runtime::DeviceError> {{\n{}\n    }}\n}}",
                fields.join("\n"),
                indent(&body, 2)
            )
        };
        cx.parts.module_items.push(impl_text);
        let mut inits = vec![format!("endpoint: {handle},")];
        inits.extend(pin_inits);
        let factory_expr = format!("{factory} {{ {} }}", inits.join(" "));
        if async_bus {
            cx.parts.device_fields.push(format!(
                "pub {name}: espforge_runtime::AsyncMutex<espforge_runtime::AsyncDeferred<{factory}>>,"
            ));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AsyncMutex::new(espforge_runtime::AsyncDeferred::new({factory_expr})),"
            ));
        } else if is_embassy(cx.board) {
            cx.parts.device_fields.push(format!(
                "pub {name}: espforge_runtime::AsyncMutex<espforge_runtime::Deferred<{factory}>>,"
            ));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AsyncMutex::new(espforge_runtime::Deferred::new({factory_expr})),"
            ));
        } else {
            cx.parts.device_fields.push(format!(
                "pub {name}: espforge_runtime::Deferred<{factory}>,"
            ));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::Deferred::new({factory_expr}),"
            ));
        }
        return Ok(());
    }
    cx.claim_pins(node);
    let args = constructor_args(&driver, Some(&handle), false)?;
    let construct = build_constructor(&new, literal, &args);
    let constructed = if driver.fallible {
        format!("{construct}{fail}?")
    } else {
        construct.clone()
    };
    let value = if steps.is_empty() {
        constructed
    } else {
        let local = format!("{name}_device");
        let statements = render_steps(steps, &local, id, step_values_boot(&driver)?)?;
        cx.parts.device_prelude.push(format!(
            "#[allow(unused_mut)]\nlet mut {local} = {constructed};\n{}",
            statements.join("\n")
        ));
        local
    };
    if is_embassy(cx.board) {
        cx.parts
            .device_fields
            .push(format!("pub {name}: espforge_runtime::AsyncMutex<{ty}>,"));
        cx.parts.device_inits.push(format!(
            "{name}: espforge_runtime::AsyncMutex::new({value}),"
        ));
    } else {
        cx.parts.device_fields.push(format!("pub {name}: {ty},"));
        cx.parts.device_inits.push(format!("{name}: {value},"));
    }
    Ok(())
}

fn emit_pins_driver(cx: &mut Cx<'_>, node: &Node) -> EmitResult<()> {
    let driver = resolve_driver(cx.board, node)?;
    let id = board_text(cx.board, node.id);
    let name = rust_ident(id);
    let ty = driver.ty.clone();
    let new = driver.new.clone();
    let fail = if driver.fallible {
        fail_tokens(id, driver.external)
    } else {
        String::new()
    };
    if node.init == Init::Deferred {
        let factory = factory_name(id);
        let (pin_fields, pin_inits) = factory_fields(cx, &driver)?;
        let args = constructor_args(&driver, None, true)?;
        let construct = build_constructor(&new, driver.literal, &args);
        let local = format!("{name}_device");
        let body = if driver.steps.is_empty() {
            if driver.fallible {
                format!("{construct}{fail}")
            } else {
                format!("Ok({construct})")
            }
        } else {
            let initial = if driver.fallible {
                format!("{construct}{fail}?")
            } else {
                construct.clone()
            };
            let statements = render_steps(&driver.steps, &local, id, step_values_factory(&driver))?;
            format!(
                "#[allow(unused_mut)]\nlet mut {local} = {initial};\n{}\nOk({local})",
                statements.join("\n")
            )
        };
        let impl_text = format!(
            "/// Built during `Devices::new`, initialised after boot.\npub struct {factory} {{\n{}\n}}\n\nimpl espforge_runtime::DeferredInit for {factory} {{\n    type Device = {ty};\n\n    fn init(self) -> Result<Self::Device, espforge_runtime::DeviceError> {{\n{}\n    }}\n}}",
            pin_fields.join("\n"),
            indent(&body, 2)
        );
        cx.parts.module_items.push(impl_text);
        let factory_expr = format!("{factory} {{ {} }}", pin_inits.join(" "));
        if is_embassy(cx.board) {
            cx.parts.device_fields.push(format!(
                "pub {name}: espforge_runtime::AsyncMutex<espforge_runtime::Deferred<{factory}>>,"
            ));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::AsyncMutex::new(espforge_runtime::Deferred::new({factory_expr})),"
            ));
        } else {
            cx.parts.device_fields.push(format!(
                "pub {name}: espforge_runtime::Deferred<{factory}>,"
            ));
            cx.parts.device_inits.push(format!(
                "{name}: espforge_runtime::Deferred::new({factory_expr}),"
            ));
        }
        return Ok(());
    }
    cx.claim_pins(node);
    let args = constructor_args(&driver, None, false)?;
    let construct = build_constructor(&new, driver.literal, &args);
    let constructed = if driver.fallible {
        format!("{construct}{fail}?")
    } else {
        construct
    };
    let value = if driver.steps.is_empty() {
        constructed
    } else {
        let local = format!("{name}_device");
        let statements = render_steps(&driver.steps, &local, id, step_values_boot(&driver)?)?;
        cx.parts.device_prelude.push(format!(
            "#[allow(unused_mut)]\nlet mut {local} = {constructed};\n{}",
            statements.join("\n")
        ));
        local
    };
    if is_embassy(cx.board) {
        cx.parts
            .device_fields
            .push(format!("pub {name}: espforge_runtime::AsyncMutex<{ty}>,"));
        cx.parts.device_inits.push(format!(
            "{name}: espforge_runtime::AsyncMutex::new({value}),"
        ));
    } else {
        cx.parts.device_fields.push(format!("pub {name}: {ty},"));
        cx.parts.device_inits.push(format!("{name}: {value},"));
    }
    Ok(())
}

fn emit_wifi(cx: &mut Cx<'_>, node: &Node) -> EmitResult<()> {
    let id = board_text(cx.board, node.id);
    let name = rust_ident(id);
    let ssid = node_param_text(cx.board, node, "ssid").unwrap_or_default();
    let password = node_param_text(cx.board, node, "password").unwrap_or_default();
    let storage = format!("__{}_STORAGE", rust_ident(id).to_uppercase());
    cx.parts.module_items.push(format!(
        "static {storage}: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();"
    ));
    cx.parts.service_prelude.push(format!(
        "let {name} = espforge_runtime::WifiStation::new(espforge_runtime::WifiConfig {{ ssid: {}, password: {} }}, &{storage});",
        rust_string(&ssid),
        rust_string(&password)
    ));
    cx.parts
        .service_fields
        .push(format!("pub {name}: espforge_runtime::WifiStation,"));
    cx.parts.service_inits.push(format!("{name},"));
    cx.parts.boot.insert("WIFI".to_string());
    cx.parts.startup.push(format!(
        "services.{name}.start(WIFI, &spawner).expect(\"wifi start failed\");"
    ));
    Ok(())
}

fn emit_protocol(cx: &mut Cx<'_>, node: &Node) -> EmitResult<()> {
    let tag = board_text(cx.board, node.tag);
    let element = cx
        .board
        .element(tag)
        .ok_or_else(|| bug(format!("the service `<{tag}>` is not in the schema")))?;
    let recipe = element
        .service_recipe
        .as_ref()
        .ok_or_else(|| bug(format!("`<{tag}>` has no service recipe")))?;
    let id = board_text(cx.board, node.id);
    let name = rust_ident(id);
    let plan = resolve_service(cx.board, element, recipe, node)?;
    let mut args: Vec<String> = Vec::new();
    if let Some(storage) = &plan.storage {
        let name = format!("__{}_STORAGE", rust_ident(id).to_uppercase());
        cx.parts
            .module_items
            .push(format!("static {name}: {storage} = {storage}::new();"));
        args.push(format!("&{name}"));
    }
    let provider = node
        .bindings(cx.board)
        .first()
        .map(|binding| binding.provider)
        .ok_or_else(|| bug(format!("service `<{tag}>` has no network provider")))?;
    let provider = cx
        .board
        .node(provider)
        .map(|provider| rust_ident(board_text(cx.board, provider.id)))
        .ok_or_else(|| {
            bug(format!(
                "service `<{tag}>` names a missing network provider"
            ))
        })?;
    args.push(format!("{provider}.stack()"));
    if let Some(config) = &plan.config {
        let fields: Vec<String> = plan
            .config_fields
            .iter()
            .map(|(field, expression)| format!("{field}: {expression},"))
            .collect();
        args.push(format!("{config} {{ {} }}", fields.join(" ")));
    }
    args.extend(plan.extra_args.iter().cloned());
    let init = format!("{}({})", plan.new, args.join(", "));
    cx.parts
        .service_fields
        .push(format!("pub {name}: {},", plan.ty));
    cx.parts
        .service_prelude
        .push(format!("let {name} = {init};"));
    cx.parts.service_inits.push(format!("{name}: {name},"));
    Ok(())
}

struct ServicePlan {
    ty: String,
    new: String,
    storage: Option<String>,
    config: Option<String>,
    config_fields: Vec<(String, String)>,
    extra_args: Vec<String>,
}

fn resolve_service(
    board: &ResolvedBoard,
    element: &Element,
    recipe: &ServiceRecipe,
    node: &Node,
) -> EmitResult<ServicePlan> {
    let mut config_fields = Vec::new();
    let mut const_field: Option<(String, String)> = None;
    for field in &recipe.fields {
        let Some(kind) = attr_kind(element, &field.name) else {
            return Err(bug(format!(
                "`<{}>` field `{}` is not an attribute",
                element.tag, field.name
            )));
        };
        let value = spelling(board, element, node, &field.name);
        if field.is_const {
            const_field = Some((field.name.clone(), value));
            continue;
        }
        let literal = literal(&value, kind);
        let expression = match &field.expr {
            Some(template) => replace_identifier(template, &field.name, &literal),
            None => literal,
        };
        config_fields.push((field.name.clone(), expression));
    }
    let const_arg = const_field
        .filter(|(name, value)| *value != templates::default_of(element, name))
        .map(|(_, value)| value);
    let mut extra_args = Vec::new();
    for name in &recipe.args {
        let Some(kind) = attr_kind(element, name) else {
            return Err(bug(format!(
                "`<{}>` argument `{name}` is not an attribute",
                element.tag
            )));
        };
        let value = spelling(board, element, node, name);
        extra_args.push(literal(&value, kind));
    }
    Ok(ServicePlan {
        ty: generic(&recipe.ty, const_arg.as_deref()),
        new: generic_path(&recipe.new, const_arg.as_deref()),
        storage: recipe
            .storage
            .as_deref()
            .map(|text| generic(text, const_arg.as_deref())),
        config: recipe.config.clone(),
        config_fields,
        extra_args,
    })
}

fn attr_kind<'a>(element: &'a Element, name: &str) -> Option<&'a AttrKind> {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .map(|attr| &attr.kind)
}

fn literal(value: &str, kind: &AttrKind) -> String {
    match kind {
        AttrKind::Str => rust_string(value),
        AttrKind::U32 => format!("{value}u32"),
        _ => value.to_string(),
    }
}

fn generic(path: &str, argument: Option<&str>) -> String {
    match argument {
        Some(value) => format!("{path}::<{value}>"),
        None => path.to_string(),
    }
}

fn generic_path(path: &str, argument: Option<&str>) -> String {
    let Some(value) = argument else {
        return path.to_string();
    };
    match path.rsplit_once("::") {
        Some((head, last)) => format!("{head}::<{value}>::{last}"),
        None => format!("{path}::<{value}>"),
    }
}

fn replace_identifier(expression: &str, name: &str, replacement: &str) -> String {
    let bytes = expression.as_bytes();
    let mut out = String::with_capacity(expression.len());
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let character = bytes[index] as char;
        if in_string {
            out.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            out.push(character);
            index += 1;
            continue;
        }
        if character.is_ascii_alphabetic() || character == '_' {
            let start = index;
            while index < bytes.len()
                && ((bytes[index] as char).is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let token = &expression[start..index];
            if token == name {
                out.push_str(replacement);
            } else {
                out.push_str(token);
            }
            continue;
        }
        out.push(character);
        index += 1;
    }
    out
}

fn render_generated(board: &ResolvedBoard, parts: &Parts) -> EmitResult<String> {
    let mut out = String::new();
    out.push_str("#![allow(dead_code, unused_variables)]\n\n");
    for item in &parts.module_items {
        out.push_str(item);
        out.push_str("\n\n");
    }
    if ota_on(board) {
        out.push_str("#[doc = \" The OTA updater's storage, filled once by `main()`.\"]\n");
        out.push_str("pub static __OTA_STORAGE: espforge_runtime::OtaStorage =\n    espforge_runtime::OtaStorage::new();\n\n");
    }
    if let Some(config) = logger_config(board)
        && !config.silenced()
    {
        let default = config.level.variant();
        let rules: Vec<String> = log_filters(&config)
            .iter()
            .map(|(prefix, level)| {
                format!(
                    "    espforge_runtime::FilterRule {{\n        prefix: {},\n        level: log::LevelFilter::{},\n    }},",
                    rust_string(prefix),
                    level.variant()
                )
            })
            .collect();
        let rules_text = if rules.is_empty() {
            "[]".to_string()
        } else {
            format!("[\n{}\n]", rules.join("\n"))
        };
        out.push_str("#[doc = \" The target filters `<logger>` declared: a module prefix and its level.\"]\n");
        out.push_str(&format!(
            "pub static LOG_FILTERS: &[espforge_runtime::FilterRule] = &{rules_text};\n\n"
        ));
        out.push_str("#[doc = \" The logger `main()` installs before any other code runs.\"]\n");
        out.push_str(&format!(
            "pub static LOGGER: espforge_runtime::FilteredLogger =\n    espforge_runtime::FilteredLogger::new(log::LevelFilter::{default}, LOG_FILTERS);\n\n"
        ));
    }
    for reserve in &board.reserves {
        let id = board_text(board, reserve.id);
        let name = reserve_type_name(id);
        let mut fields = Vec::new();
        for text_id in slice_ids(&board.str_values, reserve.peripherals) {
            if let Some(peripheral) = board.text(*text_id) {
                fields.push(format!(
                    "    pub {}: esp_hal::peripherals::{peripheral}<'static>,",
                    peripheral.to_ascii_lowercase()
                ));
            }
        }
        for pin in slice_bytes(&board.bytes, reserve.pins) {
            fields.push(format!(
                "    pub gpio{pin}: esp_hal::peripherals::GPIO{pin}<'static>,"
            ));
        }
        out.push_str("#[doc = \" Raw peripherals a `<reserve>` handed to the app.\"]\n");
        out.push_str(&format!(
            "pub struct {name} {{\n{}\n}}\n\n",
            fields.join("\n")
        ));
    }
    if parts.device_fields.is_empty() {
        out.push_str("#[doc = \" Constructed devices (none yet).\"]\npub struct Devices {}\n\n");
    } else {
        out.push_str("#[doc = \" Constructed devices.\"]\n");
        out.push_str("pub struct Devices {\n");
        for field in &parts.device_fields {
            out.push_str(&format!("    {field}\n"));
        }
        out.push_str("}\n\n");
        out.push_str("impl Devices {\n");
        out.push_str("    /// Build every declared device.\n");
        out.push_str("    ///\n");
        out.push_str("    /// Fallible: a part that does not answer is a named\n");
        out.push_str("    /// `DeviceError`, not a panic. The boot site decides whether\n");
        out.push_str("    /// to stop there.\n");
        out.push_str("    #[allow(non_snake_case)]\n");
        out.push_str("    pub fn new(\n");
        for claim in &parts.claims {
            out.push_str(&format!(
                "        {claim}: esp_hal::peripherals::{claim}<'static>,\n"
            ));
        }
        out.push_str("    ) -> Result<Self, espforge_runtime::DeviceError> {\n");
        for statement in &parts.device_prelude {
            out.push_str(&indent(statement, 2));
            out.push('\n');
        }
        out.push_str("        Ok(Self {\n");
        for init in &parts.device_inits {
            out.push_str(&format!("            {init}\n"));
        }
        out.push_str("        })\n");
        out.push_str("    }\n");
        out.push_str("}\n\n");
    }
    if parts.service_fields.is_empty() {
        out.push_str("#[doc = \" Constructed services.\"]\npub struct Services {}\n");
    } else {
        out.push_str("#[doc = \" Constructed services.\"]\n");
        out.push_str("pub struct Services {\n");
        for field in &parts.service_fields {
            out.push_str(&format!("    {field}\n"));
        }
        out.push_str("}\n\n");
        out.push_str("impl Services {\n");
        out.push_str("    pub fn new() -> Self {\n");
        for statement in &parts.service_prelude {
            out.push_str(&indent(statement, 2));
            out.push('\n');
        }
        out.push_str("        Self {\n");
        for init in &parts.service_inits {
            out.push_str(&format!("            {init}\n"));
        }
        out.push_str("        }\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }
    Ok(out)
}

fn slice_ids(
    values: &[crate::l0::ids::StrId],
    slice: crate::l0::ids::Slice,
) -> &[crate::l0::ids::StrId] {
    let start = slice.start as usize;
    let end = start.saturating_add(slice.len as usize).min(values.len());
    if start > values.len() {
        &[]
    } else {
        &values[start..end]
    }
}

fn slice_bytes(values: &[u8], slice: crate::l0::ids::Slice) -> &[u8] {
    let start = slice.start as usize;
    let end = start.saturating_add(slice.len as usize).min(values.len());
    if start > values.len() {
        &[]
    } else {
        &values[start..end]
    }
}

fn render_lib(board: &ResolvedBoard, parts: &Parts) -> String {
    let runtime = board.options.runtime_kind();
    let has_devices = !parts.device_fields.is_empty();
    let mut out = String::from("#![no_std]\n\npub mod generated;\n\n");
    out.push_str("pub use espforge_runtime::Delay;\npub use espforge_runtime::embedded_hal;\n\n");
    match (has_devices, runtime) {
        (true, RuntimeKind::Embassy) => {
            out.push_str("#[doc = \" Access a device from the `Context`: waits for its `AsyncMutex` and yields a guard. Usage: `let mut dev = device!(ctx, my_device);`\"]\n");
            out.push_str("#[macro_export]\nmacro_rules! device {\n    ($ctx:expr, $name:ident) => {\n        $ctx.devices.$name.lock().await\n    };\n}\n\n");
        }
        (true, RuntimeKind::Blocking) => {
            out.push_str("#[doc = \" Access a device from the `Context`. Usage: `device!(ctx, my_screen)`\"]\n");
            out.push_str("#[macro_export]\nmacro_rules! device {\n    ($ctx:expr, $name:ident) => {\n        &mut $ctx.devices.$name\n    };\n}\n\n");
        }
        (false, _) => {
            out.push_str("#[doc = \" Access a device from the `Context`. Usage: `device!(ctx, my_screen)`\"]\n");
            out.push_str("#[macro_export]\nmacro_rules! device {\n    ($ctx:expr, $name:ident) => {\n        &$ctx.devices.$name\n    };\n}\n\n");
        }
    }
    out.push_str(
        "#[doc = \" Access a service from the `Context`. Usage: `service!(ctx, wifi)`\"]\n",
    );
    out.push_str("#[macro_export]\nmacro_rules! service {\n    ($ctx:expr, $name:ident) => {\n        &$ctx.services.$name\n    };\n}\n\n");
    if runtime == RuntimeKind::Embassy {
        out.push_str(
            "#[doc = \" Define a cross-task signal. Usage: `crate::signal!(BUTTON_PRESSED)`\"]\n",
        );
        out.push_str("#[macro_export]\nmacro_rules! signal {\n    ($name:ident) => {\n        static $name: embassy_sync::signal::Signal<\n            embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,\n            (),\n        > = embassy_sync::signal::Signal::new();\n    };\n}\n\n");
    }
    out.push_str("pub mod app;\n\npub use generated::{Devices, Services};\n\n");
    out.push_str("#[doc = \" The whole context the app receives.\"]\npub struct Context {\n");
    out.push_str("    pub logger: espforge_runtime::Logger,\n");
    out.push_str("    pub delay: espforge_runtime::Delay,\n");
    out.push_str("    pub devices: Devices,\n");
    out.push_str("    pub services: Services,\n");
    if ota_on(board) {
        out.push_str("    #[doc = \" Dual-slot A/B firmware updates (`<ota />`).\"]\n    pub ota: espforge_runtime::Ota,\n");
    }
    for reserve in &board.reserves {
        let id = board_text(board, reserve.id);
        let field = rust_ident(id);
        let ty = reserve_type_name(id);
        if runtime == RuntimeKind::Embassy {
            out.push_str(
                "    #[doc = \" Raw peripherals reserved for the app (lock to reach them).\"]\n",
            );
            out.push_str(&format!(
                "    pub {field}: espforge_runtime::AsyncMutex<generated::{ty}>,\n"
            ));
        } else {
            out.push_str("    #[doc = \" Raw peripherals reserved for the app.\"]\n");
            out.push_str(&format!("    pub {field}: generated::{ty},\n"));
        }
    }
    out.push_str("}\n\n");
    out.push_str("#[doc = \" Set by the entry point once wiring is complete.\"]\npub static CTX: static_cell::StaticCell<Context> = static_cell::StaticCell::new();\n");
    out
}

fn render_main(board: &ResolvedBoard, parts: &Parts) -> EmitResult<String> {
    let runtime = board.options.runtime_kind();
    let crate_name = crate_name(board_text(board, board.meta.name));
    let embassy = runtime == RuntimeKind::Embassy;
    let ota = ota_on(board);
    let rollback = board.options.ota_rollback;
    let logger = logger_config(board);
    let logger_init = match logger {
        Some(config) if config.silenced() => {
            "#[doc = \" logger disabled: `<logger level=\\\"none\\\" />` strips every log call at compile time.\"]\nconst _: () = ();".to_string()
        }
        Some(_) => format!("espforge_runtime::logger::init(&{crate_name}::generated::LOGGER);"),
        None => "esp_println::logger::init_logger_from_env();".to_string(),
    };
    let ota_import = if ota {
        format!("use {crate_name}::generated::__OTA_STORAGE;")
    } else {
        String::new()
    };
    let ota_init = if ota {
        format!(
            "let ota = match espforge_runtime::Ota::new_in(&__OTA_STORAGE, FLASH, {rollback}) {{\n    Ok(ota) => ota,\n    Err(error) => {{\n        logger.error(format_args!(\"{{}}\", error));\n        loop {{\n            esp_hal::delay::Delay::new().delay_millis(1_000);\n        }}\n    }}\n}};"
        )
    } else {
        String::new()
    };
    let devices = if parts.device_fields.is_empty() {
        "let devices = Devices {};".to_string()
    } else {
        format!(
            "let devices = match Devices::new({}) {{\n    Ok(devices) => devices,\n    Err(error) => {{\n        logger.error(format_args!(\"{{}}\", error));\n        loop {{\n            esp_hal::delay::Delay::new().delay_millis(1_000);\n        }}\n    }}\n}};",
            parts.claims.iter().cloned().collect::<Vec<_>>().join(", ")
        )
    };
    let services = if parts.service_fields.is_empty() {
        "let services = Services {};".to_string()
    } else {
        "let services = Services::new();".to_string()
    };
    let mut reserve_inits = Vec::new();
    let mut reserve_context = Vec::new();
    for reserve in &board.reserves {
        let id = board_text(board, reserve.id);
        let local = rust_ident(id);
        let ty = reserve_type_name(id);
        let mut fields = Vec::new();
        for text_id in slice_ids(&board.str_values, reserve.peripherals) {
            if let Some(peripheral) = board.text(*text_id) {
                fields.push(format!(
                    "{}: {peripheral},",
                    peripheral.to_ascii_lowercase()
                ));
            }
        }
        for pin in slice_bytes(&board.bytes, reserve.pins) {
            fields.push(format!("gpio{pin}: GPIO{pin},"));
        }
        reserve_inits.push(format!(
            "let {local} = {crate_name}::generated::{ty} {{ {} }};",
            fields.join(" ")
        ));
        if embassy {
            reserve_context.push(format!(
                "{local}: espforge_runtime::AsyncMutex::new({local}),"
            ));
        } else {
            reserve_context.push(format!("{local},"));
        }
    }
    let mut moved: BTreeSet<String> = parts.boot.iter().cloned().collect();
    if !parts.device_fields.is_empty() {
        moved.extend(parts.claims.iter().cloned());
    }
    if embassy {
        moved.insert("TIMG0".to_string());
        moved.insert("FROM_CPU_INTR0".to_string());
    }
    if ota {
        moved.insert("FLASH".to_string());
    }
    for reserve in &board.reserves {
        for text_id in slice_ids(&board.str_values, reserve.peripherals) {
            if let Some(peripheral) = board.text(*text_id) {
                moved.insert(peripheral.to_string());
            }
        }
        for pin in slice_bytes(&board.bytes, reserve.pins) {
            moved.insert(format!("GPIO{pin}"));
        }
    }
    let (init_binding, split) = if moved.is_empty() {
        ("_peripherals", String::new())
    } else {
        (
            "peripherals",
            format!(
                "let esp_hal::peripherals::Peripherals {{ {}, .. }} = peripherals;",
                moved.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
        )
    };
    let context_ota = if ota { "ota," } else { "" };
    let reserve_context_text = reserve_context.join("\n");
    let mut out = String::new();
    if !embassy {
        out.push_str("#![no_std]\n#![no_main]\n\n");
        out.push_str("use esp_backtrace as _;\n");
        out.push_str(&format!(
            "use {crate_name}::{{app, Context, Devices, CTX}};\nuse {crate_name}::Services;\n"
        ));
        if !ota_import.is_empty() {
            out.push_str(&ota_import);
            out.push('\n');
        }
        out.push_str("\n#[esp_hal::main]\nfn main() -> ! {\n");
        out.push_str(&indent(&logger_init, 1));
        out.push('\n');
        out.push_str("    esp_println::print!(\"\\x1b[20h\");\n");
        out.push_str("    esp_bootloader_esp_idf::esp_app_desc!();\n");
        out.push_str(&format!(
            "    let {init_binding} = esp_hal::init(esp_hal::Config::default());\n"
        ));
        if !split.is_empty() {
            out.push_str(&indent(&split, 1));
            out.push('\n');
        }
        out.push_str("    let logger = espforge_runtime::Logger::new();\n");
        out.push_str("    let delay = espforge_runtime::Delay::new();\n\n");
        out.push_str(&indent(&devices, 1));
        out.push('\n');
        for statement in &reserve_inits {
            out.push_str(&indent(statement, 1));
            out.push('\n');
        }
        out.push_str(&indent(&services, 1));
        out.push('\n');
        if !ota_init.is_empty() {
            out.push_str(&indent(&ota_init, 1));
            out.push('\n');
        }
        out.push_str("\n    let ctx = Context {\n        logger,\n        delay,\n        devices,\n        services,\n");
        if ota {
            out.push_str(&format!("        {context_ota}\n"));
        }
        if !reserve_context_text.is_empty() {
            for line in reserve_context_text.lines() {
                out.push_str(&format!("        {line}\n"));
            }
        }
        out.push_str("    };\n    let ctx = CTX.init(ctx);\n    app::setup(ctx);\n    loop {\n        app::forever(ctx);\n    }\n}\n");
    } else {
        out.push_str("#![no_std]\n#![no_main]\n\n");
        out.push_str("use embassy_executor::Spawner;\nuse esp_backtrace as _;\nuse esp_hal::timer::timg::TimerGroup;\n");
        out.push_str(&format!(
            "use {crate_name}::{{app, Context, Devices, CTX}};\nuse {crate_name}::Services;\n"
        ));
        if !ota_import.is_empty() {
            out.push_str(&ota_import);
            out.push('\n');
        }
        out.push_str("\n#[esp_rtos::main]\nasync fn main(spawner: Spawner) {\n");
        out.push_str(&indent(&logger_init, 1));
        out.push('\n');
        out.push_str("    esp_println::print!(\"\\x1b[20h\");\n");
        out.push_str("    esp_bootloader_esp_idf::esp_app_desc!();\n");
        out.push_str(&format!(
            "    let {init_binding} = esp_hal::init(esp_hal::Config::default());\n"
        ));
        let heap = heap_line(board);
        if let Some(heap) = heap {
            out.push_str(&format!("    {heap}\n"));
        }
        if !split.is_empty() {
            out.push_str(&indent(&split, 1));
            out.push('\n');
        }
        out.push_str("\n    let logger = espforge_runtime::Logger::new();\n");
        out.push_str("    let delay = espforge_runtime::Delay::new();\n\n");
        out.push_str(&indent(&devices, 1));
        out.push('\n');
        for statement in &reserve_inits {
            out.push_str(&indent(statement, 1));
            out.push('\n');
        }
        out.push_str("\n    let timg0 = TimerGroup::new(TIMG0);\n");
        out.push_str("    esp_rtos::start(timg0.timer0, FROM_CPU_INTR0);\n\n");
        out.push_str(&indent(&services, 1));
        out.push('\n');
        if !parts.startup.is_empty() {
            out.push('\n');
            for statement in &parts.startup {
                out.push_str(&indent(statement, 1));
                out.push('\n');
            }
        }
        if !ota_init.is_empty() {
            out.push('\n');
            out.push_str(&indent(&ota_init, 1));
            out.push('\n');
        }
        out.push_str("\n    let ctx = Context {\n        logger,\n        delay,\n        devices,\n        services,\n");
        if ota {
            out.push_str(&format!("        {context_ota}\n"));
        }
        if !reserve_context_text.is_empty() {
            for line in reserve_context_text.lines() {
                out.push_str(&format!("        {line}\n"));
            }
        }
        out.push_str("    };\n    let ctx = CTX.init(ctx);\n    app::setup(ctx, spawner).await;\n    loop {\n        app::forever(ctx).await;\n    }\n}\n");
    }
    Ok(out)
}

fn heap_line(board: &ResolvedBoard) -> Option<String> {
    let heap_size = board
        .max_heap_bytes
        .or_else(|| wifi_on(board).then_some(72 * 1024));
    if let Some(size) = heap_size {
        if size % 1024 == 0 {
            Some(format!(
                "esp_alloc::heap_allocator!(size: {} * 1024);",
                size / 1024
            ))
        } else {
            Some(format!("esp_alloc::heap_allocator!(size: {size});"))
        }
    } else {
        None
    }
}

fn render_build() -> String {
    "\
fn main() {
    // make sure linkall.x is the last linker script (otherwise might cause problems with flip-link)
    println!(\"cargo:rustc-link-arg=-Tlinkall.x\");
}
"
    .to_string()
}

fn indent(text: &str, levels: usize) -> String {
    let prefix = "    ".repeat(levels);
    text.lines()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
