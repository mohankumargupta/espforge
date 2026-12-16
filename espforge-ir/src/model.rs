//! The sealed board graph: pure data with no source spans or diagnostics.
//!
//! Lowering resolves names, package names, pin modes and derived hardware
//! values before it builds a [`Board`]. Emission reads this graph and never
//! re-runs lowering rules.

use std::collections::BTreeMap;

use crate::options::ResolvedOptions;

/// Contents of the `# espforge` section that describe the board itself.
///
/// Platform settings (runtime, console, OTA, logger) are resolved options, not
/// fields here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub name: String,
    pub description: Option<String>,
    pub chip: String,
}

/// When a node is brought up or built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitStage {
    Hardware,
    Software,
}

/// When a device is brought up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Init {
    #[default]
    Boot,
    Deferred,
}

/// A GPIO number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pin(pub u8);

/// Which way a resolved pin line is driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Output,
    Input,
    Bidirectional,
}

impl Direction {
    /// The ESPF spelling used by recipe pin directions.
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Input => "input",
            Direction::Output => "output",
            Direction::Bidirectional => "bidirectional",
        }
    }
}

/// One resolved value a node or binding carries.
///
/// The IR knows only these generic kinds. What an attribute means, which
/// tokens an `Enum` allows and what its default is belong to the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(u64),
    Text(String),
    Flag(bool),
    Enum(String),
    Bytes(Vec<u8>),
}

impl Value {
    pub fn int(&self) -> Option<u64> {
        match self {
            Value::Int(value) => Some(*value),
            Value::Text(_) | Value::Flag(_) | Value::Enum(_) | Value::Bytes(_) => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(value) | Value::Enum(value) => Some(value),
            Value::Int(_) | Value::Flag(_) | Value::Bytes(_) => None,
        }
    }

    pub fn flag(&self) -> Option<bool> {
        match self {
            Value::Flag(value) => Some(*value),
            Value::Int(_) | Value::Text(_) | Value::Enum(_) | Value::Bytes(_) => None,
        }
    }

    pub fn enum_value(&self) -> Option<&str> {
        match self {
            Value::Enum(value) => Some(value),
            Value::Int(_) | Value::Text(_) | Value::Flag(_) | Value::Bytes(_) => None,
        }
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(value) => Some(value),
            Value::Int(_) | Value::Text(_) | Value::Flag(_) | Value::Enum(_) => None,
        }
    }
}

/// A sealed element id: one neutral string as written in the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(String);

impl NodeId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for NodeId {
    fn from(raw: &str) -> Self {
        Self::new(raw)
    }
}

/// Where a pin line points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinTarget {
    Chip(Pin),
    Provider { node: NodeId, pin: String },
    Deferred,
}

impl PinTarget {
    pub fn chip(&self) -> Option<Pin> {
        match self {
            PinTarget::Chip(pin) => Some(*pin),
            PinTarget::Provider { .. } | PinTarget::Deferred => None,
        }
    }
}

/// The resolved drive mode of a pin line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinMode {
    pub direction: Direction,
    pub open_drain: bool,
}

/// One sealed pin line: target plus resolved mode and configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinLine {
    pub target: PinTarget,
    pub mode: PinMode,
    pub optional: bool,
    pub level: Option<String>,
    pub pull: Option<String>,
}

impl PinLine {
    pub fn pin(&self) -> Option<Pin> {
        self.target.chip()
    }

    pub fn direction(&self) -> Direction {
        self.mode.direction
    }

    pub fn open_drain(&self) -> bool {
        self.mode.open_drain
    }
}

/// One finite pool a provider node hands out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotAlloc {
    pub name: String,
    pub capability: String,
    pub slots: Vec<u8>,
}

/// One device or service binding to a provider node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub provider: NodeId,
    pub capability: String,
    pub slots: BTreeMap<String, u8>,
    pub pins: BTreeMap<String, PinLine>,
    pub params: BTreeMap<String, Value>,
}

impl Binding {
    pub fn capability(&self) -> &str {
        &self.capability
    }

    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.get(name)
    }

    pub fn pin(&self, name: &str) -> Option<&PinLine> {
        self.pins.get(name)
    }

    pub fn slot(&self, name: &str) -> Option<u8> {
        self.slots.get(name).copied()
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        match self.params.get(name) {
            Some(Value::Int(value)) => u32::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::text)
    }

    pub fn flag(&self, name: &str) -> bool {
        matches!(self.params.get(name), Some(Value::Flag(true)))
    }

    pub fn enum_value(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::enum_value)
    }
}

/// One node in the sealed board graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,
    pub tag: String,
    pub stage: InitStage,
    pub provides: Vec<String>,
    pub bindings: Vec<Binding>,
    pub pins: BTreeMap<String, PinLine>,
    pub params: BTreeMap<String, Value>,
    pub slots: Vec<SlotAlloc>,
    pub init: Init,
}

impl Node {
    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.get(name)
    }

    pub fn pin(&self, name: &str) -> Option<&PinLine> {
        self.pins.get(name)
    }

    pub fn pins(&self) -> impl Iterator<Item = (&str, &PinLine)> {
        self.pins.iter().map(|(name, pin)| (name.as_str(), pin))
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        match self.params.get(name) {
            Some(Value::Int(value)) => u32::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::text)
    }

    pub fn flag(&self, name: &str) -> bool {
        matches!(self.params.get(name), Some(Value::Flag(true)))
    }

    pub fn enum_value(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::enum_value)
    }

    pub fn slot_spec(&self, capability: &str) -> Option<&SlotAlloc> {
        self.slots.iter().find(|spec| spec.capability == capability)
    }
}

/// One lowered `<reserve>`: raw silicon the app takes directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveDecl {
    pub id: NodeId,
    pub peripherals: Vec<String>,
    pub pins: Vec<u8>,
}

/// Everything emission reads: project settings, options, reserves and nodes.
#[derive(Debug, Clone)]
pub struct Board {
    pub meta: Meta,
    pub options: ResolvedOptions,
    pub reserves: Vec<ReserveDecl>,
    pub nodes: Vec<Node>,
}

impl Board {
    pub fn node(&self, id: &NodeId) -> Option<&Node> {
        self.nodes.iter().find(|node| &node.id == id)
    }
}
