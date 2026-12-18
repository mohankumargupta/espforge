//! Option resolution.
//!
//! Steps, in order (each error carries a span; when the cause is a default
//! the span is the `<options>` element, or the `# espforge` header if there
//! is none):
//!
//! 1. explicit values (espf, then flags)
//! 2. defaults: `defaults="true"` (the default) fills the rest from the
//!    schema; `defaults="false"` leaves unspecified bool options off
//! 3. derived flags (`embassy` from the runtime); users may not set these
//! 4. `requires` propagation: required flags are turned on; an error if one
//!    was explicitly turned off
//! 5. chip compatibility: explicit/derived/implied incompatible options are
//!    errors; incompatible *defaults* are silently switched off
//! 6. `selection_group`: at most one option per group
//! 7. console vs chip: `jtag-serial` needs USB-Serial-JTAG
//!
//! Derived option names come from `derived=#true` in the schema; there is no
//! hand-kept list.

use crate::l0::consts::{ConsoleKind, FlashSize, LOG_RULE_INHERIT, LogLevel, RuntimeKind};
use crate::l0::diag::{Diagnostic, codes};
use crate::l0::options::Options;
use crate::l1::chips;
use crate::l1::espf::{ParsedNode, node_span};
use crate::l1::schema::{Kind, OptValue, OptionDef, Schema};
use crate::l2::core::{Console, CoreSettings, Runtime};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

// ------------------------------------------------------------------ answers

/// Where an answered option came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Given in the `.espf`; span of the value.
    Espf(Range<usize>),
    /// Given on the command line.
    Flag,
}

/// One option value the user asked for explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub value: OptValue,
    pub origin: Origin,
}

/// What the user asked for explicitly: `<options .../>` plus flags.
#[derive(Debug, Clone)]
pub struct Answers {
    pub defaults: bool,
    pub values: BTreeMap<String, Answer>,
    /// Span used for errors caused by defaults.
    pub fallback_span: Range<usize>,
}

impl Answers {
    /// No explicit answers; `fallback` is where default-caused errors point.
    pub fn empty(fallback: Range<usize>) -> Self {
        Self {
            defaults: true,
            values: BTreeMap::new(),
            fallback_span: fallback,
        }
    }
}

/// Facts the derived flags and checks are computed from.
#[derive(Debug, Clone, Default)]
pub struct DerivedInputs {
    /// Tag and span of every element in `# peripherals`.
    pub peripherals: Vec<(String, Range<usize>)>,
    /// Span of `<console>` in `# espforge`, if present.
    pub console_span: Option<Range<usize>>,
}

/// Why an option has its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Explicit(Origin),
    Default,
    /// Computed; optional span of what it was computed from, and a reason.
    Derived(Option<Range<usize>>, String),
    /// Turned on because another option requires it.
    Implied(String),
}

impl Why {
    /// The source span this reason points at, when it has one.
    pub fn span(&self) -> Option<Range<usize>> {
        match self {
            Why::Explicit(Origin::Espf(s)) => Some(s.clone()),
            Why::Derived(Some(s), _) => Some(s.clone()),
            _ => None,
        }
    }

    /// The reason in words, for a diagnostic's label.
    pub fn describe(&self) -> String {
        match self {
            Why::Explicit(Origin::Espf(_)) => "set in <options>".into(),
            Why::Explicit(Origin::Flag) => "set by a command-line flag".into(),
            Why::Default => "its default".into(),
            Why::Derived(_, reason) => reason.clone(),
            Why::Implied(by) => format!("implied by `{by}`"),
        }
    }
}

/// Which pass decided one value, and whether a later pass suppressed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionValueState {
    /// No pass has filled it. A resolved set never holds one.
    Unset,
    /// The user wrote it in `<options>` or on a command-line flag.
    Explicit,
    /// The schema's default filled it.
    Defaulted,
    /// A `derived=#true` option the project computed.
    Derived,
    /// Another option's `requires` turned it on.
    Implied,
    /// A default the chip's `compatible` block hides.
    SuppressedByCompat,
    /// A default whose `selection_group` holds a deliberate choice.
    SuppressedByGroup,
}

/// One resolved option: its value, why, and which pass set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub value: OptValue,
    pub why: Why,
    /// The pass that set `value`. `Off` defaults keep their reason in `why`.
    pub state: OptionValueState,
}

impl Resolved {
    /// Whether the value counts as switched on.
    pub fn is_on(&self) -> bool {
        self.value.is_on()
    }
}

/// Parse one textual option value against its schema definition.
fn parse_text_value(
    def: &OptionDef,
    key: &str,
    value: &str,
    span: Range<usize>,
) -> Result<OptValue, Box<Diagnostic>> {
    match &def.kind {
        Kind::Bool => match value {
            "true" => Ok(OptValue::Bool(true)),
            "false" => Ok(OptValue::Bool(false)),
            other => Err(Box::new(Diagnostic::error(
                codes::VALUE_NOT_BOOLEAN,
                span,
                format!("`{key}` is not a boolean"),
                format!("\"{other}\" must be \"true\" or \"false\""),
            ))),
        },
        Kind::String => Ok(OptValue::Str(value.to_string())),
        Kind::Choice(choices) => {
            if choices.iter().any(|choice| choice == value) {
                Ok(OptValue::Str(value.to_string()))
            } else {
                Err(Box::new(Diagnostic::error(
                    codes::OPTION_INVALID_VALUE,
                    span,
                    format!("`{key}` has an invalid value"),
                    format!("\"{value}\" is not one of: {}", choices.join(", ")),
                )))
            }
        }
        Kind::List => Ok(OptValue::List(
            value
                .split(',')
                .map(|item| item.trim().to_string())
                .collect(),
        )),
    }
}

/// Read the `<options>` element (if any). `fallback` is the span to use
/// when there is no element, typically the `# espforge` header.
pub fn answers_from_node(
    schema: &Schema,
    node: Option<&ParsedNode>,
    fallback: Range<usize>,
) -> Result<Answers, Vec<Diagnostic>> {
    let mut me = Answers::empty(fallback);
    let Some(node) = node else {
        return Ok(me);
    };
    me.fallback_span = node_span(node);
    let mut errors = Vec::new();

    if let Some(attr) = node.get_attr_spanned("defaults") {
        let span = attr.val_span.clone();
        match attr.val.as_ref() {
            "true" => me.defaults = true,
            "false" => me.defaults = false,
            other => errors.push(Diagnostic::error(
                codes::VALUE_NOT_BOOLEAN,
                span,
                "`defaults` is not a boolean",
                format!("\"{other}\" must be \"true\" or \"false\""),
            )),
        }
    }

    let mut seen: Vec<&str> = Vec::new();
    for attr in &node.attributes {
        let key = attr.key;
        if key == "defaults" || key == "id" {
            continue;
        }
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let key_span = attr.key_offset..attr.key_offset + attr.key.len();
        let Some(def) = schema.get(key) else {
            errors.push(Diagnostic::error(
                codes::OPTION_UNKNOWN,
                key_span,
                format!("unknown option `{key}`"),
                "this is not an option in espf.schema.kdl",
            ));
            continue;
        };
        let values: Vec<&crate::l1::espf::TagAttribute<'_>> =
            node.attributes.iter().filter(|a| a.key == key).collect();
        let span = values[0].val_span.clone();
        let parsed = if def.kind == Kind::List {
            Ok(OptValue::List(
                values.iter().map(|a| a.val.to_string()).collect::<Vec<_>>(),
            ))
        } else {
            let last = values[values.len() - 1];
            parse_text_value(def, key, last.val.as_ref(), last.val_span.clone())
        };
        match parsed {
            Ok(v) => {
                me.values.insert(
                    key.to_string(),
                    Answer {
                        value: v,
                        origin: Origin::Espf(span),
                    },
                );
            }
            Err(e) => errors.push(*e),
        }
    }
    if errors.is_empty() {
        Ok(me)
    } else {
        errors.sort_by_key(|e| e.primary.start);
        Err(errors)
    }
}

/// Apply a command-line flag (`--option name=value`); it wins over the
/// espf. Returns the answer it replaced, so the caller can print a notice.
pub fn apply_flag(
    answers: &mut Answers,
    schema: &Schema,
    name: &str,
    raw: &str,
) -> Result<Option<Answer>, String> {
    let def = schema
        .get(name)
        .ok_or_else(|| format!("unknown option `{name}`"))?;
    let value = match &def.kind {
        Kind::Bool => match raw {
            "true" => OptValue::Bool(true),
            "false" => OptValue::Bool(false),
            _ => return Err(format!("`{name}` must be true or false, got \"{raw}\"")),
        },
        Kind::String => OptValue::Str(raw.to_string()),
        Kind::Choice(cs) if cs.iter().any(|c| c == raw) => OptValue::Str(raw.to_string()),
        Kind::Choice(cs) => {
            return Err(format!("`{name}` must be one of: {}", cs.join(", ")));
        }
        Kind::List => OptValue::List(raw.split(',').map(|s| s.trim().to_string()).collect()),
    };
    Ok(answers.values.insert(
        name.to_string(),
        Answer {
            value,
            origin: Origin::Flag,
        },
    ))
}

// ------------------------------------------------------------ derived inputs

/// Facts the derived flags and checks are computed from, read from the nodes.
pub fn derived_inputs(espforge: &[ParsedNode], peripherals: &[ParsedNode]) -> DerivedInputs {
    DerivedInputs {
        peripherals: peripherals
            .iter()
            .map(|n| (n.tag_name.to_string(), node_span(n)))
            .collect(),
        console_span: espforge
            .iter()
            .find(|n| n.tag_name == "console")
            .map(node_span),
    }
}

/// A derived option's value, or that the option is absent for this project.
enum Derived {
    Value(OptValue, Option<Range<usize>>, String),
    Absent,
}

/// The value of a derived option, from the facts it is computed from.
///
/// `None` means this slice has no rule for that derived name.
fn derived_value(name: &str, core: &CoreSettings, derived: &DerivedInputs) -> Option<Derived> {
    let logger_rule = |rule: Option<LogLevel>| match rule {
        None => "inherit".to_string(),
        Some(level) => level.choice().to_string(),
    };
    Some(match name {
        "embassy" => {
            let on = core.runtime == Runtime::Embassy;
            Derived::Value(
                OptValue::Bool(on),
                None,
                if on {
                    "derived from <runtime type=\"embassy\" />".into()
                } else {
                    "off because <runtime type=\"blocking\" />".into()
                },
            )
        }
        "wifi" => {
            let radio = derived.peripherals.iter().find(|(t, _)| t == "wifi");
            Derived::Value(
                OptValue::Bool(radio.is_some()),
                radio.map(|(_, s)| s.clone()),
                if radio.is_some() {
                    "derived from <wifi> in # peripherals".into()
                } else {
                    "off because there is no <wifi> in # peripherals".into()
                },
            )
        }
        "ota" => {
            let on = core.ota.is_some();
            Derived::Value(
                OptValue::Bool(on),
                None,
                if on {
                    "derived from <ota /> in # espforge".into()
                } else {
                    "off because there is no <ota /> in # espforge".into()
                },
            )
        }
        "runtime" => Derived::Value(
            OptValue::Str(core.runtime.as_str().into()),
            None,
            "derived from <runtime> in # espforge".into(),
        ),
        "console" => Derived::Value(
            OptValue::Str(core.console.as_str().into()),
            None,
            "derived from <console> in # espforge".into(),
        ),
        "ota_flash_size" => match core.ota {
            Some(ota) => Derived::Value(
                OptValue::Str(ota.flash_size.choice().into()),
                None,
                "derived from <ota> in # espforge".into(),
            ),
            None => Derived::Absent,
        },
        "ota_rollback" => match core.ota {
            Some(ota) => Derived::Value(
                OptValue::Bool(ota.rollback),
                None,
                "derived from <ota> in # espforge".into(),
            ),
            None => Derived::Absent,
        },
        "logger" => Derived::Value(
            OptValue::Bool(core.logger.is_some()),
            None,
            if core.logger.is_some() {
                "derived from <logger> in # espforge".into()
            } else {
                "off because there is no <logger /> in # espforge".into()
            },
        ),
        "logger_level" => match core.logger {
            Some(config) => Derived::Value(
                OptValue::Str(config.level.choice().into()),
                None,
                "derived from <logger> in # espforge".into(),
            ),
            None => Derived::Absent,
        },
        "logger_drivers" | "logger_network" | "logger_hal" => match core.logger {
            Some(config) => {
                let level = match name {
                    "logger_drivers" => config.drivers,
                    "logger_network" => config.network,
                    _ => config.hal,
                };
                Derived::Value(
                    OptValue::Str(logger_rule(level)),
                    None,
                    "derived from <logger> in # espforge".into(),
                )
            }
            None => Derived::Absent,
        },
        _ => return None,
    })
}

// ------------------------------------------------------------------ resolver

/// Resolve against the baked option schema.
pub fn resolve(
    core: &CoreSettings,
    answers: &Answers,
    derived: &DerivedInputs,
) -> Result<Options, Vec<Diagnostic>> {
    resolve_with(crate::l1::catalogue::schema(), core, answers, derived)
}

/// Resolve against a schema and project the result into fixed `Options`.
pub fn resolve_with(
    schema: &Schema,
    core: &CoreSettings,
    answers: &Answers,
    derived: &DerivedInputs,
) -> Result<Options, Vec<Diagnostic>> {
    let detailed = resolve_detailed_with(schema, core, answers, derived)?;
    Ok(project_options(&detailed, core, answers))
}

/// Project resolved named options into the fixed-size `Options` value.
fn project_options(
    map: &BTreeMap<String, Resolved>,
    core: &CoreSettings,
    answers: &Answers,
) -> Options {
    let mut options = Options::default();
    options.set(Options::DEFAULTS, answers.defaults);
    let flag_bits: [(&str, u32); 10] = [
        ("unstable-hal", Options::UNSTABLE_HAL),
        ("alloc", Options::ALLOC),
        ("embassy", Options::EMBASSY),
        ("wifi", Options::WIFI),
        ("ota", Options::OTA),
        ("probe-rs", Options::PROBE_RS),
        (
            "stack-smashing-protection",
            Options::STACK_SMASHING_PROTECTION,
        ),
        ("wokwi", Options::WOKWI),
        ("keep-zig-source", Options::KEEP_ZIG_SOURCE),
        ("logger", Options::LOGGER),
    ];
    for (name, bit) in flag_bits {
        if let Some(resolved) = map.get(name) {
            options.set(bit, resolved.value.is_on());
        }
    }
    let text = |name: &str| match map.get(name).map(|r| &r.value) {
        Some(OptValue::Str(text)) => Some(text.as_str()),
        _ => None,
    };
    options.runtime = text("runtime")
        .and_then(RuntimeKind::parse)
        .unwrap_or(core.runtime) as u8;
    options.console = text("console")
        .and_then(ConsoleKind::parse)
        .unwrap_or(core.console) as u8;
    if let Some(size) = text("ota_flash_size").and_then(FlashSize::parse) {
        options.flash_size = size as u8;
    }
    if let Some(resolved) = map.get("ota_rollback") {
        options.ota_rollback = resolved.value.is_on();
    }
    if let Some(level) = text("logger_level").and_then(LogLevel::parse) {
        options.logger_level = level as u8;
    }
    let rule = |name: &str| -> Option<u8> {
        let value = text(name)?;
        if value == "inherit" {
            Some(LOG_RULE_INHERIT)
        } else {
            LogLevel::parse(value).map(|level| level as u8)
        }
    };
    if let Some(value) = rule("logger_drivers") {
        options.logger_drivers = value;
    }
    if let Some(value) = rule("logger_network") {
        options.logger_network = value;
    }
    if let Some(value) = rule("logger_hal") {
        options.logger_hal = value;
    }
    options
}

/// Resolve and keep the reason/state metadata.
fn resolve_detailed_with(
    schema: &Schema,
    core: &CoreSettings,
    answers: &Answers,
    derived: &DerivedInputs,
) -> Result<BTreeMap<String, Resolved>, Vec<Diagnostic>> {
    let mut res = Resolution::new(schema, core, answers, derived);
    // The order is the module's documented order. No pass returns early: a
    // later pass names a different cause, and the corpus expects every cause.
    seed_explicit(&mut res);
    fill_defaults(&mut res);
    apply_derived(&mut res);
    propagate_requires(&mut res);
    filter_compat(&mut res);
    enforce_groups(&mut res);
    check_console(&mut res);
    finish_detailed(res)
}

/// The state the seven passes share, so no pass needs eight arguments.
struct Resolution<'a> {
    schema: &'a Schema,
    core: &'a CoreSettings,
    answers: &'a Answers,
    derived: &'a DerivedInputs,
    /// Span a diagnostic points at when the cause is a default.
    anchor: Range<usize>,
    map: BTreeMap<String, Resolved>,
    errors: Vec<Diagnostic>,
}

impl<'a> Resolution<'a> {
    fn new(
        schema: &'a Schema,
        core: &'a CoreSettings,
        answers: &'a Answers,
        derived: &'a DerivedInputs,
    ) -> Self {
        Self {
            schema,
            core,
            answers,
            derived,
            anchor: answers.fallback_span.clone(),
            map: BTreeMap::new(),
            errors: Vec::new(),
        }
    }
}

/// Pass 1: the values the user wrote, in the espf and then on the flags.
fn seed_explicit(res: &mut Resolution<'_>) {
    for (name, a) in &res.answers.values {
        res.map.insert(
            name.clone(),
            Resolved {
                value: a.value.clone(),
                why: Why::Explicit(a.origin.clone()),
                state: OptionValueState::Explicit,
            },
        );
    }
}

/// Pass 2: the schema's defaults fill what the user left out. With
/// `defaults="false"` a bool is off and every other kind stays unset.
fn fill_defaults(res: &mut Resolution<'_>) {
    let schema = res.schema;
    let defaults = res.answers.defaults;
    let map = &mut res.map;
    for def in &schema.options {
        if map.contains_key(&def.name) {
            continue;
        }
        let value = if defaults {
            def.default.clone()
        } else if def.kind == Kind::Bool {
            Some(OptValue::Bool(false))
        } else {
            None
        };
        if let Some(value) = value {
            map.insert(
                def.name.clone(),
                Resolved {
                    value,
                    why: Why::Default,
                    state: OptionValueState::Defaulted,
                },
            );
        }
    }
}

/// Pass 3: the flags a stage computes. A user may not set one.
fn apply_derived(res: &mut Resolution<'_>) {
    let anchor = res.anchor.clone();
    let (schema, core, derived) = (res.schema, res.core, res.derived);
    let map = &mut res.map;
    let errors = &mut res.errors;
    for def in schema.options.iter().filter(|d| d.derived) {
        let Some(outcome) = derived_value(&def.name, core, derived) else {
            continue;
        };
        if let Some(Resolved {
            why: Why::Explicit(origin),
            ..
        }) = map.get(&def.name)
        {
            let at = match origin {
                Origin::Espf(s) => s.clone(),
                Origin::Flag => anchor.clone(),
            };
            errors.push(Diagnostic::error(
                codes::OPTION_DERIVED,
                at,
                format!("`{}` cannot be set in <options>", def.name),
                "it is derived, not chosen: derived from # espforge elements; remove it",
            ));
        }
        match outcome {
            Derived::Value(value, span, reason) => {
                map.insert(
                    def.name.clone(),
                    Resolved {
                        value,
                        why: Why::Derived(span, reason),
                        state: OptionValueState::Derived,
                    },
                );
            }
            Derived::Absent => {
                map.remove(&def.name);
            }
        }
    }
}

/// Pass 4: `requires` propagation to a fixpoint. A required flag is turned
/// on; if the user turned it off, that is an error, reported once per pair.
fn propagate_requires(res: &mut Resolution<'_>) {
    let anchor = res.anchor.clone();
    let schema = res.schema;
    let map = &mut res.map;
    let errors = &mut res.errors;
    let mut reported: BTreeSet<(String, String)> = BTreeSet::new();
    loop {
        let mut changed = false;
        let on: Vec<String> = map
            .iter()
            .filter(|(_, r)| r.is_on())
            .map(|(n, _)| n.clone())
            .collect();
        for name in on {
            let Some(def) = schema.get(&name) else {
                continue;
            };
            for req in &def.requires.options {
                let a = map[&name].clone();
                let existing = map.get(req).cloned();
                match existing {
                    Some(b) if b.is_on() => {}
                    Some(b) if !matches!(b.why, Why::Default | Why::Implied(_)) => {
                        if reported.insert((name.clone(), req.clone())) {
                            let span = match &b.why {
                                Why::Explicit(Origin::Espf(s)) => s.clone(),
                                _ => a.why.span().unwrap_or_else(|| anchor.clone()),
                            };
                            errors.push(Diagnostic::error(
                                codes::OPTION_REQUIRES,
                                span,
                                format!("`{name}` requires `{req}`"),
                                format!(
                                    "`{name}` is on ({}), but `{req}` is off ({})",
                                    a.why.describe(),
                                    b.why.describe()
                                ),
                            ));
                        }
                    }
                    _ => {
                        map.insert(
                            req.clone(),
                            Resolved {
                                value: OptValue::Bool(true),
                                why: Why::Implied(name.clone()),
                                state: OptionValueState::Implied,
                            },
                        );
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Pass 5: chip compatibility. A default the chip hides is silently switched
/// off; anything the user asked for is an error.
fn filter_compat(res: &mut Resolution<'_>) {
    let anchor = res.anchor.clone();
    let (schema, core) = (res.schema, res.core);
    let map = &mut res.map;
    let errors = &mut res.errors;
    let names: Vec<String> = map.keys().cloned().collect();
    for name in names {
        let Some(def) = schema.get(&name) else {
            continue;
        };
        if def.compat.allows(&core.chip) {
            continue;
        }
        let r = map[&name].clone();
        if !r.is_on() {
            continue;
        }
        if r.why == Why::Default {
            // Hidden for this chip: switch the default off.
            map.insert(
                name,
                Resolved {
                    value: OptValue::Bool(false),
                    why: Why::Default,
                    state: OptionValueState::SuppressedByCompat,
                },
            );
        } else {
            let chips = def.compat.chips.clone().unwrap_or_default();
            errors.push(Diagnostic::error(
                codes::OPTION_UNAVAILABLE,
                r.why.span().unwrap_or_else(|| anchor.clone()),
                format!("`{name}` is not available for {}", core.chip),
                format!(
                    "`{name}` is on ({}); it supports only: {}",
                    r.why.describe(),
                    chips.join(", ")
                ),
            ));
        }
    }
}

/// Pass 6: at most one option on per `selection_group`. A default gives way
/// to a deliberate choice; two deliberate choices are an error.
fn enforce_groups(res: &mut Resolution<'_>) {
    let anchor = res.anchor.clone();
    let schema = res.schema;
    let map = &mut res.map;
    let errors = &mut res.errors;
    let mut groups: BTreeMap<&str, Vec<&OptionDef>> = BTreeMap::new();
    for def in &schema.options {
        if let Some(g) = &def.selection_group {
            groups.entry(g.as_str()).or_default().push(def);
        }
    }
    for (group, members) in groups {
        let active = |map: &BTreeMap<String, Resolved>| -> Vec<String> {
            members
                .iter()
                .filter(|d| map.get(&d.name).is_some_and(Resolved::is_on))
                .map(|d| d.name.clone())
                .collect()
        };
        let mut on = active(map);
        if on.len() > 1 {
            // A default must not fight a deliberate choice: drop defaults
            // when something else was explicitly or implicitly chosen.
            let any_deliberate = on.iter().any(|n| !matches!(map[n].why, Why::Default));
            if any_deliberate {
                for n in &on {
                    if map[n].why == Why::Default {
                        map.insert(
                            n.clone(),
                            Resolved {
                                value: OptValue::Bool(false),
                                why: Why::Default,
                                state: OptionValueState::SuppressedByGroup,
                            },
                        );
                    }
                }
                on = active(map);
            }
        }
        if on.len() > 1 {
            let span = on
                .iter()
                .rev()
                .find_map(|n| map[n].why.span())
                .unwrap_or_else(|| anchor.clone());
            errors.push(Diagnostic::error(
                codes::OPTION_MUTUALLY_EXCLUSIVE,
                span,
                format!(
                    "options {} are mutually exclusive",
                    on.iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                format!("they are all in selection group `{group}`; pick one"),
            ));
        }
    }
}

/// Pass 7: the console needs the silicon it names.
fn check_console(res: &mut Resolution<'_>) {
    let anchor = res.anchor.clone();
    let (core, derived) = (res.core, res.derived);
    let errors = &mut res.errors;
    if core.console == Console::JtagSerial && !chips::has_usb_serial_jtag(&core.chip) {
        errors.push(Diagnostic::error(
            codes::OPTION_NO_CONSOLE,
            derived
                .console_span
                .clone()
                .unwrap_or_else(|| anchor.clone()),
            format!("{} has no USB-Serial-JTAG", core.chip),
            "this chip has no native USB serial; use <console type=\"uart\" />",
        ));
    }
}

/// Hand back the resolved entries, or every error in source order.
fn finish_detailed(mut res: Resolution<'_>) -> Result<BTreeMap<String, Resolved>, Vec<Diagnostic>> {
    if res.errors.is_empty() {
        Ok(res.map)
    } else {
        res.errors.sort_by_key(|e| e.primary.start);
        Err(res.errors)
    }
}

#[cfg(test)]
#[derive(Debug)]
struct Detailed(BTreeMap<String, Resolved>);

#[cfg(test)]
impl Detailed {
    fn is_on(&self, name: &str) -> bool {
        self.0.get(name).is_some_and(Resolved::is_on)
    }
    fn value(&self, name: &str) -> Option<&OptValue> {
        self.0.get(name).map(|r| &r.value)
    }
    fn get(&self, name: &str) -> Option<&Resolved> {
        self.0.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l1::catalogue::schema;

    fn text(src: &str, span: crate::l0::ids::Span) -> &str {
        &src[span.start as usize..span.end as usize]
    }
    use crate::l1::espf::parse_espf;
    use crate::l1::schema::load;
    use crate::l2::core::core_from_section;

    const SCHEMA: &str = r#"
options {
    option "unstable-hal" {}
    option "alloc" {}
    option "embassy" derived=#true selection_group="base" { requires "unstable-hal" }
    option "wifi" derived=#true {
        requires "alloc" "unstable-hal" "embassy"
    }
    option "ota" derived=#true {}
    option "log" default=#true {}
    option "only-esp32" { compatible { chip "esp32" } }
    option "dflt-esp32" default=#true { compatible { chip "esp32" } }
    option "g1" selection_group="grp" {}
    option "g2" selection_group="grp" {}
    option "mode" kind="choice" default="fast" { choices "fast" "slow" }
}
"#;

    fn file(chip: &str, runtime: &str, extra_espforge: &str, peripherals: &str) -> String {
        format!(
            "# espforge\n  <project name=\"t\" />\n  <chip type=\"{chip}\" />\n  <runtime type=\"{runtime}\" />\n{extra_espforge}# peripherals\n{peripherals}# devices\n# services\n"
        )
    }

    fn run(src: &str) -> Result<Detailed, Vec<Diagnostic>> {
        let schema = load(SCHEMA).unwrap();
        let p = parse_espf(src);
        let header = p.header_offsets["espforge"];
        let nodes = &p.sections["espforge"];
        let (core, opt) = core_from_section(header, nodes).unwrap();
        let answers = answers_from_node(&schema, opt, header..header)?;
        let derived = derived_inputs(nodes, &p.sections["peripherals"]);
        resolve_detailed_with(&schema, &core, &answers, &derived).map(Detailed)
    }

    #[test]
    fn defaults_true_fills_from_schema() {
        let r = run(&file("esp32c3", "blocking", "", "")).unwrap();
        assert!(r.is_on("log"));
        assert!(!r.is_on("alloc"));
        assert_eq!(r.value("mode"), Some(&OptValue::Str("fast".into())));
        assert_eq!(r.get("log").unwrap().why, Why::Default);
        assert_eq!(r.get("log").unwrap().state, OptionValueState::Defaulted);
    }

    #[test]
    fn defaults_false_turns_bools_off() {
        let r = run(&file(
            "esp32c3",
            "blocking",
            "  <options defaults=\"false\" />\n",
            "",
        ))
        .unwrap();
        assert!(!r.is_on("log"));
        assert!(r.value("mode").is_none());
    }

    #[test]
    fn explicit_beats_default() {
        let r = run(&file(
            "esp32c3",
            "blocking",
            "  <options log=\"false\" mode=\"slow\" />\n",
            "",
        ))
        .unwrap();
        assert!(!r.is_on("log"));
        assert_eq!(r.value("mode"), Some(&OptValue::Str("slow".into())));
    }

    #[test]
    fn bad_option_values_and_names_are_located() {
        let src = file(
            "esp32c3",
            "blocking",
            "  <options log=\"maybe\" nope=\"1\" mode=\"warp\" />\n",
            "",
        );
        let errs = run(&src).unwrap_err();
        assert_eq!(errs.len(), 3, "{errs:?}");
        let texts: Vec<&str> = errs.iter().map(|e| text(&src, e.primary)).collect();
        assert!(
            texts.contains(&"maybe") && texts.contains(&"nope") && texts.contains(&"warp"),
            "{texts:?}"
        );
        let codes: Vec<_> = errs.iter().map(|e| e.code).collect();
        assert!(codes.contains(&codes::VALUE_NOT_BOOLEAN), "{codes:?}");
        assert!(codes.contains(&codes::OPTION_UNKNOWN), "{codes:?}");
        assert!(codes.contains(&codes::OPTION_INVALID_VALUE), "{codes:?}");
    }

    #[test]
    fn derived_flags_follow_runtime_and_peripherals() {
        let r = run(&file("esp32c3", "embassy", "", "  <wifi id=\"radio\" />\n")).unwrap();
        assert!(r.is_on("embassy") && r.is_on("wifi"));
        assert!(r.is_on("alloc") && r.is_on("unstable-hal"));
        assert!(matches!(&r.get("alloc").unwrap().why, Why::Implied(by) if by == "wifi"));
        assert_eq!(r.get("alloc").unwrap().state, OptionValueState::Implied);
        assert_eq!(r.get("embassy").unwrap().state, OptionValueState::Derived);
        let r = run(&file("esp32c3", "blocking", "", "")).unwrap();
        assert!(!r.is_on("embassy") && !r.is_on("wifi"));
    }

    /// The reason `wifi` is on names `# peripherals`: the same string is the
    /// label of the `requires` error, so it has to name where the radio was
    /// written.
    #[test]
    fn the_wifi_flag_says_where_the_radio_is() {
        let r = run(&file("esp32c3", "embassy", "", "  <wifi id=\"radio\" />\n")).unwrap();
        assert!(
            r.get("wifi").unwrap().why.describe() == "derived from <wifi> in # peripherals",
            "{:?}",
            r.get("wifi").unwrap().why
        );
        let r = run(&file("esp32c3", "embassy", "", "")).unwrap();
        assert!(!r.is_on("wifi"));
    }

    /// `ota` follows `<ota />` in `# espforge`, like `wifi` follows the radio.
    #[test]
    fn the_ota_flag_follows_the_ota_element() {
        let r = run(&file("esp32c3", "blocking", "  <ota />\n", "")).unwrap();
        assert!(r.is_on("ota"));
        assert_eq!(
            r.get("ota").unwrap().why.describe(),
            "derived from <ota /> in # espforge"
        );

        let r = run(&file("esp32c3", "blocking", "", "")).unwrap();
        assert!(!r.is_on("ota"));
        assert_eq!(
            r.get("ota").unwrap().why.describe(),
            "off because there is no <ota /> in # espforge"
        );
    }

    #[test]
    fn users_cannot_set_derived_flags() {
        let src = file("esp32c3", "embassy", "  <options embassy=\"true\" />\n", "");
        let errs = run(&src).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::OPTION_DERIVED);
        assert!(errs[0].message.contains("`embassy` cannot be set"));
        assert_eq!(text(&src, errs[0].primary), "true");
    }

    #[test]
    fn requires_error_when_user_turned_the_required_flag_off() {
        let src = file(
            "esp32c3",
            "embassy",
            "  <options alloc=\"false\" />\n",
            "  <wifi id=\"w\" />\n",
        );
        let errs = run(&src).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::OPTION_REQUIRES);
        assert!(
            errs[0].message.contains("`wifi` requires `alloc`"),
            "{}",
            errs[0].message
        );
        assert_eq!(text(&src, errs[0].primary), "false");
        assert!(
            errs[0].labels[0].text.contains("wifi") && errs[0].labels[0].text.contains("alloc")
        );
    }

    #[test]
    fn wifi_with_blocking_runtime_names_both() {
        let src = file("esp32c3", "blocking", "", "  <wifi id=\"w\" />\n");
        let errs = run(&src).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.message.contains("`wifi` requires `embassy`")),
            "{errs:?}"
        );
        let e = errs.iter().find(|e| e.message.contains("embassy")).unwrap();
        assert_eq!(text(&src, e.primary), "<wifi");
    }

    #[test]
    fn incompatible_explicit_option_is_an_error() {
        let src = file(
            "esp32c3",
            "blocking",
            "  <options only-esp32=\"true\" />\n",
            "",
        );
        let errs = run(&src).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::OPTION_UNAVAILABLE);
        assert!(
            errs[0]
                .message
                .contains("`only-esp32` is not available for esp32c3")
        );
        assert_eq!(text(&src, errs[0].primary), "true");
        assert!(
            run(&file(
                "esp32c3",
                "blocking",
                "  <options only-esp32=\"false\" />\n",
                ""
            ))
            .is_ok()
        );
    }

    #[test]
    fn incompatible_default_is_silently_off() {
        let r = run(&file("esp32c3", "blocking", "", "")).unwrap();
        assert!(!r.is_on("dflt-esp32"));
        assert_eq!(
            r.get("dflt-esp32").unwrap().state,
            OptionValueState::SuppressedByCompat
        );
        let r = run(&file("esp32", "blocking", "", "")).unwrap();
        assert!(r.is_on("dflt-esp32"));
    }

    /// A default in a selection group gives way to a deliberate choice: the
    /// value goes off, and the state says the group did it.
    #[test]
    fn a_default_gives_way_to_a_group_choice() {
        const GROUPED: &str = r#"
options {
    option "g1" selection_group="grp" {}
    option "g2" default=#true selection_group="grp" {}
}
"#;
        let schema = load(GROUPED).unwrap();
        let src = file("esp32c3", "blocking", "  <options g1=\"true\" />\n", "");
        let p = parse_espf(&src);
        let header = p.header_offsets["espforge"];
        let nodes = &p.sections["espforge"];
        let (core, opt) = core_from_section(header, nodes).unwrap();
        let answers = answers_from_node(&schema, opt, header..header).unwrap();
        let derived = derived_inputs(nodes, &p.sections["peripherals"]);
        let r = Detailed(resolve_detailed_with(&schema, &core, &answers, &derived).unwrap());
        assert!(r.is_on("g1"));
        assert!(!r.is_on("g2"));
        assert_eq!(
            r.get("g2").unwrap().state,
            OptionValueState::SuppressedByGroup
        );
    }

    #[test]
    fn selection_group_is_exclusive() {
        let src = file(
            "esp32c3",
            "blocking",
            "  <options g1=\"true\" g2=\"true\" />\n",
            "",
        );
        let errs = run(&src).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::OPTION_MUTUALLY_EXCLUSIVE);
        assert!(errs[0].message.contains("mutually exclusive"));
        assert!(errs[0].message.contains("`g1`") && errs[0].message.contains("`g2`"));
        assert!(
            run(&file(
                "esp32c3",
                "blocking",
                "  <options g1=\"true\" />\n",
                ""
            ))
            .is_ok()
        );
    }

    #[test]
    fn jtag_serial_needs_usb_serial_jtag() {
        let bad = file(
            "esp32",
            "blocking",
            "  <console type=\"jtag-serial\" />\n",
            "",
        );
        let errs = run(&bad).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::OPTION_NO_CONSOLE);
        assert!(errs[0].message.contains("no USB-Serial-JTAG"));
        assert_eq!(text(&bad, errs[0].primary), "<console");
        assert!(
            run(&file(
                "esp32c3",
                "blocking",
                "  <console type=\"jtag-serial\" />\n",
                ""
            ))
            .is_ok()
        );
    }

    #[test]
    fn flags_override_the_espf() {
        let schema = load(SCHEMA).unwrap();
        let mut a = Answers::empty(0..0);
        apply_flag(&mut a, &schema, "log", "false").unwrap();
        assert_eq!(a.values["log"].origin, Origin::Flag);
        let prev = apply_flag(&mut a, &schema, "log", "true").unwrap();
        assert!(prev.is_some());
        assert!(apply_flag(&mut a, &schema, "nope", "1").is_err());
        assert!(apply_flag(&mut a, &schema, "log", "maybe").is_err());
    }

    #[test]
    fn the_embedded_schema_resolves_the_helloworld_header() {
        // H4's gate: the real header resolves to blocking/UART and the
        // slice's defaults, with everything else off.
        let src = file(
            "esp32c3",
            "blocking",
            "  <options defaults=\"true\" />\n",
            "",
        );
        let p = parse_espf(&src);
        let header = p.header_offsets["espforge"];
        let nodes = &p.sections["espforge"];
        let (core, opt) = core_from_section(header, nodes).unwrap();
        assert_eq!(core.chip, "esp32c3");
        assert_eq!(core.runtime, Runtime::Blocking);
        assert_eq!(core.console, Console::Uart);
        let answers = answers_from_node(schema(), opt, header..header).unwrap();
        let derived = derived_inputs(nodes, &p.sections["peripherals"]);
        let r = resolve(&core, &answers, &derived).unwrap();
        assert!(r.has(Options::UNSTABLE_HAL));
        assert!(r.has(Options::ALLOC));
        assert!(r.has(Options::WOKWI));
        assert!(!r.has(Options::EMBASSY));
        assert!(!r.has(Options::PROBE_RS));
        assert!(!r.has(Options::STACK_SMASHING_PROTECTION));
    }

    /// `<options defaults="false" />` drops user bool defaults, but project
    /// settings still project into the derived option names.
    #[test]
    fn project_settings_project_even_when_defaults_are_false() {
        let schema = crate::l1::catalogue::schema();
        let src = file(
            "esp32c3",
            "blocking",
            "  <options defaults=\"false\" />\n  <ota flash_size=\"8MB\" rollback=\"false\" />\n  <logger level=\"debug\" drivers=\"warn\" network=\"error\" hal=\"none\" />\n",
            "",
        );
        let p = parse_espf(&src);
        let header = p.header_offsets["espforge"];
        let nodes = &p.sections["espforge"];
        let (core, opt) = core_from_section(header, nodes).unwrap();
        let answers = answers_from_node(schema, opt, header..header).unwrap();
        let derived = derived_inputs(nodes, &p.sections["peripherals"]);
        let r = resolve_with(schema, &core, &answers, &derived).unwrap();
        assert_eq!(r.runtime_name(), "blocking");
        assert_eq!(r.console_name(), "uart");
        assert!(r.has(Options::OTA));
        assert_eq!(r.flash_size_name(), "8MB");
        assert!(!r.ota_rollback);
        assert!(r.has(Options::LOGGER));
        assert_eq!(r.logger_level_name(), "debug");
        assert_eq!(r.logger_drivers_name(), "warn");
        assert_eq!(r.logger_network_name(), "error");
        assert_eq!(r.logger_hal_name(), "none");
    }

    #[test]
    fn absent_ota_and_logger_leave_their_derived_options_unset() {
        let schema = crate::l1::catalogue::schema();
        let src = file(
            "esp32c3",
            "blocking",
            "  <options defaults=\"false\" />\n",
            "",
        );
        let p = parse_espf(&src);
        let header = p.header_offsets["espforge"];
        let nodes = &p.sections["espforge"];
        let (core, opt) = core_from_section(header, nodes).unwrap();
        let answers = answers_from_node(schema, opt, header..header).unwrap();
        let derived = derived_inputs(nodes, &p.sections["peripherals"]);
        let r = resolve_with(schema, &core, &answers, &derived).unwrap();
        assert!(!r.has(Options::OTA));
        assert!(!r.has(Options::LOGGER));
        assert_eq!(r.logger_level_name(), "info");
        assert_eq!(r.logger_drivers_name(), "inherit");
        assert_eq!(r.logger_network_name(), "inherit");
        assert_eq!(r.logger_hal_name(), "inherit");
    }
}
