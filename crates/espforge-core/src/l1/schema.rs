//! The schema model, its KDL parsers and cross-source checks.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::l0::diag::{DiagCode, codes};

use super::deps::Dependency;
use super::driver_parse::DriverRecipe;
use super::error::{SchemaError, err};
use super::kdl_read::{
    KdlNode, child_flag, child_string, children, entry_range, hex_byte, is_interface_name,
    is_rust_path, node_range, parse_range, parse_requires_runtime, positional_strings,
    positional_u32, prop, prop_u32, props,
};
use super::template;

/// Names no section or element may have.
pub const RESERVED_NAMES: &[&str] = &["help", "examples", "overview"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsPolarity {
    ActiveLow,
    ActiveHigh,
}

/// A build option's default value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptValue {
    Bool(bool),
    Str(String),
    List(Vec<String>),
}

impl OptValue {
    pub fn is_on(&self) -> bool {
        match self {
            OptValue::Bool(b) => *b,
            OptValue::Str(s) => !s.is_empty(),
            OptValue::List(l) => !l.is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Bool,
    String,
    Choice(Vec<String>),
    List,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compat {
    pub chips: Option<Vec<String>>,
}

impl Compat {
    pub fn allows(&self, chip: &str) -> bool {
        self.chips
            .as_ref()
            .is_none_or(|chips| chips.iter().any(|x| x == chip))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requires {
    pub options: Vec<String>,
    pub tools: Vec<String>,
    pub nightly: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionDef {
    pub name: String,
    pub display_name: Option<String>,
    pub help: Option<String>,
    pub kind: Kind,
    pub default: Option<OptValue>,
    pub requires: Requires,
    pub compat: Compat,
    pub selection_group: Option<String>,
    pub derived: bool,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub sections: Vec<Section>,
    pub elements: Vec<Element>,
    pub options: Vec<OptionDef>,
    pub peripherals: Vec<PeripheralDecl>,
    pub capabilities: BTreeMap<String, CapabilityDef>,
}

impl Default for Schema {
    fn default() -> Self {
        Self::new()
    }
}

impl Schema {
    pub fn new() -> Self {
        Self {
            sections: Vec::new(),
            elements: Vec::new(),
            options: Vec::new(),
            peripherals: Vec::new(),
            capabilities: BTreeMap::new(),
        }
    }

    pub fn section_named(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.name == name)
    }

    pub fn element(&self, tag: &str) -> Option<&Element> {
        self.elements.iter().find(|element| element.tag == tag)
    }

    pub fn element_mut(&mut self, tag: &str) -> Option<&mut Element> {
        self.elements.iter_mut().find(|element| element.tag == tag)
    }

    pub fn elements_in<'a>(&'a self, section: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements
            .iter()
            .filter(move |element| element.section == section)
    }

    pub fn get(&self, name: &str) -> Option<&OptionDef> {
        self.options.iter().find(|option| option.name == name)
    }

    pub fn capability(&self, name: &str) -> Option<&CapabilityDef> {
        self.capabilities.get(name)
    }

    pub fn extend(&mut self, other: Schema, source: &str) -> Result<(), Vec<SchemaError>> {
        let mut errors = Vec::new();
        for section in other.sections {
            if self.section_named(&section.name).is_none() {
                self.sections.push(section);
            }
        }
        for mut decl in other.peripherals {
            if decl.source.is_none() {
                decl.source = Some(source.to_string());
            }
            self.peripherals.push(decl);
        }
        for option in other.options {
            if self.get(&option.name).is_some() {
                errors.push(err(
                    option.span.clone(),
                    format!("duplicate option `{}`", option.name),
                    format!("`{source}` declares it too; each option is defined once"),
                ));
            } else {
                self.options.push(option);
            }
        }
        for mut element in other.elements {
            if let Some(existing) = self.element(&element.tag) {
                let first = existing.source.as_deref().unwrap_or("an earlier source");
                errors.push(err(
                    element.span.clone(),
                    format!("duplicate tag `{}`: `{source}` and `{first}`", element.tag),
                    format!(
                        "`<{}>` is already declared by `{first}`; a driver tag has one source",
                        element.tag
                    ),
                ));
            } else {
                element.source = Some(source.to_string());
                self.elements.push(element);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub summary: String,
    pub description: String,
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
    pub see_also: Vec<String>,
    pub provides: Option<String>,
    pub recipe: Option<Recipe>,
    pub driver: Option<DriverRecipe>,
    pub peripheral: Option<PeripheralDecl>,
    pub service_recipe: Option<ServiceRecipe>,
    pub implementation: Option<Dependency>,
    pub dependencies: Vec<Dependency>,
    pub source: Option<String>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub pin: String,
    pub direction: Direction,
    pub runtime: String,
    pub invalid: DiagCode,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    pub title: String,
    pub fragment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrDef {
    pub name: String,
    pub kind: AttrKind,
    pub required: bool,
    pub default: Option<String>,
    pub range: Option<(u32, u32)>,
    pub help: Option<String>,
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
    Ref { to: Vec<String> },
    PinOrRef,
    List(Box<AttrKind>),
}

impl AttrKind {
    pub fn display(&self) -> String {
        match self {
            AttrKind::Ident => "ident".into(),
            AttrKind::Str => "string".into(),
            AttrKind::Pin => "pin".into(),
            AttrKind::Freq => "freq".into(),
            AttrKind::Hex => "hex".into(),
            AttrKind::U32 => "u32".into(),
            AttrKind::Bool => "bool".into(),
            AttrKind::Choice(choices) => choices.join(" | "),
            AttrKind::Ref { to } => format!("ref to {}", to.join(", ")),
            AttrKind::PinOrRef => "pin or ref".into(),
            AttrKind::List(inner) => format!("list of {}", inner.display()),
        }
    }
}

// ---------------------------------------------------------------- service model

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecipe {
    pub network: String,
    pub feature: String,
    pub ty: String,
    pub new: String,
    pub storage: Option<String>,
    pub config: Option<String>,
    pub heap_bytes: Option<u32>,
    pub requires_embassy: bool,
    pub fields: Vec<ServiceField>,
    pub args: Vec<String>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceField {
    pub name: String,
    pub expr: Option<String>,
    pub min: Option<u32>,
    pub range: Option<(u32, u32)>,
    pub non_empty: bool,
    pub is_const: bool,
    pub span: Range<usize>,
}

// ------------------------------------------------------------- peripheral model

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralDecl {
    pub tag: String,
    pub provides: String,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub attrs: Vec<AttrDef>,
    pub examples: Vec<Example>,
    pub see_also: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub kind: PeripheralKind,
    pub exclusive: bool,
    pub ids: IdRule,
    pub peripheral: PeripheralName,
    pub pins: Vec<PeripheralPin>,
    pub params: Vec<PeripheralParam>,
    pub slots: Vec<PeripheralSlot>,
    pub codegen: Option<Codegen>,
    pub chip_gate: Option<String>,
    pub runtime_feature: Option<String>,
    pub binding: BindingContract,
    pub invalid_id: DiagCode,
    pub invalid_pin: DiagCode,
    pub invalid_frequency: DiagCode,
    pub unsupported: Option<DiagCode>,
    pub table_noun: Option<String>,
    pub noun: String,
    pub source: Option<String>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeripheralKind {
    Singleton,
    Pool,
}

impl PeripheralKind {
    pub fn word(self) -> &'static str {
        match self {
            PeripheralKind::Singleton => "singleton",
            PeripheralKind::Pool => "pool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdRule {
    pub prefix: String,
    pub family: Option<(u8, u8)>,
    pub fixed: Option<String>,
    pub instances: Option<String>,
    pub any: bool,
    pub limit: IdLimit,
}

impl IdRule {
    pub fn family_ids(&self) -> Vec<String> {
        match self.family {
            Some((first, last)) => (first..=last)
                .map(|instance| format!("{}{instance}", self.prefix))
                .collect(),
            None => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdLimit {
    Chip,
    Offered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralName {
    Id,
    Attr(String),
    Fixed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralPin {
    pub name: String,
    pub attr: String,
    pub usage: PinUsage,
    pub optional: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinUsage {
    Bidirectional,
    Unspecified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralParam {
    pub name: String,
    pub attr: String,
    pub kind: ParamKind,
    pub default: Option<u32>,
    pub default_from: Option<String>,
    pub code: Option<DiagCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Khz,
    Hz,
    Number,
    Bits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralSlot {
    pub name: String,
    pub capability: String,
    pub table: String,
    pub unit: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindingContract {
    pub style: BindingStyle,
    pub unique_param: Option<UniqueParam>,
    pub single_peer: bool,
    pub match_project_runtime: bool,
    pub whole_block_mode: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BindingStyle {
    #[default]
    None,
    Address,
    SpiConfig,
    Pool,
    Rmt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueParam {
    pub name: String,
    pub code: DiagCode,
    pub noun: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Codegen {
    pub runtimes: Vec<CodegenRuntime>,
    pub device: Vec<DeviceValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenRuntime {
    pub mode: CodegenMode,
    pub constructors: Vec<String>,
    pub storage: Option<String>,
    pub shared_storage: Option<String>,
    pub shared_prelude: Option<String>,
    pub endpoints: Vec<EndpointTemplate>,
    pub raw_type: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodegenMode {
    Blocking,
    Async,
}

impl CodegenMode {
    pub fn word(self) -> &'static str {
        match self {
            CodegenMode::Blocking => "blocking",
            CodegenMode::Async => "async",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointTemplate {
    pub when: Option<(String, String)>,
    pub template: String,
}

impl CodegenRuntime {
    pub fn templates(&self) -> Vec<&str> {
        let mut templates: Vec<&str> = self.constructors.iter().map(String::as_str).collect();
        templates.extend(self.storage.as_deref());
        templates.extend(self.shared_storage.as_deref());
        templates.extend(self.shared_prelude.as_deref());
        templates.extend(
            self.endpoints
                .iter()
                .map(|endpoint| endpoint.template.as_str()),
        );
        templates.extend(self.raw_type.as_deref());
        templates.extend(self.raw.as_deref());
        templates
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceValue {
    pub name: String,
    pub kind: DeviceValueKind,
    pub from: Option<String>,
    pub direction: Option<PinDirection>,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceValueKind {
    Slot,
    Param,
    Pin,
    Text,
    Flag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDirection {
    Input,
    Output,
    Bidirectional,
    OpenDrain,
}

impl PinDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            PinDirection::Input => "input",
            PinDirection::Output => "output",
            PinDirection::Bidirectional => "bidirectional",
            PinDirection::OpenDrain => "open_drain",
        }
    }
}

// ----------------------------------------------------------------- capability

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Int,
    Text,
    Flag,
    Enum,
    Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDef {
    pub name: String,
    pub attributes: BTreeMap<String, AttributeDef>,
    pub binding_attributes: BTreeMap<String, AttributeDef>,
    pub slots: Vec<String>,
    pub provides: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeDef {
    pub name: String,
    pub kind: ValueKind,
    pub required: bool,
    pub default: Option<String>,
    pub allowed: Vec<String>,
    pub range: Option<(u64, u64)>,
}

// ------------------------------------------------------------------- loading

pub fn load(src: &str) -> Result<Schema, Vec<SchemaError>> {
    load_all(&[src])
}

pub fn load_all(sources: &[&str]) -> Result<Schema, Vec<SchemaError>> {
    let mut schema = Schema::new();
    let mut errors = Vec::new();
    for src in sources {
        parse_into(&mut schema, src, &mut errors);
    }
    attach_peripherals(&mut schema, &mut errors);
    schema.capabilities = build_capabilities(&schema);
    check_references(&schema, &mut errors);
    check_compositions(&schema, &mut errors);
    if errors.is_empty() {
        Ok(schema)
    } else {
        errors.sort_by_key(|e| e.span.start);
        Err(errors)
    }
}

pub fn load_composed(sources: &[(String, String)]) -> Result<Schema, Vec<SchemaError>> {
    let mut schema = Schema::new();
    let mut errors = Vec::new();
    for (label, text) in sources {
        let mut one = Schema::new();
        one.sections = schema.sections.clone();
        let inherited = schema.peripherals.len();
        one.peripherals = schema.peripherals.clone();
        parse_into(&mut one, text, &mut errors);
        one.peripherals.drain(..inherited);
        if let Err(duplicates) = schema.extend(one, label) {
            errors.extend(duplicates);
        }
    }
    attach_peripherals(&mut schema, &mut errors);
    schema.capabilities = build_capabilities(&schema);
    check_references(&schema, &mut errors);
    check_compositions(&schema, &mut errors);
    if errors.is_empty() {
        Ok(schema)
    } else {
        errors.sort_by_key(|e| e.span.start);
        Err(errors)
    }
}

/// The bundled schema with `extra` sources composed after it.
///
/// This is the runtime path for project-local driver manifests: the base is
/// the already-baked schema, and each extra source is parsed and extended the
/// same way the build script composes the bundled files.
pub fn extend_composed(
    base: &Schema,
    extra: &[(String, String)],
) -> Result<Schema, Vec<SchemaError>> {
    let mut schema = base.clone();
    let mut errors = Vec::new();
    let base_peripherals = std::mem::take(&mut schema.peripherals);
    for (label, text) in extra {
        let mut one = Schema::new();
        one.sections = schema.sections.clone();
        one.peripherals = base_peripherals.clone();
        one.peripherals.extend(schema.peripherals.iter().cloned());
        let inherited = one.peripherals.len();
        parse_into(&mut one, text, &mut errors);
        one.peripherals.drain(..inherited);
        if let Err(duplicates) = schema.extend(one, label) {
            errors.extend(duplicates);
        }
    }
    let new_peripherals = std::mem::take(&mut schema.peripherals);
    schema.peripherals = new_peripherals;
    attach_peripherals(&mut schema, &mut errors);
    let attached_new = std::mem::take(&mut schema.peripherals);
    schema.peripherals = base_peripherals;
    schema.peripherals.extend(attached_new);
    schema.capabilities = build_capabilities(&schema);
    check_references(&schema, &mut errors);
    check_compositions(&schema, &mut errors);
    if errors.is_empty() {
        Ok(schema)
    } else {
        errors.sort_by_key(|e| e.span.start);
        Err(errors)
    }
}

fn parse_into(schema: &mut Schema, src: &str, errors: &mut Vec<SchemaError>) {
    let doc = match super::kdl_read::KdlDocument::parse_v2(src) {
        Ok(doc) => doc,
        Err(syntax) => {
            if syntax.is_empty() {
                errors.push(err(0..0, "invalid KDL", "the file is not valid KDL v2"));
            } else {
                for error in syntax {
                    errors.push(err(error.span, "invalid KDL", error.message));
                }
            }
            return;
        }
    };
    for node in &doc.nodes {
        match node.name.as_str() {
            "section" => parse_section(node, schema, errors),
            "element" => parse_element(node, schema, errors),
            "driver" => super::driver_parse::parse_driver(node, schema, errors),
            "peripheral" => parse_peripheral(node, schema, errors),
            "required" | "options" => parse_options(node, schema, errors),
            other => errors.push(err(
                node_range(node),
                format!("unknown top-level node `{other}`"),
                "expected `section`, `element` or `options`",
            )),
        }
    }
}

fn parse_section(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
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
        match child.name.as_str() {
            "summary" | "description" => {
                let is_summary = child.name == "summary";
                let slot = if is_summary {
                    &mut summary
                } else {
                    &mut description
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

fn parse_element(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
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
        match child.name.as_str() {
            "summary" | "description" => {
                let is_summary = child.name == "summary";
                let slot = if is_summary {
                    &mut summary
                } else {
                    &mut description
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
                format!("`{}` is part of the removed v1 driver format", child.name),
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

fn parse_recipe(
    node: &KdlNode,
    tag: &str,
    section: &str,
    attrs: &[AttrDef],
    errors: &mut Vec<SchemaError>,
) -> Option<Recipe> {
    let span = node_range(node);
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
    if examples.iter().any(|example| &example.title == title) {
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
    if attrs.iter().any(|attr| attr.name == name) {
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
    for entry in node
        .entries
        .iter()
        .filter(|entry| entry.name.as_deref() == Some("required"))
    {
        match entry.value.as_bool() {
            Some(value) => required = value,
            None => errors.push(err(
                entry_range(entry),
                "`required` must be #true or #false",
                "KDL v2 booleans are #true / #false",
            )),
        }
    }
    let default = props(node, "default", errors).into_iter().next();
    let range = match props(node, "range", errors).into_iter().next() {
        Some((text, span)) => match parse_range::<u32>(&text) {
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
        match child.name.as_str() {
            "choices" => {
                for (choice, _) in positional_strings(child, errors) {
                    choices.push(choice);
                }
            }
            "help" => match positional_strings(child, errors).into_iter().next() {
                Some((text, _)) => help = Some(text),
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
        .map(|(target, _)| target)
        .collect();
    let of = props(node, "of", errors).into_iter().next();
    let kind = build_kind(&name, &kind_name, kind_span, choices, to, of, errors);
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

// -------------------------------------------------------------------- options

fn parse_options(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    match node.name.as_str() {
        "required" => {}
        "options" => {
            for child in children(node) {
                if child.name != "option" {
                    errors.push(err(
                        node_range(child),
                        format!("unknown node `{}` in `options`", child.name),
                        "expected `option`",
                    ));
                    continue;
                }
                parse_option(child, schema, errors);
            }
        }
        _ => {}
    }
}

fn parse_option(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "option has no name",
            "write `option \"name\" ...`",
        ));
        return;
    }
    let (name, name_span) = names.remove(0);
    if schema.get(&name).is_some() {
        errors.push(err(
            name_span,
            format!("duplicate option `{name}`"),
            "each option may be defined once",
        ));
        return;
    }
    let mut def = OptionDef {
        name: name.clone(),
        display_name: None,
        help: None,
        kind: Kind::Bool,
        default: None,
        requires: Requires::default(),
        compat: Compat::default(),
        selection_group: None,
        derived: false,
        span,
    };
    let mut kind_name = "bool".to_string();
    let mut kind_span = def.span.clone();
    let mut default_entry = None;
    for entry in node.entries.iter().filter(|entry| entry.name.is_some()) {
        let key = entry.name.as_deref().unwrap_or("");
        match key {
            "display_name" | "selection_group" | "kind" => match entry.value.as_string() {
                Some(value) => match key {
                    "display_name" => def.display_name = Some(value.to_string()),
                    "selection_group" => def.selection_group = Some(value.to_string()),
                    _ => {
                        kind_name = value.to_string();
                        kind_span = entry_range(entry);
                    }
                },
                None => errors.push(err(
                    entry_range(entry),
                    format!("`{key}` must be a string"),
                    "quote it",
                )),
            },
            "requires_nightly" | "derived" => match entry.value.as_bool() {
                Some(value) if key == "derived" => def.derived = value,
                Some(value) => def.requires.nightly = value,
                None => errors.push(err(
                    entry_range(entry),
                    format!("`{key}` must be #true or #false"),
                    "KDL v2 booleans are #true / #false",
                )),
            },
            "default" => default_entry = Some(entry),
            other => errors.push(err(
                entry_range(entry),
                format!("unknown property `{other}` on option `{name}`"),
                "expected display_name, selection_group, requires_nightly, derived, kind or default",
            )),
        }
    }
    let mut choices = Vec::new();
    for child in children(node) {
        match child.name.as_str() {
            "help" => {
                if let Some((text, _)) = positional_strings(child, errors).into_iter().next() {
                    def.help = Some(text);
                }
            }
            "requires" => {
                for (target, _) in positional_strings(child, errors) {
                    def.requires.options.push(target);
                }
            }
            "requires_tools" => {
                for (tool, _) in positional_strings(child, errors) {
                    def.requires.tools.push(tool);
                }
            }
            "choices" => {
                for (choice, _) in positional_strings(child, errors) {
                    choices.push(choice);
                }
            }
            "compatible" => {
                let mut chips = Vec::new();
                for chip in children(child) {
                    if chip.name == "chip" {
                        for (name, _) in positional_strings(chip, errors) {
                            chips.push(name);
                        }
                    } else {
                        errors.push(err(
                            node_range(chip),
                            format!("unknown node `{}` in `compatible`", chip.name),
                            "expected `chip \"name\" ...`",
                        ));
                    }
                }
                def.compat.chips = Some(chips);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in option `{name}`"),
                "expected help, requires, requires_tools, compatible or choices",
            )),
        }
    }
    def.kind = match kind_name.as_str() {
        "bool" => Kind::Bool,
        "string" => Kind::String,
        "list" => Kind::List,
        "choice" => {
            if choices.is_empty() {
                errors.push(err(
                    kind_span.clone(),
                    format!("choice option `{name}` has no choices"),
                    "add `choices \"a\" \"b\"` inside the option",
                ));
            }
            Kind::Choice(choices)
        }
        other => {
            errors.push(err(
                kind_span,
                format!("unknown kind \"{other}\""),
                "expected bool, string, choice or list",
            ));
            Kind::Bool
        }
    };
    def.default = match (&def.kind, default_entry) {
        (Kind::Bool, None) => Some(OptValue::Bool(false)),
        (Kind::Bool, Some(entry)) => match entry.value.as_bool() {
            Some(value) => Some(OptValue::Bool(value)),
            None => {
                errors.push(err(
                    entry_range(entry),
                    "bool default must be #true or #false",
                    "KDL v2 booleans are #true / #false",
                ));
                None
            }
        },
        (Kind::String, Some(entry)) => match entry.value.as_string() {
            Some(value) => Some(OptValue::Str(value.to_string())),
            None => {
                errors.push(err(
                    entry_range(entry),
                    "string default must be a string",
                    "quote it",
                ));
                None
            }
        },
        (Kind::Choice(choices), Some(entry)) => match entry.value.as_string() {
            Some(value) if choices.iter().any(|choice| choice == value) => {
                Some(OptValue::Str(value.to_string()))
            }
            _ => {
                errors.push(err(
                    entry_range(entry),
                    "default is not one of the choices",
                    format!("choices: {}", choices.join(", ")),
                ));
                None
            }
        },
        (Kind::List, Some(entry)) => {
            errors.push(err(
                entry_range(entry),
                "list options cannot have a default",
                "remove `default=`",
            ));
            None
        }
        (_, None) => None,
    };
    schema.options.push(def);
}

// ------------------------------------------------------------------- services

fn service_expr_ok(text: &str, slot: &str) -> bool {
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
    }
    let _ = slot;
    paren == 0
        && bracket == 0
        && brace == 0
        && !matches!(
            trimmed.chars().last(),
            Some('+' | '-' | '*' | '/' | '%' | '=' | '.' | ',' | ':')
        )
        && !trimmed
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| matches!(word, "fn" | "struct" | "impl"))
}

fn parse_service_recipe(
    node: &KdlNode,
    tag: &str,
    section: &str,
    attrs: &[AttrDef],
    errors: &mut Vec<SchemaError>,
) -> Option<ServiceRecipe> {
    let span = node_range(node);
    if section != "services" {
        errors.push(err(
            span,
            "`service_recipe` is for services",
            "only an element in `# services` rides on a network provider",
        ));
        return None;
    }
    if !attrs
        .iter()
        .any(|attr| attr.name == "id" && attr.kind == AttrKind::Ident)
    {
        errors.push(err(
            span.clone(),
            format!("`service_recipe` element `{tag}` has no `id`"),
            "write `attr \"id\" kind=\"ident\" required=#true`",
        ));
    }
    for name in [
        "network",
        "feature",
        "type",
        "new",
        "storage",
        "config",
        "heap_bytes",
        "requires_embassy",
    ] {
        if children(node)
            .iter()
            .filter(|child| child.name == name)
            .count()
            > 1
        {
            errors.push(err(
                node_range(node),
                format!("`{name}` given twice"),
                "keep one",
            ));
        }
    }
    let Some((network, network_span)) = child_string(node, "network", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `network`",
            "name the element's `ref` attribute, e.g. `network \"network\"`",
        ));
        return None;
    };
    if !attrs
        .iter()
        .any(|attr| attr.name == network && matches!(attr.kind, AttrKind::Ref { .. }))
    {
        errors.push(err(
            network_span,
            format!("`<{tag}>` has no ref attribute `{network}`"),
            "`network` must name the element's `$` reference attribute",
        ));
        return None;
    }
    let Some((feature, feature_span)) = child_string(node, "feature", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `feature`",
            "name the `espforge-runtime` feature, e.g. `feature \"ntp\"`",
        ));
        return None;
    };
    if feature.is_empty() {
        errors.push(err(
            feature_span,
            "`feature` is empty",
            "name the `espforge-runtime` feature",
        ));
        return None;
    }
    let Some((ty, ty_span)) = child_string(node, "type", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `type`",
            "name the field's Rust type, e.g. `type \"espforge_runtime::NtpClient\"`",
        ));
        return None;
    };
    if !is_rust_path(&ty) {
        errors.push(err(
            ty_span,
            "`type` must be a Rust path such as `espforge_runtime::NtpClient`",
            "segments are identifiers separated by `::`",
        ));
        return None;
    }
    let Some((new, new_span)) = child_string(node, "new", errors) else {
        errors.push(err(
            span.clone(),
            "`service_recipe` has no `new`",
            "name the constructor, e.g. `new \"espforge_runtime::NtpClient::new\"`",
        ));
        return None;
    };
    if !is_rust_path(&new) {
        errors.push(err(
            new_span,
            "`new` must be a Rust path such as `espforge_runtime::NtpClient::new`",
            "segments are identifiers separated by `::`",
        ));
        return None;
    }
    let storage = match child_string(node, "storage", errors) {
        Some((storage, storage_span)) => {
            if !is_rust_path(&storage) {
                errors.push(err(
                    storage_span,
                    "`storage` must be a Rust path such as `espforge_runtime::HttpClientStorage`",
                    "segments are identifiers separated by `::`",
                ));
                return None;
            }
            Some(storage)
        }
        None => None,
    };
    let config = match child_string(node, "config", errors) {
        Some((config, config_span)) => {
            if !is_rust_path(&config) {
                errors.push(err(
                    config_span,
                    "`config` must be a Rust path such as `espforge_runtime::NtpConfig`",
                    "segments are identifiers separated by `::`",
                ));
                return None;
            }
            Some(config)
        }
        None => None,
    };
    let heap_bytes = match children(node)
        .iter()
        .find(|child| child.name == "heap_bytes")
    {
        Some(child) => match positional_u32(child, errors) {
            Some(0) => {
                errors.push(err(
                    node_range(child),
                    "`heap_bytes` must be positive",
                    "give the number of bytes the service needs",
                ));
                None
            }
            bytes => bytes,
        },
        None => None,
    };
    let requires_embassy = child_flag(node, "requires_embassy", true, errors);
    let mut fields: Vec<ServiceField> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    for child in children(node) {
        match child.name.as_str() {
            "network" | "feature" | "type" | "new" | "storage" | "config" | "heap_bytes"
            | "requires_embassy" => {}
            "field" => parse_service_field(child, tag, attrs, &mut fields, errors),
            "arg" => {
                let mut names = positional_strings(child, errors);
                if names.is_empty() {
                    errors.push(err(
                        node_range(child),
                        "`arg` has no name",
                        "write `arg \"attr\"`",
                    ));
                    continue;
                }
                let (name, name_span) = names.remove(0);
                if args.contains(&name) {
                    errors.push(err(
                        name_span,
                        format!("duplicate `arg` `{name}`"),
                        "each argument is declared once",
                    ));
                } else if !attrs.iter().any(|attr| attr.name == name) {
                    errors.push(err(
                        name_span,
                        format!("`<{tag}>` has no attribute `{name}`"),
                        "an `arg` reads one of the element's own attributes",
                    ));
                } else {
                    args.push(name);
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `service_recipe` of `{tag}`"),
                "expected network, feature, type, new, storage, config, heap_bytes, \
                 requires_embassy, field or arg",
            )),
        }
    }
    let consts: Vec<&ServiceField> = fields.iter().filter(|field| field.is_const).collect();
    for field in consts.iter().skip(1) {
        errors.push(err(
            field.span.clone(),
            "more than one `const` field",
            "a recipe parameterizes its Rust types with one value",
        ));
    }
    for attr in attrs {
        if attr.name == "id" || attr.name == network {
            continue;
        }
        if !fields.iter().any(|field| field.name == attr.name) && !args.contains(&attr.name) {
            errors.push(err(
                attr.span.clone(),
                format!(
                    "`{tag}.{}` has no `field` or `arg` in `service_recipe`",
                    attr.name
                ),
                "a service recipe names every attribute except `id` and its `network`",
            ));
        }
    }
    let _ = ty_span;
    Some(ServiceRecipe {
        network,
        feature,
        ty,
        new,
        storage,
        config,
        heap_bytes,
        requires_embassy,
        fields,
        args,
        span,
    })
}

fn parse_service_field(
    node: &KdlNode,
    tag: &str,
    attrs: &[AttrDef],
    fields: &mut Vec<ServiceField>,
    errors: &mut Vec<SchemaError>,
) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(span, "`field` has no name", "write `field \"attr\"`"));
        return;
    }
    let (name, name_span) = names.remove(0);
    if fields.iter().any(|field| field.name == name) {
        errors.push(err(
            name_span,
            format!("duplicate `field` `{name}`"),
            "each config field is declared once",
        ));
        return;
    }
    let Some(declared) = attrs.iter().find(|attr| attr.name == name) else {
        errors.push(err(
            name_span,
            format!("`<{tag}>` has no attribute `{name}`"),
            "a `field` reads one of the element's own attributes",
        ));
        return;
    };
    let expr = prop(node, "as", errors).map(|(expr, expr_span)| {
        if !service_expr_ok(&expr, &name) {
            errors.push(err(
                expr_span,
                format!("`as=\"{expr}\"` is not a Rust expression"),
                "write a Rust expression such as `timeout_ms as u64`",
            ));
        }
        expr
    });
    let min = prop_u32(node, "min", errors);
    let range = match prop(node, "range", errors) {
        Some((text, range_span)) => match parse_range::<u32>(&text) {
            Some((low, high)) if low <= high => Some((low, high)),
            _ => {
                errors.push(err(
                    range_span,
                    format!("range `{text}` is not `low..=high`"),
                    "write two unsigned integers separated by `..=`, as in `range=\"1..=65535\"`",
                ));
                None
            }
        },
        None => None,
    };
    let non_empty = prop_flag_checked(node, "non_empty", errors).unwrap_or(false);
    let is_const = prop_flag_checked(node, "const", errors).unwrap_or(false);
    if is_const {
        if expr.is_some() {
            errors.push(err(
                span.clone(),
                format!("`const` field `{name}` has an `as=`"),
                "a `const` value is not written into the config, so it has no expression",
            ));
        }
        if declared.kind != AttrKind::U32 {
            errors.push(err(
                span.clone(),
                format!(
                    "`const` needs a `u32` attribute, but `{tag}.{name}` is {}",
                    declared.kind.display()
                ),
                "declare the attribute `kind=\"u32\"`",
            ));
        }
        if declared.default.is_none() {
            errors.push(err(
                span.clone(),
                format!("`const` field `{name}` needs a `default`"),
                "a project that omits the attribute still needs a value",
            ));
        }
    }
    for child in children(node) {
        errors.push(err(
            node_range(child),
            format!("unknown node `{}` in `field` `{name}`", child.name),
            "a `field` is a name plus `as=`, `min=`, `range=`, `non_empty=` and `const=`",
        ));
    }
    if let Some((low, high)) = range
        && let Some(minimum) = min
        && minimum > high
    {
        errors.push(err(
            span.clone(),
            format!("`min={minimum}` is above `range=\"{low}..={high}\"`"),
            "lower the minimum or widen the range",
        ));
    }
    fields.push(ServiceField {
        name,
        expr,
        min,
        range,
        non_empty,
        is_const,
        span,
    });
}

fn prop_flag_checked(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node
        .entries
        .iter()
        .find(|entry| entry.name.as_deref() == Some(key))?;
    let value = entry.value.as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{key}` must be `#true` or `#false`"),
            "write it as a KDL boolean",
        ));
    }
    value
}

// ---------------------------------------------------------------- peripherals

const SLOT_TABLES: &[&str] = &[
    "ledc_timers",
    "ledc_channels",
    "pcnt_units",
    "rmt_tx_channels",
    "rmt_rx_channels",
];

pub fn parse_peripheral(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "peripheral has no tag",
            "write `peripheral \"i2c\" { .. }`",
        ));
        return;
    }
    let (tag, _) = names.remove(0);
    let mut format_version = None;
    let mut requires_runtime = false;
    let mut summary = None;
    let mut description = None;
    let mut attrs = Vec::new();
    let mut examples = Vec::new();
    let mut see_also = Vec::new();
    let mut dependencies = Vec::new();
    let mut provides = None;
    let mut kind = None;
    let mut exclusive = None;
    let mut chip_gate = None;
    let mut runtime_feature = None;
    let mut binding = None;
    let mut ids = None;
    let mut peripheral = None;
    let mut pins = Vec::new();
    let mut params = Vec::new();
    let mut slots = Vec::new();
    let mut codegen = None;
    let mut invalid_id = None;
    let mut invalid_pin = None;
    let mut invalid_frequency = None;
    let mut unsupported = None;
    let mut table_noun = None;
    let mut noun = None;

    for child in children(node) {
        match child.name.as_str() {
            "format_version" => match child.positional().next().and_then(|entry| {
                entry
                    .value
                    .as_integer()
                    .or_else(|| entry.value.as_string().and_then(|s| s.parse().ok()))
            }) {
                Some(2) => format_version = Some(2),
                _ => errors.push(err(
                    node_range(child),
                    "`format_version` must be 2",
                    "a peripheral declares `format_version 2`",
                )),
            },
            "requires_runtime" => {
                if requires_runtime {
                    errors.push(err(
                        node_range(child),
                        "`requires_runtime` given twice",
                        "keep one",
                    ));
                } else {
                    requires_runtime = true;
                    parse_requires_runtime(child, errors);
                }
            }
            "summary" | "description" => {
                let is_summary = child.name == "summary";
                let slot = if is_summary {
                    &mut summary
                } else {
                    &mut description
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
            "attr" => parse_attr(child, &mut attrs, errors),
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
            "dependency" => {
                if let Some(dependency) = super::deps::parse_dependency(child, &tag, false, errors)
                {
                    if dependencies
                        .iter()
                        .any(|known: &Dependency| known.package == dependency.package)
                    {
                        errors.push(err(
                            node_range(child),
                            format!("duplicate dependency `{}`", dependency.package),
                            "each crate is declared once",
                        ));
                    } else {
                        dependencies.push(dependency);
                    }
                }
            }
            "provides" => {
                let value = positional_strings(child, errors).into_iter().next();
                match value {
                    Some((value, _)) if is_interface_name(&value) => provides = Some(value),
                    Some((value, value_span)) => errors.push(err(
                        value_span,
                        format!("`{value}` is not an interface name"),
                        "lowercase letters, digits and `_`",
                    )),
                    None => errors.push(err(
                        node_range(child),
                        "`provides` takes a string",
                        "write `provides \"i2c\"`",
                    )),
                }
            }
            "kind" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "singleton" => kind = Some(PeripheralKind::Singleton),
                    "pool" => kind = Some(PeripheralKind::Pool),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a peripheral kind"),
                        "write `kind \"singleton\"` or `kind \"pool\"`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`kind` takes a string",
                    "write `kind \"singleton\"`",
                )),
            },
            "exclusive" => {
                if exclusive.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`exclusive` given twice",
                        "keep one",
                    ));
                } else {
                    exclusive = flag_node(child, errors);
                }
            }
            "chip_gate" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if value.starts_with("soc_has_") || !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a chip gate"),
                            "write the symbol without its `soc_has_` prefix (`ledc`)",
                        ));
                    } else {
                        chip_gate = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`chip_gate` takes the symbol",
                    "write `chip_gate \"ledc\"`",
                )),
            },
            "runtime_feature" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a runtime feature"),
                            "lowercase letters, digits and `_`",
                        ));
                    } else {
                        runtime_feature = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`runtime_feature` takes the feature name",
                    "write `runtime_feature \"rmt\"`",
                )),
            },
            "binding" => {
                if binding.is_some() {
                    errors.push(err(node_range(child), "`binding` given twice", "keep one"));
                } else {
                    binding = parse_binding(child, errors);
                }
            }
            "ids" => {
                if ids.is_some() {
                    errors.push(err(node_range(child), "`ids` given twice", "keep one"));
                } else {
                    ids = parse_ids(child, errors);
                }
            }
            "peripheral" => {
                if peripheral.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`peripheral` given twice",
                        "keep one",
                    ));
                } else {
                    peripheral = parse_peripheral_name(child, errors);
                }
            }
            "pin" => {
                if let Some((pin, pin_span)) = parse_pin(child, errors) {
                    if pins
                        .iter()
                        .any(|known: &PeripheralPin| known.name == pin.name)
                    {
                        errors.push(err(
                            pin_span,
                            format!("duplicate `pin` `{}`", pin.name),
                            "each pin is declared once",
                        ));
                    } else {
                        pins.push(pin);
                    }
                }
            }
            "param" => {
                if let Some((param, param_span)) = parse_param(child, errors) {
                    if params
                        .iter()
                        .any(|known: &PeripheralParam| known.name == param.name)
                    {
                        errors.push(err(
                            param_span,
                            format!("duplicate `param` `{}`", param.name),
                            "each parameter is declared once",
                        ));
                    } else {
                        params.push(param);
                    }
                }
            }
            "slot" => {
                if let Some((slot, slot_span)) = parse_slot(child, errors) {
                    if slots.iter().any(|known: &PeripheralSlot| {
                        known.name == slot.name && known.capability == slot.capability
                    }) {
                        errors.push(err(
                            slot_span,
                            format!(
                                "duplicate `slot` `{}` for capability `{}`",
                                slot.name, slot.capability
                            ),
                            "each pool is declared once per capability",
                        ));
                    } else {
                        slots.push(slot);
                    }
                }
            }
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(node_range(child), "`codegen` given twice", "keep one"));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "diagnostics" => {
                invalid_id = code_prop(child, "invalid_id", errors);
                invalid_pin = code_prop(child, "invalid_pin", errors);
                invalid_frequency = code_prop(child, "invalid_frequency", errors);
                unsupported = code_prop(child, "unsupported", errors);
                table_noun = prop(child, "table_noun", errors).map(|(value, _)| value);
                noun = prop(child, "noun", errors).map(|(value, _)| value);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in peripheral `{tag}`"),
                "expected format_version, requires_runtime, summary, description, attr, example, \
                 see_also, dependency, provides, kind, exclusive, chip_gate, runtime_feature, ids, \
                 peripheral, pin, param, slot, codegen, binding or diagnostics",
            )),
        }
    }

    if format_version.is_none() {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `format_version`"),
            "write `format_version 2`",
        ));
    }
    let Some(exclusive) = exclusive else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `exclusive`"),
            "write `exclusive #true` or `exclusive #false`",
        ));
        return;
    };
    let Some(ids) = ids else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `ids`"),
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return;
    };
    let Some(peripheral) = peripheral else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `peripheral`"),
            "write `peripheral from=\"id\"`",
        ));
        return;
    };
    let Some(invalid_id) = invalid_id else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_id` code"),
            "name the diagnostic an invalid id reports",
        ));
        return;
    };
    let Some(invalid_pin) = invalid_pin else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_pin` code"),
            "name the diagnostic an invalid pin reports",
        ));
        return;
    };
    let Some(invalid_frequency) = invalid_frequency else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_frequency` code"),
            "name the diagnostic an invalid frequency reports",
        ));
        return;
    };
    for param in &params {
        if let Some(from) = &param.default_from {
            if !matches!(from.as_str(), "rmt_base_khz") {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`param \"{}\"` names unknown `default_from=\"{from}\"`",
                        param.name
                    ),
                    "use `rmt_base_khz`",
                ));
            }
            if param.default.is_some() {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`param \"{}\"` declares both `default` and `default_from`",
                        param.name
                    ),
                    "keep one default source",
                ));
            }
        }
    }
    if let Some(codegen) = &codegen {
        validate_peripheral_codegen(codegen, &pins, &params, span.clone(), errors);
    }
    schema.peripherals.push(PeripheralDecl {
        tag,
        provides: provides.unwrap_or_default(),
        summary,
        description,
        attrs,
        examples,
        see_also,
        dependencies,
        kind: kind.unwrap_or(PeripheralKind::Singleton),
        ids,
        peripheral,
        pins,
        params,
        slots,
        codegen,
        chip_gate,
        runtime_feature,
        binding: binding.unwrap_or_default(),
        exclusive,
        invalid_id,
        invalid_pin,
        invalid_frequency,
        unsupported,
        table_noun,
        noun: noun.unwrap_or_default(),
        source: None,
        span,
    });
}

fn flag_node(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node.positional().next()?;
    let value = entry.value.as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{}` takes `#true` or `#false`", node.name),
            "write it as a KDL boolean",
        ));
    }
    value
}

fn flag_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node
        .entries
        .iter()
        .find(|entry| entry.name.as_deref() == Some(key))?;
    let value = entry.value.as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{key}` must be `#true` or `#false`"),
            "write it as a KDL boolean",
        ));
    }
    value
}

fn code_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<DiagCode> {
    let (code, code_span) = prop(node, key, errors)?;
    match codes::ALL.iter().find(|known| known.as_str() == code) {
        Some(known) => Some(*known),
        None => {
            errors.push(err(
                code_span,
                format!("`{code}` is not a diagnostic code this workspace defines"),
                "see espforge-diagnostics/src/codes.rs",
            ));
            None
        }
    }
}

fn parse_ids(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<IdRule> {
    let span = node_range(node);
    let prefix = positional_strings(node, errors)
        .into_iter()
        .next()
        .map(|(value, _)| value);
    let family =
        prop(node, "family", errors).and_then(|(text, text_span)| match parse_range::<u8>(&text) {
            Some((low, high)) if low <= high => Some((low, high)),
            _ => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not an id range"),
                    "write `family=\"0..=2\"`",
                ));
                None
            }
        });
    let fixed = prop(node, "fixed", errors).map(|(value, _)| value);
    let instances = prop(node, "instances", errors).map(|(value, _)| value);
    let limit = match prop(node, "limit", errors) {
        None => IdLimit::Chip,
        Some((value, value_span)) => match value.as_str() {
            "chip" => IdLimit::Chip,
            "offered" => IdLimit::Offered,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not an id limit"),
                    "write `limit=\"chip\"` or `limit=\"offered\"`",
                ));
                return None;
            }
        },
    };
    let Some(prefix) = prefix else {
        errors.push(err(
            span,
            "`ids` takes its prefix as a string",
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return None;
    };
    let any = flag_prop(node, "any", errors).unwrap_or(false);
    let chosen = usize::from(family.is_some()) + usize::from(fixed.is_some()) + usize::from(any);
    if chosen != 1 {
        errors.push(err(
            span,
            "`ids` needs exactly one of `family`, `fixed` and `any`",
            "a family numbers its ids; a fixed rule names the one id; `any=#true` accepts a label",
        ));
        return None;
    }
    if let Some(instances) = &instances
        && !matches!(instances.as_str(), "i2c" | "spi" | "uart")
    {
        errors.push(err(
            node_range(node),
            format!("`{instances}` is not a chip instance table"),
            "use `i2c`, `spi` or `uart`",
        ));
        return None;
    }
    Some(IdRule {
        prefix,
        family,
        fixed,
        instances,
        any,
        limit,
    })
}

fn parse_peripheral_name(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<PeripheralName> {
    let span = node_range(node);
    if let Some((name, _)) = prop(node, "fixed", errors) {
        return Some(PeripheralName::Fixed(name));
    }
    match prop(node, "from", errors) {
        Some((value, _)) if value == "id" => Some(PeripheralName::Id),
        Some((value, _)) if value == "attr" => match prop(node, "attr", errors) {
            Some((attr, _)) => Some(PeripheralName::Attr(attr)),
            None => {
                errors.push(err(
                    span,
                    "`from=\"attr\"` needs `attr=\"..\"`",
                    "name the attribute that carries the peripheral name",
                ));
                None
            }
        },
        Some((value, value_span)) => {
            errors.push(err(
                value_span,
                format!("`{value}` is not a peripheral source"),
                "write `from=\"id\"`, `from=\"attr\"` or `fixed=\"RMT\"`",
            ));
            None
        }
        None => {
            errors.push(err(
                span,
                "`peripheral` needs a source",
                "write `peripheral from=\"id\"`",
            ));
            None
        }
    }
}

fn parse_pin(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralPin, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`pin` takes its name",
            "write `pin \"sda\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`pin \"{name}\"` has no `attr`"),
            "name the element attribute that carries its GPIO number",
        ));
        return None;
    };
    let usage = match prop(node, "usage", errors) {
        None => PinUsage::Bidirectional,
        Some((value, value_span)) => match value.as_str() {
            "bidirectional" => PinUsage::Bidirectional,
            "unspecified" => PinUsage::Unspecified,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a pin usage"),
                    "write `usage=\"bidirectional\"` or `usage=\"unspecified\"`",
                ));
                return None;
            }
        },
    };
    let optional = flag_prop(node, "optional", errors).unwrap_or(false);
    Some((
        PeripheralPin {
            name,
            attr,
            usage,
            optional,
        },
        span,
    ))
}

fn parse_param(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralParam, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`param` takes its name",
            "write `param \"frequency\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `attr`"),
            "name the element attribute that carries its value",
        ));
        return None;
    };
    let Some((kind, kind_span)) = prop(node, "kind", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `kind`"),
            "write `kind=\"khz\"` or `kind=\"number\"`",
        ));
        return None;
    };
    let kind = match kind.as_str() {
        "khz" => ParamKind::Khz,
        "hz" => ParamKind::Hz,
        "number" => ParamKind::Number,
        "bits" => ParamKind::Bits,
        other => {
            errors.push(err(
                kind_span,
                format!("`{other}` is not a parameter kind"),
                "write `kind=\"khz\"`, `\"hz\"`, `\"number\"` or `\"bits\"`",
            ));
            return None;
        }
    };
    let code = code_prop(node, "code", errors);
    let default = match prop(node, "default", errors) {
        None => None,
        Some((text, text_span)) => match text.parse::<u32>() {
            Ok(value) => Some(value),
            Err(_) => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not a number"),
                    "write the default as a bare integer",
                ));
                None
            }
        },
    };
    let default_from = prop(node, "default_from", errors).map(|(value, _)| value);
    Some((
        PeripheralParam {
            name,
            attr,
            kind,
            default,
            default_from,
            code,
        },
        span,
    ))
}

fn parse_slot(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralSlot, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`slot` takes its name",
            "write `slot \"channel\"`",
        ));
        return None;
    };
    let Some((capability, _)) = prop(node, "capability", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `capability`"),
            "name the capability it serves (`pwm`)",
        ));
        return None;
    };
    let Some((table, _)) = prop(node, "table", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `table`"),
            "name the chip table its slot numbers come from",
        ));
        return None;
    };
    if !SLOT_TABLES.contains(&table.as_str()) {
        errors.push(err(
            node_range(node),
            format!("`{table}` is not a chip slot table"),
            format!("use one of: {}", SLOT_TABLES.join(", ")),
        ));
        return None;
    }
    let unit = flag_prop(node, "unit", errors).unwrap_or(false);
    Some((
        PeripheralSlot {
            name,
            capability,
            table,
            unit,
        },
        span,
    ))
}

fn parse_binding(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<BindingContract> {
    let span = node_range(node);
    let mut contract = BindingContract::default();
    let mut style = None;
    for child in children(node) {
        match child.name.as_str() {
            "style" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "none" => style = Some(BindingStyle::None),
                    "address" => style = Some(BindingStyle::Address),
                    "spi_config" => style = Some(BindingStyle::SpiConfig),
                    "pool" => style = Some(BindingStyle::Pool),
                    "rmt" => style = Some(BindingStyle::Rmt),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a binding style"),
                        "write `address`, `spi_config`, `pool`, `rmt` or `none`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`style` takes a name",
                    "write `style \"address\"`",
                )),
            },
            "unique_param" => {
                let Some((name, _)) = positional_strings(child, errors).into_iter().next()
                else {
                    errors.push(err(
                        node_range(child),
                        "`unique_param` takes the value it names",
                        "write `unique_param \"address\" code=\"E0708\"`",
                    ));
                    continue;
                };
                let Some(code) = code_prop(child, "code", errors) else {
                    errors.push(err(
                        node_range(child),
                        format!("`unique_param \"{name}\"` has no `code`"),
                        "name the diagnostic a duplicate reports",
                    ));
                    continue;
                };
                let noun = prop(child, "noun", errors)
                    .map(|(value, _)| value)
                    .unwrap_or_else(|| name.clone());
                contract.unique_param = Some(UniqueParam { name, code, noun });
            }
            "single_peer" => contract.single_peer = flag_node(child, errors).unwrap_or(false),
            "match_project_runtime" => {
                contract.match_project_runtime = flag_node(child, errors).unwrap_or(false)
            }
            "whole_block_mode" => {
                contract.whole_block_mode = flag_node(child, errors).unwrap_or(false)
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `binding`"),
                "expected style, unique_param, single_peer, match_project_runtime or whole_block_mode",
            )),
        }
    }
    let Some(style) = style else {
        errors.push(err(
            span,
            "`binding` has no `style`",
            "write `style \"address\"`",
        ));
        return None;
    };
    contract.style = style;
    Some(contract)
}

fn parse_codegen(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<Codegen> {
    let mut runtimes: Vec<CodegenRuntime> = Vec::new();
    let mut device: Vec<DeviceValue> = Vec::new();
    for child in children(node) {
        match child.name.as_str() {
            "runtime" => {
                if let Some(runtime) = parse_codegen_runtime(child, errors) {
                    if runtimes.iter().any(|known| known.mode == runtime.mode) {
                        errors.push(err(
                            node_range(child),
                            format!("duplicate `{}` runtime", runtime.mode.word()),
                            "each driver mode has one codegen block",
                        ));
                    } else {
                        runtimes.push(runtime);
                    }
                }
            }
            "device" => {
                for value in children(child) {
                    let kind = value.name.as_str();
                    if !matches!(kind, "pin" | "param" | "slot" | "text" | "flag") {
                        errors.push(err(
                            node_range(value),
                            format!("unknown node `{kind}` in `device`"),
                            "expected pin, param, slot, text or flag",
                        ));
                        continue;
                    }
                    let Some((name, name_span)) =
                        positional_strings(value, errors).into_iter().next()
                    else {
                        errors.push(err(
                            node_range(value),
                            "`device` value has no name",
                            "write `pin \"cs\"`",
                        ));
                        continue;
                    };
                    let from = prop(value, "from", errors).map(|(from, _)| from);
                    let choices: Vec<String> = props(value, "choices", errors)
                        .into_iter()
                        .flat_map(|(text, _)| {
                            text.split(['|', ','])
                                .map(|part| part.trim().to_string())
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    let direction = match prop(value, "direction", errors) {
                        None => None,
                        Some((text, text_span)) => match kind {
                            "pin" => match text.as_str() {
                                "input" => Some(PinDirection::Input),
                                "output" => Some(PinDirection::Output),
                                "bidirectional" => Some(PinDirection::Bidirectional),
                                "open_drain" | "open-drain" => Some(PinDirection::OpenDrain),
                                other => {
                                    errors.push(err(
                                        text_span,
                                        format!("`{other}` is not a pin direction"),
                                        "write `direction=\"input\"` or `direction=\"output\"`",
                                    ));
                                    None
                                }
                            },
                            _ => {
                                errors.push(err(
                                    text_span,
                                    format!("`{name}` is a `{kind}`, so it takes no `direction`"),
                                    "only a `pin` has a direction",
                                ));
                                None
                            }
                        },
                    };
                    if !choices.is_empty() && kind != "text" {
                        errors.push(err(
                            name_span.clone(),
                            format!("`{name}` is a `{kind}`, so it takes no `choices`"),
                            "only a `text` value lists choices",
                        ));
                    }
                    if from.is_some() && kind != "param" {
                        errors.push(err(
                            name_span.clone(),
                            format!("`{name}` is a `{kind}`, so it takes no `from`"),
                            "only a `param` falls back to a resource value",
                        ));
                    }
                    if device.iter().any(|known| known.name == name) {
                        errors.push(err(
                            name_span,
                            format!("duplicate `device` value `{name}`"),
                            "each binding value is declared once",
                        ));
                    } else {
                        device.push(DeviceValue {
                            name,
                            kind: match kind {
                                "slot" => DeviceValueKind::Slot,
                                "param" => DeviceValueKind::Param,
                                "pin" => DeviceValueKind::Pin,
                                "text" => DeviceValueKind::Text,
                                _ => DeviceValueKind::Flag,
                            },
                            from,
                            direction,
                            choices,
                        });
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `codegen`"),
                "expected `runtime` or `device`",
            )),
        }
    }
    if runtimes.is_empty() {
        errors.push(err(
            node_range(node),
            "`codegen` has no `runtime` block",
            "write `runtime \"blocking\" { .. }`",
        ));
        return None;
    }
    Some(Codegen { runtimes, device })
}

fn parse_codegen_runtime(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<CodegenRuntime> {
    let span = node_range(node);
    let mode = match positional_strings(node, errors).into_iter().next() {
        Some((value, value_span)) => match value.as_str() {
            "blocking" => CodegenMode::Blocking,
            "async" => CodegenMode::Async,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a driver mode"),
                    "write `runtime \"blocking\"` or `runtime \"async\"`",
                ));
                return None;
            }
        },
        None => {
            errors.push(err(
                span,
                "`runtime` takes its mode",
                "write `runtime \"blocking\" { .. }`",
            ));
            return None;
        }
    };
    let mut constructors = Vec::new();
    let mut storage = None;
    let mut shared_storage = None;
    let mut shared_prelude = None;
    let mut endpoints = Vec::new();
    let mut raw_type = None;
    let mut raw = None;
    for child in children(node) {
        let key = child.name.as_str();
        let Some((text, text_span)) = positional_strings(child, errors).into_iter().next() else {
            errors.push(err(
                node_range(child),
                format!("`{key}` takes its template as a string"),
                "write it as a raw string: `constructor #\"..\"#`",
            ));
            continue;
        };
        match key {
            "constructor" => constructors.push(text),
            "storage" => set_once(&mut storage, text, key, text_span, errors),
            "shared_storage" => set_once(&mut shared_storage, text, key, text_span, errors),
            "shared_prelude" => set_once(&mut shared_prelude, text, key, text_span, errors),
            "endpoint" => {
                let when = prop(child, "when", errors);
                let value = prop(child, "value", errors);
                let selector = match (when, value) {
                    (None, None) => None,
                    (Some((name, _)), Some((value, _))) => Some((name, value)),
                    _ => {
                        errors.push(err(
                            text_span,
                            "`endpoint` names only one of `when` and `value`",
                            "write both `when=\"direction\" value=\"tx\"`, or neither",
                        ));
                        None
                    }
                };
                endpoints.push(EndpointTemplate {
                    when: selector,
                    template: text,
                });
            }
            "raw_type" => set_once(&mut raw_type, text, key, text_span, errors),
            "raw" => set_once(&mut raw, text, key, text_span, errors),
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `runtime`"),
                "expected constructor, storage, shared_storage, shared_prelude, endpoint, \
                 raw_type or raw",
            )),
        }
    }
    if constructors.is_empty() {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `constructor` template", mode.word()),
            "name how the bus is built",
        ));
        return None;
    }
    if endpoints.is_empty() {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `endpoint` template", mode.word()),
            "name the expression a bound device receives",
        ));
        return None;
    }
    if raw_type.is_some() != raw.is_some() {
        errors.push(err(
            span.clone(),
            format!("`{}` declares `raw_type` and `raw` separately", mode.word()),
            "a raw handle needs both its type and its value, or neither",
        ));
        return None;
    }
    for template in &constructors {
        template::validate_block_template(template, "constructor", span.clone(), errors);
    }
    if let Some(template) = &storage {
        template::validate_block_template(template, "storage", span.clone(), errors);
    }
    if let Some(template) = &shared_storage {
        template::validate_block_template(template, "shared_storage", span.clone(), errors);
    }
    if let Some(template) = &shared_prelude {
        template::validate_block_template(template, "shared_prelude", span.clone(), errors);
    }
    for endpoint in &endpoints {
        template::validate_peripheral_expr_template(
            &endpoint.template,
            "endpoint",
            span.clone(),
            errors,
        );
    }
    if let Some(template) = &raw_type {
        template::validate_peripheral_type_template(template, "raw_type", span.clone(), errors);
    }
    if let Some(template) = &raw {
        template::validate_peripheral_expr_template(template, "raw", span.clone(), errors);
    }
    Some(CodegenRuntime {
        mode,
        constructors,
        storage,
        shared_storage,
        shared_prelude,
        endpoints,
        raw_type,
        raw,
    })
}

fn set_once(
    slot: &mut Option<String>,
    text: String,
    key: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    if slot.is_some() {
        errors.push(err(span, format!("`{key}` given twice"), "keep one"));
    } else {
        *slot = Some(text);
    }
}

fn validate_peripheral_codegen(
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    for runtime in &codegen.runtimes {
        for template in runtime.templates() {
            for hole in template::hole_names(template, template::HoleStyle::PERIPHERAL) {
                check_hole(&hole, codegen, pins, params, &span, errors);
            }
        }
        for endpoint in &runtime.endpoints {
            if let Some((name, _)) = &endpoint.when
                && !codegen.device.iter().any(|declared| declared.name == *name)
            {
                errors.push(err(
                    span.clone(),
                    format!(
                        "`endpoint` selects on `{name}`, which this peripheral does not declare"
                    ),
                    "name a `codegen { device { .. } }` value",
                ));
            }
        }
    }
    for value in &codegen.device {
        if let Some(from) = &value.from
            && !params.iter().any(|param| param.name == *from)
        {
            errors.push(err(
                span.clone(),
                format!(
                    "`{}` reads `from=\"{from}\"`, which this peripheral does not declare",
                    value.name
                ),
                "name a declared `param`",
            ));
        }
    }
}

fn check_hole(
    hole: &str,
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: &Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let known = match hole.split_once(':') {
        None => matches!(hole, "handle" | "storage" | "name" | "peripheral"),
        Some(("pin", name)) => pins.iter().any(|pin| pin.name == name),
        Some(("param", name)) => params.iter().any(|param| param.name == name),
        Some(("bind", name)) => codegen.device.iter().any(|value| value.name == name),
        Some(_) => false,
    };
    if !known {
        errors.push(err(
            span.clone(),
            format!("`{{{hole}}}` is not a codegen hole this peripheral can fill"),
            "use {handle}, {storage}, {name}, {peripheral}, {pin:<pin>}, {param:<param>} or {bind:<value>}",
        ));
    }
}

fn attach_peripherals(schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let decls = std::mem::take(&mut schema.peripherals);
    for decl in decls {
        let has_element_fields = decl.summary.is_some()
            || decl.description.is_some()
            || !decl.attrs.is_empty()
            || !decl.examples.is_empty()
            || !decl.see_also.is_empty();
        if schema.element(&decl.tag).is_none() {
            if decl.summary.is_none() {
                errors.push(err(
                    decl.span.clone(),
                    format!("peripheral `{}` has no `element` block", decl.tag),
                    "an `element` block declares its attributes and examples; \
                     the peripheral block adds its lowering",
                ));
                continue;
            }
            if decl.examples.is_empty() {
                errors.push(err(
                    decl.span.clone(),
                    format!("element `{}` has no example", decl.tag),
                    "write `example \"minimal\" #\"<tag ... />\"#`",
                ));
                continue;
            }
            schema.elements.push(Element {
                tag: decl.tag.clone(),
                section: "peripherals".to_string(),
                summary: decl.summary.clone().unwrap_or_default(),
                description: decl.description.clone(),
                attrs: decl.attrs.clone(),
                examples: decl.examples.clone(),
                see_also: decl.see_also.clone(),
                provides: (!decl.provides.is_empty()).then(|| decl.provides.clone()),
                recipe: None,
                driver: None,
                peripheral: None,
                service_recipe: None,
                implementation: None,
                dependencies: Vec::new(),
                source: decl.source.clone(),
                span: decl.span.clone(),
            });
        } else if has_element_fields {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "peripheral `{}` declares element fields beside an existing `element` block",
                    decl.tag
                ),
                "keep the attributes and examples in one place: the element block or the peripheral block",
            ));
            continue;
        }
        let Some(element) = schema.element_mut(&decl.tag) else {
            continue;
        };
        if element.section != "peripherals" {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "peripheral `{}` names an element in `# {}`",
                    decl.tag, element.section
                ),
                "a peripheral block describes a `# peripherals` element",
            ));
            continue;
        }
        if element.peripheral.is_some() {
            errors.push(err(
                decl.span.clone(),
                format!("duplicate peripheral `{}`", decl.tag),
                "each element has one peripheral block",
            ));
            continue;
        }
        let mut consistent = true;
        for pin in &decl.pins {
            if !element.attrs.iter().any(|attr| attr.name == pin.attr) {
                errors.push(err(
                    decl.span.clone(),
                    format!(
                        "`pin \"{}\"` reads `attr=\"{}\"`, which `{}` does not declare",
                        pin.name, pin.attr, decl.tag
                    ),
                    "add the attribute to the element block, or fix the name",
                ));
                consistent = false;
            }
        }
        for param in &decl.params {
            if !element.attrs.iter().any(|attr| attr.name == param.attr) {
                errors.push(err(
                    decl.span.clone(),
                    format!(
                        "`param \"{}\"` reads `attr=\"{}\"`, which `{}` does not declare",
                        param.name, param.attr, decl.tag
                    ),
                    "add the attribute to the element block, or fix the name",
                ));
                consistent = false;
            }
        }
        if let PeripheralName::Attr(attr) = &decl.peripheral
            && !element.attrs.iter().any(|known| known.name == *attr)
        {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "`peripheral from=\"attr\"` reads `{attr}`, which `{}` does not declare",
                    decl.tag
                ),
                "name a declared attribute, or use `from=\"id\"`",
            ));
            consistent = false;
        }
        if consistent {
            for dependency in &decl.dependencies {
                if element
                    .dependencies
                    .iter()
                    .any(|known| known.package == dependency.package)
                {
                    errors.push(err(
                        decl.span.clone(),
                        format!(
                            "peripheral `{}` declares duplicate dependency `{}`",
                            decl.tag, dependency.package
                        ),
                        "each crate is declared once",
                    ));
                } else {
                    element.dependencies.push(dependency.clone());
                }
            }
            let kept = decl.clone();
            element.peripheral = Some(decl);
            schema.peripherals.push(kept);
        }
    }
}

fn check_references(schema: &Schema, errors: &mut Vec<SchemaError>) {
    for element in &schema.elements {
        for attr in &element.attrs {
            if let AttrKind::Ref { to } = &attr.kind {
                for target in to {
                    let known = schema.element(target).is_some()
                        || schema
                            .elements
                            .iter()
                            .any(|element| element.provides.as_deref() == Some(target.as_str()));
                    if !known {
                        errors.push(err(
                            attr.span.clone(),
                            format!(
                                "`{}` refers to unknown element or interface `{target}`",
                                attr.name
                            ),
                            "`to=` must name an element in this file, or an interface one provides",
                        ));
                    }
                }
            }
        }
        for target in &element.see_also {
            let known = target.split_once('/').is_some_and(|(section, tag)| {
                schema.section_named(section).is_some() && schema.element(tag).is_some()
            });
            if !known {
                errors.push(err(
                    element.span.clone(),
                    format!("`see_also \"{target}\"` names no element"),
                    "write `section/tag` for an element defined in this file",
                ));
            }
        }
    }
}

fn check_compositions(schema: &Schema, errors: &mut Vec<SchemaError>) {
    for element in &schema.elements {
        let Some(recipe) = &element.driver else {
            continue;
        };
        for part in &recipe.parts {
            let Some(part_element) = schema.element(&part.tag) else {
                errors.push(err(
                    part.span.clone(),
                    format!("`compose` names unknown driver `{}`", part.tag),
                    "`compose` names a `driver` declared in this schema or a project manifest",
                ));
                continue;
            };
            let Some(part_recipe) = &part_element.driver else {
                errors.push(err(
                    part.span.clone(),
                    format!("`<{}>` is not a driver", part.tag),
                    "`compose` builds a device, so the tag must declare a driver recipe",
                ));
                continue;
            };
            if part_recipe.bus != recipe.bus {
                errors.push(err(
                    part.span.clone(),
                    format!(
                        "`<{}>` drives an <{}> bus, but `{}` composes it on <{}>",
                        part.tag, part_recipe.bus, element.tag, recipe.bus
                    ),
                    "a part rides the composite's bus; a part on another bus is a separate element",
                ));
                continue;
            }
            if let Some(inner) = part_recipe.parts.first() {
                errors.push(err(
                    part.span.clone(),
                    format!(
                        "`<{}>` composes `<{}>` too, so `{}` would nest two levels",
                        part.tag, inner.tag, element.tag
                    ),
                    "a composed driver must not compose: the pin mapping would name a name the \
                     spec does not write",
                ));
                continue;
            }
            for attr in &part.attrs {
                let Some(declared) = part_element
                    .attrs
                    .iter()
                    .find(|known| known.name == attr.name)
                else {
                    let known: Vec<&str> = part_element
                        .attrs
                        .iter()
                        .map(|known| known.name.as_str())
                        .collect();
                    errors.push(err(
                        attr.span.clone(),
                        format!("`<{}>` has no attribute `{}`", part.tag, attr.name),
                        format!("the part declares: {}", known.join(", ")),
                    ));
                    continue;
                };
                match &attr.source {
                    PartSource::From(name) => {
                        if !element.attrs.iter().any(|known| known.name == *name) {
                            errors.push(err(
                                attr.span.clone(),
                                format!("`{name}` is not an attribute of `{}`", element.tag),
                                "`from=` names one of the composite's own `attr`s or `pin`s",
                            ));
                        }
                    }
                    PartSource::Value(value) => {
                        if !literal_fits(declared, value) {
                            errors.push(err(
                                attr.span.clone(),
                                format!(
                                    "`value=\"{value}\"` is not a valid `{}` for `<{}>`",
                                    attr.name, part.tag
                                ),
                                format!("`{}` takes {}", attr.name, declared.kind.display()),
                            ));
                        }
                    }
                }
            }
            for attr in &part_element.attrs {
                if !attr.required || matches!(attr.name.as_str(), "id" | "bus") {
                    continue;
                }
                if !part.attrs.iter().any(|mapped| mapped.name == attr.name) {
                    errors.push(err(
                        part.span.clone(),
                        format!("`compose \"{}\"` does not fill `{}`", part.tag, attr.name),
                        format!(
                            "`<{}>` requires `{}`, and the part declares no default for it",
                            part.tag, attr.name
                        ),
                    ));
                }
            }
        }
    }
}

fn literal_fits(attr: &AttrDef, value: &str) -> bool {
    match &attr.kind {
        AttrKind::Str | AttrKind::Freq | AttrKind::Ref { .. } | AttrKind::PinOrRef => true,
        AttrKind::Ident => !value.is_empty(),
        AttrKind::Pin => value.parse::<u8>().is_ok(),
        AttrKind::Hex => hex_byte(value).is_some(),
        AttrKind::U32 => value.parse::<u32>().is_ok_and(|number| {
            attr.range
                .is_none_or(|(low, high)| (low..=high).contains(&number))
        }),
        AttrKind::Bool => matches!(value, "true" | "false"),
        AttrKind::Choice(choices) => choices.iter().any(|choice| choice == value),
        AttrKind::List(_) => false,
    }
}

// ---------------------------------------------------------------- capabilities

fn build_capabilities(schema: &Schema) -> BTreeMap<String, CapabilityDef> {
    let mut map: BTreeMap<String, CapabilityDef> = BTreeMap::new();
    for element in &schema.elements {
        let mut def = CapabilityDef {
            name: element.tag.clone(),
            attributes: BTreeMap::new(),
            binding_attributes: BTreeMap::new(),
            slots: Vec::new(),
            provides: element.provides.clone(),
        };
        if element.section == "peripherals" {
            match &element.peripheral {
                Some(decl) => build_peripheral(element, decl, &mut def),
                None => build_hand_written_peripheral(element, &mut def),
            }
        } else if element.recipe.is_some()
            && matches!(element.section.as_str(), "peripherals" | "devices")
        {
            def.attributes.insert(
                "runtime".into(),
                AttributeDef {
                    name: "runtime".into(),
                    kind: ValueKind::Text,
                    required: true,
                    default: None,
                    allowed: Vec::new(),
                    range: None,
                },
            );
            for attr in &element.attrs {
                if matches!(attr.kind, AttrKind::Bool) {
                    let mut sealed = sealed_attr(attr);
                    sealed.required = attr.required;
                    def.attributes.insert(attr.name.clone(), sealed);
                }
            }
        } else if element.driver.is_some() || element.service_recipe.is_some() {
            for attr in &element.attrs {
                def.attributes.insert(attr.name.clone(), sealed_attr(attr));
            }
        } else if element.section == "services" {
            for attr in &element.attrs {
                if matches!(attr.kind, AttrKind::Ident | AttrKind::Ref { .. }) {
                    continue;
                }
                def.attributes.insert(attr.name.clone(), sealed_attr(attr));
            }
        } else {
            for attr in &element.attrs {
                if matches!(
                    attr.kind,
                    AttrKind::Ident | AttrKind::Ref { .. } | AttrKind::Pin
                ) {
                    continue;
                }
                def.attributes.insert(attr.name.clone(), sealed_attr(attr));
            }
        }
        def.attributes.insert(
            "exec_mode".into(),
            AttributeDef {
                name: "exec_mode".into(),
                kind: ValueKind::Enum,
                required: true,
                default: None,
                allowed: vec!["blocking".into(), "async".into()],
                range: None,
            },
        );
        if let Some(decl) = &element.peripheral {
            for slot in &decl.slots {
                if !def.slots.contains(&slot.name) {
                    def.slots.push(slot.name.clone());
                }
            }
            if let Some(unique) = &decl.binding.unique_param {
                let mut attr = AttributeDef::int(&unique.name).required(true);
                attr.range = Some((0, 255));
                def.binding_attributes.insert(unique.name.clone(), attr);
            }
            if let Some(codegen) = &decl.codegen {
                for value in &codegen.device {
                    match value.kind {
                        DeviceValueKind::Slot => {
                            if !def.slots.contains(&value.name) {
                                def.slots.push(value.name.clone());
                            }
                        }
                        DeviceValueKind::Pin => {}
                        DeviceValueKind::Param => {
                            let mut attr = AttributeDef::int(&value.name);
                            if let Some(from) = &value.from {
                                let source = decl
                                    .attrs
                                    .iter()
                                    .chain(element.attrs.iter())
                                    .find(|attr| attr.name == *from);
                                if let Some(source) = source {
                                    attr.range =
                                        source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
                                    attr.default = source.default.clone();
                                }
                            }
                            def.binding_attributes.insert(value.name.clone(), attr);
                        }
                        DeviceValueKind::Text => {
                            let attr = if value.choices.is_empty() {
                                AttributeDef::text(&value.name)
                            } else {
                                let mut attr = AttributeDef::text(&value.name);
                                attr.kind = ValueKind::Enum;
                                attr.allowed = value.choices.clone();
                                attr
                            };
                            def.binding_attributes.insert(value.name.clone(), attr);
                        }
                        DeviceValueKind::Flag => {
                            def.binding_attributes
                                .insert(value.name.clone(), AttributeDef::flag(&value.name));
                        }
                    }
                }
            }
        }
        map.insert(element.tag.clone(), def);
    }
    for element in &schema.elements {
        if let Some(interface) = &element.provides
            && !map.contains_key(interface)
        {
            map.insert(
                interface.clone(),
                CapabilityDef {
                    name: interface.clone(),
                    attributes: BTreeMap::new(),
                    binding_attributes: BTreeMap::new(),
                    slots: Vec::new(),
                    provides: Some(interface.clone()),
                },
            );
        }
    }
    map
}

impl AttributeDef {
    fn int(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: ValueKind::Int,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }
    fn text(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: ValueKind::Text,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }
    fn flag(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: ValueKind::Flag,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }
    fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }
}

fn build_peripheral(element: &Element, decl: &PeripheralDecl, def: &mut CapabilityDef) {
    def.attributes.insert(
        "peripheral".into(),
        AttributeDef::text("peripheral").required(true),
    );
    for param in &decl.params {
        let mut attr = AttributeDef::int(&param.name).required(true);
        if let Some(default) = param.default {
            attr.default = Some(default.to_string());
        }
        if let Some(source) = element
            .attrs
            .iter()
            .find(|a| a.name == param.attr || a.name == param.name)
        {
            attr.range = source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
        }
        def.attributes.insert(param.name.clone(), attr);
    }
}

fn build_hand_written_peripheral(element: &Element, def: &mut CapabilityDef) {
    if element.tag == "uart" {
        def.attributes.insert(
            "peripheral".into(),
            AttributeDef::text("peripheral").required(true),
        );
        let mut baud = AttributeDef::int("baud").required(true);
        if let Some(source) = element.attrs.iter().find(|a| a.name == "baud_rate") {
            baud.range = source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
        }
        def.attributes.insert("baud".into(), baud);
        for name in ["parity", "stop_bits"] {
            if let Some(source) = element.attrs.iter().find(|a| a.name == name)
                && let AttrKind::Choice(choices) = &source.kind
            {
                let mut attr = AttributeDef::text(name).required(true);
                attr.kind = ValueKind::Enum;
                attr.allowed = choices.clone();
                def.attributes.insert(name.into(), attr);
            }
        }
    }
}

fn sealed_attr(attr: &AttrDef) -> AttributeDef {
    let mut out = match &attr.kind {
        AttrKind::Pin | AttrKind::Hex | AttrKind::U32 => AttributeDef::int(&attr.name),
        AttrKind::Bool => AttributeDef::flag(&attr.name),
        AttrKind::Choice(_) => AttributeDef::text(&attr.name),
        AttrKind::Ident
        | AttrKind::Str
        | AttrKind::Freq
        | AttrKind::Ref { .. }
        | AttrKind::PinOrRef
        | AttrKind::List(_) => AttributeDef::text(&attr.name),
    };
    out.required = attr.required
        && !matches!(
            attr.kind,
            AttrKind::Ident | AttrKind::Ref { .. } | AttrKind::Pin
        );
    out.range = attr.range.map(|(l, h)| (u64::from(l), u64::from(h)));
    out.default = attr.default.clone();
    out
}

/// One attribute of a driver recipe's `compose` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartAttr {
    pub name: String,
    pub source: PartSource,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartSource {
    From(String),
    Value(String),
}

/// Used by the driver parser for `compose`.
pub(crate) fn parse_part_attr(
    node: &KdlNode,
    tag: &str,
    parts_attrs: &mut Vec<PartAttr>,
    errors: &mut Vec<SchemaError>,
) {
    let attr_span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            attr_span,
            "`attr` has no name",
            "write `attr \"cs\" from=\"touch_cs\"`",
        ));
        return;
    }
    let (name, _) = names.remove(0);
    if parts_attrs.iter().any(|known| known.name == name) {
        errors.push(err(
            attr_span,
            format!("`{tag}.{name}` mapped twice"),
            "each part attribute is filled once",
        ));
        return;
    }
    let from = prop(node, "from", errors);
    let value = prop(node, "value", errors);
    let source = match (from, value) {
        (Some((from, _)), None) => PartSource::From(from),
        (None, Some((value, _))) => PartSource::Value(value),
        (Some(_), Some(_)) => {
            errors.push(err(
                attr_span,
                format!("`{tag}.{name}` names both `from` and `value`"),
                "read it from the composite (`from=`) or fix it (`value=`), not both",
            ));
            return;
        }
        (None, None) => {
            errors.push(err(
                attr_span,
                format!("`{tag}.{name}` names no source"),
                "write `from=\"<composite attr>\"` or `value=\"<literal>\"`",
            ));
            return;
        }
    };
    parts_attrs.push(PartAttr {
        name,
        source,
        span: attr_span,
    });
}
