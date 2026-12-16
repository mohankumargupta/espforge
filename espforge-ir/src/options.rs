//! The option values data: what the schema default can be, and the resolved
//! values a board carries.

use std::collections::BTreeMap;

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

/// Every resolved option, by name: a read-only map of values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedOptions {
    entries: BTreeMap<String, OptValue>,
}

impl ResolvedOptions {
    /// Build a resolved set from its values.
    pub fn from_entries(entries: BTreeMap<String, OptValue>) -> Self {
        Self { entries }
    }

    pub fn get(&self, name: &str) -> Option<&OptValue> {
        self.entries.get(name)
    }

    pub fn value(&self, name: &str) -> Option<&OptValue> {
        self.entries.get(name)
    }

    pub fn is_on(&self, name: &str) -> bool {
        self.entries.get(name).is_some_and(OptValue::is_on)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &OptValue)> {
        self.entries.iter()
    }
}
