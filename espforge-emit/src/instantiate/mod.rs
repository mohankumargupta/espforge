//! One instantiation pass: the board and the schema become every Rust value
//! the emitters read.
//!
//! The board keeps only what lowering knows: the coerced attribute values, the
//! claimed control lines and the recipe-independent facts. Everything that is
//! a template filled from those values is derived here, once, so no emitter
//! re-runs a lookup and no schema text reaches emitted code.
//!
//! A hole that cannot be filled is a [`Diagnostic`] at the span of the value
//! that produced it, so `espforge check` reports the same failure `gen` would.

use std::collections::BTreeMap;

use espforge_diagnostics::{Diagnostic, codes};
use espforge_ir::Service;
use espforge_ir::model::{
    AttrKind, AttrValue, Board, Device, Direction, Driver, Ident, ProtocolService,
};
use espforge_schema::{
    AddressNeed, AttrKind as SchemaKind, CtorArg, Dependency, DeviceArg, DriverRecipe, Element,
    MappedValue, RustExpr, RustPath, RustType, Schema, ServiceRecipe, Step as RecipeStep,
    TypeTemplate,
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

/// A problem this pass found, boxed.
///
/// `Diagnostic` is 136 bytes, so a `Result` that carries one by value is
/// larger than `clippy::result_large_err` allows. The pass boxes it at the
/// boundary and unboxes into [`UnfilledHoles`], which owns the list.
type Hole = Box<Diagnostic>;

/// Fill every placeholder `board` leaves for emission.
///
/// Returns every problem it found; a board that fails here produced a
/// diagnostic lowering would have produced, so the caller reports them as the
/// build's errors.
pub fn instantiate(board: &Board, schema: &Schema) -> Result<EmitPlan, Vec<Diagnostic>> {
    let mut problems = Vec::new();
    let mut plan = EmitPlan::default();
    for device in &board.devices {
        let Some((id, tag, driver, class)) = driver_device(device) else {
            continue;
        };
        let asynchronous = board.device_is_async(device);
        match driver_plan(schema, &id.raw, tag, class, driver, asynchronous) {
            Ok(driver) => {
                plan.insert_driver(id.raw.clone(), driver);
            }
            Err(problem) => problems.push(problem),
        }
    }
    for service in &board.services {
        let Service::Protocol(service) = service else {
            continue;
        };
        match service_plan(schema, service) {
            Ok(filled) => {
                plan.insert_service(service.id.raw.clone(), filled);
            }
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        Ok(plan)
    } else {
        Err(problems.into_iter().map(|hole| *hole).collect())
    }
}

/// The id, tag, driver data and bus class of a device that has a recipe.
fn driver_device(device: &Device) -> Option<(&Ident, &str, &Driver, Option<&str>)> {
    match device {
        Device::Bus(bus) => Some((&bus.id, &bus.tag, &bus.driver, Some(bus.transport.class()))),
        Device::Pins(pins) => Some((&pins.id, &pins.tag, &pins.driver, None)),
        Device::Pin(_) | Device::Rmt(_) => None,
    }
}

/// One driver's plan, from its attrs, its control lines and its recipe.
#[allow(clippy::too_many_arguments)]
fn driver_plan(
    schema: &Schema,
    id: &str,
    tag: &str,
    class: Option<&str>,
    driver: &Driver,
    asynchronous: bool,
) -> Result<DriverPlan, Hole> {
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
        id: id,
        element,
        recipe,
        attrs: &driver.attrs,
    };
    let address = address_of(&at)?;
    let ty_template = type_template(&at, &recipe.ty)?;
    let async_template = match recipe.async_mode.ty.as_deref() {
        Some(text) => Some(type_template(&at, text)?),
        None => None,
    };
    let slots = slots(&at, driver, address, &ty_template, async_template.as_ref())?;
    let ty = ty_template.fill(&slots.types);
    let async_ty = async_template
        .as_ref()
        .map(|template| template.fill(&slots.types));
    Ok(DriverPlan {
        ty,
        async_ty,
        new: path(&at, "the constructor", &recipe.new)?,
        async_new: match recipe.async_mode.new.as_deref() {
            Some(text) => Some(path(&at, "the async constructor", text)?),
            None => None,
        },
        fallible: recipe.fallible,
        external: driver.external,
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
        deps: driver.deps.clone(),
        manifest: driver.manifest.clone(),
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
fn recipe_of<'a>(element: &'a Element, class: Option<&str>) -> Option<&'a DriverRecipe> {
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
    attrs: &'a BTreeMap<String, AttrValue>,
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
fn address_of(at: &At<'_>) -> Result<Option<u8>, Hole> {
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
    driver: &Driver,
    address: Option<u8>,
    ty: &TypeTemplate,
    async_ty: Option<&TypeTemplate>,
) -> Result<Slots, Hole> {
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
    let address_expr = |at: &At<'_>| -> Result<RustExpr, Hole> {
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
                driver,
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
    driver: &Driver,
    arg: &DeviceArg,
    template: &str,
    out: &mut Slots,
    boot_values: &mut BTreeMap<String, RustExpr>,
    factory_values: &mut BTreeMap<String, RustExpr>,
) -> Result<(), Hole> {
    let claimed = driver.pins.iter().find(|pin| pin.name == arg.name);
    let optional = !required(at.element, &arg.name);
    let expression = match claimed {
        Some(pin) => {
            let text = template.replace("{n}", &pin.pin.to_string());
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
    // A step may name the line as `{dc}` or `{dc_pin}`. At boot it is the
    // expression the constructor takes; a deferred factory rebuilds it from
    // the peripheral it stored, so the hook stays a sentinel emission fills.
    for name in [arg.name.clone(), format!("{}_pin", arg.name)] {
        boot_values.insert(name.clone(), expression.clone());
        if claimed.is_none() {
            factory_values.insert(name, RustExpr::none());
        }
    }
    out.factory_args.push(match claimed {
        Some(_) => FactoryArg::Pin {
            name: arg.name.clone(),
            optional,
            direction: direction(arg.direction),
            level: arg.level,
            pull: arg.pull,
            open_drain: arg.open_drain,
        },
        None => FactoryArg::Constant(RustExpr::none()),
    });
    Ok(())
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
) -> Result<Vec<Step>, Hole> {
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
fn mapped(at: &At<'_>, arg: &DeviceArg, needs_type: bool) -> Result<MappedValue, Hole> {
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
fn service_plan(schema: &Schema, service: &ProtocolService) -> Result<ServicePlan, Hole> {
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
    let id = service.id.raw.clone();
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
        let value = spelling(element, &service.attrs, &field.name);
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
        let value = spelling(element, &service.attrs, name);
        let argument = literal(&value, kind).map_err(|message| {
            at.invalid(
                span_of(&service.attrs, name),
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
    /// A diagnostic for a service recipe the schema accepted but could not be
    /// expressed as Rust.
    fn invalid(&self, span: std::ops::Range<usize>, what: &str, message: &str) -> Hole {
        Box::new(Diagnostic::error(
            codes::SERVICE_INVALID,
            span,
            format!("invalid {} recipe", self.tag),
            format!("{what} is not Rust syntax: {message}"),
        ))
    }
}

/// The config expression a service field emits.
fn config_expression(
    at: &ServiceAt<'_>,
    id: &str,
    field: &espforge_schema::ServiceField,
    value: &str,
    kind: &SchemaKind,
) -> Result<RustExpr, Hole> {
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
    fn span(&self, name: &str) -> std::ops::Range<usize> {
        match self.attrs.get(name) {
            Some(value) => value.span.clone(),
            None => self.recipe.span.clone(),
        }
    }

    /// A diagnostic for a recipe the schema accepted but could not be
    /// expressed as Rust.
    fn invalid(&self, span: std::ops::Range<usize>, what: &str, message: &str) -> Hole {
        Box::new(Diagnostic::error(
            codes::DEVICE_INVALID,
            span,
            format!("invalid {} recipe", self.tag),
            format!(
                "<{} id=\"{}\">: {what} is not Rust syntax: {message}",
                self.tag, self.id
            ),
        ))
    }
}

/// The value written for `name`: the coerced value, else the schema default.
fn spelling(element: &Element, attrs: &BTreeMap<String, AttrValue>, name: &str) -> String {
    match attrs.get(name).map(|value| &value.value) {
        Some(AttrKind::Text(text)) => text.clone(),
        Some(AttrKind::Number(number)) => number.to_string(),
        Some(AttrKind::Flag(flag)) => flag.to_string(),
        None => default_of(element, name),
    }
}

/// The number `name` carries, if it is one.
fn number(attrs: &BTreeMap<String, AttrValue>, name: &str) -> Option<u32> {
    match attrs.get(name).map(|value| &value.value) {
        Some(AttrKind::Number(number)) => Some(*number),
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

/// The Rust expression an attribute's value is written as.
fn literal(value: &str, kind: &SchemaKind) -> Result<RustExpr, String> {
    match kind {
        SchemaKind::Str => Ok(RustExpr::string(value)),
        SchemaKind::U32 => {
            RustExpr::parse(&format!("{value}u32")).map_err(|error| error.to_string())
        }
        _ => RustExpr::parse(value).map_err(|error| error.to_string()),
    }
}

/// `espforge_runtime::HttpClientStorage` plus the const argument, as a type.
fn generic(path: &str, argument: Option<&str>) -> String {
    match argument {
        Some(value) => format!("{path}::<{value}>"),
        None => path.to_string(),
    }
}

/// A constructor path with the const argument before its last segment.
fn generic_path(path: &str, argument: Option<&str>) -> String {
    let Some(value) = argument else {
        return path.to_string();
    };
    match path.rsplit_once("::") {
        Some((head, last)) => format!("{head}::<{value}>::{last}"),
        None => format!("{path}::<{value}>"),
    }
}

/// A device recipe's field type template, parsed once.
fn type_template(at: &At<'_>, text: &str) -> Result<TypeTemplate, Hole> {
    TypeTemplate::parse(text)
        .map_err(|message| at.invalid(at.recipe.span.clone(), "the field type", &message))
}

/// A parsed Rust expression from the schema.
fn expr(
    at: &At<'_>,
    span: std::ops::Range<usize>,
    what: &str,
    text: &str,
) -> Result<RustExpr, Hole> {
    RustExpr::parse(text).map_err(|error| at.invalid(span, what, &error.to_string()))
}

/// A parsed Rust path from the schema.
fn path(at: &At<'_>, what: &str, text: &str) -> Result<RustPath, Hole> {
    RustPath::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// A parsed Rust type the schema supplied.
fn rust_type(at: &ServiceAt<'_>, what: &str, text: &str) -> Result<RustType, Hole> {
    RustType::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// A parsed Rust path the schema supplied (a service constructor).
fn rust_path(at: &ServiceAt<'_>, what: &str, text: &str) -> Result<RustPath, Hole> {
    RustPath::parse(text)
        .map_err(|error| at.invalid(at.recipe.span.clone(), what, &error.to_string()))
}

/// The span the value of `name` was written at, or `0..0`.
fn span_of(attrs: &BTreeMap<String, AttrValue>, name: &str) -> std::ops::Range<usize> {
    attrs
        .get(name)
        .map(|value| value.span.clone())
        .unwrap_or(0..0)
}

/// The model's direction for one the schema declared.
fn direction(value: espforge_schema::PinDirection) -> Direction {
    match value {
        espforge_schema::PinDirection::Input => Direction::Input,
        espforge_schema::PinDirection::Output => Direction::Output,
        espforge_schema::PinDirection::Bidirectional => Direction::Bidirectional,
        // An open-drain line is one the driver both drives and reads.
        espforge_schema::PinDirection::OpenDrain => Direction::Bidirectional,
    }
}

/// One or more holes in the board that the schema cannot fill.
///
/// The spec is at fault, and every problem is located, so the caller renders
/// them like any other spec error rather than as an internal failure.
#[derive(Debug)]
pub struct UnfilledHoles(Vec<Diagnostic>);

impl UnfilledHoles {
    /// Wrap the problems [`instantiate`] found.
    pub fn new(problems: Vec<Diagnostic>) -> Self {
        Self(problems)
    }

    /// The problems, in board order.
    pub fn problems(&self) -> &[Diagnostic] {
        &self.0
    }
}

impl std::fmt::Display for UnfilledHoles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} value(s) the spec wrote could not be filled",
            self.0.len()
        )
    }
}

impl std::error::Error for UnfilledHoles {}

/// A failure that means the board and the schema disagree: a bug, not a spec
/// error.
fn internal(message: String) -> Hole {
    Box::new(Diagnostic::error(
        codes::INTERNAL,
        0..0,
        "internal emitter error",
        message,
    ))
}

#[cfg(test)]
impl EmitPlan {
    /// A plan assembled by hand, for a fixture board that predates the pass.
    pub fn from_parts(
        drivers: BTreeMap<String, DriverPlan>,
        services: BTreeMap<String, ServicePlan>,
    ) -> Self {
        let mut plan = Self::default();
        for (id, driver) in drivers {
            plan.insert_driver(id, driver);
        }
        plan.services = services;
        plan
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_elements::{Session, lower};
    use espforge_ir::model::{Console, Meta, Runtime};

    /// The board and plan one source lowers to.
    fn plan_of(src: &str, name: &str, runtime: Runtime) -> (Board, EmitPlan) {
        let parsed = espf::parser::parse_espf(src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let meta = Meta {
            name: name.into(),
            description: None,
            chip: "esp32c3".into(),
            runtime,
            console: Console::Uart,
            ota: None,
            logger: None,
        };
        let session = Session::bundled();
        let lowered = lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
        .unwrap_or_else(|problems| panic!("{name} lowers: {problems:#?}"));
        let board = lowered.board;
        let plan = instantiate(&board, session.schema())
            .unwrap_or_else(|problems| panic!("{name} instantiates: {problems:#?}"));
        (board, plan)
    }

    /// The plan this pass derives, from a lowered board.
    fn same_as_lowering(src: &str, name: &str, runtime: Runtime) -> usize {
        let (_board, plan) = plan_of(src, name, runtime);
        let seen = plan.driver_count() + plan.service_count();
        assert!(seen > 0, "{name}: nothing to compare");
        seen
    }

    /// A mapped type slot, a mapped constructor slot and the address: the
    /// display recipe fills all three.
    #[test]
    fn a_display_plan_equals_the_lowered_driver() {
        let src = "# espforge\n  <project name=\"ssd1306\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n\
                   # peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n\
                   # devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" \
                   size=\"128x64\" />\n# services\n";
        assert_eq!(same_as_lowering(src, "ssd1306", Runtime::Blocking), 1);
    }

    /// A deferred device adds the factory arguments a constructor rebuilds
    /// after boot.
    #[test]
    fn a_deferred_plan_equals_the_lowered_driver() {
        let src = "# espforge\n  <project name=\"i2c_multi\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n\
                   # peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n\
                   # devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" \
                   size=\"128x64\" />\n  <scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" \
                   init=\"deferred\" />\n# services\n";
        assert_eq!(same_as_lowering(src, "i2c_multi", Runtime::Blocking), 2);
    }

    /// A service's type, constructor, storage, config and arguments are all
    /// filled here, from the attrs lowering recorded.
    #[test]
    fn a_service_plan_fills_its_config_and_arguments() {
        let src = "# espforge\n  <project name=\"http_client\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"embassy\" />\n\
                   # peripherals\n  <wifi id=\"radio\" />\n# devices\n\
                   # services\n  <wifi_station id=\"home\" wifi=\"$radio\" \
                   ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  <http_client id=\"client\" \
                   network=\"$home\" />\n";
        let (_, plan) = plan_of(src, "http_client", Runtime::Embassy);
        let service = plan.service("client").expect("the client has a plan");
        assert_eq!(service.ty.text(), "espforge_runtime::HttpClient");
        assert_eq!(service.new.text(), "espforge_runtime::HttpClient::new_in");
        assert_eq!(
            service.storage.as_ref().map(|ty| ty.text()).as_deref(),
            Some("espforge_runtime::HttpClientStorage")
        );
        assert_eq!(
            service.config.as_ref().map(|ty| ty.text()).as_deref(),
            Some("espforge_runtime::HttpClientConfig")
        );
        let field = |name: &str| {
            service
                .config_fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, expr)| expr.text())
        };
        assert_eq!(field("rx_buffer_size").as_deref(), Some("2048u32 as usize"));
        assert_eq!(field("tx_buffer_size").as_deref(), Some("1024u32 as usize"));
        assert_eq!(field("timeout_ms").as_deref(), Some("10000u32 as u64"));
        assert!(service.extra_args.is_empty());
    }

    /// A `const` attribute parameterizes the types instead of joining the
    /// config struct.
    #[test]
    fn a_const_attribute_parameterizes_the_service_types() {
        let src = "# espforge\n  <project name=\"http_client\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"embassy\" />\n\
                   # peripherals\n  <wifi id=\"radio\" />\n# devices\n\
                   # services\n  <wifi_station id=\"home\" wifi=\"$radio\" \
                   ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  <http_client id=\"client\" \
                   network=\"$home\" connections=\"2\" />\n";
        let (_, plan) = plan_of(src, "http_client", Runtime::Embassy);
        let service = plan.service("client").expect("the client has a plan");
        assert_eq!(
            service.ty.text().replace(' ', ""),
            "espforge_runtime::HttpClient::<2>"
        );
        assert_eq!(
            service.new.text().replace(' ', ""),
            "espforge_runtime::HttpClient::<2>::new_in"
        );
        assert_eq!(
            service
                .storage
                .as_ref()
                .map(|ty| ty.text().replace(' ', ""))
                .as_deref(),
            Some("espforge_runtime::HttpClientStorage::<2>")
        );
        assert!(
            !service
                .config_fields
                .iter()
                .any(|(name, _)| name == "connections"),
            "the slot count is not a config member"
        );
    }
    /// The per-mode fixture: one crate whose blocking and async halves are one
    /// Cargo feature each.
    const MODE_PROBE: &str = r##"
driver "mode_probe" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "mode-crate" {
        version "1.0.0"
        features "blocking"
        async_features "async"
        default_features #false
        async_default_features #true
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x40" allowed="0x08..=0x77" }
    codegen {
        runtime "blocking" {
            type "mode_crate::Probe<espforge_runtime::BlockingI2cEndpoint>"
            constructor "mode_crate::Probe::new({bus_device}, {address})"
            endpoint "espforge_runtime::BlockingI2cEndpoint"
        }
        runtime "async" {
            type "mode_crate::AsyncProbe<espforge_runtime::AsyncI2cBus>"
            constructor "mode_crate::AsyncProbe::new({bus_device}, {address})"
            endpoint "espforge_runtime::AsyncI2cBus"
        }
    }
    example "minimal" #"<mode_probe id="probe" bus="$i2c0" address="0x40" />"#
}
"##;

    /// The plan one probe project yields on `runtime`.
    fn mode_probe_plan(runtime: Runtime) -> EmitPlan {
        let session =
            Session::compose(&[("mode-probe.schema.kdl".to_string(), MODE_PROBE.to_string())])
                .expect("the probe schema loads");
        let src = "# espforge\n  <project name=\"mode\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"{runtime}\" />\n# peripherals\n  <i2c id=\"i2c0\" \
                   sda=\"6\" scl=\"7\" />\n# devices\n  <mode_probe id=\"probe\" \
                   bus=\"$i2c0\" address=\"0x40\" />\n# services\n"
            .replace(
                "{runtime}",
                match runtime {
                    Runtime::Embassy => "embassy",
                    Runtime::Blocking => "blocking",
                },
            );
        let parsed = espf::parser::parse_espf(&src);
        let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let meta = Meta {
            name: "mode".into(),
            description: None,
            chip: "esp32c3".into(),
            runtime,
            console: Console::Uart,
            ota: None,
            logger: None,
        };
        let lowered = lower(
            meta,
            section("peripherals"),
            section("devices"),
            section("services"),
            &session,
        )
        .unwrap_or_else(|problems| panic!("the probe lowers: {problems:#?}"));
        instantiate(&lowered.board, session.schema())
            .unwrap_or_else(|problems| panic!("the probe instantiates: {problems:#?}"))
    }

    /// Which half of a per-mode crate a project needs is the board's decision:
    /// the same manifest selects `blocking` on a blocking board and `async` on
    /// an embassy one, and features never mix both halves.
    #[test]
    fn the_board_decides_the_half_of_a_per_mode_crate() {
        let blocking = mode_probe_plan(Runtime::Blocking);
        let merged = crate::instantiate::dependencies::merge(&blocking).expect("one dependency");
        assert_eq!(merged.lines[0].features, ["blocking"]);
        assert!(!merged.lines[0].default_features);

        let asynchronous = mode_probe_plan(Runtime::Embassy);
        let merged =
            crate::instantiate::dependencies::merge(&asynchronous).expect("one dependency");
        assert_eq!(merged.lines[0].features, ["async"]);
        assert!(
            merged.lines[0].default_features,
            "the crate defaults to async"
        );
    }

    /// A v2 manifest's own block and a bundled element's list reach the plan,
    /// so the Cargo backend reads one merged list.
    #[test]
    fn a_plan_carries_every_driver_dependency() {
        let src = "# espforge\n  <project name=\"deps\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"blocking\" />\n# peripherals\n  <i2c id=\"i2c0\" \
                   sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n# devices\n  \
                   <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x64\" />\n  \
                   <sht31 id=\"air\" bus=\"$i2c0\" address=\"0x44\" />\n# services\n";
        let (_, plan) = plan_of(src, "deps", Runtime::Blocking);
        let merged = crate::instantiate::dependencies::merge(&plan).expect("two packages");
        let package = |name: &str| {
            merged
                .lines
                .iter()
                .find(|dependency| dependency.package == name)
                .unwrap_or_else(|| panic!("{name} is missing"))
        };
        assert_eq!(
            package("embedded-graphics").version.as_deref(),
            Some("0.8.1")
        );
        assert_eq!(package("embedded-sht3x").version.as_deref(), Some("0.2.0"));
        assert!(
            merged
                .origins
                .get("embedded-sht3x")
                .is_some_and(|(tag, _)| tag == "air"),
            "the external manifest is the origin"
        );
    }
}
