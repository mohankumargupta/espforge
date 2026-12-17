//! The schema model and its KDL parsers.

use std::ops::Range;

use espforge_diagnostics::{DiagCode, codes};
use espforge_ir::Direction;
use kdl::KdlNode;

use crate::capability::CapabilityDef;
use crate::options::OptionDef;
use crate::{
    Dependency, DriverRecipe, PeripheralDecl, SchemaError, ServiceRecipe, children, entry_range,
    err, hex_byte, is_interface_name, is_rust_path, node_range, parse_range, parse_service_recipe,
    positional_strings, prop, props,
};


/// Names no section or element may have.
pub const RESERVED_NAMES: &[&str] = &["help", "examples", "overview"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub sections: Vec<Section>,
    pub elements: Vec<Element>,
    pub options: Vec<OptionDef>,
    /// The `peripheral` blocks read from a catalogue.
    ///
    /// They are parsed before every source is read, then attached to the
    /// elements they describe (`peripheral::attach`). The list is kept so a
    /// consumer can see the catalogue's order.
    pub peripherals: Vec<PeripheralDecl>,
    /// The capability contracts derived from the loaded sources.
    pub capabilities: std::collections::BTreeMap<String, CapabilityDef>,
}

impl Default for Schema {
    fn default() -> Self {
        Self::new()
    }
}

impl Schema {
    /// An empty schema, for [`crate::load_all`] to fill from several sources.
    pub fn new() -> Self {
        Self {
            sections: Vec::new(),
            elements: Vec::new(),
            options: Vec::new(),
            peripherals: Vec::new(),
            capabilities: std::collections::BTreeMap::new(),
        }
    }

    pub fn section_named(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    pub fn element(&self, tag: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.tag == tag)
    }

    pub fn element_mut(&mut self, tag: &str) -> Option<&mut Element> {
        self.elements.iter_mut().find(|e| e.tag == tag)
    }

    /// Every element that lives in `section`, in schema order.
    pub fn elements_in<'a>(&'a self, section: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements.iter().filter(move |e| e.section == section)
    }

    pub fn get(&self, name: &str) -> Option<&OptionDef> {
        self.options.iter().find(|o| o.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    /// One line, shown in listings.
    pub summary: String,
    /// Paragraph shown above the section's elements.
    pub description: String,
    /// Span of the `section` node in `espf.schema.kdl`.
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub tag: String,
    pub section: String,
    pub summary: String,
    pub description: Option<String>,
    pub attrs: Vec<AttrDef>,
    pub examples: Vec<Example>,
    /// Targets of `see_also`, as `section/tag`.
    pub see_also: Vec<String>,
    /// The interface this element provides (`provides "network"`), if any.
    ///
    /// A `ref` `to=` may name an interface instead of a tag; the reference is
    /// then resolved by this declaration rather than by the provider's tag.
    pub provides: Option<String>,
    /// The `recipe` child, when this element is a device built from a pin
    /// reference and booleans rather than its own Rust file.
    pub recipe: Option<Recipe>,
    /// The driver recipe, when this element is a driver built from a bus,
    /// auxiliary pins and value slots rather than its own Rust file.
    pub driver: Option<DriverRecipe>,
    /// The peripheral catalogue block, when this element's lowering is data
    /// rather than a Rust file.
    pub peripheral: Option<PeripheralDecl>,
    /// The `service_recipe` child, when this element is a service built from
    /// its network provider, config fields and arguments rather than its own
    /// Rust file.
    pub service_recipe: Option<ServiceRecipe>,
    /// The crate whose type this driver's codegen names, when an external
    /// package implements it rather than the bundled `espforge-drivers`
    /// umbrella. `None` for a bundled feature driver.
    pub implementation: Option<Dependency>,
    /// Every crate the manifest names, in declaration order.
    ///
    /// A `driver` fills this from its `dependency` blocks, so the emitter
    /// consumes one list.
    pub dependencies: Vec<Dependency>,
    /// The schema source this element came from: the path of a project
    /// manifest, a `--driver-dir` file, or a bundled file's label.
    pub source: Option<String>,
    /// Span of the `element` node in `espf.schema.kdl`.
    pub span: Range<usize>,
}

/// The `recipe` child of a `# devices` element: how to build it from an id,
/// one pin reference and booleans, with no Rust file of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// The element's `attr` of `kind="ref"` that names the referenced element.
    pub pin: String,
    /// The direction the referenced element must declare, and the claim's use.
    pub direction: Direction,
    /// The Rust type constructed as `new(pin, <bool attrs in schema order>)`.
    pub runtime: String,
    /// The `DiagCode` for "cannot be built".
    pub invalid: DiagCode,
    /// Span of the `recipe` node in `espf.schema.kdl`.
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    /// Shown as the title of the example.
    pub title: String,
    /// One or more lines of valid ESPF (may include `# section` headers).
    pub fragment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrDef {
    /// Dotted names allowed: `network1.ssid`.
    pub name: String,
    pub kind: AttrKind,
    pub required: bool,
    pub default: Option<String>,
    /// Inclusive bounds for a `kind="u32"` attribute, from `range="0..=3"`.
    pub range: Option<(u32, u32)>,
    pub help: Option<String>,
    /// Span of the `attr` node in `espf.schema.kdl`.
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrKind {
    Ident,
    Str,
    Pin,
    Freq,
    Hex,
    U32,
    Bool,
    Choice(Vec<String>),
    /// A `$id` reference to elements of these tags.
    Ref {
        to: Vec<String>,
    },
    /// A GPIO number or a reference to a `<gpio>`.
    PinOrRef,
    /// Repeated with `+=` on every entry, the first one included.
    List(Box<AttrKind>),
}

impl AttrKind {
    /// The short form shown in listings (`pin`, `ref to i2c`, `none | even`).
    pub fn display(&self) -> String {
        match self {
            AttrKind::Ident => "ident".into(),
            AttrKind::Str => "string".into(),
            AttrKind::Pin => "pin".into(),
            AttrKind::Freq => "freq".into(),
            AttrKind::Hex => "hex".into(),
            AttrKind::U32 => "u32".into(),
            AttrKind::Bool => "bool".into(),
            AttrKind::Choice(c) => c.join(" | "),
            AttrKind::Ref { to } => format!("ref to {}", to.join(", ")),
            AttrKind::PinOrRef => "pin or ref".into(),
            AttrKind::List(inner) => format!("list of {}", inner.display()),
        }
    }
}

pub(crate) fn parse_section(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "section has no name",
            "write `section \"name\" ...`",
        ));
        return;
    }
    let (name, name_span) = names.remove(0);
    if RESERVED_NAMES.contains(&name.as_str()) {
        errors.push(err(
            name_span,
            format!("`{name}` is a reserved name"),
            "a section cannot be called help, examples or overview",
        ));
        return;
    }
    if schema.section_named(&name).is_some() {
        errors.push(err(
            name_span,
            format!("duplicate section `{name}`"),
            "each section may be defined once",
        ));
        return;
    }

    let mut summary = None;
    let mut description = None;
    for child in children(node) {
        match child.name().value() {
            "summary" | "description" => {
                let slot = if child.name().value() == "summary" {
                    &mut summary
                } else {
                    &mut description
                };
                let value = positional_strings(child, errors).into_iter().next();
                if slot.is_some() {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` given twice", child.name().value()),
                        "keep one",
                    ));
                } else if let Some((value, _)) = value {
                    *slot = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` takes a string", child.name().value()),
                        "quote it",
                    ));
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in section `{name}`"),
                "expected `summary` or `description`",
            )),
        }
    }
    for (taken, what) in [(&summary, "summary"), (&description, "description")] {
        if taken.is_none() {
            errors.push(err(
                span.clone(),
                format!("section `{name}` has no {what}"),
                "write it as a quoted string inside the section",
            ));
        }
    }

    schema.sections.push(Section {
        name,
        summary: summary.unwrap_or_default(),
        description: description.unwrap_or_default(),
        span,
    });
}

pub(crate) fn parse_element(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "element has no tag",
            "write `element \"tag\" ...`",
        ));
        return;
    }
    let (tag, tag_span) = names.remove(0);
    if RESERVED_NAMES.contains(&tag.as_str()) {
        errors.push(err(
            tag_span,
            format!("`{tag}` is a reserved name"),
            "an element cannot be called help, examples or overview",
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
    let Some((section_name, section_span)) = prop(node, "section", errors) else {
        errors.push(err(
            span,
            format!("element `{tag}` has no section"),
            "add `section=\"name\"` naming a section",
        ));
        return;
    };
    if schema.section_named(&section_name).is_none() {
        errors.push(err(
            section_span,
            format!("element `{tag}` names unknown section `{section_name}`"),
            "define that `section` node first, or fix the name",
        ));
        return;
    }

    let mut summary = None;
    let mut description = None;
    let mut attrs = Vec::new();
    let mut examples = Vec::new();
    let mut see_also = Vec::new();
    let mut provides = None;
    let mut recipe_node: Option<&KdlNode> = None;
    let mut service_recipe_node: Option<&KdlNode> = None;
    for child in children(node) {
        match child.name().value() {
            "summary" | "description" => {
                let slot = if child.name().value() == "summary" {
                    &mut summary
                } else {
                    &mut description
                };
                let value = positional_strings(child, errors).into_iter().next();
                if slot.is_some() {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` given twice", child.name().value()),
                        "keep one",
                    ));
                } else if let Some((value, _)) = value {
                    *slot = Some(value);
                } else {
                    errors.push(err(
                        node_range(child),
                        format!("`{}` takes a string", child.name().value()),
                        "quote it",
                    ));
                }
            }
            "attr" => parse_attr(child, &mut attrs, errors),
            "recipe" => {
                if recipe_node.is_some() {
                    errors.push(err(node_range(child), "`recipe` given twice", "keep one"));
                } else {
                    recipe_node = Some(child);
                }
            }
            "device_recipe" | "crate" | "expose" => errors.push(err(
                node_range(child),
                format!(
                    "`{}` is part of the removed v1 driver format",
                    child.name().value()
                ),
                "rewrite it as `driver \"<tag>\" { format_version 2 ... }`; \
                 see docs/002-external-driver-manifest.md",
            )),
            "service_recipe" => {
                if service_recipe_node.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`service_recipe` given twice",
                        "keep one",
                    ));
                } else {
                    service_recipe_node = Some(child);
                }
            }
            "provides" => {
                let value = positional_strings(child, errors).into_iter().next();
                if provides.is_some() {
                    errors.push(err(node_range(child), "`provides` given twice", "keep one"));
                } else if let Some((value, _)) = value {
                    if is_interface_name(&value) {
                        provides = Some(value);
                    } else {
                        errors.push(err(
                            node_range(child),
                            format!("`{value}` is not an interface name"),
                            "write `provides \"network\"`: lowercase letters, digits and `_`",
                        ));
                    }
                } else {
                    errors.push(err(
                        node_range(child),
                        "`provides` takes a string",
                        "write `provides \"network\"`",
                    ));
                }
            }
            "example" => parse_example(child, &mut examples, errors),
            "see_also" => {
                for (target, target_span) in positional_strings(child, errors) {
                    if target.split_once('/').is_none() {
                        errors.push(err(
                            target_span,
                            format!("`{target}` is not a `section/leaf` target"),
                            "write for example `devices/ssd1306`",
                        ));
                        continue;
                    }
                    see_also.push(target);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in element `{tag}`"),
                "expected summary, description, attr, provides, recipe, service_recipe, \
                 example or see_also",
            )),
        }
    }

    // Validated after the walk so the recipes can be checked against every
    // `attr` the element declares, wherever the recipe line sits.
    let recipe =
        recipe_node.and_then(|node| parse_recipe(node, &tag, &section_name, &attrs, errors));
    let service_recipe = service_recipe_node
        .and_then(|node| parse_service_recipe(node, &tag, &section_name, &attrs, errors));

    if summary.is_none() {
        errors.push(err(
            span.clone(),
            format!("element `{tag}` has no summary"),
            "write `summary \"...\"`",
        ));
    }
    if examples.is_empty() {
        errors.push(err(
            span.clone(),
            format!("element `{tag}` has no example"),
            "every element carries at least one `example \"title\" \"fragment\"`",
        ));
    }

    schema.elements.push(Element {
        tag,
        section: section_name,
        summary: summary.unwrap_or_default(),
        description,
        attrs,
        examples,
        see_also,
        provides,
        recipe,
        driver: None,
        peripheral: None,
        service_recipe,
        implementation: None,
        dependencies: Vec::new(),
        source: None,
        span,
    });
}

/// Parse and validate the `recipe` child of an element.
///
/// Every rule is checked here, with the offending node's span, so a bad recipe
/// is a load error and never a runtime surprise.
fn parse_recipe(
    node: &KdlNode,
    tag: &str,
    section: &str,
    attrs: &[AttrDef],
    errors: &mut Vec<SchemaError>,
) -> Option<Recipe> {
    let span = node_range(node);

    // A recipe is for a device: a peripheral has no pin reference.
    if section != "devices" {
        errors.push(err(
            span,
            "`recipe` is for devices",
            "a peripheral with no pin reference needs an `Element`",
        ));
        return None;
    }

    let Some((pin, _)) = prop(node, "pin", errors) else {
        errors.push(err(
            span.clone(),
            "`recipe` has no `pin`",
            "name the element's `ref` attribute, e.g. `pin=\"gpio\"`",
        ));
        return None;
    };

    // `pin` must name one of this element's `ref` attributes.
    if !attrs
        .iter()
        .any(|attr| attr.name == pin && matches!(attr.kind, AttrKind::Ref { .. }))
    {
        let refs: Vec<String> = attrs
            .iter()
            .filter(|attr| matches!(attr.kind, AttrKind::Ref { .. }))
            .map(|attr| format!("`{}`", attr.name))
            .collect();
        errors.push(err(
            span.clone(),
            format!("`<{tag}>` has no ref attribute `{pin}`"),
            format!(
                "recipe pin must name one of: {}",
                if refs.is_empty() {
                    "(none)".to_string()
                } else {
                    refs.join(", ")
                }
            ),
        ));
        return None;
    }

    let Some((direction_name, direction_span)) = prop(node, "direction", errors) else {
        errors.push(err(
            span.clone(),
            "`recipe` has no `direction`",
            "write `direction=\"input\"` or `direction=\"output\"`",
        ));
        return None;
    };
    let direction = match direction_name.as_str() {
        "input" => Direction::Input,
        "output" => Direction::Output,
        _ => {
            errors.push(err(
                direction_span,
                "`direction` must be `input` or `output`",
                format!("`{direction_name}` is neither"),
            ));
            return None;
        }
    };

    let Some((runtime, runtime_span)) = prop(node, "runtime", errors) else {
        errors.push(err(
            span.clone(),
            "`recipe` has no `runtime`",
            "name the Rust type, e.g. `runtime=\"espforge_runtime::Led\"`",
        ));
        return None;
    };
    if !is_rust_path(&runtime) {
        errors.push(err(
            runtime_span,
            "`runtime` must be a Rust path such as `espforge_runtime::Led`",
            "segments are identifiers separated by `::`",
        ));
        return None;
    }

    let invalid = match prop(node, "invalid", errors) {
        Some((code, code_span)) => match codes::ALL.iter().find(|known| known.as_str() == code) {
            Some(known) => *known,
            None => {
                errors.push(err(
                    code_span,
                    format!("`{code}` is not a diagnostic code this workspace defines"),
                    "see espforge-diagnostics/src/codes.rs",
                ));
                return None;
            }
        },
        None => codes::COMPONENT_INVALID,
    };

    // A recipe device is an id, one pin reference (or a literal `pin=`
    // number) and booleans; anything else needs a hand-written `Element`.
    for attr in attrs {
        if attr.name == pin || matches!(attr.kind, AttrKind::Pin) {
            continue;
        }
        if !matches!(attr.kind, AttrKind::Ident | AttrKind::Bool) {
            errors.push(err(
                attr.span.clone(),
                format!("`{tag}.{}` is `{}`", attr.name, attr.kind.display()),
                "a recipe device is an id, one pin reference and booleans; write an `Element`",
            ));
        }
    }

    Some(Recipe {
        pin,
        direction,
        runtime,
        invalid,
        span,
    })
}

pub(crate) fn parse_example(
    node: &KdlNode,
    examples: &mut Vec<Example>,
    errors: &mut Vec<SchemaError>,
) {
    let strings = positional_strings(node, errors);
    if strings.len() != 2 {
        if strings.len() == 1 {
            errors.push(err(
                node_range(node),
                "`example` takes title and fragment",
                "write `example \"title\" #\"<tag ... />\"#`",
            ));
        }
        return;
    }
    let (title, title_span) = &strings[0];
    if examples.iter().any(|ex| &ex.title == title) {
        errors.push(err(
            title_span.clone(),
            format!("duplicate example title `{title}`"),
            "give each example a different title",
        ));
        return;
    }
    examples.push(Example {
        title: title.clone(),
        fragment: strings[1].0.clone(),
    });
}

pub(crate) fn parse_attr(node: &KdlNode, attrs: &mut Vec<AttrDef>, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(span, "attr has no name", "write `attr \"name\" ...`"));
        return;
    }
    let (name, name_span) = names.remove(0);
    if attrs.iter().any(|a| a.name == name) {
        errors.push(err(
            name_span,
            format!("duplicate attribute `{name}`"),
            "each attribute may be declared once per element",
        ));
        return;
    }
    let Some((kind_name, kind_span)) = prop(node, "kind", errors) else {
        errors.push(err(span, "attr has no kind", "add `kind=\"..\"`"));
        return;
    };

    let mut required = false;
    for e in node
        .entries()
        .iter()
        .filter(|e| e.name().is_some_and(|n| n.value() == "required"))
    {
        match e.value().as_bool() {
            Some(b) => required = b,
            None => errors.push(err(
                entry_range(e),
                "`required` must be #true or #false",
                "KDL v2 booleans are #true / #false",
            )),
        }
    }

    let default = props(node, "default", errors).into_iter().next();
    let range = match props(node, "range", errors).into_iter().next() {
        Some((text, span)) => match parse_range(&text) {
            Some((low, high)) if low <= high => Some((low, high)),
            Some((low, high)) => {
                errors.push(err(
                    span,
                    format!("range `{low}..={high}` is reversed"),
                    "write the lower bound first, as in `range=\"0..=3\"`",
                ));
                None
            }
            None => {
                errors.push(err(
                    span,
                    format!("range `{text}` is not `low..=high`"),
                    "write two unsigned integers separated by `..=`, as in `range=\"0..=3\"`",
                ));
                None
            }
        },
        None => None,
    };
    let mut choices = Vec::new();
    let mut help = None;
    for child in children(node) {
        match child.name().value() {
            "choices" => {
                for (choice, _) in positional_strings(child, errors) {
                    choices.push(choice);
                }
            }
            "help" => match positional_strings(child, errors).into_iter().next() {
                Some((h, _)) => help = Some(h),
                None => errors.push(err(node_range(child), "`help` takes a string", "quote it")),
            },
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in attribute `{name}`"),
                "expected `choices` or `help`",
            )),
        }
    }

    let to: Vec<String> = props(node, "to", errors)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    let of = props(node, "of", errors).into_iter().next();
    let kind = build_kind(&name, &kind_name, kind_span, choices, to, of, errors);

    // A default is a value like any other: check it against the kind, the
    // range and the choices here, so a bad `.kdl` is a load error rather than
    // a value lowering has to trust. `parse_option` checks its own the same
    // way.
    let default = match default {
        Some((text, span)) => match check_default(&text, &kind, range) {
            Ok(()) => Some(text),
            Err((summary, detail)) => {
                errors.push(err(span, summary, detail));
                None
            }
        },
        None => None,
    };

    attrs.push(AttrDef {
        name,
        kind,
        required,
        default,
        range,
        help,
        span,
    });
}

/// Check a declared `default=` against the attribute's kind, `range` and
/// `choices`.
///
/// Only a `str`, `freq`, `ref` and `pin_or_ref` default is accepted as written:
/// the first two are free text, and a reference is checked where it resolves.
fn check_default(
    text: &str,
    kind: &AttrKind,
    range: Option<(u32, u32)>,
) -> Result<(), (String, String)> {
    let accepted = match kind {
        AttrKind::List(_) => {
            return Err((
                "a list attribute cannot have a default".to_string(),
                "remove `default=`".to_string(),
            ));
        }
        AttrKind::Bool => matches!(text, "true" | "false"),
        AttrKind::Pin => text.parse::<u8>().is_ok(),
        AttrKind::Hex => hex_byte(text).is_some(),
        AttrKind::U32 => match text.parse::<u32>() {
            Ok(number) => range.is_none_or(|(low, high)| (low..=high).contains(&number)),
            Err(_) => false,
        },
        AttrKind::Choice(choices) => choices.iter().any(|choice| choice == text),
        AttrKind::Ident => !text.is_empty(),
        AttrKind::Str | AttrKind::Freq | AttrKind::Ref { .. } | AttrKind::PinOrRef => true,
    };
    if accepted {
        return Ok(());
    }
    Err((
        "default is not a value of this kind".to_string(),
        format!("`{text}` is not {}", kind.display()),
    ))
}

/// Turn the declared pieces into an `AttrKind`, erroring on shapes that do
/// not fit (choice without choices, ref without `to=`, list without `of=`).
fn build_kind(
    name: &str,
    kind_name: &str,
    kind_span: Range<usize>,
    choices: Vec<String>,
    to: Vec<String>,
    of: Option<(String, Range<usize>)>,
    errors: &mut Vec<SchemaError>,
) -> AttrKind {
    let kind: Option<AttrKind> = match kind_name {
        "ident" => Some(AttrKind::Ident),
        "str" => Some(AttrKind::Str),
        "pin" => Some(AttrKind::Pin),
        "freq" => Some(AttrKind::Freq),
        "hex" => Some(AttrKind::Hex),
        "u32" => Some(AttrKind::U32),
        "bool" => Some(AttrKind::Bool),
        "pin_or_ref" => Some(AttrKind::PinOrRef),
        "choice" => {
            if choices.is_empty() {
                errors.push(err(
                    kind_span.clone(),
                    format!("choice attribute `{name}` has no choices"),
                    "add `choices \"a\" \"b\"`",
                ));
            }
            Some(AttrKind::Choice(choices))
        }
        "ref" => {
            if to.is_empty() {
                errors.push(err(
                    kind_span.clone(),
                    format!("ref attribute `{name}` has no `to=`"),
                    "write `kind=\"ref\" to=\"gpio\"`",
                ));
            }
            Some(AttrKind::Ref { to })
        }
        "list" => match of {
            Some((of_name, of_span)) => {
                let inner = build_kind(
                    name,
                    &of_name,
                    of_span,
                    Vec::new(),
                    Vec::new(),
                    None,
                    errors,
                );
                Some(AttrKind::List(Box::new(inner)))
            }
            None => {
                errors.push(err(
                    kind_span.clone(),
                    format!("list attribute `{name}` has no `of=`"),
                    "write `kind=\"list\" of=\"str\"`",
                ));
                None
            }
        },
        other => {
            errors.push(err(
                kind_span.clone(),
                format!("unknown kind \"{other}\""),
                "expected ident, str, pin, freq, hex, u32, bool, choice, ref, pin_or_ref or list",
            ));
            None
        }
    };
    kind.unwrap_or(AttrKind::Str)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::{load, OptValue};

const SAMPLE: &str = r##"
section "devices" {
    summary "How a peripheral is used"
    description "A device binds a peripheral to a purpose."
}
section "peripherals" {
    summary "The chip's hardware blocks"
    description "Each one gets an id."
}
element "gpio" section="peripherals" {
    summary "A single GPIO pin"
    attr "id" kind="ident" required=#true
    attr "pin" kind="pin" required=#true
    example "minimal" #"<gpio id="gpio4" pin="4" />"#
}
element "led" section="devices" {
    summary "An LED on a GPIO output"
    attr "id" kind="ident" required=#true
    attr "gpio" kind="ref" to="gpio" required=#true
    example "minimal" #"<led id="led" gpio="$gpio4" />"#
    see_also "peripherals/gpio"
}
options {
    option "alloc" default=#true { help "heap" }
    option "embassy" derived=#true { help "async" }
    option "mode" kind="choice" default="fast" { choices "fast" "slow" }
}
"##;

#[test]
fn loads_sections_elements_and_options() {
    let schema = load(SAMPLE).unwrap();
    assert_eq!(schema.sections.len(), 2);
    assert_eq!(schema.elements.len(), 2);
    let led = schema.element("led").unwrap();
    assert_eq!(led.section, "devices");
    assert_eq!(led.examples[0].title, "minimal");
    assert_eq!(led.see_also, ["peripherals/gpio"]);
    let gpio = schema.element("gpio").unwrap();
    assert_eq!(gpio.attrs.len(), 2);
    assert!(gpio.attrs[1].required);

    let alloc = schema.get("alloc").unwrap();
    assert_eq!(alloc.default, Some(OptValue::Bool(true)));
    assert!(!alloc.derived);
    assert!(schema.get("embassy").unwrap().derived);
    assert_eq!(
        schema.get("mode").unwrap().default,
        Some(OptValue::Str("fast".into()))
    );
}

/// A schema with one attribute whose `range` the test varies.
fn ranged(range: &str) -> String {
    format!(
        r##"
section "peripherals" {{ summary "s"; description "d" }}
element "spi" section="peripherals" {{
    summary "SPI"
    attr "id" kind="ident" required=#true
    attr "mode" kind="u32" default="0" range="{range}"
    example "e" #"<spi id="spi2" />"#
}}
"##
    )
}

#[test]
fn a_good_range_is_parsed_into_inclusive_bounds() {
    let schema = load(&ranged("0..=3")).unwrap();
    let mode = schema
        .element("spi")
        .unwrap()
        .attrs
        .iter()
        .find(|a| a.name == "mode")
        .unwrap();
    assert_eq!(mode.range, Some((0, 3)));
}

#[test]
fn a_reversed_range_is_a_schema_error() {
    let errors = load(&ranged("3..=0")).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains("reversed")),
        "{errors:?}"
    );
}

#[test]
fn a_non_numeric_range_is_a_schema_error() {
    let errors = load(&ranged("zero..=three")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("is not `low..=high`")),
        "{errors:?}"
    );
}

#[test]
fn a_default_outside_its_kind_range_or_choices_is_a_load_error() {
    let src = r##"
section "peripherals" { summary "s"; description "d" }
element "gpio" section="peripherals" {
    summary "A pin"
    attr "pin" kind="pin" required=#true default="999"
    attr "speed" kind="u32" range="0..=3" default="9"
    attr "mode" kind="choice" default="sideways" { choices "fast" "slow" }
    example "one" #"<gpio pin="4" />"#
}
"##;
    let errors = load(src).unwrap_err();
    let messages: Vec<&str> = errors.iter().map(|e| e.message.as_str()).collect();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|m| m.contains("default is not a value of this kind")),
        "{messages:?}"
    );
    assert!(
        errors.iter().all(|e| !e.label.is_empty()),
        "every error explains itself"
    );
}

#[test]
fn reserved_names_and_missing_summaries_are_errors() {
    let src = r##"
section "devices" { summary "s"; description "d" }
element "help" section="devices" {
    summary "s"
    example "e" #"<help />"#
}
element "bare" section="devices" {
    attr "id" kind="ident"
}
"##;
    let errors = load(src).unwrap_err();
    let messages: Vec<&str> = errors.iter().map(|e| e.message.as_str()).collect();
    assert!(
        messages.iter().any(|m| m.contains("reserved name")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("no summary")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("no example")),
        "{messages:?}"
    );
}

/// The v1 `element` front end is gone, so its children are refused with a
/// message that names the replacement format instead of "unknown node".
#[test]
fn a_v1_device_recipe_is_refused() {
    let src = r##"
section "devices" { summary "s"; description "d" }
element "sensor" section="devices" {
    summary "A sensor"
    device_recipe {
        bus "i2c"
        feature "sensor"
        type "demo::Sensor"
        new "demo::Sensor::new"
    }
    example "minimal" #"<sensor id="air" />"#
}
"##;
    let errors = load(src).unwrap_err();
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`device_recipe` is part of the removed v1 driver format")),
        "{errors:?}"
    );
}

/// A schema with one peripheral and one recipe device over it.
const RECIPE: &str = r##"
section "peripherals" { summary "s"; description "d" }
section "devices" { summary "s"; description "d" }
element "gpio" section="peripherals" {
    summary "A pin"
    attr "id" kind="ident" required=#true
    attr "pin" kind="pin" required=#true
    example "minimal" #"<gpio id="g" pin="4" />"#
}
element "led" section="devices" {
    summary "An LED"
    recipe pin="gpio" direction="output" runtime="espforge_runtime::Led" invalid="E0601"
    attr "id" kind="ident" required=#true
    attr "gpio" kind="ref" to="gpio" required=#true
    attr "active_low" kind="bool" default="false"
    example "minimal" #"<led id="l" gpio="$g" />"#
}
"##;

/// A one-line failure, for tests that only care what went wrong.
fn only_message(src: &str) -> String {
    let errors = load(src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors[0].message.clone()
}

#[test]
fn a_full_recipe_parses_into_for_facts() {
    let schema = load(RECIPE).unwrap();
    let recipe = schema.element("led").unwrap().recipe.as_ref().unwrap();
    assert_eq!(recipe.pin, "gpio");
    assert_eq!(recipe.direction, Direction::Output);
    assert_eq!(recipe.runtime, "espforge_runtime::Led");
    assert_eq!(recipe.invalid, codes::COMPONENT_INVALID_LED);
    assert!(recipe.span.start > 0 && recipe.span.end > recipe.span.start);
    // A non-recipe element carries none.
    assert!(schema.element("gpio").unwrap().recipe.is_none());
}

#[test]
fn a_recipe_without_invalid_takes_the_generic_code() {
    let src = RECIPE.replace(" invalid=\"E0601\"", "");
    let schema = load(&src).unwrap();
    let recipe = schema.element("led").unwrap().recipe.as_ref().unwrap();
    assert_eq!(recipe.invalid, codes::COMPONENT_INVALID);
    assert_eq!(codes::COMPONENT_INVALID.as_str(), "E0615");
}

#[test]
fn a_recipe_outside_devices_is_refused() {
    let src = r##"
section "peripherals" { summary "s"; description "d" }
section "devices" { summary "s"; description "d" }
element "gpio" section="peripherals" {
    summary "A pin"
    recipe pin="pin" direction="output" runtime="espforge_runtime::Led"
    attr "id" kind="ident" required=#true
    attr "pin" kind="pin" required=#true
    example "minimal" #"<gpio id="g" pin="4" />"#
}
"##;
    assert_eq!(only_message(src), "`recipe` is for devices");
}

#[test]
fn pin_must_name_a_ref_attribute_and_lists_the_alternatives() {
    let src = RECIPE.replace("pin=\"gpio\"", "pin=\"nope\"");
    let errors = load(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].message, "`<led>` has no ref attribute `nope`");
    assert_eq!(errors[0].label, "recipe pin must name one of: `gpio`");
}

#[test]
fn a_non_ident_non_bool_attribute_is_refused() {
    let src = RECIPE.replace(
        "    attr \"active_low\" kind=\"bool\" default=\"false\"\n",
        "    attr \"active_low\" kind=\"bool\" default=\"false\"\n    attr \"address\" kind=\"u32\"\n",
    );
    let errors = load(&src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].message, "`led.address` is `u32`");
    assert!(
        errors[0].label.contains("write an `Element`"),
        "{}",
        errors[0].label
    );
}

#[test]
fn runtime_must_be_a_rust_path() {
    let src = RECIPE.replace("espforge_runtime::Led", "Led!");
    assert_eq!(
        only_message(&src),
        "`runtime` must be a Rust path such as `espforge_runtime::Led`"
    );
    // A trailing `::` is not a path either.
    let src = RECIPE.replace("espforge_runtime::Led", "espforge_runtime::");
    assert_eq!(
        only_message(&src),
        "`runtime` must be a Rust path such as `espforge_runtime::Led`"
    );
}

#[test]
fn invalid_must_be_a_workspace_code() {
    let src = RECIPE.replace("invalid=\"E0601\"", "invalid=\"E9999\"");
    assert_eq!(
        only_message(&src),
        "`E9999` is not a diagnostic code this workspace defines"
    );
}

#[test]
fn direction_must_be_input_or_output() {
    let src = RECIPE.replace("direction=\"output\"", "direction=\"sideways\"");
    assert_eq!(
        only_message(&src),
        "`direction` must be `input` or `output`"
    );
}

#[test]
fn a_second_recipe_node_is_refused() {
    let src = RECIPE.replace(
        "    recipe pin=\"gpio\" direction=\"output\" runtime=\"espforge_runtime::Led\" invalid=\"E0601\"\n",
        "    recipe pin=\"gpio\" direction=\"output\" runtime=\"espforge_runtime::Led\" invalid=\"E0601\"\n    recipe pin=\"gpio\" direction=\"output\" runtime=\"espforge_runtime::Led\"\n",
    );
    assert_eq!(only_message(&src), "`recipe` given twice");
}
}
