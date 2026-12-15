//! The option values data: what the schema default can be, and what an
//! answered, resolved set looks like.
//!
//! The resolver itself (which reads the ESPF node, applies defaults and
//! checks chip compatibility) lives in `espforge-elements`; these shapes live
//! here because a board's resolved options travel with the IR.

use std::collections::BTreeMap;
use std::ops::Range;

/// One option's value: a flag, a string, or a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptValue {
    Bool(bool),
    Str(String),
    List(Vec<String>),
}

impl OptValue {
    /// "Switched on": `true`, a non-empty string, or a non-empty list.
    pub fn is_on(&self) -> bool {
        match self {
            OptValue::Bool(b) => *b,
            OptValue::Str(s) => !s.is_empty(),
            OptValue::List(l) => !l.is_empty(),
        }
    }
}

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
///
/// [`Why`] says the reason in words for a diagnostic; this names the step, so
/// a reader can tell "off by default" from "off because the chip hides it".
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

/// Every resolved option, by name.
#[derive(Debug, Clone, Default)]
pub struct ResolvedOptions {
    entries: BTreeMap<String, Resolved>,
}

impl ResolvedOptions {
    /// Build a resolved set from its resolved entries.
    pub fn from_entries(entries: BTreeMap<String, Resolved>) -> Self {
        Self { entries }
    }

    pub fn get(&self, name: &str) -> Option<&Resolved> {
        self.entries.get(name)
    }
    pub fn value(&self, name: &str) -> Option<&OptValue> {
        self.entries.get(name).map(|r| &r.value)
    }
    pub fn is_on(&self, name: &str) -> bool {
        self.entries.get(name).is_some_and(Resolved::is_on)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Resolved)> {
        self.entries.iter()
    }
}
