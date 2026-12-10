//! The `peripheral` catalog: one on-chip block, declared as data.
//!
//! A `peripheral "<tag>"` block adds the lowering facts an `element "<tag>"`
//! block cannot carry: which ids the tag accepts, which chip table bounds
//! them, how the esp-hal peripheral name is derived, which attributes claim
//! pins, and which attributes become the resource's values. The `element`
//! block stays the single source of truth for the attribute list itself; this
//! block is checked against it at load.
//!
//! The block is data, not code: no branch, no arithmetic, no Rust. Emission
//! reads the [`PeripheralDecl`] a lowering stored on the resource, so a new
//! class costs one catalog entry instead of a variant and a `match` arm in
//! every consumer.
//!
//! ```kdl
//! peripheral "i2c" {
//!     format_version 2
//!     provides "i2c"
//!     kind "singleton"
//!     ids "i2c" family="0..=2" instances="i2c"
//!     peripheral from="id"
//!     pin "sda" attr="sda" usage="bidirectional"
//!     param "frequency" attr="frequency" kind="khz"
//!     diagnostics invalid_id="E0504" invalid_pin="E0505" invalid_frequency="E0506" noun="I2C controller"
//! }
//! ```

use std::ops::Range;

use espforge_diagnostics::{DiagCode, codes};

use super::*;

/// One peripheral block, attached to its `element` after every source is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralDecl {
    /// The schema tag this block describes (`i2c`).
    pub tag: String,
    /// The capability a driver binds to (`i2c`).
    pub provides: String,
    /// How many silicon instances the class has and who hands them out.
    pub kind: PeripheralKind,
    /// The ids the tag accepts.
    pub ids: IdRule,
    /// How the esp-hal peripheral name is derived from the element.
    pub peripheral: PeripheralName,
    /// The pins the class claims, in catalogue order.
    pub pins: Vec<PeripheralPin>,
    /// The values the class records on its resource, in catalogue order.
    pub params: Vec<PeripheralParam>,
    /// The `DiagCode` for an id the class refuses.
    pub invalid_id: DiagCode,
    /// The `DiagCode` for a pin the class refuses.
    pub invalid_pin: DiagCode,
    /// The `DiagCode` for a frequency the class refuses.
    pub invalid_frequency: DiagCode,
    /// The noun the instance-limit diagnostic uses (`I2C controller`).
    pub noun: String,
    /// Span of the `peripheral` node in the catalogue text.
    pub span: Range<usize>,
}

/// Which engine shape a class has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeripheralKind {
    /// One silicon block with a fixed set of pins (`i2c`, `spi`, `uart`).
    Singleton,
    /// One silicon block owning `N` finite slots (`rmt`, `ledc`).
    Pool,
}

/// The ids one tag accepts.
///
/// Exactly one of `family` and `fixed` is written. A family numbers the ids
/// (`i2c0`..`i2c2`) and, when `instances` names a chip table, the chip bounds
/// how many of them exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdRule {
    /// The id prefix (`i2c`, `spi`).
    pub prefix: String,
    /// The instance numbers the family defines, inclusive.
    pub family: Option<(u8, u8)>,
    /// The single id the tag accepts (`rmt0`).
    pub fixed: Option<String>,
    /// The chip capability that bounds the family (`i2c`, `spi`, `uart`).
    pub instances: Option<String>,
    /// How an id the chip's instance table does not offer is reported.
    pub limit: IdLimit,
}

/// How an id outside the chip's instance table is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdLimit {
    /// Name the chip and how many blocks it has
    /// (`esp32c3 has 1 I2C controller, so use i2c0`).
    Chip,
    /// List only the ids the chip offers (`the id must be spi2`).
    Offered,
}

/// How the esp-hal peripheral name is derived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralName {
    /// The upper-cased id (`i2c0` -> `I2C0`).
    Id,
    /// The `attr` when written, the upper-cased id otherwise.
    Attr(String),
    /// A name the element does not choose (`RMT`).
    Fixed(String),
}

/// One pin the class claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralPin {
    /// The resource key and codegen hole (`sda`).
    pub name: String,
    /// The element attribute carrying the GPIO number (`sda`).
    pub attr: String,
    /// How the line is used, which the chip's pin table checks.
    pub usage: PinUsage,
    /// Whether an omitted pin is legal (`miso`, `cs`).
    pub optional: bool,
}

/// The use a declared pin is claimed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinUsage {
    /// A line the class drives and reads (`sda`, `scl`, `sclk`).
    Bidirectional,
    /// A line the class uses without a direction rule (`tx`, `cs`).
    Unspecified,
}

/// One value the class records on its resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralParam {
    /// The resource key and codegen hole (`frequency`).
    pub name: String,
    /// The element attribute carrying the value (`frequency`).
    pub attr: String,
    /// How the value is coerced.
    pub kind: ParamKind,
    /// The value when the attribute is absent, in the class's own unit.
    pub default: Option<u32>,
    /// The diagnostic an invalid value reports, when the class has its own
    /// (`mode` is not a pin). The schema's `range`/`choices` name the values
    /// the message lists.
    pub code: Option<DiagCode>,
}

/// How a declared parameter is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A frequency in kHz (`100kHz`, `40MHz`).
    Khz,
    /// A plain number (`mode`, `baud`).
    Number,
}

impl PeripheralKind {
    /// The schema spelling (`singleton`/`pool`).
    pub fn word(self) -> &'static str {
        match self {
            PeripheralKind::Singleton => "singleton",
            PeripheralKind::Pool => "pool",
        }
    }
}

impl IdRule {
    /// Every id the family defines, in order.
    pub fn family_ids(&self) -> Vec<String> {
        match self.family {
            Some((first, last)) => (first..=last)
                .map(|instance| format!("{}{instance}", self.prefix))
                .collect(),
            None => Vec::new(),
        }
    }
}

/// Parse one top-level `peripheral` node into `schema`.
///
/// The declaration is checked against its `element` block once every source is
/// read ([`attach`]), because a composed schema may declare the element in an
/// earlier file than the catalogue.
pub(crate) fn parse_peripheral(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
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
    let mut provides = None;
    let mut kind = None;
    let mut ids = None;
    let mut peripheral = None;
    let mut pins: Vec<PeripheralPin> = Vec::new();
    let mut params: Vec<PeripheralParam> = Vec::new();
    let mut invalid_id = None;
    let mut invalid_pin = None;
    let mut invalid_frequency = None;
    let mut noun = None;

    for child in children(node) {
        match child.name().value() {
            "format_version" => match child
                .entries()
                .iter()
                .find(|entry| entry.name().is_none())
                .and_then(|entry| {
                    entry
                        .value()
                        .as_integer()
                        .or_else(|| entry.value().as_string().and_then(|s| s.parse().ok()))
                }) {
                Some(2) => format_version = Some(2),
                _ => errors.push(err(
                    node_range(child),
                    "`format_version` must be 2",
                    "a peripheral declares `format_version 2`",
                )),
            },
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
                    if pins.iter().any(|known| known.name == pin.name) {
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
                    if params.iter().any(|known| known.name == param.name) {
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
            "diagnostics" => {
                invalid_id = code_prop(child, "invalid_id", errors);
                invalid_pin = code_prop(child, "invalid_pin", errors);
                invalid_frequency = code_prop(child, "invalid_frequency", errors);
                noun = prop(child, "noun", errors).map(|(value, _)| value);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in peripheral `{tag}`"),
                "expected format_version, provides, kind, ids, peripheral, pin, param or diagnostics",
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

    schema.peripherals.push(PeripheralDecl {
        tag,
        provides: provides.unwrap_or_default(),
        kind: kind.unwrap_or(PeripheralKind::Singleton),
        ids,
        peripheral,
        pins,
        params,
        invalid_id,
        invalid_pin,
        invalid_frequency,
        noun: noun.unwrap_or_default(),
        span,
    });
}

/// One `ids` line.
fn parse_ids(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<IdRule> {
    let span = node_range(node);
    let prefix = positional_strings(node, errors)
        .into_iter()
        .next()
        .map(|(value, _)| value);
    let family =
        prop(node, "family", errors).and_then(|(text, text_span)| match parse_range(&text) {
            Some(range) => Some(range),
            None => {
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
    if family.is_some() == fixed.is_some() {
        errors.push(err(
            span,
            "`ids` needs exactly one of `family` and `fixed`",
            "a family numbers its ids; a fixed rule names the one id",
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
        limit,
    })
}

/// `0..=2` -> `(0, 2)`.
fn parse_range(text: &str) -> Option<(u8, u8)> {
    let (first, last) = text.split_once("..=")?;
    let first: u8 = first.trim().parse().ok()?;
    let last: u8 = last.trim().parse().ok()?;
    (first <= last).then_some((first, last))
}

/// One `peripheral from=...` line.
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

/// One `pin "<name>"` line.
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

/// One `param "<name>"` line.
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
        "number" => ParamKind::Number,
        other => {
            errors.push(err(
                kind_span,
                format!("`{other}` is not a parameter kind"),
                "write `kind=\"khz\"` or `kind=\"number\"`",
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
    Some((
        PeripheralParam {
            name,
            attr,
            kind,
            default,
            code,
        },
        span,
    ))
}

/// One `invalid_..="E0504"` property, resolved against the workspace codes.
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

/// A `#true`/`#false` property.
fn flag_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node
        .entries()
        .iter()
        .find(|entry| entry.name().is_some_and(|name| name.value() == key))?;
    let value = entry.value().as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{key}` must be `#true` or `#false`"),
            "write it as a KDL boolean",
        ));
    }
    value
}

/// Attach every parsed peripheral block to the element it describes.
///
/// Runs once, after every source is composed, so a catalogue may name an
/// element declared in another file. Every contract this block makes with the
/// `element` block is checked here: the tag exists in `# peripherals`, the
/// block is declared once, and every pin and parameter it reads is a declared
/// attribute.
pub(crate) fn attach(schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let decls = std::mem::take(&mut schema.peripherals);
    for decl in decls {
        let Some(element) = schema.element_mut(&decl.tag) else {
            errors.push(err(
                decl.span.clone(),
                format!("peripheral `{}` has no `element` block", decl.tag),
                "an `element` block declares its attributes and examples; \
                 the peripheral block adds its lowering",
            ));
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
            element.peripheral = Some(decl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_with(catalogue: &str) -> Result<Schema, Vec<SchemaError>> {
        load_all(&[SCHEMA_KDL, catalogue])
    }

    #[test]
    fn the_bundled_catalogue_attaches_i2c() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let decl = schema
            .element("i2c")
            .expect("`<i2c>` is a schema element")
            .peripheral
            .as_ref()
            .expect("`<i2c>` has a catalogue block");
        assert_eq!(decl.provides, "i2c");
        assert_eq!(decl.kind, PeripheralKind::Singleton);
        assert_eq!(decl.ids.family_ids(), ["i2c0", "i2c1", "i2c2"]);
        assert_eq!(decl.invalid_id, codes::I2C_INVALID_ID);
        assert_eq!(decl.pins[0].name, "sda");
        assert_eq!(decl.pins[0].usage, PinUsage::Bidirectional);
        assert_eq!(decl.params[0].kind, ParamKind::Khz);
    }

    #[test]
    fn the_bundled_catalogue_attaches_spi() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let decl = schema
            .element("spi")
            .expect("`<spi>` is a schema element")
            .peripheral
            .as_ref()
            .expect("`<spi>` has a catalogue block");
        assert_eq!(decl.ids.family_ids(), ["spi2", "spi3"]);
        assert_eq!(decl.ids.limit, IdLimit::Offered);
        assert_eq!(decl.invalid_id, codes::SPI_INVALID_ID);
        let miso = decl.pins.iter().find(|pin| pin.name == "miso").unwrap();
        assert!(miso.optional, "a display bus omits MISO");
        let mode = decl
            .params
            .iter()
            .find(|param| param.name == "mode")
            .unwrap();
        assert_eq!(mode.code, Some(codes::SPI_INVALID_MODE));
        let frequency = decl
            .params
            .iter()
            .find(|param| param.name == "frequency")
            .unwrap();
        assert_eq!(frequency.default, Some(1000), "the runtime's 1MHz");
    }

    #[test]
    fn a_pin_reading_an_undeclared_attribute_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("attr=\"sda\"", "attr=\"data\"");
        let errors = load_with(&catalogue).expect_err("`data` is not an i2c attribute");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("does not declare")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_block_for_an_unknown_element_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("peripheral \"i2c\"", "peripheral \"twai\"");
        let errors = load_with(&catalogue).expect_err("there is no `<twai>` element");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("has no `element` block")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_second_block_for_one_element_is_refused() {
        let twice = format!("{PERIPHERALS_SCHEMA_KDL}\n{PERIPHERALS_SCHEMA_KDL}");
        let errors = load_with(&twice).expect_err("one block per element");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("duplicate peripheral")),
            "{errors:?}"
        );
    }
}
