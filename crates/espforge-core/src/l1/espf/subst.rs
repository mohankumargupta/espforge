//! `env:NAME` substitution: values read from a small dotenv table or the
//! process environment, resolved in one pass.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use crate::l0::diag::{Diagnostic, Span, codes};

use super::parse::{Ast, AttrOp};

pub const FILE_NAME: &str = "substitutions.env";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Table {
    values: HashMap<String, String>,
}

impl Table {
    /// Parse `KEY=VALUE` lines. `Err` is the 1-based line number and message.
    pub fn parse(text: &str) -> Result<Self, (usize, String)> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut values = HashMap::new();
        for (index, line) in text.lines().enumerate() {
            let line_number = index + 1;
            let line = line.trim_start_matches([' ', '\t']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err((line_number, format!("expected KEY=VALUE, found `{line}`")));
            };
            if !is_name(key) {
                return Err((
                    line_number,
                    format!(
                        "`{key}` is not a variable name (letters, digits and `_`, not starting with a digit)"
                    ),
                ));
            }
            let value = match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                Some(quoted) => quoted,
                None => value.trim_matches([' ', '\t']),
            };
            values.insert(key.to_string(), value.to_string());
        }
        Ok(Self { values })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }
}

/// Resolve every `env:NAME` in `ast` in place. `table` supplies file values;
/// `env` wins over it.
pub fn resolve(
    ast: &mut Ast<'_>,
    table: &Table,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<Diagnostic> {
    let Some(first) = first_marker(ast) else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    let _ = &first;

    for nodes in ast.sections.values_mut() {
        for node in nodes.iter_mut() {
            let mut substituted_id: Option<Cow<'_, str>> = None;
            for attr in node.attributes.iter_mut() {
                let Some(name) = attr.val.strip_prefix("env:") else {
                    continue;
                };
                if name.starts_with([' ', '\t']) {
                    continue;
                }
                let span = attr.val_span.clone();
                let primary = Span::new(span.start as u32, span.end as u32);
                if !is_name(name) {
                    errors.push(Diagnostic::error(
                        codes::SUBSTITUTION_INVALID_NAME,
                        primary,
                        "invalid substitution",
                        format!(
                            "`env:{name}` is not `env:NAME`: NAME is letters, digits and `_`, not starting with a digit"
                        ),
                    ));
                    continue;
                }
                let Some(value) = env(name).or_else(|| table.get(name).map(str::to_string)) else {
                    errors.push(Diagnostic::error(
                        codes::SUBSTITUTION_UNDEFINED,
                        primary,
                        format!("`env:{name}` is not defined"),
                        format!("not defined in `{FILE_NAME}` or the environment"),
                    ));
                    continue;
                };
                if attr.key == "id" && attr.op == AttrOp::Set {
                    substituted_id = Some(Cow::Owned(value.clone()));
                }
                attr.val = Cow::Owned(value);
            }
            if let Some(id) = substituted_id {
                node.id = id;
            }
        }
    }

    errors.sort_by_key(|error| error.primary.start);
    errors
}

fn first_marker(ast: &Ast<'_>) -> Option<Range<usize>> {
    ast.sections
        .values()
        .flatten()
        .flat_map(|node| node.attributes.iter())
        .filter(|attr| is_marker(&attr.val))
        .map(|attr| attr.val_span.clone())
        .min_by_key(|span| span.start)
}

fn is_marker(value: &str) -> bool {
    value
        .strip_prefix("env:")
        .is_some_and(|name| !name.starts_with([' ', '\t']))
}

/// `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
