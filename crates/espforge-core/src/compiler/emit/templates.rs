//! Reading the sealed board and rendering catalogue templates.

use std::collections::BTreeSet;

use crate::consts::{PinLevel, PinPull};
use crate::ids::StrId;
use crate::pins::{Direction as PinDir, PinLine};
use crate::driver_parse::{AddressNeed, CtorArg, DriverRecipe, Step as RecipeStep};
use crate::schema::{Codegen, CodegenMode, CodegenRuntime, Element};
use crate::template::{self, HoleStyle, Piece, SENTINEL};
use crate::compiler::board::{Binding, Node, ResolvedBoard, Scalar};

use super::EmitError;

pub type EmitResult<T> = Result<T, EmitError>;

/// An internal emission bug: a lowered board and a schema that disagree.
pub fn bug(message: impl Into<String>) -> EmitError {
    EmitError::internal(message)
}

/// Resolve a string id against the board's table.
pub fn board_text(board: &ResolvedBoard, id: StrId) -> &str {
    board.text(id).unwrap_or("")
}

/// The textual rendering of a scalar, as template holes use it.
pub fn scalar_text(board: &ResolvedBoard, value: &Scalar) -> Option<String> {
    match value {
        Scalar::Int(number) => Some(number.to_string()),
        Scalar::Text(id) | Scalar::Enum(id) => board.text(*id).map(str::to_string),
        Scalar::Flag(flag) => Some(flag.to_string()),
    }
}

/// One node parameter, by name.
pub fn node_param(board: &ResolvedBoard, node: &Node, name: &str) -> Option<Scalar> {
    node.params(board)
        .iter()
        .find(|param| board.text(param.key) == Some(name))
        .map(|param| param.value)
}

pub fn node_param_text(board: &ResolvedBoard, node: &Node, name: &str) -> Option<String> {
    let value = node_param(board, node, name)?;
    scalar_text(board, &value)
}

pub fn node_param_number(board: &ResolvedBoard, node: &Node, name: &str) -> Option<u32> {
    match node_param(board, node, name) {
        Some(Scalar::Int(value)) => Some(value as u32),
        Some(Scalar::Text(id)) | Some(Scalar::Enum(id)) => {
            board.text(id).and_then(|text| text.parse::<u32>().ok())
        }
        _ => None,
    }
}

pub fn node_param_flag(board: &ResolvedBoard, node: &Node, name: &str) -> bool {
    match node_param(board, node, name) {
        Some(Scalar::Flag(flag)) => flag,
        Some(Scalar::Text(id)) => board.text(id) == Some("true"),
        Some(Scalar::Enum(id)) => board.text(id) == Some("true"),
        _ => false,
    }
}

/// A binding parameter by name.
pub fn binding_param(board: &ResolvedBoard, binding: &Binding, name: &str) -> Option<Scalar> {
    binding
        .params(board)
        .iter()
        .find(|param| board.text(param.key) == Some(name))
        .map(|param| param.value)
}

pub fn binding_param_text(board: &ResolvedBoard, binding: &Binding, name: &str) -> Option<String> {
    let value = binding_param(board, binding, name)?;
    scalar_text(board, &value)
}

/// A binding's pin line under `role`.
pub fn binding_pin<'a>(
    board: &'a ResolvedBoard,
    binding: &Binding,
    role: &str,
) -> Option<&'a PinLine> {
    binding
        .pins(board)
        .iter()
        .find(|entry| board.text(entry.role) == Some(role))
        .map(|entry| &entry.line)
}

/// A binding's slot choice under `name`.
pub fn binding_slot(board: &ResolvedBoard, binding: &Binding, name: &str) -> Option<u8> {
    binding
        .slots(board)
        .iter()
        .find(|slot| board.text(slot.name) == Some(name))
        .map(|slot| slot.slot)
}

/// A node's pin line under `role`.
pub fn node_pin<'a>(board: &'a ResolvedBoard, node: &Node, role: &str) -> Option<&'a PinLine> {
    node.pins(board)
        .iter()
        .find(|entry| board.text(entry.role) == Some(role))
        .map(|entry| &entry.line)
}

/// Whether a node is a hardware peripheral (`gpio`, `wifi` or a cable class).
pub fn is_peripheral(board: &ResolvedBoard, node: &Node) -> bool {
    crate::compiler::board::is_peripheral(board, node)
}

/// Whether a node is a device (`pig` recipe or a driver).
pub fn is_device(board: &ResolvedBoard, node: &Node) -> bool {
    crate::compiler::board::is_device(board, node)
}

/// Whether a node is a service.
pub fn is_service(board: &ResolvedBoard, node: &Node) -> bool {
    crate::compiler::board::is_service(board, node)
}

/// Whether a node is a resource with codegen templates.
pub fn is_resource(board: &ResolvedBoard, node: &Node) -> bool {
    crate::compiler::board::is_resource(board, node)
}

/// The encoded execution mode of a node.
pub fn node_exec_mode(board: &ResolvedBoard, node: &Node) -> EmitResult<bool> {
    match crate::compiler::board::node_param_text(board, node, "exec_mode").as_deref() {
        Some("async") => Ok(true),
        Some("blocking") => Ok(false),
        other => Err(bug(format!(
            "`<{}>` records exec_mode `{}`",
            board_text(board, node.tag),
            other.unwrap_or("<missing>")
        ))),
    }
}

/// The catalogue `codegen` block on an element.
pub fn codegen_for(element: &Element) -> Option<&Codegen> {
    element.peripheral.as_ref()?.codegen.as_ref()
}

/// The runtime codegen block selected by mode.
pub fn codegen_runtime(element: &Element, asynchronous: bool) -> EmitResult<&CodegenRuntime> {
    let codegen = codegen_for(element).ok_or_else(|| {
        bug(format!(
            "`<{}>` declares no `codegen` templates to emit from",
            element.tag
        ))
    })?;
    let wanted = if asynchronous {
        CodegenMode::Async
    } else {
        CodegenMode::Blocking
    };
    codegen
        .runtimes
        .iter()
        .find(|runtime| runtime.mode == wanted)
        .ok_or_else(|| {
            bug(format!(
                "`<{}>` has no `{}` codegen block",
                element.tag,
                wanted.word()
            ))
        })
}

/// Select the recipe for a transport capability.
pub fn recipe_of<'a>(element: &'a Element, class: Option<&str>) -> Option<&'a DriverRecipe> {
    let wanted = class.unwrap_or("none");
    let recipe = element.driver.as_ref()?;
    recipe
        .transports
        .iter()
        .find(|known| known.bus == wanted)
        .or(Some(recipe).filter(|known| known.bus == wanted))
}

/// Find a node by id text.
pub fn node_by_id<'a>(board: &'a ResolvedBoard, id: &str) -> Option<&'a Node> {
    board
        .nodes
        .iter()
        .find(|node| board_text(board, node.id) == id)
}

/// The text of an element attribute default.
pub fn default_of(element: &Element, name: &str) -> String {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .and_then(|attr| attr.default.clone())
        .unwrap_or_default()
}

/// Whether an attribute is required.
pub fn required(element: &Element, name: &str) -> bool {
    element
        .attrs
        .iter()
        .find(|attr| attr.name == name)
        .is_some_and(|attr| attr.required)
}

/// A spelling for one attribute of a node: the sealed value, else the default.
pub fn spelling(board: &ResolvedBoard, element: &Element, node: &Node, name: &str) -> String {
    match node_param(board, node, name) {
        Some(value) => scalar_text(board, &value).unwrap_or_else(|| default_of(element, name)),
        None => default_of(element, name),
    }
}

/// Fill a driver-style template (`{name}` holes) from a lookup.
pub fn fill_driver(text: &str, lookup: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for piece in template::pieces(text, HoleStyle::DRIVER) {
        match piece {
            Piece::Literal(literal) => out.push_str(&literal),
            Piece::Hole(name) => out.push_str(&lookup(&name)?),
            Piece::Unclosed(_) | Piece::Unmatched => return None,
        }
    }
    Some(out)
}

/// Fill a catalogue template (`{{`/`}}` literal braces and `{name}` holes).
pub fn fill_catalogue(
    text: &str,
    lookup: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for piece in template::pieces(text, HoleStyle::PERIPHERAL) {
        match piece {
            Piece::Literal(literal) => out.push_str(&literal),
            Piece::Hole(name) => out.push_str(&lookup(&name)?),
            Piece::Unclosed(_) | Piece::Unmatched => return None,
        }
    }
    Some(out)
}

/// Replace `__espforge_<name>` sentinels in a generated expression.
pub fn substitute_sentinels(
    text: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> EmitResult<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find(SENTINEL) {
        out.push_str(&rest[..position]);
        let after = &rest[position + SENTINEL.len()..];
        let end = after
            .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .unwrap_or(after.len());
        let name = &after[..end];
        let value = lookup(name).ok_or_else(|| {
            bug(format!(
                "the template placeholder `{{{name}}}` has no value"
            ))
        })?;
        out.push_str(&value);
        rest = &after[end..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A `Peripherals` field named by a catalogue template.
fn claimed(name: &str, claims: &mut BTreeSet<String>) -> String {
    claims.insert(name.to_string());
    name.to_string()
}

/// Render one catalogue template against a resource.
pub fn render_catalogue(
    board: &ResolvedBoard,
    resource: &Node,
    binding: Option<&Binding>,
    template: &str,
    claims: &mut BTreeSet<String>,
) -> Option<String> {
    let tag = board_text(board, resource.tag);
    let element = board.element(tag)?;
    fill_catalogue(template, &mut |hole| {
        catalogue_hole(board, element, resource, binding, hole, claims)
    })
}

fn catalogue_hole(
    board: &ResolvedBoard,
    element: &Element,
    resource: &Node,
    binding: Option<&Binding>,
    hole: &str,
    claims: &mut BTreeSet<String>,
) -> Option<String> {
    let id = board_text(board, resource.id);
    match hole.split_once(':') {
        None => match hole {
            "handle" => Some(format!("{}_bus", rust_ident(id))),
            "storage" => Some(format!("__{}_STORAGE", rust_ident(id).to_uppercase())),
            "name" => Some(rust_ident(id)),
            "peripheral" => {
                node_param_text(board, resource, "peripheral").map(|name| claimed(&name, claims))
            }
            _ => None,
        },
        Some(("pin", name)) => node_pin(board, resource, name)
            .and_then(|line| line.pin())
            .map(|pin| claimed(&format!("GPIO{}", pin.0), claims)),
        Some(("param", name)) => node_param_text(board, resource, name),
        Some(("bind", name)) => binding
            .and_then(|binding| binding_hole(board, element, resource, binding, name, claims)),
        Some(_) => None,
    }
}

fn binding_hole(
    board: &ResolvedBoard,
    element: &Element,
    resource: &Node,
    binding: &Binding,
    name: &str,
    claims: &mut BTreeSet<String>,
) -> Option<String> {
    if let Some(line) = binding_pin(board, binding, name) {
        return line
            .pin()
            .map(|pin| claimed(&format!("GPIO{}", pin.0), claims));
    }
    if let Some(slot) = binding_slot(board, binding, name) {
        return Some(slot.to_string());
    }
    if let Some(token) = binding_param_text(board, binding, name) {
        return Some(match name {
            "cs_idle" | "idle_level" => level_variant(&token)?.to_string(),
            "cs_polarity" => polarity_variant(&token)?.to_string(),
            _ => token,
        });
    }
    let codegen = codegen_for(element)?;
    let from = codegen
        .device
        .iter()
        .find(|value| value.name == name)?
        .from
        .as_deref()?;
    node_param_text(board, resource, from)
}

/// A canonical level token as its runtime variant name.
pub fn level_variant(token: &str) -> Option<&'static str> {
    match token {
        "low" => Some("Low"),
        "high" => Some("High"),
        _ => None,
    }
}

/// A canonical pull token as its runtime variant name.
pub fn pull_variant(token: &str) -> Option<&'static str> {
    match token {
        "none" => Some("None"),
        "up" => Some("Up"),
        "down" => Some("Down"),
        _ => None,
    }
}

/// A canonical CS polarity token as its runtime variant name.
pub fn polarity_variant(token: &str) -> Option<&'static str> {
    match token {
        "active-low" => Some("ActiveLow"),
        "active-high" => Some("ActiveHigh"),
        _ => None,
    }
}

/// Normalize a Rust identifier from an id.
pub fn rust_ident(id: &str) -> String {
    id.replace('-', "_")
}

/// UpperCamelCase for generated type names.
pub fn type_name(id: &str) -> String {
    rust_ident(id)
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase()
                }
                None => String::new(),
            }
        })
        .collect()
}

pub fn factory_name(id: &str) -> String {
    format!("{}Factory", type_name(id))
}

pub fn reserve_type_name(id: &str) -> String {
    format!("Reserved{}", type_name(id))
}

/// The crate name derived from a project name.
pub fn crate_name(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        "espforge_project".to_string()
    } else if slug.starts_with(|character: char| character.is_ascii_digit()) {
        format!("p_{slug}")
    } else {
        slug
    }
}

/// What the emitter needs from a driver recipe for one device.
pub struct ResolvedDriver<'a> {
    pub id: String,
    pub tag: String,
    pub element: &'a Element,
    pub recipe: &'a DriverRecipe,
    pub ty: String,
    pub async_ty: Option<String>,
    pub new: String,
    /// Whether `new` is a struct-literal template (`__espforge_arg_N` holes).
    pub literal: bool,
    pub async_new: Option<String>,
    pub async_literal: bool,
    pub fallible: bool,
    pub external: bool,
    pub passthrough: bool,
    pub args: Vec<RawArg>,
    pub address: Option<String>,
    pub bus_index: Option<usize>,
    pub steps: Vec<ResolvedStep>,
    pub async_steps: Vec<ResolvedStep>,
    pub awaits: bool,
}

/// One constructor argument, kept in a form both boot and factory can fill.
pub enum RawArg {
    Bus,
    Address(String),
    Fixed(String),
    Mapped { name: String, expression: String },
    Pin(PinArg),
}

pub struct PinArg {
    pub name: String,
    pub optional: bool,
    pub irq: bool,
    pub pin: Option<PinLine>,
    pub template: String,
}

/// Build the constructor expression for a driver.
///
/// A call path becomes `new(args)`; a struct-literal template replaces its
/// `__espforge_arg_N` markers with the argument expressions.
pub fn build_constructor(new: &str, literal: bool, args: &[String]) -> String {
    if !literal {
        return format!("{new}({})", args.join(", "));
    }
    let mut out = new.to_string();
    for (index, arg) in args.iter().enumerate() {
        out = out.replace(&format!("__espforge_arg_{index}"), arg);
    }
    out
}

/// One `then` step with its receiver placeholder intact.
pub struct ResolvedStep {
    pub call: String,
    pub awaits: bool,
    pub rebind: bool,
    pub fallible: bool,
}

/// Resolve one device's driver recipe against the sealed node.
pub fn resolve_driver<'a>(board: &'a ResolvedBoard, node: &Node) -> EmitResult<ResolvedDriver<'a>> {
    let id = board_text(board, node.id).to_string();
    let tag = board_text(board, node.tag).to_string();
    let element = board
        .element(&tag)
        .ok_or_else(|| bug(format!("the driver `<{tag}>` is not in the session schema")))?;
    let class = node
        .bindings(board)
        .first()
        .map(|binding| board_text(board, binding.capability));
    let recipe = recipe_of(element, class).ok_or_else(|| {
        bug(format!(
            "`<{tag}>` has no recipe for transport `{}`",
            class.unwrap_or("none")
        ))
    })?;
    let address = address_of(board, element, node, recipe);
    let address_expression =
        address.map(|address| address_expr(board, element, node, recipe, address));
    let mut args = Vec::new();
    let mut bus_index = None;
    for arg in &recipe.args {
        match arg {
            CtorArg::Bus => {
                if bus_index.is_none() {
                    bus_index = Some(args.len());
                }
                args.push(RawArg::Bus);
            }
            CtorArg::Address => {
                if let Some(address) = address {
                    args.push(RawArg::Address(address_expr(
                        board, element, node, recipe, address,
                    )));
                }
            }
            CtorArg::Fixed { text, .. } => {
                args.push(RawArg::Fixed(text.clone()));
            }
            CtorArg::Slot(slot) => {
                if let Some(pin_template) = &slot.pin {
                    args.push(RawArg::Pin(PinArg {
                        name: slot.name.clone(),
                        optional: !required(element, &slot.name),
                        irq: slot.irq,
                        pin: node_pin(board, node, &slot.name).copied(),
                        template: pin_template.clone(),
                    }));
                } else {
                    let spelling = spelling(board, element, node, &slot.name);
                    let expression = slot
                        .map
                        .as_ref()
                        .and_then(|entries| {
                            entries
                                .iter()
                                .find(|(value, _)| *value == spelling)
                                .map(|(_, expression)| expression.clone())
                        })
                        .ok_or_else(|| {
                            bug(format!(
                                "the recipe has no mapping for {}=\"{spelling}\"",
                                slot.name
                            ))
                        })?;
                    args.push(RawArg::Mapped {
                        name: slot.name.clone(),
                        expression,
                    });
                }
            }
        }
    }
    let type_values: Vec<(String, String)> = args
        .iter()
        .filter_map(|arg| match arg {
            RawArg::Mapped { name, expression } => Some((name.clone(), expression.clone())),
            _ => None,
        })
        .collect();
    let mut type_lookup = |hole: &str| {
        type_values
            .iter()
            .find(|(name, _)| name == hole)
            .map(|(_, value)| value.clone())
            .or_else(|| attr_hole(board, element, node, hole))
    };
    let ty = fill_driver(&recipe.ty, &mut type_lookup).ok_or_else(|| {
        bug(format!(
            "`<{tag}>` type template has an unfilled placeholder"
        ))
    })?;
    let async_ty = match recipe.async_mode.ty.as_deref() {
        Some(text) => Some(
            fill_driver(text, &mut type_lookup)
                .ok_or_else(|| bug(format!("`<{tag}>` async type has an unfilled placeholder")))?,
        ),
        None => None,
    };
    let steps = resolve_steps(&recipe.steps)?;
    let async_steps = resolve_steps(&recipe.async_mode.steps)?;
    Ok(ResolvedDriver {
        id,
        tag,
        element,
        recipe,
        ty,
        async_ty,
        new: recipe.new.clone(),
        literal: recipe.literal,
        async_new: recipe.async_mode.new.clone(),
        async_literal: recipe.async_mode.literal,
        fallible: recipe.fallible,
        external: element.implementation.is_some(),
        passthrough: recipe.passthrough,
        args,
        address: address_expression,
        bus_index,
        steps,
        async_steps,
        awaits: recipe.async_mode.awaits,
    })
}

fn attr_hole(board: &ResolvedBoard, _element: &Element, node: &Node, name: &str) -> Option<String> {
    node_param_text(board, node, name)
}

fn address_of(
    board: &ResolvedBoard,
    _element: &Element,
    node: &Node,
    recipe: &DriverRecipe,
) -> Option<u8> {
    if recipe.bus == "none" {
        return None;
    }
    match recipe.address {
        AddressNeed::None => None,
        _ => node_param_number(board, node, "address")
            .map(|value| value as u8)
            .or_else(|| {
                node.bindings(board).first().and_then(|binding| {
                    match binding_param(board, binding, "address") {
                        Some(Scalar::Int(value)) => Some(value as u8),
                        Some(Scalar::Text(id)) | Some(Scalar::Enum(id)) => {
                            board.text(id).and_then(|text| text.parse::<u8>().ok())
                        }
                        _ => None,
                    }
                })
            })
            .or(recipe.address_default),
    }
}

fn address_expr(
    board: &ResolvedBoard,
    element: &Element,
    node: &Node,
    recipe: &DriverRecipe,
    address: u8,
) -> String {
    let _ = (board, element, node);
    if let Some(entries) = &recipe.address_map
        && let Some((_, text)) = entries.iter().find(|(known, _)| *known == address)
    {
        return text.clone();
    }
    address.to_string()
}

fn resolve_steps(steps: &[RecipeStep]) -> EmitResult<Vec<ResolvedStep>> {
    steps
        .iter()
        .map(|step| {
            let call = step
                .call()
                .map_err(|message| bug(format!("a `then` step is invalid: {message}")))?;
            Ok(ResolvedStep {
                call,
                awaits: step.awaits,
                rebind: step.rebind,
                fallible: step.fallible,
            })
        })
        .collect()
}

/// Render a deferred device's endpoint type template.
pub fn endpoint_type(board: &ResolvedBoard, node: &Node, asynchronous: bool) -> EmitResult<String> {
    let tag = board_text(board, node.tag);
    let element = board
        .element(tag)
        .ok_or_else(|| bug(format!("`<{tag}>` is not in the schema")))?;
    let class = node
        .bindings(board)
        .first()
        .map(|binding| board_text(board, binding.capability));
    let recipe = recipe_of(element, class)
        .ok_or_else(|| bug(format!("deferred device `<{tag}>` has no recipe")))?;
    recipe
        .async_mode
        .endpoint
        .as_deref()
        .filter(|_| asynchronous)
        .or(recipe.endpoint.as_deref())
        .map(str::to_string)
        .ok_or_else(|| bug(format!("deferred device `<{tag}>` has no `endpoint`")))
}

/// The bare chip pin number for a line.
pub fn line_pin(line: &PinLine) -> EmitResult<u8> {
    line.pin()
        .map(|pin| pin.0)
        .ok_or_else(|| bug("a pin line has no resolved chip pin"))
}

/// The `espforge_runtime` driver-mode type for a project runtime.
pub fn runtime_type(board: &ResolvedBoard) -> &'static str {
    match board.options.runtime_kind() {
        crate::consts::RuntimeKind::Blocking => "espforge_runtime::Blocking",
        crate::consts::RuntimeKind::Embassy => "espforge_runtime::Async",
    }
}

/// Whether the project uses the embassy runtime.
pub fn is_embassy(board: &ResolvedBoard) -> bool {
    board.options.runtime_kind() == crate::consts::RuntimeKind::Embassy
}

/// A `DeviceError` mapping expression for a fallible constructor or step.
pub fn fail_tokens(device: &str, external: bool) -> String {
    let device = crate::compiler::emit::writer::rust_string(device);
    if external {
        format!(
            ".map_err(|_| espforge_runtime::DeviceError {{ device: {device}, kind: espforge_runtime::DeviceErrorKind::Init }})"
        )
    } else {
        format!(".map_err(|kind| espforge_runtime::DeviceError {{ device: {device}, kind }})")
    }
}

/// The `DeviceError` mapping for one step.
pub fn step_fail(device: &str) -> String {
    let device = crate::compiler::emit::writer::rust_string(device);
    format!(
        ".map_err(|_| espforge_runtime::DeviceError {{ device: {device}, kind: espforge_runtime::DeviceErrorKind::Init }})"
    )
}

/// Render a line constructor from a raw pin expression.
pub fn line_from(arg: &PinArg, field: &str, optional: bool) -> String {
    let direction = match arg.pin.map(|line| line.direction()) {
        Some(PinDir::Input) => 1,
        Some(PinDir::Output) => 0,
        Some(PinDir::Bidirectional) => 2,
        None => 0,
    };
    let is_open_drain = arg.pin.is_some_and(|line| line.open_drain());
    let level = match arg.pin.and_then(|line| line.level_kind()) {
        Some(PinLevel::High) => "espforge_runtime::Level::High",
        _ => "espforge_runtime::Level::Low",
    };
    let pull = match arg.pin.and_then(|line| line.pull_kind()) {
        Some(PinPull::Up) => "espforge_runtime::Pull::Up",
        Some(PinPull::Down) => "espforge_runtime::Pull::Down",
        _ => "espforge_runtime::Pull::None",
    };
    let pin = if optional { "pin" } else { field };
    let build = if arg.irq {
        format!("espforge_runtime::IrqPin::new({pin}, {pull})")
    } else {
        match direction {
            1 => format!("espforge_runtime::input_pin({pin}, {pull})"),
            2 if is_open_drain => {
                format!("espforge_runtime::OpenDrainPin::new({pin}, {level}, {pull})")
            }
            2 => format!("espforge_runtime::Bidirectional::new({pin}, {pull})"),
            _ => format!("espforge_runtime::output_pin({pin}, {level})"),
        }
    };
    if optional {
        format!("{field}.map(|pin| {build})")
    } else {
        build
    }
}

impl PinArg {
    /// The boot-time expression for this pin argument.
    pub fn boot(&self) -> EmitResult<String> {
        match self.pin {
            Some(line) => {
                let number = line_pin(&line)?;
                let expression = self.template.replace("{n}", &number.to_string());
                if self.optional {
                    Ok(format!("Some({expression})"))
                } else {
                    Ok(expression)
                }
            }
            None => Ok("None".to_string()),
        }
    }

    /// The deferred factory expression for this pin argument.
    pub fn factory(&self) -> String {
        let field = format!("self.pin_{}", rust_ident(&self.name));
        if self.pin.is_some() {
            line_from(self, &field, self.optional)
        } else {
            "None".to_string()
        }
    }
}

/// Fill a fixed constructor expression's `{address}` and `{bus_device}` holes.
pub fn fill_fixed(text: &str, address: Option<&str>, bus: Option<&str>) -> EmitResult<String> {
    let mut lookup = |hole: &str| match hole {
        "address" => address.map(str::to_string),
        "bus_device" | "spi_device" => bus.map(str::to_string),
        _ => None,
    };
    fill_driver(text, &mut lookup).ok_or_else(|| {
        bug(format!(
            "fixed constructor expression `{text}` has no value for a hole"
        ))
    })
}

/// Build the catalogue bus templates with real module/prelude capture.
pub struct BusPrelude {
    pub module_items: Vec<String>,
    pub device_prelude: Vec<String>,
}

/// Render a codegen block's storage and constructor into the shared lists.
#[allow(clippy::too_many_arguments)]
pub fn render_bus(
    board: &ResolvedBoard,
    resource: &Node,
    runtime: &CodegenRuntime,
    claims: &mut BTreeSet<String>,
    module_items: &mut Vec<String>,
    device_prelude: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
    once: &mut BTreeSet<String>,
) -> EmitResult<()> {
    let id = board_text(board, resource.id);
    let handle = format!("{}_bus", rust_ident(id));
    if let Some(template) = &runtime.shared_storage {
        let item = render_catalogue(board, resource, None, template, claims).ok_or_else(|| {
            bug(format!(
                "the `shared_storage` template for `<{}>` does not fit",
                board_text(board, resource.tag)
            ))
        })?;
        if seen.insert(item.clone()) {
            module_items.push(item);
        }
    }
    if let Some(template) = &runtime.shared_prelude {
        let statement =
            render_catalogue(board, resource, None, template, claims).ok_or_else(|| {
                bug(format!(
                    "the `shared_prelude` template for `<{}>` does not fit",
                    board_text(board, resource.tag)
                ))
            })?;
        if seen.insert(statement.clone()) {
            device_prelude.push(statement);
        }
    }
    let constructor = runtime
        .constructors
        .iter()
        .find_map(|template| render_catalogue(board, resource, None, template, claims))
        .ok_or_else(|| {
            bug(format!(
                "no `constructor` template for `<{}>` fits its pins",
                board_text(board, resource.tag)
            ))
        })?;
    if once.insert(handle) {
        device_prelude.push(constructor);
        if let Some(storage) = &runtime.storage {
            let item =
                render_catalogue(board, resource, None, storage, claims).ok_or_else(|| {
                    bug(format!(
                        "the `storage` template for `<{}>` does not fit",
                        board_text(board, resource.tag)
                    ))
                })?;
            module_items.push(item);
        }
    }
    Ok(())
}
