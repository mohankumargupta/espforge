//! The `driver` manifest parser and compiled driver recipe model.

use std::collections::BTreeMap;
use std::ops::Range;

use super::deps::{Dependency, parse_dependency};
use super::error::{SchemaError, err};
use super::kdl_read::{KdlNode, children, node_range, positional_strings, prop};
use super::schema::{
    AttrDef, AttrKind, BindingStyle, CsPolarity, Element, Example, PartAttr, PartSource,
    RESERVED_NAMES, Schema, parse_attr, parse_example, parse_part_attr,
};
use super::template;
use super::template::HoleStyle;

/// The usable 7-bit I2C addresses.
pub const USABLE_I2C_ADDRESSES: std::ops::RangeInclusive<u8> = 0x08..=0x77;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runtimes {
    pub blocking: bool,
    pub asynchronous: bool,
}

impl Runtimes {
    pub const fn blocking() -> Self {
        Self {
            blocking: true,
            asynchronous: false,
        }
    }

    pub fn async_only(self) -> bool {
        self.asynchronous && !self.blocking
    }

    pub fn blocking_only(self) -> bool {
        self.blocking && !self.asynchronous
    }
}

impl Default for Runtimes {
    fn default() -> Self {
        Self::blocking()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncMode {
    pub ty: Option<String>,
    pub new: Option<String>,
    /// Whether `new` is a struct-literal template (`__espforge_arg_N` holes)
    /// rather than a call path.
    pub literal: bool,
    pub feature: Option<String>,
    pub endpoint: Option<String>,
    pub steps: Vec<Step>,
    pub awaits: bool,
}

impl Default for AsyncMode {
    fn default() -> Self {
        Self {
            ty: None,
            new: None,
            literal: false,
            feature: None,
            endpoint: None,
            steps: Vec::new(),
            awaits: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtBusDirection {
    Tx,
    Rx,
}

impl RmtBusDirection {
    pub fn word(self) -> &'static str {
        match self {
            RmtBusDirection::Tx => "tx",
            RmtBusDirection::Rx => "rx",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtBusIdle {
    Low,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmtBusConfig {
    pub direction: RmtBusDirection,
    pub clk_divider: u8,
    pub idle_level: RmtBusIdle,
    pub carrier_hz: Option<u32>,
    pub duty: u8,
}

impl Default for RmtBusConfig {
    fn default() -> Self {
        Self {
            direction: RmtBusDirection::Tx,
            clk_divider: 1,
            idle_level: RmtBusIdle::Low,
            carrier_hz: None,
            duty: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolBus {
    pub slot: String,
    pub pin: Option<String>,
    pub pin_direction: super::schema::PinDirection,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverRecipe {
    pub bus: String,
    pub rmt: Option<RmtBusConfig>,
    pub pool: Option<PoolBus>,
    pub feature: String,
    pub kind: String,
    pub ty: String,
    pub new: String,
    /// Whether `new` is a struct-literal template (`__espforge_arg_N` holes)
    /// rather than a call path.
    pub literal: bool,
    pub fallible: bool,
    pub deps: Vec<String>,
    pub args: Vec<CtorArg>,
    pub steps: Vec<Step>,
    pub runtimes: Runtimes,
    pub async_mode: AsyncMode,
    pub endpoint: Option<String>,
    pub spi_config: bool,
    /// An SPI bus with no chip select (`cs_via "none"`).
    pub cs_less: bool,
    pub cs_polarity: CsPolarity,
    pub address: AddressNeed,
    pub address_default: Option<u8>,
    pub address_allowed: Option<(u8, u8)>,
    pub address_map: Option<Vec<(u8, String)>>,
    pub parts: Vec<RecipePart>,
    pub dependencies: Vec<Dependency>,
    pub transports: Vec<DriverRecipe>,
    pub passthrough: bool,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipePart {
    pub tag: String,
    pub attrs: Vec<PartAttr>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtorArg {
    Bus,
    Address,
    Slot(DeviceArg),
    Fixed { text: String, span: Range<usize> },
}

impl CtorArg {
    pub fn slot(&self) -> Option<&DeviceArg> {
        match self {
            CtorArg::Slot(arg) => Some(arg),
            _ => None,
        }
    }

    pub(crate) fn shape(&self) -> Option<(Option<&str>, Option<&str>)> {
        match self {
            CtorArg::Bus | CtorArg::Address => None,
            CtorArg::Slot(arg) => Some((Some(arg.name.as_str()), None)),
            CtorArg::Fixed { text, .. } => Some((None, Some(text.as_str()))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub awaits: bool,
    pub rebind: bool,
    pub fallible: bool,
    pub span: Range<usize>,
}

impl Step {
    /// The step as a method call text on the device receiver placeholder.
    pub fn call(&self) -> Result<String, String> {
        let (substituted, _) = template::substitute(&self.text).map_err(|(message, _)| message)?;
        Ok(format!("__espforge_receiver.{substituted}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceArg {
    pub name: String,
    pub map: Option<Vec<(String, String)>>,
    pub pin: Option<String>,
    pub direction: super::schema::PinDirection,
    pub open_drain: bool,
    pub irq: bool,
    pub level: Option<&'static str>,
    pub pull: Option<&'static str>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressNeed {
    None,
    Any,
    Fixed(u8),
}

// ------------------------------------------------------------ internal model

#[derive(Clone)]
struct TransportDecl {
    kind: String,
    bus: BusDecl,
    codegen: CodegenDecl,
    dependencies: Vec<Dependency>,
    span: Range<usize>,
}

#[derive(Clone)]
struct BusDecl {
    kind: String,
    binding: BusBinding,
    address: AddressNeed,
    address_default: Option<u8>,
    address_allowed: Option<(u8, u8)>,
    spi_config: bool,
    cs_less: bool,
    mode: Option<String>,
    frequency: Option<String>,
    cs_polarity: CsPolarity,
    rmt: Option<RmtBusConfig>,
    pool: Option<PoolBus>,
    rmt_direction_span: Option<Range<usize>>,
    rmt_idle_span: Option<Range<usize>>,
    rmt_carrier_span: Option<Range<usize>>,
    rmt_duty_span: Option<Range<usize>>,
    span: Range<usize>,
}

#[derive(Clone)]
struct PinDecl {
    name: String,
    direction: super::schema::PinDirection,
    level: Level,
    pull: Pull,
    optional: bool,
    ref_only: bool,
    irq: bool,
    span: Range<usize>,
}

#[derive(Clone, Copy)]
enum Level {
    Low,
    High,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Low => "Low",
            Level::High => "High",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pull {
    None,
    Up,
    Down,
}

impl Pull {
    fn word(self) -> &'static str {
        match self {
            Pull::None => "None",
            Pull::Up => "Up",
            Pull::Down => "Down",
        }
    }
}

#[derive(Clone, Default)]
struct RuntimeDecl {
    ty: Option<(String, Range<usize>)>,
    constructor: Option<(String, Range<usize>)>,
    literal: Option<(String, Range<usize>)>,
    endpoint: Option<String>,
    feature: Option<String>,
    awaits: Option<bool>,
    steps: Vec<StepDecl>,
    span: Range<usize>,
}

#[derive(Clone)]
struct StepDecl {
    text: String,
    awaits: bool,
    rebind: bool,
    fallible: bool,
    span: Range<usize>,
}

#[derive(Clone, Default)]
struct CodegenDecl {
    feature: Option<String>,
    blocking: Option<RuntimeDecl>,
    asynchronous: Option<RuntimeDecl>,
    maps: Vec<MapDecl>,
    fallible: bool,
    passthrough: bool,
    span: Range<usize>,
}

#[derive(Clone)]
struct MapDecl {
    name: String,
    entries: Vec<(String, MapValue)>,
    span: Range<usize>,
}

#[derive(Clone)]
enum MapValue {
    Type(String),
    Expr(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BusBinding {
    Busless,
    Handle,
    Address,
    SpiConfig,
    Pool,
    Rmt,
}

const HAND_WRITTEN_BINDINGS: &[(&str, BusBinding)] = &[("uart", BusBinding::Handle)];

fn binding_for(schema: &Schema, kind: &str) -> Option<BusBinding> {
    if kind == "none" {
        return Some(BusBinding::Busless);
    }
    if let Some(decl) = schema.peripherals.iter().find(|decl| decl.tag == kind) {
        return Some(match decl.binding.style {
            BindingStyle::None => BusBinding::Handle,
            BindingStyle::Address => BusBinding::Address,
            BindingStyle::SpiConfig => BusBinding::SpiConfig,
            BindingStyle::Pool => BusBinding::Pool,
            BindingStyle::Rmt => BusBinding::Rmt,
        });
    }
    HAND_WRITTEN_BINDINGS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, binding)| *binding)
}

fn pool_of(schema: &Schema, kind: &str) -> Option<PoolBus> {
    let decl = schema.peripherals.iter().find(|decl| decl.tag == kind)?;
    if decl.binding.style != BindingStyle::Pool {
        return None;
    }
    let device = decl
        .codegen
        .as_ref()
        .map(|codegen| codegen.device.as_slice())
        .unwrap_or(&[]);
    let slot = device
        .iter()
        .find(|value| value.kind == super::schema::DeviceValueKind::Slot)
        .map(|value| value.name.clone())
        .or_else(|| {
            decl.slots
                .iter()
                .find(|slot| !slot.unit)
                .map(|slot| slot.name.clone())
        })?;
    let pin = device
        .iter()
        .find(|value| value.kind == super::schema::DeviceValueKind::Pin);
    Some(PoolBus {
        slot,
        pin: pin.map(|value| value.name.clone()),
        pin_direction: pin
            .and_then(|value| value.direction)
            .unwrap_or(super::schema::PinDirection::Output),
        values: device
            .iter()
            .filter(|value| {
                matches!(
                    value.kind,
                    super::schema::DeviceValueKind::Param
                        | super::schema::DeviceValueKind::Text
                        | super::schema::DeviceValueKind::Flag
                )
            })
            .map(|value| value.name.clone())
            .collect(),
    })
}

// ------------------------------------------------------------------- parsing

pub(crate) fn parse_driver(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "driver has no tag",
            "write `driver \"tag\" { .. }`",
        ));
        return;
    }
    let (tag, tag_span) = names.remove(0);
    if RESERVED_NAMES.contains(&tag.as_str()) {
        errors.push(err(
            tag_span,
            format!("`{tag}` is a reserved name"),
            "a driver cannot be called help, examples or overview",
        ));
        return;
    }
    if schema.element(&tag).is_some() {
        errors.push(err(
            tag_span,
            format!("duplicate tag `{tag}`"),
            "tags are unique across sections",
        ));
        return;
    }

    let mut format_version = None;
    let mut requires_runtime = false;
    let mut summary = None;
    let mut description = None;
    let mut category = None;
    let mut dependencies: Vec<Dependency> = Vec::new();
    let mut bus: Option<BusDecl> = None;
    let mut pins: Vec<PinDecl> = Vec::new();
    let mut declared_attrs: Vec<AttrDef> = Vec::new();
    let mut parts: Vec<RecipePart> = Vec::new();
    let mut codegen: Option<CodegenDecl> = None;
    let mut transports: Vec<TransportDecl> = Vec::new();
    let mut examples: Vec<Example> = Vec::new();
    let mut see_also: Vec<String> = Vec::new();
    let mut provides: Option<String> = None;

    for child in children(node) {
        match child.name.as_str() {
            "summary" | "description" | "category" => {
                let slot = match child.name.as_str() {
                    "summary" => &mut summary,
                    "description" => &mut description,
                    _ => &mut category,
                };
                let value = positional_strings(child, errors).into_iter().next();
                if slot.is_some() {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` given twice", child.name),
                        "keep one",
                    ));
                } else if let Some((value, _)) = value {
                    *slot = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` takes a string", child.name),
                        "quote it",
                    ));
                }
            }
            "requires_runtime" => {
                if requires_runtime {
                    errors.push(err(
                        node_range(child),
                        "`requires_runtime` given twice",
                        "keep one",
                    ));
                } else {
                    requires_runtime = true;
                    super::kdl_read::parse_requires_runtime(child, errors);
                }
            }
            "provides" => {
                if provides.is_some() {
                    errors.push(err(node_range(child), "`provides` given twice", "keep one"));
                } else {
                    match positional_strings(child, errors).into_iter().next() {
                        Some((value, at)) => {
                            if super::kdl_read::is_interface_name(&value) {
                                provides = Some(value);
                            } else {
                                errors.push(err(
                                    at,
                                    format!("`{value}` is not an interface name"),
                                    "write `provides \"gpio\"`: lowercase letters, digits and `_`",
                                ));
                            }
                        }
                        None => errors.push(err(
                            node_range(child),
                            "`provides` takes a string",
                            "write `provides \"gpio\"`",
                        )),
                    }
                }
            }
            "format_version" => {
                if format_version.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`format_version` given twice",
                        "keep one",
                    ));
                    continue;
                }
                let value = child.positional().next().and_then(|entry| {
                    entry
                        .value
                        .as_integer()
                        .or_else(|| entry.value.as_string().and_then(|s| s.parse().ok()))
                });
                match value {
                    Some(2) => format_version = Some(2),
                    _ => errors.push(err(
                        node_range(child),
                        "`format_version` must be 2",
                        "a v2 driver declares `format_version 2`",
                    )),
                }
            }
            "dependency" => {
                if let Some(dependency) = parse_dependency(child, &tag, false, errors) {
                    dependencies.push(dependency);
                }
            }
            "bus" => {
                if bus.is_some() {
                    errors.push(err(node_range(child), "`bus` given twice", "keep one"));
                } else {
                    bus = parse_bus(child, None, schema, errors);
                }
            }
            "pin" => {
                if let Some(pin) = parse_pin(child, errors) {
                    if pins.iter().any(|known| known.name == pin.name) {
                        errors.push(err(
                            pin.span,
                            format!("duplicate `pin` `{}`", pin.name),
                            "each pin is declared once",
                        ));
                    } else {
                        pins.push(pin);
                    }
                }
            }
            "attr" => parse_attr(child, &mut declared_attrs, errors),
            "compose" => parse_compose(child, &mut parts, errors),
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "transport" => {
                if let Some(transport) = parse_transport(child, schema, errors) {
                    if transports.iter().any(|known| known.kind == transport.kind) {
                        errors.push(err(
                            transport.span,
                            format!("duplicate `transport` `{}`", transport.kind),
                            "each transport kind is declared once",
                        ));
                    } else {
                        transports.push(transport);
                    }
                }
            }
            "example" => parse_example(child, &mut examples, errors),
            "see_also" => {
                for (target, target_span) in positional_strings(child, errors) {
                    if target.split_once('/').is_none() {
                        errors.push(err(
                            target_span,
                            format!("`{target}` is not a `section/leaf` target"),
                            "write for example `peripherals/i2c`",
                        ));
                    } else {
                        see_also.push(target);
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in driver `{tag}`"),
                "expected format_version, requires_runtime, summary, description, category, \
                 dependency, bus, pin, attr, compose, codegen, transport, example or see_also",
            )),
        }
    }

    if format_version.is_none() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no `format_version`"),
            "write `format_version 2`",
        ));
    }
    if summary.is_none() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no summary"),
            "write `summary \"...\"`",
        ));
    }
    if examples.is_empty() {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` has no example"),
            "every driver carries at least one `example \"title\" \"fragment\"`",
        ));
    }
    let multi = !transports.is_empty();
    if multi && (bus.is_some() || codegen.is_some()) {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` declares both `transport` and a top-level `bus`/`codegen`"),
            "a multi-transport driver keeps its bus and codegen inside each `transport` block",
        ));
        return;
    }
    if multi && transports.len() < 2 {
        errors.push(err(
            span.clone(),
            format!("driver `{tag}` declares only one `transport`"),
            "two transports make a multi-transport driver; one is `bus \"..\"` + `codegen`",
        ));
        return;
    }
    let single: Option<(&BusDecl, &CodegenDecl)> = if multi {
        None
    } else {
        let Some(bus) = bus.as_ref() else {
            errors.push(err(
                span.clone(),
                format!("driver `{tag}` has no `bus`"),
                "write `bus \"i2c\" { .. }`, `bus \"spi\" { .. }` or `bus \"uart\"`",
            ));
            return;
        };
        let Some(codegen) = codegen.as_ref() else {
            errors.push(err(
                span.clone(),
                format!("driver `{tag}` has no `codegen`"),
                "name at least one `runtime \"blocking\"` or `runtime \"async\"` block",
            ));
            return;
        };
        Some((bus, codegen))
    };

    let mut attrs: Vec<AttrDef> = Vec::new();
    attrs.push(AttrDef {
        name: "id".into(),
        kind: AttrKind::Ident,
        required: true,
        default: None,
        range: None,
        help: None,
        span: tag_span.clone(),
    });
    match &single {
        Some((bus, _)) => {
            if bus.binding == BusBinding::Busless {
                if pins.is_empty() {
                    errors.push(err(
                        span.clone(),
                        format!("driver `{tag}` declares no pin"),
                        "a `bus \"none\"` driver owns the lines it claims: declare at least one \
                         `pin`",
                    ));
                    return;
                }
            } else {
                attrs.push(AttrDef {
                    name: "bus".into(),
                    kind: AttrKind::Ref {
                        to: vec![bus.kind.clone()],
                    },
                    required: true,
                    default: None,
                    range: None,
                    help: None,
                    span: bus.span.clone(),
                });
            }
            add_bus_attrs(bus, &mut attrs);
        }
        None => {
            let kinds: Vec<String> = transports
                .iter()
                .map(|transport| transport.kind.clone())
                .filter(|kind| kind != "none")
                .collect();
            if !kinds.is_empty() {
                attrs.push(AttrDef {
                    name: "bus".into(),
                    kind: AttrKind::Ref { to: kinds },
                    required: !transports.iter().any(|transport| transport.kind == "none"),
                    default: None,
                    range: None,
                    help: None,
                    span: span.clone(),
                });
            }
            for transport in &transports {
                add_union_bus_attrs(&transport.bus, &mut attrs);
            }
        }
    }
    for pin in &pins {
        let kind = if pin.ref_only {
            AttrKind::Ref {
                to: vec!["gpio".into()],
            }
        } else {
            AttrKind::PinOrRef
        };
        attrs.push(AttrDef {
            name: pin.name.clone(),
            kind,
            required: !pin.optional,
            default: None,
            range: None,
            help: None,
            span: pin.span.clone(),
        });
    }
    for attr in declared_attrs {
        if attrs.iter().any(|known| known.name == attr.name) {
            errors.push(err(
                attr.span.clone(),
                format!("duplicate attribute `{}`", attr.name),
                "the bus, a pin and an `attr` cannot share a name",
            ));
        } else {
            attrs.push(attr);
        }
    }

    let (recipe, transport_recipes) = if let Some((bus, codegen)) = single {
        let Some(recipe) = build_recipe(
            &tag,
            bus,
            &pins,
            &attrs,
            codegen,
            &dependencies,
            &parts,
            errors,
        ) else {
            return;
        };
        (recipe, Vec::new())
    } else {
        let mut built: Vec<DriverRecipe> = Vec::new();
        for transport in &transports {
            let mut merged = dependencies.clone();
            for dependency in &transport.dependencies {
                absorb_dependency(&mut merged, dependency, &tag, transport, errors);
            }
            let Some(mut recipe) = build_recipe(
                &tag,
                &transport.bus,
                &pins,
                &attrs,
                &transport.codegen,
                &merged,
                &parts,
                errors,
            ) else {
                return;
            };
            recipe.dependencies = merged;
            built.push(recipe);
        }
        for dependency in built.iter().flat_map(|recipe| recipe.dependencies.iter()) {
            match dependencies
                .iter_mut()
                .find(|known| known.package == dependency.package)
            {
                Some(known) if known.same_source(dependency) => known.absorb(dependency),
                Some(_) => {}
                None => dependencies.push(dependency.clone()),
            }
        }
        let Some(first) = built.first().cloned() else {
            return;
        };
        (first, built)
    };

    let kind = category.clone().unwrap_or_else(|| "device".to_string());
    let mut recipe = recipe;
    recipe.kind = kind.clone();
    recipe.transports = transport_recipes;
    for transport in &mut recipe.transports {
        transport.kind = kind.clone();
    }
    let implementation = if recipe.feature.is_empty() {
        implementation_dependency(&recipe, &dependencies)
    } else {
        None
    };
    schema.elements.push(Element {
        tag,
        section: "devices".into(),
        summary: summary.unwrap_or_default(),
        description,
        attrs,
        examples,
        see_also,
        provides,
        runtime_feature: None,
        recipe: None,
        driver: Some(recipe),
        peripheral: None,
        service_recipe: None,
        implementation,
        dependencies,
        source: None,
        span,
    });
}

fn absorb_dependency(
    dependencies: &mut Vec<Dependency>,
    dependency: &Dependency,
    tag: &str,
    transport: &TransportDecl,
    errors: &mut Vec<SchemaError>,
) {
    let Some(known) = dependencies
        .iter_mut()
        .find(|known| known.package == dependency.package)
    else {
        if dependency.version.is_none() && dependency.path.is_none() && dependency.git.is_none() {
            errors.push(err(
                transport.span.clone(),
                format!(
                    "`dependency` `{}` in `transport \"{}\"` of `{tag}` names no source",
                    dependency.package, transport.kind
                ),
                "name a `version`, `path` or `git`, or declare the crate at the driver level",
            ));
        } else {
            dependencies.push(dependency.clone());
        }
        return;
    };
    if !known.same_source(dependency) {
        errors.push(err(
            transport.span.clone(),
            format!(
                "`dependency` `{}` in `transport \"{}\"` of `{tag}` names another source",
                dependency.package, transport.kind
            ),
            "a transport adds features to the driver's crate, it does not replace it",
        ));
        return;
    }
    known.absorb(dependency);
}

fn implementation_dependency(
    recipe: &DriverRecipe,
    dependencies: &[Dependency],
) -> Option<Dependency> {
    let type_root = recipe.ty.split("::").next().unwrap_or_default().to_string();
    let normalized = |name: &str| name.replace('-', "_");
    dependencies
        .iter()
        .find(|dependency| normalized(&dependency.package) == type_root)
        .or_else(|| {
            dependencies
                .iter()
                .find(|dependency| dependency.path.is_some() || dependency.git.is_some())
        })
        .or_else(|| dependencies.first())
        .cloned()
}

// --------------------------------------------------------------------- blocks

fn child_integer(node: &KdlNode) -> Option<i128> {
    node.positional()
        .next()
        .and_then(|entry| entry.value.as_integer())
}

fn parse_pin(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<PinDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(span, "`pin` has no name", "write `pin \"dc\" ..`"));
        return None;
    }
    let (name, _) = names.remove(0);
    let direction = match prop(node, "direction", errors) {
        Some((direction, at)) => match direction.as_str() {
            "output" => super::schema::PinDirection::Output,
            "input" => super::schema::PinDirection::Input,
            "bidirectional" => super::schema::PinDirection::Bidirectional,
            "open_drain" | "open-drain" => super::schema::PinDirection::OpenDrain,
            other => {
                errors.push(err(
                    at,
                    format!("`{other}` is not a pin direction"),
                    "write `direction=\"output\"`, `\"input\"`, `\"bidirectional\"` or \
                     `\"open_drain\"`",
                ));
                super::schema::PinDirection::Output
            }
        },
        None => super::schema::PinDirection::Output,
    };
    let level = match prop(node, "default_level", errors) {
        Some((level, at)) => {
            if !matches!(
                direction,
                super::schema::PinDirection::Output | super::schema::PinDirection::OpenDrain
            ) {
                errors.push(err(
                    at.clone(),
                    "`default_level` is for a driven pin",
                    "an input starts at its pull resistor and a bidirectional line \
                     starts released; drop `default_level`",
                ));
            }
            match level.as_str() {
                "low" => Level::Low,
                "high" => Level::High,
                other => {
                    errors.push(err(
                        at,
                        format!("`{other}` is not a pin level"),
                        "write `default_level=\"low\"` or `\"high\"`",
                    ));
                    Level::Low
                }
            }
        }
        None => Level::Low,
    };
    let mut pull = Pull::None;
    if let Some((spelling, at)) = prop(node, "pull", errors) {
        pull = match spelling.as_str() {
            "up" => Pull::Up,
            "down" => Pull::Down,
            "none" => Pull::None,
            other => {
                errors.push(err(
                    at.clone(),
                    format!("`{other}` is not a pin pull"),
                    "write `pull=\"up\"`, `\"down\"` or `\"none\"`",
                ));
                Pull::None
            }
        };
        if matches!(direction, super::schema::PinDirection::Output) {
            errors.push(err(
                at,
                format!("`pull` is for an input or bidirectional line, but `{name}` is an output"),
                "write `direction=\"input\"` or `\"bidirectional\"`, or drop `pull`",
            ));
        }
    }
    let optional = node
        .entries
        .iter()
        .filter(|entry| entry.name.as_deref() == Some("optional"))
        .any(|entry| entry.value.as_bool() != Some(false));
    let irq = node
        .entries
        .iter()
        .filter(|entry| entry.name.as_deref() == Some("irq"))
        .any(|entry| entry.value.as_bool() != Some(false));
    if irq
        && !matches!(
            direction,
            super::schema::PinDirection::Input | super::schema::PinDirection::Bidirectional
        )
    {
        errors.push(err(
            span.clone(),
            format!("`irq=#true` is for an input line, but `{name}` is an output"),
            "write `direction=\"input\"` or drop `irq=#true`",
        ));
    }
    for child in children(node) {
        errors.push(err(
            node_range(child),
            format!("unknown node `{}` in `pin` `{name}`", child.name),
            "a pin is a name plus `direction=`, `default_level=`, `pull=`, `optional=`, `via=` and `irq=`",
        ));
    }
    let ref_only = match prop(node, "via", errors) {
        Some((spelling, at)) => match spelling.as_str() {
            "ref" => true,
            "pin_or_ref" => false,
            other => {
                errors.push(err(
                    at,
                    format!("`{other}` is not a pin form"),
                    "write `via=\"ref\"` for a `$<gpio>` reference, or drop it",
                ));
                false
            }
        },
        None => false,
    };
    Some(PinDecl {
        name,
        direction,
        level,
        pull,
        optional,
        ref_only,
        irq,
        span,
    })
}

fn part_uses_pin(parts: &[RecipePart], name: &str) -> bool {
    parts.iter().any(|part| {
        part.attrs
            .iter()
            .any(|attr| matches!(&attr.source, PartSource::From(from) if from == name))
    })
}

fn parse_compose(node: &KdlNode, parts: &mut Vec<RecipePart>, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`compose` has no tag",
            "write `compose \"<driver tag>\" { .. }`",
        ));
        return;
    }
    let (tag, tag_span) = names.remove(0);
    if parts.iter().any(|part| part.tag == tag) {
        errors.push(err(
            tag_span,
            format!("`compose \"{tag}\"` given twice"),
            "each companion driver is composed once",
        ));
        return;
    }
    let mut attrs: Vec<PartAttr> = Vec::new();
    for child in children(node) {
        if child.name != "attr" {
            errors.push(err(
                node_range(child),
                format!("unknown node `{}` in `compose` `{tag}`", child.name),
                "expected `attr \"<name>\" from=\"..\"` or `attr \"<name>\" value=\"..\"`",
            ));
            continue;
        }
        parse_part_attr(child, &tag, &mut attrs, errors);
    }
    parts.push(RecipePart { tag, attrs, span });
}

// ------------------------------------------------------------------ bus parse

fn parse_transport(
    node: &KdlNode,
    schema: &Schema,
    errors: &mut Vec<SchemaError>,
) -> Option<TransportDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`transport` has no kind",
            "write `transport \"i2c\" { .. }`",
        ));
        return None;
    }
    let (kind, kind_span) = names.remove(0);
    if binding_for(schema, &kind).is_none() {
        errors.push(err(
            kind_span,
            format!("`{kind}` is not a bus capability"),
            "name a peripheral tag, `uart`, `rmt` or `none`",
        ));
        return None;
    }
    let mut bus = None;
    let mut codegen = None;
    let mut dependencies = Vec::new();
    for child in children(node) {
        match child.name.as_str() {
            "bus" => {
                if bus.is_some() {
                    errors.push(err(node_range(child), "`bus` given twice", "keep one"));
                } else {
                    bus = parse_bus(child, Some(&kind), schema, errors);
                }
            }
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "dependency" => {
                if let Some(dependency) = parse_dependency(child, &kind, true, errors) {
                    dependencies.push(dependency);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `transport \"{kind}\"`"),
                "expected `bus`, `codegen` or `dependency`",
            )),
        }
    }
    let Some(bus) = bus else {
        errors.push(err(
            span.clone(),
            format!("`transport \"{kind}\"` has no `bus`"),
            "write `bus \"<kind>\" { .. }` inside the transport",
        ));
        return None;
    };
    if bus.kind != kind {
        errors.push(err(
            bus.span.clone(),
            format!("`transport \"{kind}\"` declares a `{}` bus", bus.kind),
            "the transport's kind and its bus agree",
        ));
        return None;
    }
    let Some(codegen) = codegen else {
        errors.push(err(
            span.clone(),
            format!("`transport \"{kind}\"` has no `codegen`"),
            "name at least one `runtime \"blocking\"` or `runtime \"async\"` block",
        ));
        return None;
    };
    Some(TransportDecl {
        kind,
        bus,
        codegen,
        dependencies,
        span,
    })
}

fn add_union_bus_attrs(bus: &BusDecl, attrs: &mut Vec<AttrDef>) {
    match bus.binding {
        BusBinding::Rmt => {
            attrs.push(AttrDef {
                name: "pin".into(),
                kind: AttrKind::PinOrRef,
                required: false,
                default: None,
                range: None,
                help: Some("RMT channel GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            attrs.push(AttrDef {
                name: "channel".into(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Channel number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::Pool => {
            let Some(pool) = &bus.pool else { return };
            if let Some(pin) = pool.pin.as_deref() {
                attrs.push(AttrDef {
                    name: pin.into(),
                    kind: AttrKind::PinOrRef,
                    required: false,
                    default: None,
                    range: None,
                    help: Some("The GPIO the pool's slot drives, or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            attrs.push(AttrDef {
                name: pool.slot.clone(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Slot number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
            for value in &pool.values {
                attrs.push(AttrDef {
                    name: value.clone(),
                    kind: AttrKind::U32,
                    required: false,
                    default: Some("0".into()),
                    range: Some((0, 100)),
                    help: Some("Value the pool binding records, 0..=100.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        BusBinding::Address => {
            if matches!(bus.address, AddressNeed::None) && bus.address_allowed.is_none() {
                return;
            }
            attrs.push(AttrDef {
                name: "address".into(),
                kind: AttrKind::Hex,
                required: false,
                default: bus
                    .address_default
                    .map(|address| format!("0x{address:02X}")),
                range: None,
                help: Some("7-bit I2C slave address.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::SpiConfig => {
            if !bus.cs_less {
                attrs.push(AttrDef {
                    name: "cs".into(),
                    kind: AttrKind::PinOrRef,
                    required: false,
                    default: None,
                    range: None,
                    help: Some("Chip-select GPIO number or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            if bus.spi_config {
                attrs.push(AttrDef {
                    name: "mode".into(),
                    kind: AttrKind::Choice(vec!["0".into(), "1".into(), "2".into(), "3".into()]),
                    required: false,
                    default: Some(bus.mode.clone().unwrap_or_else(|| "0".into())),
                    range: None,
                    help: Some("SPI mode applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
                attrs.push(AttrDef {
                    name: "frequency".into(),
                    kind: AttrKind::Freq,
                    required: false,
                    default: Some(bus.frequency.clone().unwrap_or_else(|| "40000kHz".into())),
                    range: None,
                    help: Some("SPI clock applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        _ => {}
    }
}

fn add_bus_attrs(bus: &BusDecl, attrs: &mut Vec<AttrDef>) {
    match bus.binding {
        BusBinding::Rmt => {
            attrs.push(AttrDef {
                name: "pin".into(),
                kind: AttrKind::PinOrRef,
                required: true,
                default: None,
                range: None,
                help: Some("RMT channel GPIO number or a <gpio> reference.".into()),
                span: bus.span.clone(),
            });
            attrs.push(AttrDef {
                name: "channel".into(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Channel number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::Pool => {
            let Some(pool) = &bus.pool else { return };
            if let Some(pin) = pool.pin.as_deref() {
                attrs.push(AttrDef {
                    name: pin.into(),
                    kind: AttrKind::PinOrRef,
                    required: true,
                    default: None,
                    range: None,
                    help: Some("The GPIO the pool's slot drives, or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            attrs.push(AttrDef {
                name: pool.slot.clone(),
                kind: AttrKind::U32,
                required: false,
                default: None,
                range: None,
                help: Some("Slot number; the lowest free one is used when omitted.".into()),
                span: bus.span.clone(),
            });
            for value in &pool.values {
                attrs.push(AttrDef {
                    name: value.clone(),
                    kind: AttrKind::U32,
                    required: false,
                    default: Some("0".into()),
                    range: Some((0, 100)),
                    help: Some("Value the pool binding records, 0..=100.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        BusBinding::Address => {
            if matches!(bus.address, AddressNeed::None) && bus.address_allowed.is_none() {
                return;
            }
            let (required, default) = match (bus.address, bus.address_default) {
                (AddressNeed::Fixed(_), _) => (true, None),
                (_, Some(address)) => (false, Some(format!("0x{address:02X}"))),
                (AddressNeed::Any, None) => (true, None),
                _ => (true, None),
            };
            attrs.push(AttrDef {
                name: "address".into(),
                kind: AttrKind::Hex,
                required,
                default,
                range: None,
                help: Some("7-bit I2C slave address.".into()),
                span: bus.span.clone(),
            });
        }
        BusBinding::SpiConfig => {
            if !bus.cs_less {
                attrs.push(AttrDef {
                    name: "cs".into(),
                    kind: AttrKind::PinOrRef,
                    required: true,
                    default: None,
                    range: None,
                    help: Some("Chip-select GPIO number or a <gpio> reference.".into()),
                    span: bus.span.clone(),
                });
            }
            if bus.spi_config {
                attrs.push(AttrDef {
                    name: "mode".into(),
                    kind: AttrKind::Choice(vec!["0".into(), "1".into(), "2".into(), "3".into()]),
                    required: false,
                    default: Some(bus.mode.clone().unwrap_or_else(|| "0".into())),
                    range: None,
                    help: Some("SPI mode applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
                attrs.push(AttrDef {
                    name: "frequency".into(),
                    kind: AttrKind::Freq,
                    required: false,
                    default: Some(bus.frequency.clone().unwrap_or_else(|| "40000kHz".into())),
                    range: None,
                    help: Some("SPI clock applied before each transaction.".into()),
                    span: bus.span.clone(),
                });
            }
        }
        _ => {}
    }
}

fn parse_bus(
    node: &KdlNode,
    transport_kind: Option<&str>,
    schema: &Schema,
    errors: &mut Vec<SchemaError>,
) -> Option<BusDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    let (kind, kind_span) = if !names.is_empty() {
        names.remove(0)
    } else {
        match transport_kind {
            Some(kind) => (kind.to_string(), span.clone()),
            None => {
                errors.push(err(
                    span,
                    "`bus` has no kind",
                    "write `bus \"i2c\"`, `bus \"spi\"` or `bus \"uart\"`",
                ));
                return None;
            }
        }
    };
    let Some(binding) = binding_for(schema, &kind) else {
        errors.push(err(
            kind_span,
            format!("`{kind}` is not a bus capability"),
            "name a peripheral tag, `uart`, `rmt` or `none`",
        ));
        return None;
    };
    let mut bus = BusDecl {
        kind: kind.clone(),
        binding,
        address: AddressNeed::None,
        address_default: None,
        address_allowed: None,
        spi_config: false,
        cs_less: false,
        mode: None,
        frequency: None,
        cs_polarity: CsPolarity::ActiveLow,
        rmt: None,
        pool: pool_of(schema, &kind),
        rmt_direction_span: None,
        rmt_idle_span: None,
        rmt_carrier_span: None,
        rmt_duty_span: None,
        span: span.clone(),
    };
    for child in children(node) {
        match (bus.binding, child.name.as_str()) {
            (BusBinding::Address, "address") => {
                let fixed = prop(child, "fixed", errors);
                let default = prop(child, "default", errors);
                let allowed = prop(child, "allowed", errors);
                if fixed.is_some() && default.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`address` names both `fixed` and `default`",
                        "a fixed address is not also a default",
                    ));
                }
                if let Some((value, at)) = &fixed {
                    match super::kdl_read::hex_byte(value) {
                        Some(address) if USABLE_I2C_ADDRESSES.contains(&address) => {
                            bus.address = AddressNeed::Fixed(address)
                        }
                        _ => errors.push(err(
                            at.clone(),
                            format!("`{value}` is not a usable I2C address"),
                            "write a 7-bit address in 0x08..=0x77",
                        )),
                    }
                } else if let Some((value, at)) = &default {
                    match super::kdl_read::hex_byte(value) {
                        Some(address) if USABLE_I2C_ADDRESSES.contains(&address) => {
                            bus.address = AddressNeed::Any;
                            bus.address_default = Some(address);
                        }
                        _ => errors.push(err(
                            at.clone(),
                            format!("`{value}` is not a usable I2C address"),
                            "write a 7-bit address in 0x08..=0x77",
                        )),
                    }
                } else {
                    bus.address = AddressNeed::Any;
                }
                if let Some((text, at)) = &allowed {
                    bus.address_allowed = match text.split_once("..=") {
                        Some((low, high)) => {
                            match (
                                super::kdl_read::hex_byte(low.trim()),
                                super::kdl_read::hex_byte(high.trim()),
                            ) {
                                (Some(low), Some(high))
                                    if low <= high
                                        && USABLE_I2C_ADDRESSES.contains(&low)
                                        && USABLE_I2C_ADDRESSES.contains(&high) =>
                                {
                                    Some((low, high))
                                }
                                _ => {
                                    errors.push(err(
                                        at.clone(),
                                        format!("`{text}` is not a usable address range"),
                                        "write an inclusive range in 0x08..=0x77, e.g. 0x08..=0x77",
                                    ));
                                    None
                                }
                            }
                        }
                        None => {
                            errors.push(err(
                                at.clone(),
                                format!("`{text}` is not `low..=high`"),
                                "write `allowed \"0x08..=0x77\"`",
                            ));
                            None
                        }
                    };
                }
                if let (AddressNeed::Fixed(fixed), Some((low, high))) =
                    (bus.address, bus.address_allowed)
                    && !(low..=high).contains(&fixed)
                {
                    errors.push(err(
                        node_range(child),
                        format!(
                            "fixed address 0x{fixed:02X} is outside 0x{low:02X}..=0x{high:02X}"
                        ),
                        "widen `allowed`, or fix an address inside it",
                    ));
                }
            }
            (BusBinding::SpiConfig, "mode") => {
                let value = child.positional().next().and_then(|entry| {
                    entry
                        .value
                        .as_integer()
                        .map(|number| number.to_string())
                        .or_else(|| entry.value.as_string().map(str::to_string))
                });
                match value {
                    Some(value) if matches!(value.as_str(), "0" | "1" | "2" | "3") => {
                        bus.mode = Some(value)
                    }
                    _ => errors.push(err(
                        node_range(child),
                        "`mode` must be 0, 1, 2 or 3",
                        "write `mode 0`",
                    )),
                }
            }
            (BusBinding::SpiConfig, "frequency") => {
                if let Some((value, _)) = positional_strings(child, errors).into_iter().next() {
                    bus.frequency = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        "`frequency` takes a string",
                        "write `frequency \"40MHz\"`",
                    ));
                }
            }
            (BusBinding::SpiConfig, "cs_polarity") => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    match value.as_str() {
                        "low" | "active-low" => bus.cs_polarity = CsPolarity::ActiveLow,
                        "high" | "active-high" => bus.cs_polarity = CsPolarity::ActiveHigh,
                        other => errors.push(err(
                            at,
                            format!("`{other}` is not a chip-select polarity"),
                            "write `cs_polarity \"active-low\"` or `\"active-high\"`",
                        )),
                    }
                }
            }
            (BusBinding::SpiConfig, "cs_via") => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    match value.as_str() {
                        "pin_or_ref" => bus.cs_less = false,
                        "none" => bus.cs_less = true,
                        other => errors.push(err(
                            at,
                            format!("`{other}` is not a chip-select form"),
                            "write `cs_via \"pin_or_ref\"` or `cs_via \"none\"`",
                        )),
                    }
                }
            }
            (BusBinding::SpiConfig, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"spi\"`"),
                "expected mode, frequency, cs_polarity or cs_via",
            )),
            (BusBinding::Address, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"i2c\"`"),
                "expected `address`",
            )),
            (BusBinding::Handle, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"uart\"`"),
                "a uart bus has no bus-level configuration",
            )),
            (BusBinding::Busless, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"none\"`"),
                "a busless driver has no bus-level configuration",
            )),
            (BusBinding::Rmt, "direction") => {
                let Some((value, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`direction` takes a string",
                        "write `direction \"tx\"` or `direction \"rx\"`",
                    ));
                    continue;
                };
                let direction = match value.as_str() {
                    "tx" => RmtBusDirection::Tx,
                    "rx" => RmtBusDirection::Rx,
                    other => {
                        errors.push(err(
                            at.clone(),
                            format!("`{other}` is not an RMT direction"),
                            "write `direction \"tx\"` or `direction \"rx\"`",
                        ));
                        continue;
                    }
                };
                if bus.rmt_direction_span.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`direction` given twice",
                        "a channel moves one way",
                    ));
                } else {
                    bus.rmt_direction_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).direction = direction;
                }
            }
            (BusBinding::Rmt, "clk_divider") => match child_integer(child) {
                Some(value) if (1..=255).contains(&value) => {
                    bus.rmt
                        .get_or_insert_with(RmtBusConfig::default)
                        .clk_divider = value as u8;
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a channel divider"),
                    "write an integer in 1..=255",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`clk_divider` takes an integer",
                    "write `clk_divider 1`",
                )),
            },
            (BusBinding::Rmt, "idle_level") => {
                let Some((value, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`idle_level` takes a string",
                        "write `idle_level \"low\"` or `\"high\"`",
                    ));
                    continue;
                };
                let level = match value.as_str() {
                    "low" => RmtBusIdle::Low,
                    "high" => RmtBusIdle::High,
                    other => {
                        errors.push(err(
                            at.clone(),
                            format!("`{other}` is not an idle level"),
                            "write `idle_level \"low\"` or `\"high\"`",
                        ));
                        continue;
                    }
                };
                bus.rmt_idle_span = Some(node_range(child));
                bus.rmt.get_or_insert_with(RmtBusConfig::default).idle_level = level;
            }
            (BusBinding::Rmt, "carrier_hz") => match child_integer(child) {
                Some(value) if (1..=u32::MAX as i128).contains(&value) => {
                    bus.rmt_carrier_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).carrier_hz =
                        Some(value as u32);
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a carrier frequency"),
                    "write a positive integer in Hz",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`carrier_hz` takes an integer",
                    "write `carrier_hz 38000`",
                )),
            },
            (BusBinding::Rmt, "duty") => match child_integer(child) {
                Some(value) if (1..=100).contains(&value) => {
                    bus.rmt_duty_span = Some(node_range(child));
                    bus.rmt.get_or_insert_with(RmtBusConfig::default).duty = value as u8;
                }
                Some(value) => errors.push(err(
                    node_range(child),
                    format!("`{value}` is not a duty cycle"),
                    "write an integer in 1..=100",
                )),
                None => errors.push(err(
                    node_range(child),
                    "`duty` takes an integer",
                    "write `duty 50`",
                )),
            },
            (BusBinding::Rmt, other) => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `bus \"rmt\"`"),
                "expected direction, clk_divider, idle_level, carrier_hz or duty",
            )),
            _ => {}
        }
    }
    bus.spi_config = bus.mode.is_some() || bus.frequency.is_some();
    if bus.binding == BusBinding::Rmt {
        if bus.rmt_direction_span.is_none() {
            errors.push(err(
                span.clone(),
                "`bus \"rmt\"` has no `direction`",
                "write `direction \"tx\"` or `direction \"rx\"`; a channel cannot be allocated without one",
            ));
            bus.rmt = None;
        } else if let Some(config) = bus.rmt {
            if config.direction == RmtBusDirection::Rx {
                for (name, at) in [
                    ("idle_level", bus.rmt_idle_span.clone()),
                    ("carrier_hz", bus.rmt_carrier_span.clone()),
                    ("duty", bus.rmt_duty_span.clone()),
                ] {
                    if let Some(at) = at {
                        errors.push(err(
                            at,
                            format!("`{name}` is for an RMT TX bus"),
                            "an RX channel only captures pulses; drop this setting",
                        ));
                    }
                }
            } else if config.carrier_hz.is_none() && bus.rmt_duty_span.is_some() {
                errors.push(err(
                    bus.rmt_duty_span.clone().unwrap_or_else(|| span.clone()),
                    "`duty` needs `carrier_hz`",
                    "name a carrier frequency, or drop the duty cycle",
                ));
            }
        }
    }
    Some(bus)
}

// ------------------------------------------------------------- codegen parse

fn parse_codegen(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<CodegenDecl> {
    let span = node_range(node);
    let mut codegen = CodegenDecl {
        span: span.clone(),
        fallible: true,
        ..CodegenDecl::default()
    };
    for child in children(node) {
        match child.name.as_str() {
            "feature" => match positional_strings(child, errors).into_iter().next() {
                Some((feature, _)) => {
                    if codegen.feature.is_some() {
                        errors.push(err(node_range(child), "`feature` given twice", "keep one"));
                    } else if feature.is_empty() {
                        errors.push(err(
                            node_range(child),
                            "`feature` is empty",
                            "name the `espforge-drivers` feature",
                        ));
                    } else {
                        codegen.feature = Some(feature);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`feature` takes a string",
                    "write `feature \"ssd1306\"`",
                )),
            },
            "runtime" => {
                let value = child
                    .positional()
                    .next()
                    .and_then(|entry| entry.value.as_string());
                match value {
                    Some("blocking") => {
                        if codegen.blocking.is_some() {
                            errors.push(err(
                                node_range(child),
                                "`runtime \"blocking\"` given twice",
                                "keep one",
                            ));
                        } else {
                            codegen.blocking = parse_runtime(child, false, errors);
                        }
                    }
                    Some("async") => {
                        if codegen.asynchronous.is_some() {
                            errors.push(err(
                                node_range(child),
                                "`runtime \"async\"` given twice",
                                "keep one",
                            ));
                        } else {
                            codegen.asynchronous = parse_runtime(child, true, errors);
                        }
                    }
                    _ => errors.push(err(
                        node_range(child),
                        "`runtime` must be `blocking` or `async`",
                        "write `runtime \"blocking\" { .. }`",
                    )),
                }
            }
            "fallible" => {
                codegen.fallible = child
                    .positional()
                    .next()
                    .map(|entry| entry.value.as_bool() != Some(false))
                    .unwrap_or(true);
            }
            "passthrough" => {
                codegen.passthrough = child
                    .positional()
                    .next()
                    .map(|entry| entry.value.as_bool() != Some(false))
                    .unwrap_or(true);
            }
            "map" => {
                if let Some(map) = parse_map(child, errors) {
                    if codegen.maps.iter().any(|known| known.name == map.name) {
                        errors.push(err(
                            map.span,
                            format!("duplicate `map` `{}`", map.name),
                            "each attribute has one map",
                        ));
                    } else {
                        codegen.maps.push(map);
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `codegen`"),
                "expected feature, fallible, runtime or map",
            )),
        }
    }
    Some(codegen)
}

fn parse_runtime(
    node: &KdlNode,
    asynchronous: bool,
    errors: &mut Vec<SchemaError>,
) -> Option<RuntimeDecl> {
    let span = node_range(node);
    let mut runtime = RuntimeDecl {
        span: span.clone(),
        ..RuntimeDecl::default()
    };
    for child in children(node) {
        match child.name.as_str() {
            "type" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if runtime.ty.is_some() {
                        errors.push(err(at, "`type` given twice", "keep one"));
                    } else {
                        runtime.ty = Some((value, at));
                    }
                }
            }
            "constructor" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if runtime.constructor.is_some() {
                        errors.push(err(at, "`constructor` given twice", "keep one"));
                    } else {
                        runtime.constructor = Some((value, at));
                    }
                }
            }
            "literal" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if runtime.literal.is_some() {
                        errors.push(err(at, "`literal` given twice", "keep one"));
                    } else {
                        runtime.literal = Some((value, at));
                    }
                }
            }
            "endpoint" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    match template::first_hole(&value, HoleStyle::DRIVER) {
                        Some(placeholder) => errors.push(err(
                            at,
                            "`endpoint` takes no `{placeholder}`",
                            format!(
                                "remove `{{{placeholder}}}`: an endpoint is a type, not a template"
                            ),
                        )),
                        None => {
                            template::validate_placeholders::<&str>(
                                &value,
                                &[],
                                at.clone(),
                                "endpoint",
                                errors,
                            );
                            template::validate_type_template(&value, "endpoint", at, errors);
                            runtime.endpoint = Some(value);
                        }
                    }
                }
            }
            "feature" => {
                if let Some((value, at)) = positional_strings(child, errors).into_iter().next() {
                    if value.is_empty() {
                        errors.push(err(at, "`feature` is empty", "name the async feature"));
                    } else {
                        runtime.feature = Some(value);
                    }
                }
            }
            "awaits" => {
                if !asynchronous {
                    errors.push(err(
                        node_range(child),
                        "`awaits` belongs to the async runtime",
                        "a blocking constructor is a plain `fn`",
                    ));
                } else {
                    runtime.awaits = Some(
                        child
                            .positional()
                            .next()
                            .map(|entry| entry.value.as_bool() != Some(false))
                            .unwrap_or(true),
                    );
                }
            }
            "then" => {
                if let Some(step) = parse_step(child, asynchronous, errors) {
                    runtime.steps.push(step);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `runtime`"),
                "expected type, constructor, literal, endpoint, feature, awaits or then",
            )),
        }
    }
    if runtime.ty.is_none() {
        errors.push(err(
            span.clone(),
            "`runtime` has no `type`",
            "name the generated field's Rust type",
        ));
    }
    if runtime.constructor.is_some() && runtime.literal.is_some() {
        errors.push(err(
            span.clone(),
            "`runtime` has both `constructor` and `literal`",
            "keep one: a call path or a struct literal",
        ));
    } else if runtime.constructor.is_none() && runtime.literal.is_none() {
        errors.push(err(
            span.clone(),
            "`runtime` has no `constructor`",
            "name the constructor call or a struct `literal`",
        ));
    }
    Some(runtime)
}

fn parse_step(
    node: &KdlNode,
    asynchronous: bool,
    errors: &mut Vec<SchemaError>,
) -> Option<StepDecl> {
    let span = node_range(node);
    let mut call_text = None;
    let mut saw_call = false;
    let mut awaits = asynchronous;
    let mut rebind = false;
    let mut fallible = true;
    for child in children(node) {
        match child.name.as_str() {
            "call" => {
                saw_call = true;
                if child
                    .positional()
                    .filter_map(|entry| entry.value.as_string())
                    .any(|text| text == "awaits")
                {
                    errors.push(err(
                        node_range(child),
                        "`awaits` is a step line, not part of `call`",
                        "keep `call \"..\"` and write `awaits #false` on the next line",
                    ));
                    continue;
                }
                let Some((text, at)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`call` takes a string",
                        "write `call \"init({delay})\"`",
                    ));
                    continue;
                };
                if call_text.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`then` has two `call`s",
                        "one method call per `then`",
                    ));
                    continue;
                }
                if text.trim_start().starts_with("self.") {
                    errors.push(err(
                        at,
                        "a `then` step takes no receiver",
                        "write `call \"init({delay})\"`: the device is the receiver",
                    ));
                    continue;
                }
                match validate_step_call(&text) {
                    Ok(()) => call_text = Some(text),
                    Err((message, label)) => {
                        errors.push(err(at, message, label));
                        continue;
                    }
                }
            }
            "awaits" => {
                if !asynchronous {
                    errors.push(err(
                        node_range(child),
                        "`awaits` belongs to the async runtime",
                        "a blocking step is a plain method call",
                    ));
                }
                awaits = asynchronous
                    && child
                        .positional()
                        .next()
                        .map(|entry| entry.value.as_bool() != Some(false))
                        .unwrap_or(true);
            }
            "rebind" => {
                rebind = child
                    .positional()
                    .next()
                    .map(|entry| entry.value.as_bool() != Some(false))
                    .unwrap_or(true);
            }
            "fallible" => {
                fallible = child
                    .positional()
                    .next()
                    .map(|entry| entry.value.as_bool() != Some(false))
                    .unwrap_or(true);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `then`"),
                "write `then { call \"init({delay})\" }`",
            )),
        }
    }
    if call_text.is_none() && !saw_call {
        errors.push(err(
            span.clone(),
            "`then` has no `call`",
            "write `then { call \"init({delay})\" }`",
        ));
    }
    call_text.map(|text| StepDecl {
        text,
        awaits,
        rebind,
        fallible,
        span,
    })
}

/// Check that `text` substitutes to a single method call `name(args)`.
fn validate_step_call(text: &str) -> Result<(), (String, String)> {
    let (substituted, _) = template::substitute(text)?;
    let trimmed = substituted.trim();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == 0 || bytes.get(i) != Some(&b'(') {
        return Err((
            "a `then` step must be one method call on the device".into(),
            "write `call \"init({delay})\"`: the step names no receiver".into(),
        ));
    }
    let valid = trimmed.ends_with(')') && balanced_call(&trimmed[i..]);
    if !valid {
        return Err((
            format!("`{text}` is not a Rust expression"),
            "write a method call such as `init({delay})`".into(),
        ));
    }
    // Check the call text is a plain method call with no trailing operators.
    let mut depth = 0i32;
    let mut end = None;
    for (index, ch) in trimmed[i..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i + index + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    if end != Some(trimmed.len()) {
        return Err((
            format!("`{text}` is not a Rust expression"),
            "write a method call such as `init({delay})`".into(),
        ));
    }
    Ok(())
}

fn balanced_call(text: &str) -> bool {
    let mut depth = 0i32;
    for ch in text.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn parse_steps(
    runtime: Option<&RuntimeDecl>,
    args: &[CtorArg],
    errors: &mut Vec<SchemaError>,
) -> Vec<Step> {
    let Some(runtime) = runtime else {
        return Vec::new();
    };
    let known: Vec<&str> = args
        .iter()
        .filter_map(|arg| match arg {
            CtorArg::Bus => None,
            CtorArg::Address => Some("address"),
            CtorArg::Slot(arg) => Some(arg.name.as_str()),
            CtorArg::Fixed { .. } => None,
        })
        .collect();
    let mut steps = Vec::new();
    for decl in &runtime.steps {
        let mut usable = true;
        let names = template::substitute(&decl.text)
            .map(|(_, names)| names)
            .unwrap_or_default();
        for name in names {
            let pin = name.strip_suffix("_pin").unwrap_or(name.as_str());
            if !known.iter().any(|arg| *arg == name.as_str() || *arg == pin) {
                errors.push(err(
                    decl.span.clone(),
                    format!("`{{{name}}}` in a `then` step is not a constructor argument"),
                    "a step reads only the values the constructor already takes",
                ));
                usable = false;
            }
        }
        if usable {
            steps.push(Step {
                text: decl.text.clone(),
                awaits: decl.awaits,
                rebind: decl.rebind,
                fallible: decl.fallible,
                span: decl.span.clone(),
            });
        }
    }
    steps
}

fn parse_map(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<MapDecl> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`map` has no name",
            "write `map \"size\" { .. }`",
        ));
        return None;
    }
    let (name, _) = names.remove(0);
    let mut entries = Vec::new();
    for child in children(node) {
        let spelling = child.name.clone();
        if entries.iter().any(|(known, _)| *known == spelling) {
            errors.push(err(
                node_range(child),
                format!("duplicate map entry `{spelling}`"),
                "map each spelling once",
            ));
            continue;
        }
        let mut value = None;
        for entry in children(child) {
            let kind = entry.name.as_str();
            if !matches!(kind, "type" | "expr") {
                errors.push(err(
                    node_range(entry),
                    format!("unknown node `{kind}` in map entry"),
                    "write `type \"..\"` or `expr \"..\"`",
                ));
                continue;
            }
            let Some((text, at)) = positional_strings(entry, errors).into_iter().next() else {
                errors.push(err(
                    node_range(entry),
                    format!("`{kind}` takes a string"),
                    "quote it",
                ));
                continue;
            };
            if value.is_some() {
                errors.push(err(at, "map entry has both `type` and `expr`", "keep one"));
            } else {
                value = Some(if kind == "type" {
                    MapValue::Type(text)
                } else {
                    MapValue::Expr(text)
                });
            }
        }
        match value {
            Some(value) => entries.push((spelling, value)),
            None => errors.push(err(
                node_range(child),
                format!("map entry `{spelling}` has no value"),
                "write `type \"..\"` or `expr \"..\"`",
            )),
        }
    }
    Some(MapDecl {
        name,
        entries,
        span,
    })
}

// --------------------------------------------------------------- compile

#[derive(Clone)]
enum CtorSpec {
    Placeholder { name: String, span: Range<usize> },
    Fixed { text: String, span: Range<usize> },
}

impl CtorSpec {
    fn uses(&self, name: &str) -> bool {
        match self {
            CtorSpec::Placeholder { name: known, .. } => known == name,
            CtorSpec::Fixed { text, .. } => template::uses_placeholder(text, name),
        }
    }

    fn shape(&self) -> Option<(Option<&str>, Option<&str>)> {
        match self {
            CtorSpec::Placeholder { name, .. }
                if matches!(name.as_str(), "address" | "bus_device" | "spi_device") =>
            {
                None
            }
            CtorSpec::Placeholder { name, .. } => Some((Some(name.as_str()), None)),
            CtorSpec::Fixed { text, .. } => Some((None, Some(text.as_str()))),
        }
    }
}

const WRAPPED_HOLES: [&str; 3] = ["bus_device", "spi_device", "address"];

struct ConstructorCtx<'a> {
    tag: &'a str,
    bus: &'a BusDecl,
    pins: &'a [PinDecl],
    attrs: &'a [AttrDef],
    maps: &'a BTreeMap<&'a str, &'a MapDecl>,
}

fn split_call_args(text: &str) -> Option<(String, Vec<String>)> {
    let trimmed = text.trim();
    let mut paren_index = None;
    let mut depth = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for (index, ch) in trimmed.char_indices() {
        match ch {
            '(' if depth == 0 && bracket == 0 && brace == 0 => {
                paren_index = Some(index);
                depth = 1;
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
    }
    let open = paren_index?;
    if depth != 0 || bracket != 0 || brace != 0 {
        return None;
    }
    let path = trimmed[..open].trim().to_string();
    // Find the matching close paren of the call.
    let bytes = trimmed.as_bytes();
    let mut level = 0i32;
    let mut close = None;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => level += 1,
            b')' => {
                level -= 1;
                if level == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let close = close?;
    if !trimmed[close + 1..].trim().is_empty() {
        return None;
    }
    let inner = &trimmed[open + 1..close];
    let mut args = Vec::new();
    let mut start = 0usize;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for (index, ch) in inner.char_indices() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            ',' if paren == 0 && bracket == 0 && brace == 0 => {
                args.push(inner[start..index].trim().to_string());
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        args.push(tail.to_string());
    }
    if args.iter().any(|arg| arg.is_empty()) {
        return None;
    }
    Some((path, args))
}

/// Take one `<...>` generic argument group starting at `i`, returning its text.
fn take_angle_group(chars: &[char], i: &mut usize) -> Option<String> {
    if chars.get(*i) != Some(&'<') {
        return None;
    }
    let start = *i;
    let mut depth = 0i32;
    let mut has_type_letter = false;
    while *i < chars.len() {
        let ch = chars[*i];
        match ch {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    *i += 1;
                    if !has_type_letter {
                        return None;
                    }
                    return Some(chars[start..*i].iter().collect());
                }
                if depth < 0 {
                    return None;
                }
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                if !c.is_ascii_digit() {
                    has_type_letter = true;
                }
            }
            ':' | ',' | ' ' | '\'' | '&' | '*' | '[' | ']' => {}
            _ => return None,
        }
        *i += 1;
    }
    None
}

/// Check a constructor path: plain identifiers, with optional turbofish or
/// generic argument groups (`Type::<Model>::new`, `Type<Model>::new`).
fn path_text(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0usize;
    let mut segments: Vec<String> = Vec::new();
    loop {
        let start = i;
        if i >= chars.len() || !(chars[i].is_ascii_alphabetic() || chars[i] == '_') {
            return None;
        }
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        let mut segment: String = chars[start..i].iter().collect();
        if i < chars.len() && chars[i] == '<' {
            let group = take_angle_group(&chars, &mut i)?;
            segment.push_str(&group);
        }
        segments.push(segment);
        if i == chars.len() {
            break;
        }
        if chars[i] == ':' && i + 1 < chars.len() && chars[i + 1] == ':' {
            i += 2;
            if i < chars.len() && chars[i] == '<' {
                let group = take_angle_group(&chars, &mut i)?;
                segments.push(group);
                if i == chars.len() {
                    break;
                }
                if !(chars[i] == ':' && i + 1 < chars.len() && chars[i + 1] == ':') {
                    return None;
                }
                i += 2;
            }
            continue;
        }
        return None;
    }
    Some(segments.join("::"))
}

/// Split the inside of a struct literal (`field: value, ..`) into its fields.
///
/// Braces stay balanced so a `{hole}` inside a value is not split on.
fn split_literal_fields(inner: &str) -> Option<Vec<(String, String)>> {
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let mut angle = 0i32;
    for (index, ch) in inner.char_indices() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            '<' => angle += 1,
            '>' => angle -= 1,
            ',' if paren == 0 && bracket == 0 && brace == 0 && angle <= 0 => {
                parts.push(inner[start..index].to_string());
                start = index + 1;
            }
            _ => {}
        }
        if paren < 0 || bracket < 0 || brace < 0 || angle < -1 {
            return None;
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    if paren != 0 || bracket != 0 || brace != 0 || angle > 0 {
        return None;
    }
    let mut fields = Vec::new();
    for part in parts {
        if part.trim().is_empty() {
            return None;
        }
        let (name, value) = part.split_once(':')?;
        let name = name.trim();
        if name.is_empty()
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || name.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        fields.push((name.to_string(), value.to_string()));
    }
    Some(fields)
}

fn parse_constructor(
    text: &str,
    span: Range<usize>,
    ctx: &ConstructorCtx<'_>,
    errors: &mut Vec<SchemaError>,
) -> Option<(String, Vec<CtorSpec>, bool)> {
    let busless = ctx.bus.binding == BusBinding::Busless;
    let mut allowed: Vec<String> = if busless {
        Vec::new()
    } else {
        vec!["bus_device".to_string()]
    };
    match ctx.bus.binding {
        BusBinding::Address => allowed.push("address".to_string()),
        BusBinding::SpiConfig => {
            allowed.extend(["cs_pin".to_string(), "spi_device".to_string()]);
        }
        _ => {}
    }
    allowed.extend(ctx.attrs.iter().map(|attr| attr.name.clone()));
    for pin in ctx.pins {
        allowed.push(pin.name.clone());
        allowed.push(template::pin_alias(&pin.name));
    }
    let raw_trimmed = text.trim();
    let literal_open = raw_trimmed.find('{').filter(|_| raw_trimmed.ends_with('}'));
    let (new, raw_args, field_names, is_literal) = if let Some(open) = literal_open {
        let raw_path = raw_trimmed[..open].trim();
        let inner = &raw_trimmed[open + 1..raw_trimmed.len() - 1];
        let Some(fields) = split_literal_fields(inner) else {
            errors.push(err(
                span.clone(),
                "the constructor is not a Rust struct literal",
                "write `literal \"Type { field: {hole} }\"`",
            ));
            return None;
        };
        let Some(new) = path_text(raw_path) else {
            errors.push(err(
                span.clone(),
                "the constructor path must be plain identifiers",
                "write `literal \"crate::Type { field: {hole} }\"`",
            ));
            return None;
        };
        let mut names = Vec::new();
        let mut values = Vec::new();
        for (name, raw_value) in fields {
            template::validate_placeholders(&raw_value, &allowed, span.clone(), "literal", errors);
            let (substituted, _) = match template::substitute(&raw_value) {
                Ok(result) => result,
                Err((message, label)) => {
                    errors.push(err(span.clone(), message, label));
                    return None;
                }
            };
            if !expression_shape_ok(&substituted) {
                errors.push(err(
                    span.clone(),
                    "the constructor is not a Rust expression",
                    "write a Rust expression",
                ));
                return None;
            }
            names.push(name);
            values.push(substituted);
        }
        (new, values, names, true)
    } else {
        template::validate_placeholders(text, &allowed, span.clone(), "constructor", errors);
        let substituted = match template::substitute(text) {
            Ok((text, _)) => text,
            Err((message, label)) => {
                errors.push(err(span, message, label));
                return None;
            }
        };
        if !expression_shape_ok(&substituted) {
            errors.push(err(
                span.clone(),
                "the constructor is not a Rust expression",
                "write `Type::new({bus_device}, ..)`",
            ));
            return None;
        }
        let trimmed_ctor = substituted.trim();
        {
            let Some((path, raw_args)) = split_call_args(&substituted) else {
                // Distinguish "not a call" from a broken expression.
                if !trimmed_ctor.contains('(') {
                    errors.push(err(
                        span,
                        "the constructor must be a call",
                        "write `Type::new({bus_device}, ..)`",
                    ));
                } else {
                    errors.push(err(
                        span,
                        "the constructor is not a Rust expression",
                        "write `Type::new({bus_device}, ..)`",
                    ));
                }
                return None;
            };
            let path_trimmed = path.trim();
            if path_trimmed.is_empty() {
                errors.push(err(
                    span,
                    "the constructor must be a call",
                    "write `Type::new({bus_device}, ..)`",
                ));
                return None;
            }
            let Some(new) = path_text(path_trimmed) else {
                if path_trimmed.split("::").any(|segment| {
                    segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && !segment.is_empty()
                }) {
                    errors.push(err(
                        span,
                        "the constructor path must be plain identifiers",
                        "write `crate::Type::new`",
                    ));
                } else {
                    errors.push(err(
                        span,
                        "the constructor must name a path",
                        "write `Type::new({bus_device}, ..)`",
                    ));
                }
                return None;
            };
            (new, raw_args, Vec::new(), false)
        }
    };

    let mut args: Vec<CtorSpec> = Vec::new();
    for argument in &raw_args {
        let argument = argument.trim();
        let placeholder = template::placeholder_of(argument);
        let Some(placeholder) = placeholder else {
            if !expression_shape_ok(argument) {
                errors.push(err(
                    span.clone(),
                    "the constructor is not a Rust expression",
                    "write a Rust expression",
                ));
                return None;
            }
            let holes = template::sentinels(argument);
            if let Some(unknown) = holes
                .iter()
                .find(|hole| !WRAPPED_HOLES.contains(&hole.as_str()))
            {
                errors.push(err(
                    span.clone(),
                    format!("`{{{unknown}}}` must be an argument of its own"),
                    "only `{bus_device}`, `{spi_device}` and `{address}` may sit inside an expression",
                ));
                continue;
            }
            let buses = holes
                .iter()
                .filter(|hole| matches!(hole.as_str(), "bus_device" | "spi_device"))
                .count();
            if buses > 1 {
                errors.push(err(
                    span.clone(),
                    "the constructor takes the bus twice",
                    "write `{bus_device}` once: one bus wrapper per argument",
                ));
                continue;
            }
            args.push(CtorSpec::Fixed {
                text: template::template_text(argument, holes),
                span: span.clone(),
            });
            continue;
        };
        let resolved = resolve_pin(ctx.pins, &placeholder)
            .map(str::to_string)
            .unwrap_or_else(|| placeholder.clone());
        if args.iter().any(|known| known.uses(&resolved)) {
            errors.push(err(
                span.clone(),
                format!("`{{{placeholder}}}` appears twice in the constructor"),
                "each constructor argument is filled once",
            ));
        }
        if placeholder == "address"
            && !matches!(ctx.bus.address, AddressNeed::Any | AddressNeed::Fixed(_))
        {
            errors.push(err(
                span.clone(),
                format!(
                    "`{}` has no I2C address but its constructor takes `{{address}}`",
                    ctx.tag
                ),
                "add an `address` to `bus \"i2c\"` or drop the argument",
            ));
        }
        if placeholder == "cs_pin" && ctx.bus.binding != BusBinding::SpiConfig {
            errors.push(err(
                span.clone(),
                "`{cs_pin}` is an SPI chip-select argument",
                "use `{bus_device}` on an I2C bus",
            ));
        }
        if placeholder == "cs_pin" && ctx.bus.cs_less {
            errors.push(err(
                span.clone(),
                "`{cs_pin}` needs a chip select, but the bus declares `cs_via \"none\"`",
                "drop `{cs_pin}`: this bus has no chip-select line",
            ));
        }
        if !ctx.maps.contains_key(resolved.as_str())
            && !ctx.pins.iter().any(|pin| pin.name == resolved)
            && !matches!(
                placeholder.as_str(),
                "bus_device" | "spi_device" | "cs_pin" | "address"
            )
            && ctx.attrs.iter().any(|attr| attr.name == resolved)
        {
            errors.push(err(
                span.clone(),
                format!("`{{{placeholder}}}` has no `map` in `codegen`"),
                format!("add `map \"{placeholder}\" {{ .. }}`"),
            ));
        }
        args.push(CtorSpec::Placeholder {
            name: resolved,
            span: span.clone(),
        });
    }
    if is_literal {
        let template = format!(
            "{new} {{ {} }}",
            field_names
                .iter()
                .enumerate()
                .map(|(index, name)| format!("{name}: __espforge_arg_{index}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let checked = if busless {
            true
        } else {
            let buses = args
                .iter()
                .filter(|spec| spec.uses("bus_device") || spec.uses("spi_device"))
                .count();
            if buses == 0 {
                errors.push(err(
                    span,
                    format!("`{}` constructor does not take the bus", ctx.tag),
                    "write `{bus_device}` once, on its own or inside a wrapper",
                ));
            } else if buses > 1 {
                errors.push(err(
                    span,
                    "the constructor takes the bus twice",
                    "write `{bus_device}` once: one bus argument or one wrapper",
                ));
            }
            buses == 1
        };
        let _ = checked;
        return Some((template, args, true));
    }
    if busless {
        return Some((new, args, false));
    }
    let buses = args
        .iter()
        .filter(|spec| spec.uses("bus_device") || spec.uses("spi_device"))
        .count();
    if buses == 0 {
        errors.push(err(
            span,
            format!("`{}` constructor does not take the bus", ctx.tag),
            "write `{bus_device}` once, on its own or inside a wrapper",
        ));
    } else if buses > 1 {
        errors.push(err(
            span,
            "the constructor takes the bus twice",
            "write `{bus_device}` once: one bus argument or one wrapper",
        ));
    }
    Some((new, args, false))
}

fn expression_shape_ok(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
        if paren < 0 || bracket < 0 || brace < 0 {
            return false;
        }
    }
    if paren != 0 || bracket != 0 || brace != 0 {
        return false;
    }
    if matches!(
        trimmed.chars().last(),
        Some('+' | '-' | '*' | '/' | '%' | '=' | '|' | '.' | ',' | ':')
    ) {
        return false;
    }
    !trimmed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| matches!(word, "fn" | "struct" | "impl" | "let"))
}

fn resolve_pin<'a>(pins: &'a [PinDecl], placeholder: &str) -> Option<&'a str> {
    pins.iter()
        .map(|pin| pin.name.as_str())
        .find(|name| *name == placeholder || template::pin_alias(name) == placeholder)
}

fn pin_template(
    direction: super::schema::PinDirection,
    level: Level,
    pull: Pull,
    irq: bool,
) -> String {
    if irq {
        return format!(
            "espforge_runtime::IrqPin::new(GPIO{{n}}, espforge_runtime::Pull::{})",
            pull.word()
        );
    }
    match direction {
        super::schema::PinDirection::Output => format!(
            "espforge_runtime::output_pin(GPIO{{n}}, espforge_runtime::Level::{})",
            level.word()
        ),
        super::schema::PinDirection::Input => format!(
            "espforge_runtime::input_pin(GPIO{{n}}, espforge_runtime::Pull::{})",
            pull.word()
        ),
        super::schema::PinDirection::Bidirectional => format!(
            "espforge_runtime::Bidirectional::new(GPIO{{n}}, espforge_runtime::Pull::{})",
            pull.word()
        ),
        super::schema::PinDirection::OpenDrain => format!(
            "espforge_runtime::OpenDrainPin::new(GPIO{{n}}, espforge_runtime::Level::{}, espforge_runtime::Pull::{})",
            level.word(),
            pull.word()
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_recipe(
    tag: &str,
    bus: &BusDecl,
    pins: &[PinDecl],
    attrs: &[AttrDef],
    codegen: &CodegenDecl,
    dependencies: &[Dependency],
    parts: &[RecipePart],
    errors: &mut Vec<SchemaError>,
) -> Option<DriverRecipe> {
    if codegen.blocking.is_none() && codegen.asynchronous.is_none() {
        errors.push(err(
            codegen.span.clone(),
            format!("`codegen` in `{tag}` declares no runtime"),
            "add `runtime \"blocking\" { .. }` or `runtime \"async\" { .. }`",
        ));
        return None;
    }
    if codegen.passthrough {
        if bus.binding != BusBinding::Rmt {
            errors.push(err(
                codegen.span.clone(),
                format!("`passthrough` in `{tag}` needs a `bus \"rmt\"`"),
                "use `passthrough #true` only for a raw bus endpoint",
            ));
            return None;
        }
        let primary = codegen
            .blocking
            .as_ref()
            .or(codegen.asynchronous.as_ref())?;
        let (ty, ty_span) = primary.ty.clone()?;
        template::validate_type_template(&ty, "type", ty_span.clone(), errors);
        template::validate_placeholders::<String>(&ty, &[], ty_span, "type", errors);
        let (runtimes, async_mode) = match (&codegen.blocking, &codegen.asynchronous) {
            (Some(_), Some(runtime)) => {
                let (async_ty, async_span) = runtime.ty.clone()?;
                template::validate_type_template(&async_ty, "type", async_span.clone(), errors);
                template::validate_placeholders::<String>(
                    &async_ty,
                    &[],
                    async_span,
                    "type",
                    errors,
                );
                (
                    Runtimes {
                        blocking: true,
                        asynchronous: true,
                    },
                    AsyncMode {
                        ty: Some(async_ty),
                        new: None,
                        literal: false,
                        feature: runtime.feature.clone(),
                        endpoint: runtime.endpoint.clone(),
                        steps: Vec::new(),
                        awaits: runtime.awaits.unwrap_or(true),
                    },
                )
            }
            (Some(_), None) => (Runtimes::blocking(), AsyncMode::default()),
            (None, Some(runtime)) => {
                let (async_ty, async_span) = runtime.ty.clone()?;
                template::validate_type_template(&async_ty, "type", async_span.clone(), errors);
                template::validate_placeholders::<String>(
                    &async_ty,
                    &[],
                    async_span,
                    "type",
                    errors,
                );
                (
                    Runtimes {
                        blocking: false,
                        asynchronous: true,
                    },
                    AsyncMode {
                        ty: Some(async_ty),
                        new: None,
                        literal: false,
                        feature: runtime.feature.clone(),
                        endpoint: runtime.endpoint.clone(),
                        steps: Vec::new(),
                        awaits: runtime.awaits.unwrap_or(true),
                    },
                )
            }
            (None, None) => return None,
        };
        return Some(DriverRecipe {
            bus: bus.kind.clone(),
            rmt: bus.rmt,
            pool: bus.pool.clone(),
            feature: codegen.feature.clone().unwrap_or_default(),
            kind: "device".into(),
            ty,
            new: "core::convert::identity".into(),
            literal: false,
            fallible: false,
            deps: Vec::new(),
            args: Vec::new(),
            steps: Vec::new(),
            parts: parts.to_vec(),
            runtimes,
            async_mode,
            endpoint: codegen
                .blocking
                .as_ref()
                .and_then(|runtime| runtime.endpoint.clone())
                .or_else(|| {
                    codegen
                        .asynchronous
                        .as_ref()
                        .and_then(|runtime| runtime.endpoint.clone())
                }),
            spi_config: false,
            cs_less: bus.cs_less,
            cs_polarity: bus.cs_polarity,
            address: bus.address,
            address_default: bus.address_default,
            address_allowed: bus.address_allowed,
            address_map: None,
            dependencies: Vec::new(),
            transports: Vec::new(),
            passthrough: true,
            span: codegen.span.clone(),
        });
    }
    if codegen.feature.is_none() && dependencies.is_empty() {
        errors.push(err(
            codegen.span.clone(),
            format!("`{tag}` names no crate"),
            "write `codegen { feature \"..\" }` or a `dependency` block",
        ));
    }
    if !codegen.fallible && codegen.feature.is_some() {
        errors.push(err(
            codegen.span.clone(),
            "`fallible #false` needs a crate that returns the device directly",
            "drop `feature \"..\"` or the flag",
        ));
    }
    let mut address_map: Option<Vec<(u8, String)>> = None;
    if let Some(map) = codegen.maps.iter().find(|map| map.name == "address") {
        match bus.address {
            AddressNeed::None => errors.push(err(
                map.span.clone(),
                format!("`map \"address\"` in `{tag}` names no I2C address"),
                "add an `address` to `bus \"i2c\"`, or drop the map",
            )),
            _ => {
                let required: Vec<u8> = match bus.address {
                    AddressNeed::Fixed(fixed) => vec![fixed],
                    _ => match bus.address_allowed {
                        Some((low, high)) => (low..=high).collect(),
                        None => {
                            errors.push(err(
                                map.span.clone(),
                                format!("`map \"address\"` in `{tag}` has no address range"),
                                "declare `address allowed=\"0x..=0x..\"` so the map can be complete",
                            ));
                            Vec::new()
                        }
                    },
                };
                let mut entries: Vec<(u8, String)> = Vec::new();
                for (spelling, value) in &map.entries {
                    let Some(address) = super::kdl_read::hex_byte(spelling) else {
                        errors.push(err(
                            map.span.clone(),
                            format!("`{spelling}` is not an I2C address"),
                            "write the address the element declares, for example `\"0x20\"`",
                        ));
                        continue;
                    };
                    if !required.contains(&address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`0x{address:02X}` is not an address of `{tag}`"),
                            match bus.address_allowed {
                                Some((low, high)) => {
                                    format!("addresses: 0x{low:02X}..=0x{high:02X}")
                                }
                                None => format!("the part is fixed at 0x{address:02X}"),
                            },
                        ));
                        continue;
                    }
                    if entries.iter().any(|(known, _)| *known == address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`0x{address:02X}` is mapped twice"),
                            "write each address once, in hex or decimal",
                        ));
                        continue;
                    }
                    let MapValue::Expr(text) = value else {
                        errors.push(err(
                            map.span.clone(),
                            format!("`map \"address\"` entry `{spelling}` is a type"),
                            "an address fills a value: write `expr \"..\"`",
                        ));
                        continue;
                    };
                    template::validate_expr_template(text, "expr", map.span.clone(), errors);
                    entries.push((address, text.clone()));
                }
                for address in required {
                    if !entries.iter().any(|(known, _)| *known == address) {
                        errors.push(err(
                            map.span.clone(),
                            format!("`map \"address\"` has no entry for `0x{address:02X}`"),
                            "every address the driver allows needs an entry",
                        ));
                    }
                }
                address_map = Some(entries);
            }
        }
    }
    let maps: BTreeMap<&str, &MapDecl> = codegen
        .maps
        .iter()
        .filter(|map| map.name != "address")
        .map(|map| (map.name.as_str(), map))
        .collect();
    for map in codegen.maps.iter().filter(|map| map.name != "address") {
        let Some(attr) = attrs.iter().find(|attr| attr.name == map.name) else {
            errors.push(err(
                map.span.clone(),
                format!("`map` names no attribute `{tag}.{}`", map.name),
                "a map fills one of the driver's `attr`s",
            ));
            continue;
        };
        let spellings: Vec<String> = match &attr.kind {
            AttrKind::Choice(choices) => choices.clone(),
            AttrKind::Bool => vec!["true".into(), "false".into()],
            other => {
                errors.push(err(
                    map.span.clone(),
                    format!("`{tag}.{}` is `{}`", map.name, other.display()),
                    "a map fills a `choice` or `bool` attribute",
                ));
                continue;
            }
        };
        for spelling in &spellings {
            if !map.entries.iter().any(|(known, _)| known == spelling) {
                errors.push(err(
                    map.span.clone(),
                    format!("`map \"{}\"` has no entry for `{spelling}`", map.name),
                    "every value the attribute allows needs an entry",
                ));
            }
        }
        for (spelling, value) in &map.entries {
            if !spellings.contains(spelling) {
                errors.push(err(
                    map.span.clone(),
                    format!("`{spelling}` is not a value of `{tag}.{}`", map.name),
                    format!("choices: {}", spellings.join(", ")),
                ));
            }
            match value {
                MapValue::Type(text) => {
                    template::validate_type_template(text, "type", map.span.clone(), errors)
                }
                MapValue::Expr(text) => {
                    template::validate_expr_template(text, "expr", map.span.clone(), errors)
                }
            }
        }
    }
    let primary = codegen
        .blocking
        .as_ref()
        .or(codegen.asynchronous.as_ref())?;
    let (ty, ty_span) = primary.ty.clone()?;
    let (constructor, ctor_span) = primary
        .constructor
        .clone()
        .or_else(|| primary.literal.clone())?;
    let type_names: Vec<&str> = maps.keys().copied().collect();
    template::validate_type_template(&ty, "type", ty_span.clone(), errors);
    template::validate_placeholders(&ty, &type_names, ty_span.clone(), "type", errors);
    let (new, ctor_args, literal) = parse_constructor(
        &constructor,
        ctor_span.clone(),
        &ConstructorCtx {
            tag,
            bus,
            pins,
            attrs,
            maps: &maps,
        },
        errors,
    )?;
    let address_at = ctor_args.iter().position(|spec| spec.uses("address"));
    match (bus.address, address_at.is_some()) {
        (AddressNeed::Any, false) => errors.push(err(
            ctor_span.clone(),
            format!("`{tag}` declares an address but its constructor does not take it"),
            "add `{address}` to the constructor",
        )),
        (AddressNeed::Fixed(_), _) => {}
        (AddressNeed::None, true) => errors.push(err(
            ctor_span.clone(),
            format!("`{tag}` has no I2C address but its constructor takes `{{address}}`"),
            "add an `address` to `bus \"i2c\"` or drop the argument",
        )),
        _ => {}
    }
    if address_map.is_some() && address_at.is_none() {
        errors.push(err(
            ctor_span.clone(),
            format!("`map \"address\"` in `{tag}` is not used"),
            "the constructor takes no `{address}`, so nothing reads the map",
        ));
    }
    let mut args: Vec<CtorArg> = Vec::new();
    let mut used_pins: Vec<&str> = Vec::new();
    for spec in ctor_args {
        let (name, at) = match spec {
            CtorSpec::Placeholder { name, .. }
                if matches!(name.as_str(), "bus_device" | "spi_device") =>
            {
                args.push(CtorArg::Bus);
                continue;
            }
            CtorSpec::Placeholder { name, .. } if name == "address" => {
                args.push(CtorArg::Address);
                continue;
            }
            CtorSpec::Fixed { text, span } => {
                args.push(CtorArg::Fixed { text, span });
                continue;
            }
            CtorSpec::Placeholder { name, span } => (name, span),
        };
        if let Some(pin) = pins.iter().find(|pin| pin.name == name) {
            used_pins.push(&pin.name);
            args.push(CtorArg::Slot(DeviceArg {
                name: pin.name.clone(),
                map: None,
                pin: Some(pin_template(pin.direction, pin.level, pin.pull, pin.irq)),
                direction: pin.direction,
                open_drain: matches!(pin.direction, super::schema::PinDirection::OpenDrain),
                irq: pin.irq,
                level: Some(pin.level.word()),
                pull: Some(pin.pull.word()),
                span: at,
            }));
            continue;
        }
        if name == "cs_pin" {
            continue;
        }
        let Some(map) = maps.get(name.as_str()) else {
            errors.push(err(
                at.clone(),
                format!("`{{{name}}}` is not a mapped attribute or a declared pin"),
                "declare it with `attr`/`map` or `pin`, or drop it from the constructor",
            ));
            continue;
        };
        let entries = map
            .entries
            .iter()
            .map(|(spelling, value)| {
                let text = match value {
                    MapValue::Type(text) | MapValue::Expr(text) => text.clone(),
                };
                (spelling.clone(), text)
            })
            .collect();
        args.push(CtorArg::Slot(DeviceArg {
            name: map.name.clone(),
            map: Some(entries),
            pin: None,
            direction: super::schema::PinDirection::Output,
            open_drain: false,
            irq: false,
            level: None,
            pull: None,
            span: at,
        }));
    }
    for pin in pins {
        if used_pins.contains(&pin.name.as_str()) || part_uses_pin(parts, &pin.name) {
            continue;
        }
        errors.push(err(
            pin.span.clone(),
            format!("`pin \"{}\"` is not a constructor argument", pin.name),
            format!(
                "add `{{{}}}` to the constructor, or map it in a `compose` block",
                pin.name
            ),
        ));
    }
    let steps = parse_steps(codegen.blocking.as_ref(), &args, errors);
    let async_steps = parse_steps(codegen.asynchronous.as_ref(), &args, errors);
    let (runtimes, mut async_mode) = match (&codegen.blocking, &codegen.asynchronous) {
        (Some(_), Some(runtime)) => {
            let (async_ty, async_span) = runtime.ty.clone()?;
            template::validate_type_template(&async_ty, "type", async_span.clone(), errors);
            template::validate_placeholders(
                &async_ty,
                &type_names,
                async_span.clone(),
                "type",
                errors,
            );
            let async_spec = runtime
                .constructor
                .clone()
                .or_else(|| runtime.literal.clone());
            let (async_new, async_args, async_literal) = async_spec.and_then(|(ctor, span)| {
                parse_constructor(
                    &ctor,
                    span,
                    &ConstructorCtx {
                        tag,
                        bus,
                        pins,
                        attrs,
                        maps: &maps,
                    },
                    errors,
                )
            })?;
            let async_shapes: Vec<_> = async_args.iter().filter_map(CtorSpec::shape).collect();
            let blocking_shapes: Vec<_> = args.iter().filter_map(CtorArg::shape).collect();
            if blocking_shapes != async_shapes {
                errors.push(err(
                    runtime.span.clone(),
                    format!("the async constructor of `{tag}` takes different arguments"),
                    "both constructors must take the same bus, pins, slots and fixed values",
                ));
            }
            (
                Runtimes {
                    blocking: true,
                    asynchronous: true,
                },
                AsyncMode {
                    ty: Some(async_ty),
                    new: Some(async_new),
                    literal: async_literal,
                    feature: runtime.feature.clone(),
                    endpoint: runtime.endpoint.clone(),
                    steps: Vec::new(),
                    awaits: runtime.awaits.unwrap_or(true),
                },
            )
        }
        (Some(_), None) => (Runtimes::blocking(), AsyncMode::default()),
        (None, Some(runtime)) => {
            let (async_ty, async_span) = runtime.ty.clone()?;
            template::validate_type_template(&async_ty, "type", async_span.clone(), errors);
            template::validate_placeholders(
                &async_ty,
                &type_names,
                async_span.clone(),
                "type",
                errors,
            );
            (
                Runtimes {
                    blocking: false,
                    asynchronous: true,
                },
                AsyncMode {
                    ty: Some(async_ty),
                    new: Some(new.clone()),
                    literal,
                    feature: runtime.feature.clone(),
                    endpoint: runtime.endpoint.clone(),
                    steps: Vec::new(),
                    awaits: runtime.awaits.unwrap_or(true),
                },
            )
        }
        (None, None) => return None,
    };
    async_mode.steps = async_steps;
    Some(DriverRecipe {
        bus: bus.kind.clone(),
        rmt: bus.rmt,
        pool: bus.pool.clone(),
        feature: codegen.feature.clone().unwrap_or_default(),
        kind: "device".into(),
        ty,
        new,
        literal,
        fallible: codegen.fallible,
        deps: dependencies
            .iter()
            .map(|dependency| dependency.package.clone())
            .collect(),
        args,
        steps,
        parts: parts.to_vec(),
        runtimes,
        async_mode,
        endpoint: codegen
            .blocking
            .as_ref()
            .and_then(|runtime| runtime.endpoint.clone())
            .or_else(|| {
                codegen
                    .asynchronous
                    .as_ref()
                    .and_then(|runtime| runtime.endpoint.clone())
            }),
        spi_config: bus.spi_config,
        cs_less: bus.cs_less,
        cs_polarity: bus.cs_polarity,
        address: bus.address,
        address_default: bus.address_default,
        address_allowed: bus.address_allowed,
        address_map,
        dependencies: Vec::new(),
        transports: Vec::new(),
        passthrough: false,
        span: codegen.span.clone(),
    })
}
