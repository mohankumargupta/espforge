//! Pre-seal validation: check a sealed board against the schema contracts.
//!
//! The board carries no schema, spans or errors. Lowering calls this pass
//! before returning a board; every failure is a lowering bug (`E1301`)
//! because valid `.espf` input should have been caught with a located
//! diagnostic earlier.

use std::collections::BTreeSet;

use crate::l0::board::{Board, Node, Scalar};
use crate::l1::schema::{AttributeDef, Schema, ValueKind};

/// One failed contract check, naming the node when one is involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub node: Option<String>,
    pub message: String,
}

/// Map a sealed scalar to the schema value kind.
fn scalar_kind(value: &Scalar) -> ValueKind {
    match value {
        Scalar::Int(_) => ValueKind::Int,
        Scalar::Text(_) => ValueKind::Text,
        Scalar::Flag(_) => ValueKind::Flag,
        Scalar::Enum(_) => ValueKind::Enum,
    }
}

/// Check one value against an attribute contract.
fn check_value(
    capability: &str,
    attribute: &str,
    def: Option<&AttributeDef>,
    value: &Scalar,
    board: &Board,
) -> Result<(), String> {
    let Some(def) = def else {
        return Err(format!(
            "`{capability}` has no sealed attribute `{attribute}`"
        ));
    };
    let found = scalar_kind(value);
    if found != def.kind {
        return Err(format!(
            "`{capability}.{attribute}` expects {:?}, found {:?}",
            def.kind, found
        ));
    }
    if let Scalar::Enum(id) = value {
        let token = board.text(*id).unwrap_or("");
        if !def.allowed.is_empty() && !def.allowed.iter().any(|allowed| allowed == token) {
            return Err(format!(
                "`{capability}.{attribute}` = `{token}` is not one of: {}",
                def.allowed.join(", ")
            ));
        }
    }
    if let Scalar::Int(number) = value
        && let Some((low, high)) = def.range
        && (*number < low || *number > high)
    {
        return Err(format!(
            "`{capability}.{attribute}` = {number} is outside {low}..={high}"
        ));
    }
    Ok(())
}

/// Validate every node, binding, value and slot allocation against `schema`.
pub fn validate_board(board: &Board, schema: &Schema) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for node in &board.nodes {
        let id = board.text(node.id).unwrap_or("");
        if !seen.insert(id) {
            problems.push(Problem {
                node: Some(id.to_string()),
                message: format!("duplicate node id `{id}`"),
            });
        }
    }
    for node in &board.nodes {
        validate_node(board, node, schema, &mut problems);
    }
    problems
}

fn validate_node(board: &Board, node: &Node, schema: &Schema, problems: &mut Vec<Problem>) {
    let name = board.text(node.id).unwrap_or("").to_string();
    let tag = board.text(node.tag).unwrap_or("").to_string();
    let Some(capability) = schema.capability(&tag) else {
        problems.push(Problem {
            node: Some(name),
            message: format!("node tag `{tag}` is not a schema capability"),
        });
        return;
    };
    for param in node.params(board) {
        let attr = board.text(param.key).unwrap_or("");
        let def = capability.attributes.get(attr);
        if let Err(error) = check_value(&tag, attr, def, &param.value, board) {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!("`<{tag}>`: {error}"),
            });
        }
    }
    for (attr, def) in &capability.attributes {
        if def.required
            && node
                .param(
                    board,
                    board.strings.lookup(attr).unwrap_or(param_key_absent()),
                )
                .is_none()
        {
            // Fall back to a name lookup below when the key is not interned.
            let present = node
                .params(board)
                .iter()
                .any(|param| board.text(param.key) == Some(attr.as_str()));
            if !present {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!("`<{tag}>` is missing required attribute `{attr}`"),
                });
            }
        }
    }
    for binding in node.bindings(board) {
        if binding.provider.0 as usize >= board.nodes.len() {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!(
                    "binding provider `{}` is not in the board",
                    binding.provider.0
                ),
            });
        }
        let cap_name = board.text(binding.capability).unwrap_or("");
        let Some(def) = schema.capability(cap_name) else {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!("binding capability `{cap_name}` is not a schema capability"),
            });
            continue;
        };
        for param in binding.params(board) {
            let attr = board.text(param.key).unwrap_or("");
            let attr_def = def.binding_attributes.get(attr);
            if let Err(error) = check_value(cap_name, attr, attr_def, &param.value, board) {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!("`<{tag}>` binding: {error}"),
                });
            }
        }
        for (attr, attr_def) in &def.binding_attributes {
            if attr_def.required
                && !binding
                    .params(board)
                    .iter()
                    .any(|param| board.text(param.key) == Some(attr.as_str()))
            {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!("`<{tag}>` binding is missing required attribute `{attr}`"),
                });
            }
        }
        for slot in binding.slots(board) {
            let slot_name = board.text(slot.name).unwrap_or("");
            if !def.slots.is_empty() && !def.slots.iter().any(|name| name == slot_name) {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!(
                        "`<{tag}>` binds slot `{slot_name}`, which `{cap_name}` does not declare"
                    ),
                });
            }
            if let Some(provider) = board.node(binding.provider)
                && let Some(pool) = provider.slot(board, slot.name)
                && !pool.mask.contains(slot.slot)
            {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!(
                        "`<{tag}>` allocates {slot_name} {}, outside the provider pool",
                        slot.slot
                    ),
                });
            }
        }
    }
}

fn param_key_absent() -> crate::l0::ids::StrId {
    crate::l0::ids::StrId(u32::MAX)
}
