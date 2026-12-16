//! One instantiation pass: the board and the schema become every Rust value
//! the emitters read.
//!
//! The board keeps only what lowering knows: the coerced attribute values, the
//! claimed control lines and the recipe-independent facts. Everything that is
//! a template filled from those values is derived here, once, so no emitter
//! re-runs a lookup and no schema text reaches emitted code.
//!
//! Schema and lowering already validated every recipe, so a failure here
//! means the board and the schema disagree: an internal bug (`E1301`).

use std::collections::BTreeMap;

use crate::codegen::values;
use espforge_ir::model::{Board, Direction, Node, PinLine, Value};
use espforge_schema::{
    AddressNeed, AttrKind as SchemaKind, CtorArg, Dependency, DeviceArg, DriverRecipe, Element,
    MappedValue, RustExpr, RustPath, RustType, Schema, ServiceRecipe, Step as RecipeStep,
    TypeTemplate, generic, generic_path, literal,
};

pub mod dependencies;
pub use dependencies::MergedDependencies;

/// Every Rust value one generation reads, derived from the board and the
/// schema it was lowered against.
///
/// Keyed by the element id the spec wrote: a device and a service live in
/// different generated structs, so they have a map each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmitPlan {
    drivers: BTreeMap<String, DriverPlan>,
    services: BTreeMap<String, ServicePlan>,
    /// The driver ids in the order the board declares them: dependency lines
    /// keep that order, so a golden diff stays readable.
    order: Vec<String>,
    /// Dependencies a lowered peripheral package names, in board order.
    peripheral_dependencies: Vec<PeripheralDependencies>,
}

impl EmitPlan {
    /// The plan for the driver with `id`, if the board has one.
    pub fn driver(&self, id: &str) -> Option<&DriverPlan> {
        self.drivers.get(id)
    }

    /// The plan for the service with `id`, if the board has one.
    pub fn service(&self, id: &str) -> Option<&ServicePlan> {
        self.services.get(id)
    }

    /// Record one service's plan.
    pub fn insert_service(&mut self, id: String, plan: ServicePlan) {
        self.services.insert(id, plan);
    }

    /// Record one driver's plan.
    pub fn insert_driver(&mut self, id: String, plan: DriverPlan) {
        if self.drivers.insert(id.clone(), plan).is_none() {
            self.order.push(id);
        }
    }

    /// The drivers in board order, with their ids.
    pub fn drivers_in_order(&self) -> impl Iterator<Item = (&str, &DriverPlan)> {
        self.order
            .iter()
            .filter_map(|id| self.drivers.get(id).map(|plan| (id.as_str(), plan)))
    }

    /// How many drivers the plan holds.
    pub fn driver_count(&self) -> usize {
        self.drivers.len()
    }

    /// How many services the plan holds.
    pub fn service_count(&self) -> usize {
        self.services.len()
    }

    /// The dependencies external peripheral packages name.
    pub fn peripheral_dependencies(&self) -> &[PeripheralDependencies] {
        &self.peripheral_dependencies
    }
}

/// One external peripheral package's dependency lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralDependencies {
    pub tag: String,
    pub manifest: Option<String>,
    pub asynchronous: bool,
    pub dependencies: Vec<Dependency>,
}

/// One driver's field type, constructor and arguments, with every template
/// filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverPlan {
    /// The `Devices` field type, its command slots already filled.
    pub ty: RustType,
    /// The async half of the type, when the recipe declares one.
    pub async_ty: Option<RustType>,
    /// The Rust path of the constructor.
    pub new: RustPath,
    /// Whether the endpoint itself is the device (`rmt_tx`/`rmt_rx`).
    pub passthrough: bool,
    /// The async constructor, when the recipe declares one.
    pub async_new: Option<RustPath>,
    /// Whether the constructor returns a `Result`.
    pub fallible: bool,
    /// Whether an external crate implements the driver, so its error type is
    /// a foreign one and a failure reports as `Init`.
    pub external: bool,
    /// The arguments after the bus, in the manifest's order.
    pub args: Vec<RustExpr>,
    /// Where the endpoint goes among [`Self::args`].
    pub bus_index: Option<usize>,
    /// The same arguments, split for a deferred factory.
    pub factory_args: Vec<FactoryArg>,
    /// The `then` steps of the blocking constructor.
    pub steps: Vec<Step>,
    /// The `then` steps of the async constructor.
    pub async_steps: Vec<Step>,
    /// Whether the async constructor is an `async fn` to await.
    pub async_awaits: bool,
    /// The schema tag the plan was read from.
    pub tag: String,
    /// The bundled crates the recipe names, for a driver whose manifest
    /// declares no dependency block.
    pub deps: Vec<String>,
    /// The manifest file the element was read from, when it is not bundled.
    pub manifest: Option<String>,
    /// Whether this device resolves to its async half: which features its
    /// per-mode crates need.
    pub asynchronous: bool,
    /// Every dependency the manifest names, before the board merges them.
    pub dependencies: Vec<Dependency>,
}

/// One service's field type, constructor and config, with every template
/// filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePlan {
    /// The `Services` field type.
    pub ty: RustType,
    /// The Rust path of the constructor.
    pub new: RustPath,
    /// The `static` storage type the constructor takes first, if any.
    pub storage: Option<RustType>,
    /// The config struct passed to `new`, if the recipe declares one.
    pub config: Option<RustType>,
    /// `(field, expression)` pairs, in config-struct order.
    pub config_fields: Vec<(String, RustExpr)>,
    /// The Rust expressions passed to `new` after the config.
    pub extra_args: Vec<RustExpr>,
}

/// One problem this pass found. Schema and lowering should have caught it, so
/// every entry means the board and the schema disagree: an internal bug.
type Bug = String;

/// Fill every placeholder `board` leaves for emission.
///
/// Returns every problem it found; the caller reports them as internal bugs.
pub fn instantiate(board: &Board, schema: &Schema) -> Result<EmitPlan, Vec<Bug>> {
    let mut problems = Vec::new();
    let mut plan = EmitPlan::default();
    for node in &board.nodes {
        let Some(element) = schema.element(&node.tag) else {
            continue;
        };
        if element.driver.is_none() || element.peripheral.is_some() {
            continue;
        }
        let class = node
            .bindings
            .first()
            .map(|binding| binding.capability.as_str());
        let asynchronous = match node_is_async(schema, node) {
            Ok(asynchronous) => asynchronous,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        match driver_plan(
            schema,
            node.id.as_str(),
            &node.tag,
            class,
            node,
            asynchronous,
        ) {
            Ok(driver) => {
                plan.insert_driver(node.id.as_str().to_string(), driver);
            }
            Err(problem) => problems.push(problem),
        }
    }
    for node in &board.nodes {
        let Some(element) = schema.element(&node.tag) else {
            continue;
        };
        if element.peripheral.is_none() || element.dependencies.is_empty() {
            continue;
        }
        let asynchronous = match node_is_async(schema, node) {
            Ok(asynchronous) => asynchronous,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        plan.peripheral_dependencies.push(PeripheralDependencies {
            tag: node.tag.clone(),
            manifest: element.source.clone(),
            asynchronous,
            dependencies: element.dependencies.clone(),
        });
    }
    for node in &board.nodes {
        let Some(element) = schema.element(&node.tag) else {
            continue;
        };
        if element.service_recipe.is_none() {
            continue;
        }
        match service_plan(schema, node) {
            Ok(filled) => {
                plan.insert_service(node.id.as_str().to_string(), filled);
            }
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        Ok(plan)
    } else {
        Err(problems)
    }
}

/// Whether a node runs on the async runtime, decoded from `exec_mode`.
fn node_is_async(schema: &Schema, node: &Node) -> Result<bool, Bug> {
    let token = values::token(schema, &node.tag, false, &node.params, "exec_mode")
        .map_err(|message| internal(format!("<{}>: {message}", node.tag)))?;
    let runtime = values::exec_mode(token)?;
    Ok(runtime == values::ExecRuntime::Async)
}

/// One driver's plan, from its attrs, its control lines and its recipe.
#[allow(clippy::too_many_arguments)]
fn driver_plan(
    schema: &Schema,
    id: &str,
    tag: &str,
    class: Option<&str>,
    node: &Node,
    asynchronous: bool,
) -> Result<DriverPlan, Bug> {
    let Some(element) = schema.element(tag) else {
        return Err(internal(format!(
            "the driver `<{tag}>` is not in the session schema"
        )));
    };
    let Some(recipe) = recipe_of(element, class) else {
        return Err(internal(format!(
            "the driver `<{tag}>` has no recipe for this transport"
        )));
    };
    let at = At {
        tag,
        id,
        element,
        recipe,
        attrs: &node.params,
    };
    let address = address_of(&at)?;
    let ty_template = type_template(&at, &recipe.ty)?;
    let async_template = match recipe.async_mode.ty.as_deref() {
        Some(text) => Some(type_template(&at, text)?),
        None => None,
    };
    let slots = slots(&at, node, address, &ty_template, async_template.as_ref())?;
    let ty = ty_template.fill(&slots.types);
    let async_ty = async_template
        .as_ref()
        .map(|template| template.fill(&slots.types));
    Ok(DriverPlan {
        ty,
        async_ty,
        new: path(&at, "the constructor", &recipe.new)?,
        passthrough: recipe.passthrough,
        async_new: match recipe.async_mode.new.as_deref() {
            Some(text) => Some(path(&at, "the async constructor", text)?),
            None => None,
        },
        fallible: recipe.fallible,
        external: element.implementation.is_some(),
        args: slots.args,
        bus_index: recipe
            .args
            .iter()
            .position(|arg| matches!(arg, CtorArg::Bus)),
        factory_args: slots.factory_args,
        steps: slots.steps,
        async_steps: slots.async_steps,
        async_awaits: recipe.async_mode.awaits,
        tag: tag.to_string(),
        deps: recipe.deps.clone(),
        manifest: element.source.clone(),
        asynchronous,
        // The manifest's own block wins; a bundled element's list is the
        // fallback `dependencies` module applies.
        dependencies: if recipe.dependencies.is_empty() {
            element.dependencies.clone()
        } else {
            recipe.dependencies.clone()
        },
    })
}

/// The recipe in force: the only one, or the one the bus class selected.
pub(crate) fn recipe_of<'a>(element: &'a Element, class: Option<&str>) -> Option<&'a DriverRecipe> {
    let recipe = element.driver.as_ref()?;
    if recipe.transports.is_empty() {
        return Some(recipe);
    }
    let wanted = class.unwrap_or("none");
    recipe.transports.iter().find(|known| known.bus == wanted)
}

/// What one recipe is read against.
struct At<'a> {
    /// The schema tag, which names the recipe.
    tag: &'a str,
    /// The id the spec wrote, for diagnostics.
    id: &'a str,
    element: &'a Element,
    recipe: &'a DriverRecipe,
    /// The coerced values, owned, so a failure points at the written value.
    attrs: &'a BTreeMap<String, Value>,
}

/// The slots one recipe's arguments fill, in recipe order.
#[derive(Default)]
struct Slots {
    args: Vec<RustExpr>,
    factory_args: Vec<FactoryArg>,
    steps: Vec<Step>,
    async_steps: Vec<Step>,
    types: BTreeMap<String, RustType>,
}

/// The address the recipe routes to, if the bus takes one.
fn address_of(at: &At<'_>) -> Result<Option<u8>, Bug> {
    if at.recipe.bus == "none" {
        return Ok(None);
    }
    Ok(match at.recipe.address {
        AddressNeed::None => None,
        _ => number(at.attrs, "address")
            .map(|value| value as u8)
            .or(at.recipe.address_default),
    })
}

/// Resolve every declared argument to the Rust expression it contributes.
fn slots(
    at: &At<'_>,
    node: &Node,
    address: Option<u8>,
    ty: &TypeTemplate,
    async_ty: Option<&TypeTemplate>,
) -> Result<Slots, Bug> {
    let mut out = Slots::default();
    // `{address}` is the element's; a recipe that maps it turns the byte into
    // the crate's own value.
    let mapped_address = match (address, at.recipe.address_map.as_ref()) {
        (Some(address), Some(entries)) => match entries
            .iter()
            .find(|(known, _)| *known == address)
            .map(|(_, text)| text.as_str())
        {
            Some(text) => Some(text),
            None => {
                return Err(at.invalid(
                    at.span("address"),
                    "the mapped address",
                    &format!("no mapping for address 0x{address:02X}"),
                ));
            }
        },
        _ => None,
    };
    let address_expr = |at: &At<'_>| -> Result<RustExpr, Bug> {
        match mapped_address {
            Some(text) => expr(at, at.span("address"), "the mapped address", text),
            None => Ok(RustExpr::number(address.unwrap_or_default() as u64)),
        }
    };
    // What a `then` step may name: the constructor's own values, as the call
    // at boot gets them and as a deferred factory rebuilds them.
    let mut boot_values: BTreeMap<String, RustExpr> = BTreeMap::new();
    let mut factory_values: BTreeMap<String, RustExpr> = BTreeMap::new();
    for arg in &at.recipe.args {
        // The endpoint does not exist until the bus is emitted: emission
        // inserts it at this argument's position.
        if matches!(arg, CtorArg::Bus) {
            continue;
        }
        if matches!(arg, CtorArg::Address) {
            let Some(_) = address else {
                continue;
            };
            let expression = address_expr(at)?;
            out.args.push(expression.clone());
            out.factory_args
                .push(FactoryArg::Constant(expression.clone()));
            boot_values.insert("address".to_string(), expression.clone());
            factory_values.insert("address".to_string(), expression);
            continue;
        }
        if let CtorArg::Fixed { text, .. } = arg {
            // `{bus_device}` stays a sentinel for emission; `{address}` is
            // spliced here as an expression rather than text, so a string
            // literal keeps its braces.
            let template = RustExpr::parse_template(text).map_err(|message| {
                at.invalid(at.recipe.span.clone(), "a constructor argument", &message)
            })?;
            let expression = match address {
                Some(_) => template.splice(&BTreeMap::from([(
                    "address".to_string(),
                    address_expr(at)?,
                )])),
                None => template,
            };
            out.args.push(expression.clone());
            out.factory_args.push(FactoryArg::Constant(expression));
            continue;
        }
        let Some(arg) = arg.slot() else {
            continue;
        };
        match &arg.pin {
            Some(template) => pin_slot(
                at,
                node,
                arg,
                template,
                &mut out,
                &mut boot_values,
                &mut factory_values,
            )?,
            None => {
                let needs_type =
                    ty.uses(&arg.name) || async_ty.is_some_and(|template| template.uses(&arg.name));
                let value = mapped(at, arg, needs_type)?;
                if let Some(value_ty) = &value.ty {
                    out.types.insert(arg.name.clone(), value_ty.clone());
                }
                let expression = value.expr.unwrap_or_else(RustExpr::none);
                out.args.push(expression.clone());
                out.factory_args
                    .push(FactoryArg::Constant(expression.clone()));
                boot_values.insert(arg.name.clone(), expression.clone());
                factory_values.insert(arg.name.clone(), expression);
            }
        }
    }
    out.steps = resolve_steps(at, &at.recipe.steps, &boot_values, &factory_values)?;
    out.async_steps = resolve_steps(
        at,
        &at.recipe.async_mode.steps,
        &boot_values,
        &factory_values,
    )?;
    Ok(out)
}

/// One claimed control line as a constructor argument.
fn pin_slot(
    at: &At<'_>,
    node: &Node,
    arg: &DeviceArg,
    template: &str,
    out: &mut Slots,
    boot_values: &mut BTreeMap<String, RustExpr>,
    factory_values: &mut BTreeMap<String, RustExpr>,
) -> Result<(), Bug> {
    let claimed: Option<&PinLine> = node.pins.get(&arg.name);
    let optional = !required(at.element, &arg.name);
    let expression = match claimed {
        Some(pin) => {
            let pin_number = pin.pin().ok_or_else(|| {
                at.invalid(
                    at.span(&arg.name),
                    &format!("the pin `{}`", arg.name),
                    "the pin is not a resolved chip pin",
                )
            })?;
            let text = template.replace("{n}", &pin_number.0.to_string());
            let expression = expr(
                at,
                at.span(&arg.name),
                &format!("the pin `{}`", arg.name),
                &text,
            )?;
            if optional {
                RustExpr::some(&expression)
            } else {
                expression
            }
        }
        None => RustExpr::none(),
    };
    out.args.push(expression.clone());
    for name in [arg.name.clone(), format!("{}_pin", arg.name)] {
        boot_values.insert(name.clone(), expression.clone());
        if claimed.is_none() {
            factory_values.insert(name, RustExpr::none());
        }
    }
    out.factory_args.push(match claimed {
        Some(pin) => FactoryArg::Pin {
            name: arg.name.clone(),
            optional,
            direction: pin.direction(),
            level: pin.level.as_deref().and_then(static_level),
            pull: pin.pull.as_deref().and_then(static_pull),
            open_drain: pin.open_drain(),
        },
        None => FactoryArg::Constant(RustExpr::none()),
    });
    Ok(())
}

fn static_level(value: &str) -> Option<&'static str> {
    crate::codegen::values::level_variant(value)
        .ok()
        .and_then(|variant| match variant {
            "Low" => Some("low"),
            "High" => Some("high"),
            _ => None,
        })
}

fn static_pull(value: &str) -> Option<&'static str> {
    crate::codegen::values::pull_variant(value)
        .ok()
        .and_then(|variant| match variant {
            "None" => Some("none"),
            "Up" => Some("up"),
            "Down" => Some("down"),
            _ => None,
        })
}

/// One runtime's `then` steps, with their argument holes filled.
///
/// The receiver stays a placeholder: emission is the only place that knows the
/// local the device was built into.
fn resolve_steps(
    at: &At<'_>,
    steps: &[RecipeStep],
    boot: &BTreeMap<String, RustExpr>,
    factory: &BTreeMap<String, RustExpr>,
) -> Result<Vec<Step>, Bug> {
    steps
        .iter()
        .map(|step| {
            let call = step
                .call()
                .map_err(|message| at.invalid(step.span.clone(), "a `then` step", &message))?;
            Ok(Step {
                boot: call.splice(boot),
                factory: call.splice(factory),
                awaits: step.awaits,
                rebind: step.rebind,
                fallible: step.fallible,
            })
        })
        .collect()
}

/// The value one mapped `arg` resolves to.
fn mapped(at: &At<'_>, arg: &DeviceArg, needs_type: bool) -> Result<MappedValue, Bug> {
    let spelling = spelling(at.element, at.attrs, &arg.name);
    let text = arg.map.as_ref().and_then(|map| {
        map.iter()
            .find(|(value, _)| *value == spelling)
            .map(|(_, expression)| expression.as_str())
    });
    let Some(text) = text else {
        return Err(at.invalid(
            at.span(&arg.name),
            &format!("the value of `{}`", arg.name),
            &format!("the recipe has no mapping for {}=\"{spelling}\"", arg.name),
        ));
    };
    MappedValue::parse(text, needs_type, true).map_err(|message| {
        at.invalid(
            at.span(&arg.name),
            &format!("the value of `{}`", arg.name),
            &message,
        )
    })
}

/// One service's plan, from its attrs and its recipe.
fn service_plan(schema: &Schema, service: &Node) -> Result<ServicePlan, Bug> {
    let tag = service.tag.as_str();
    let Some(element) = schema.element(tag) else {
        return Err(internal(format!(
            "the service `<{tag}>` is not in the session schema"
        )));
    };
    let Some(recipe) = element.service_recipe.as_ref() else {
        return Err(internal(format!("the service `<{tag}>` has no recipe")));
    };
    let at = ServiceAt { tag, recipe };
    let id = service.id.as_str().to_string();
    // A `const` field is not a config member: it parameterizes the recipe's
    // Rust types, and holding the attribute's declared default leaves the
    // generated type bare.
    let mut config_fields = Vec::new();
    let mut const_field: Option<(String, String)> = None;
    for field in &recipe.fields {
        let Some(kind) = kind_of(element, &field.name) else {
            return Err(internal(format!(
                "`<{tag}>` field `{}` is not an attribute",
                field.name
            )));
        };
        let value = spelling(element, &service.params, &field.name);
        if field.is_const {
            const_field = Some((field.name.clone(), value));
            continue;
        }
        config_fields.push((
            field.name.clone(),
            config_expression(&at, &id, field, &value, kind)?,
        ));
    }
    let const_arg = const_field
        .filter(|(name, value)| *value != default_of(element, name))
        .map(|(_, value)| value);
    let mut extra_args = Vec::new();
    for name in &recipe.args {
        let Some(kind) = kind_of(element, name) else {
            return Err(internal(format!(
                "`<{tag}>` argument `{name}` is not an attribute"
            )));
        };
        let value = spelling(element, &service.params, name);
        let argument = literal(&value, kind).map_err(|message| {
            at.invalid(
                std::ops::Range::default(),
                &format!("the `{name}` argument"),
                &message,
            )
        })?;
        extra_args.push(argument);
    }
    Ok(ServicePlan {
        ty: rust_type(
            &at,
            "the field type",
            &generic(&recipe.ty, const_arg.as_deref()),
        )?,
        new: rust_path(
            &at,
            "the constructor",
            &generic_path(&recipe.new, const_arg.as_deref()),
        )?,
        storage: match recipe.storage.as_deref() {
            Some(text) => Some(rust_type(
                &at,
                "the storage type",
                &generic(text, const_arg.as_deref()),
            )?),
            None => None,
        },
        config: match recipe.config.as_deref() {
            Some(text) => Some(rust_type(&at, "the config type", text)?),
            None => None,
        },
        config_fields,
        extra_args,
    })
}

/// What one service recipe is read against.
struct ServiceAt<'a> {
    tag: &'a str,
    recipe: &'a ServiceRecipe,
}

impl ServiceAt<'_> {
    /// An internal bug for a service recipe the schema accepted but could not
    /// be expressed as Rust.
    fn invalid(&self, _span: std::ops::Range<usize>, what: &str, message: &str) -> Bug {
        format!(
            "service `{}` recipe: {what} is not valid Rust syntax: {message}",
            self.tag
        )
    }
}

/// The config expression a service field emits.
fn config_expression(
    at: &ServiceAt<'_>,
    id: &str,
    field: &espforge_schema::ServiceField,
    value: &str,
    kind: &SchemaKind,
) -> Result<RustExpr, Bug> {
    let literal = literal(value, kind).map_err(|message| {
        at.invalid(
            field.span.clone(),
            &format!("`<{} id=\"{id}\">` `{}`", at.tag, field.name),
            &message,
        )
    })?;
    match &field.expr {
        Some(text) => {
            let template = espforge_schema::ServiceExprTemplate::parse(text, &field.name).map_err(
                |error| {
                    at.invalid(
                        field.span.clone(),
                        &format!("`<{} id=\"{id}\">` `{}`", at.tag, field.name),
                        &format!("as=\"{text}\" is not a Rust expression: {error}"),
                    )
                },
            )?;
            Ok(template.fill(&literal))
        }
        None => Ok(literal),
    }
}

impl At<'_> {
    /// The span the value of `name` was written at, or the recipe's.
    fn span(&self, _name: &str) -> std::ops::Range<usize> {
        self.recipe.span.clone()
    }

    /// An internal bug for a recipe the schema accepted but could not be
    /// expressed as Rust.
    fn invalid(&self, _span: std::ops::Range<usize>, what: &str, message: &str) -> Bug {
        format!(
            "<{} id=\"{}\">: {what} is not valid Rust syntax: {message}",
            self.tag, self.id
        )
    }
}

/// The value written for `name`: the coerced value, else the schema default.
fn spelling(element: &Element, attrs: &BTreeMap<String, Value>, name: &str) -> String {
    match attrs.get(name) {
        Some(Value::Text(text)) => text.clone(),
        Some(Value::Int(number)) => number.to_string(),
        Some(Value::Flag(flag)) => flag.to_string(),
        Some(Value::Enum(token)) => token.clone(),
        Some(Value::Bytes(_)) | None => default_of(element, name),
    }
}

/// The number `name` carries, if it is one.
fn number(attrs: &BTreeMap<String, Value>, name: &str) -> Option<u32> {
    match attrs.get(name) {
        Some(Value::Int(number)) => u32::try_from(*number).ok(),
        _ => None,
    }
}

/// The default the schema gives `name`.
fn default_of(element: &Element, name: &str) -> String {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .and_then(|attr| attr.default.clone())
        .unwrap_or_default()
}

/// Whether the schema marks `name` required on `element`.
fn required(element: &Element, name: &str) -> bool {
    element
        .attrs
        .iter()
        .any(|attr| attr.name == name && attr.required)
}

/// The kind the schema declares for `name`.
fn kind_of<'a>(element: &'a Element, name: &str) -> Option<&'a SchemaKind> {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .map(|attr| &attr.kind)
}

/// A device recipe's field type template, parsed once.
fn type_template(at: &At<'_>, text: &str) -> Result<TypeTemplate, Bug> {
    TypeTemplate::parse(text)
        .map_err(|message| at.invalid(at.recipe.span.clone(), "the field type", &message))
}

/// A parsed Rust expression from the schema.
fn expr(
    at: &At<'_>,
    span: std::ops::Range<usize>,
    what: &str,
    text: &str,
) -> Result<RustExpr, Bug> {
    RustExpr::parse(text).map_err(|error| at.invalid(span, what, &error.to_string()))
}

/// A parsed Rust path from the schema.
fn path(at: &At<'_>, what: &str, text: &str) -> Result<RustPath, Bug> {
    RustPath::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// A parsed Rust type the schema supplied.
fn rust_type(at: &ServiceAt<'_>, what: &str, text: &str) -> Result<RustType, Bug> {
    RustType::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// A parsed Rust path the schema supplied (a service constructor).
fn rust_path(at: &ServiceAt<'_>, what: &str, text: &str) -> Result<RustPath, Bug> {
    RustPath::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// A failure that means the board and the schema disagree: a bug, not a spec
/// error.
fn internal(message: String) -> Bug {
    message
}

/// One constructor argument a deferred device stores in its factory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactoryArg {
    /// A value recomputed after boot: a mapped spelling (`Oled128x64`) or the
    /// address the lowerer consumed.
    Constant(RustExpr),
    /// A control line the factory builds after boot, so `Devices::new` moves
    /// the raw peripheral instead of driving the pin.
    Pin {
        name: String,
        optional: bool,
        /// The wrapper the factory builds in `init`.
        direction: Direction,
        /// The output level the line starts at (`Low`/`High`).
        level: Option<&'static str>,
        /// The input pull resistor (`None`/`Up`/`Down`).
        pull: Option<&'static str>,
        /// Whether the line is open-drain: high is *released*, not driven.
        open_drain: bool,
    },
}

/// One post-construction call a manifest declared with `then`.
///
/// A step names no receiver: the generated code calls it on the value the
/// constructor just returned, so a manifest can order calls but cannot reach
/// any other object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The call at boot, on the local the device is built into.
    pub boot: RustExpr,
    /// The same call inside a deferred factory, where a pin is rebuilt from
    /// the peripheral the factory stored instead of moved at boot.
    pub factory: RustExpr,
    /// Whether the call is awaited (`runtime "async"` only).
    pub awaits: bool,
    /// Whether the call's return value replaces the device (`rebind #true`).
    ///
    /// A typestate `init(self) -> Result<Ready, E>` consumes the value the
    /// constructor built and hands back the type the field declares.
    pub rebind: bool,
    /// Whether the call returns a `Result` (`fallible #false`).
    ///
    /// `#false` names a setup call that returns `()` or `&mut Self`.
    pub fallible: bool,
}
