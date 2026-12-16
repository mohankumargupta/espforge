//! Turning a lowered [`Board`] into the Rust tokens the backends print.
//!
//! This module is the whole of emission: the collector ([`EmitCx`]), the
//! board walk ([`collect`]) and one small renderer per device family
//! (`pin`, `device`, `service`) plus the bus builders and template renderer
//! those renderers share. `espforge-elements` owns the IR only, so it
//! never spells a HAL path or a `quote!`; a device's emitted field and
//! initialiser are built here, from the data lowering recorded.
//!
//! Nothing in this tree knows an element tag: a driver is emitted from its
//! `Driver` recipe, and a catalogue bus from its `codegen` templates.

use std::collections::BTreeSet;

use crate::instantiate::EmitPlan;
use espforge_ir::{Board, Node, ResolvedOptions};
use espforge_schema::{Runtime, Schema};
use proc_macro2::TokenStream;
use quote::format_ident;

pub(crate) mod bus;
mod device;
mod logger;
mod pin;
mod raw;
mod service;
mod templates;

pub use logger::{esp_log, log_filters};

/// The locals an emitted startup statement may name in `main()`.
///
/// Typed rather than a documented sentence: a typo in a startup statement is
/// then a compile error in the emitter, not a test failure someone may forget
/// to run.
#[derive(Debug, Clone)]
pub struct MainCtx {
    pub spawner: proc_macro2::Ident,
    pub services: proc_macro2::Ident,
}

impl MainCtx {
    /// The `main()` locals this context names, as written.
    ///
    /// The emitter's drift test checks each one against
    /// [`RESERVED_IDENTS`](espforge_elements::RESERVED_IDENTS): a new
    /// local that is not reserved there lets a user id collide with it.
    pub fn names(&self) -> [String; 2] {
        [self.spawner.to_string(), self.services.to_string()]
    }
}

impl Default for MainCtx {
    fn default() -> Self {
        Self {
            spawner: format_ident!("spawner"),
            services: format_ident!("services"),
        }
    }
}

/// The emission context: a plain collector with no knowledge of any element.
#[derive(Debug)]
pub struct EmitCx {
    module_items: Vec<TokenStream>,
    once: std::collections::BTreeSet<String>,
    device_fields: Vec<TokenStream>,
    device_inits: Vec<TokenStream>,
    service_fields: Vec<TokenStream>,
    service_inits: Vec<TokenStream>,
    /// Statements `Services::new` runs before `Self { .. }`, in board order:
    /// a provider's local (`let home = …;`) so its clients can call
    /// `home.stack()` without an intermediate provider field.
    service_prelude: Vec<TokenStream>,
    startup: Vec<TokenStream>,
    /// Statements `Devices::new` runs before `Self { .. }`.
    device_prelude: Vec<TokenStream>,
    /// The `Peripherals` fields `Devices::new` takes by value, by name
    /// (`GPIO18`, `I2C0`): one destructured local each, exactly once.
    claims: BTreeSet<String>,
    /// The `Peripherals` fields `main()` moves for itself (the radio, the OTA
    /// flash, the scheduler's timer).
    boot: BTreeSet<String>,
    /// Emitter bugs met while walking the board, in walk order. Emission skips
    /// the part it could not build and keeps going so the message can name all
    /// of them; `generate` refuses to print a project with any here.
    errors: Vec<String>,
    main: MainCtx,
    runtime: Runtime,
}

/// What an [`EmitCx`] collected, in board order.
pub struct EmitParts {
    /// Module-scope items the elements own (the generated `static` storage), in
    /// board order. They outlive `Devices::new`, so they cannot live in it.
    pub module_items: Vec<TokenStream>,
    /// One field of the generated `Devices` struct.
    pub device_fields: Vec<TokenStream>,
    /// One initialiser inside `Devices::new`.
    pub device_inits: Vec<TokenStream>,
    /// One field of the generated `Services` struct.
    pub service_fields: Vec<TokenStream>,
    /// One initialiser inside `Services::new`.
    pub service_inits: Vec<TokenStream>,
    /// Statements `Services::new` runs before `Self { .. }`, in board order.
    pub service_prelude: Vec<TokenStream>,
    /// Statements for `main()` after the scheduler starts, in first-use order.
    pub startup: Vec<TokenStream>,
    /// Statements `Devices::new` runs before `Self { .. }`, in board order:
    /// a device's bus is built here, inside `Devices::new`.
    pub device_prelude: Vec<TokenStream>,
    /// The `Peripherals` fields `Devices::new` takes, in name order. They are
    /// destructured in `main()` and passed to `Devices::new` by value.
    pub claims: Vec<String>,
    /// The `Peripherals` fields `main()` moves itself, in name order.
    pub boot: Vec<String>,
    /// The board's `<reserve>` blocks: their handles become `Context` fields
    /// and their types are generated beside `Devices`.
    pub reserves: Vec<espforge_ir::ReserveDecl>,
    /// Emitter bugs met while walking the board. `generate` turns a non-empty
    /// list into one `E1301` error instead of printing broken Rust.
    pub errors: Vec<String>,
}

impl Default for EmitCx {
    fn default() -> Self {
        Self {
            module_items: Vec::new(),
            once: std::collections::BTreeSet::new(),
            device_fields: Vec::new(),
            device_inits: Vec::new(),
            service_fields: Vec::new(),
            service_inits: Vec::new(),
            service_prelude: Vec::new(),
            startup: Vec::new(),
            device_prelude: Vec::new(),
            claims: BTreeSet::new(),
            boot: BTreeSet::new(),
            errors: Vec::new(),
            main: MainCtx::default(),
            runtime: Runtime::Blocking,
        }
    }
}

impl EmitCx {
    pub fn new() -> Self {
        Self::default()
    }

    /// The same, with the `main()` locals handed in.
    pub fn with_main(main: MainCtx) -> Self {
        Self {
            main,
            ..Self::default()
        }
    }

    /// One statement `Devices::new` runs before `Self { .. }`.
    pub fn device_prelude(&mut self, statement: TokenStream) {
        self.device_prelude.push(statement);
    }

    /// A statement `Devices::new` runs before `Self { .. }`, emitted once per
    /// key. Returns whether this call inserted it.
    ///
    /// The bus builder is the caller: two devices on one bus share one `let`,
    /// and a bus with no device is never built.
    pub fn device_once(&mut self, key: &str, statement: TokenStream) -> bool {
        if self.first(key) {
            self.device_prelude.push(statement);
            true
        } else {
            false
        }
    }

    /// The locals a startup statement names.
    pub fn main(&self) -> &MainCtx {
        &self.main
    }

    /// The project runtime decoded from the resolved options.
    pub fn runtime(&self) -> Runtime {
        self.runtime
    }

    /// Record one `Peripherals` field `Devices::new` takes by value.
    pub fn claim(&mut self, name: &str) {
        self.claims.insert(name.to_string());
    }

    /// The claim set, for the template renderer that names `{peripheral}` and
    /// `{pin:…}` holes.
    pub(crate) fn claims(&mut self) -> &mut BTreeSet<String> {
        &mut self.claims
    }

    /// Record one `Peripherals` field `main()` moves for itself.
    pub fn boot_claim(&mut self, name: &str) {
        self.boot.insert(name.to_string());
    }

    /// Record an emitter bug: the catalogue and the lowered board disagree
    /// about something emission relies on (a class with no template for the
    /// resolved mode, a hole that cannot be filled, a pin the recipe names but
    /// the lowering did not record).
    ///
    /// The emitting call skips the part and returns, so the walk still reaches
    /// every other element and reports all the bugs at once; [`EmitParts`]
    /// carries the list to `generate`, which refuses to print the project.
    pub fn bug(&mut self, what: impl Into<String>) {
        self.errors.push(what.into());
    }

    /// One field of the generated `Devices` struct.
    pub fn device_field(&mut self, field: TokenStream) {
        self.device_fields.push(field);
    }

    /// One initialiser inside `Devices::new`.
    pub fn device_init(&mut self, init: TokenStream) {
        self.device_inits.push(init);
    }

    /// One field of the generated `Services` struct.
    pub fn service_field(&mut self, field: TokenStream) {
        self.service_fields.push(field);
    }

    /// One initialiser inside `Services::new`.
    pub fn service_init(&mut self, init: TokenStream) {
        self.service_inits.push(init);
    }

    /// One statement `Services::new` runs before `Self { .. }`.
    pub fn service_prelude(&mut self, statement: TokenStream) {
        self.service_prelude.push(statement);
    }

    /// A statement for `main()` after the scheduler starts, in first-use order.
    pub fn startup(&mut self, statement: TokenStream) {
        self.startup.push(statement);
    }

    /// One field of the generated `Devices` struct.
    ///
    /// A bus handle, an addressed endpoint and a driver are all constructed
    /// devices.
    pub fn field(&mut self, field: TokenStream) {
        self.device_fields.push(field);
    }

    /// One initialiser inside `Devices::new`.
    pub fn init(&mut self, init: TokenStream) {
        self.device_inits.push(init);
    }

    /// A module-scope item: generated storage statics, which must outlive the
    /// constructor that fills them.
    pub fn module_item(&mut self, item: TokenStream) {
        self.module_items.push(item);
    }

    /// A statement that must appear before `Self { .. }`, emitted at most once
    /// per key, in first-use order. Returns whether this call inserted it.
    ///
    /// The SPI prelude is the caller: two devices on one bus must not build
    /// the bus twice, and a bus with no device must not be built at all.
    pub fn once(&mut self, key: &str, statement: TokenStream) -> bool {
        self.device_once(key, statement)
    }

    /// Mark `key` as seen, and report whether this is the first time. Unlike
    /// [`Self::once`] it prints nothing, so a consumed bus can own the
    /// statement itself and still keep its module items unique.
    pub fn first(&mut self, key: &str) -> bool {
        self.once.insert(key.to_string())
    }

    pub fn into_parts(self) -> EmitParts {
        EmitParts {
            module_items: self.module_items,
            device_fields: self.device_fields,
            device_inits: self.device_inits,
            service_fields: self.service_fields,
            service_inits: self.service_inits,
            service_prelude: self.service_prelude,
            startup: self.startup,
            device_prelude: self.device_prelude,
            claims: self.claims.into_iter().collect(),
            boot: self.boot.into_iter().collect(),
            reserves: Vec::new(),
            errors: self.errors,
        }
    }
}

/// Fill the `Devices` and `Services` fields and initialisers, and collect the
/// `main()` startup statements, by walking the board.
///
/// One topological walk over the sealed board: nodes are already ordered
/// provider-before-consumer inside each init stage, and each node dispatches
/// to its renderer. A peripheral no device binds still exposes its raw handle;
/// a recipe pin, a bus driver, a busless driver and a service all render here.
pub fn collect(
    board: &Board,
    schema: &Schema,
    opts: &ResolvedOptions,
    plan: &EmitPlan,
) -> EmitParts {
    let mut cx = EmitCx::with_main(MainCtx::default());
    match crate::codegen::values::runtime(opts) {
        Ok(runtime) => cx.runtime = runtime,
        Err(message) => cx.bug(message),
    }
    let bound: BTreeSet<&str> = board
        .nodes
        .iter()
        .filter(|node| is_device(schema, node))
        .filter_map(|node| {
            node.bindings
                .first()
                .map(|binding| binding.provider.as_str())
        })
        .collect();
    for node in &board.nodes {
        if is_peripheral(schema, node)
            && node.tag != "gpio"
            && node.tag != "wifi"
            && !bound.contains(node.id.as_str())
        {
            raw::emit_raw_bus(board, schema, node, &mut cx);
            continue;
        }
        if is_device(schema, node) {
            let element = schema.element(&node.tag);
            if element
                .and_then(|element| element.recipe.as_ref())
                .is_some()
            {
                pin::emit(node, board, &mut cx);
            } else if element
                .and_then(|element| element.driver.as_ref())
                .is_some()
                && !node.bindings.is_empty()
            {
                device::emit_bus(node, board, schema, plan, &mut cx);
            } else if element
                .and_then(|element| element.driver.as_ref())
                .is_some()
            {
                device::emit_pins(node, board, plan, &mut cx);
            }
            continue;
        }
        if is_service(schema, node) {
            if node.tag == "wifi_station" {
                service::emit_wifi(node, board, &mut cx);
            } else if schema
                .element(&node.tag)
                .and_then(|element| element.service_recipe.as_ref())
                .is_some()
            {
                service::emit_protocol(node, board, plan, &mut cx);
            }
        }
    }
    let mut parts = cx.into_parts();
    parts.reserves = board.reserves.clone();
    parts
}

/// Whether a node is a hardware peripheral (a catalogue bus, `gpio` or `wifi`).
pub(crate) fn is_peripheral(schema: &Schema, node: &Node) -> bool {
    if node.tag == "gpio" || node.tag == "wifi" {
        return true;
    }
    schema
        .element(&node.tag)
        .is_some_and(|element| element.section == "peripherals")
}

/// Whether a node is a device (a pin recipe or a driver).
pub(crate) fn is_device(schema: &Schema, node: &Node) -> bool {
    if is_peripheral(schema, node) {
        return false;
    }
    schema
        .element(&node.tag)
        .is_some_and(|element| element.driver.is_some() || element.recipe.is_some())
}

/// Whether a node is a software service (`wifi_station` or a service recipe).
pub(crate) fn is_service(schema: &Schema, node: &Node) -> bool {
    node.tag == "wifi_station"
        || schema
            .element(&node.tag)
            .is_some_and(|element| element.service_recipe.is_some())
}

/// Whether a node is a peripheral that owns codegen templates.
pub(crate) fn is_resource(schema: &Schema, node: &Node) -> bool {
    is_peripheral(schema, node) && node.tag != "gpio" && node.tag != "wifi"
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn once_emits_one_statement_per_key_in_first_use_order() {
        let mut cx = EmitCx::new();
        assert!(cx.once("spi2_bus", quote! { let a = 1; }));
        assert!(!cx.once("spi2_bus", quote! { let a = 1; }));
        assert!(cx.once("spi3_bus", quote! { let b = 2; }));

        let parts = cx.into_parts();
        let statements: Vec<String> = parts
            .device_prelude
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(statements, ["let a = 1 ;", "let b = 2 ;"]);
    }
}
