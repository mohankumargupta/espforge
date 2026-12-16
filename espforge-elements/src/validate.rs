//! Pre-seal validation: check a sealed board against the schema contracts.
//!
//! The IR itself carries no schema, spans or errors. Lowering calls this pass
//! before returning a [`Board`]; every failure is a lowering bug (`E1301`)
//! because valid `.espf` input should have been caught with a located
//! diagnostic earlier.

use std::collections::BTreeSet;

use espforge_ir::Value;
use espforge_ir::model::{Board, Node};
use espforge_schema::Schema;

/// One failed contract check, naming the node when one is involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub node: Option<String>,
    pub message: String,
}

/// Validate every node, binding, value and slot allocation against `schema`.
pub fn validate_board(board: &Board, schema: &Schema) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for node in &board.nodes {
        if !seen.insert(node.id.as_str()) {
            problems.push(Problem {
                node: Some(node.id.as_str().to_string()),
                message: format!("duplicate node id `{}`", node.id.as_str()),
            });
        }
    }
    for node in &board.nodes {
        validate_node(board, node, schema, &mut problems);
    }
    problems
}

fn validate_node(board: &Board, node: &Node, schema: &Schema, problems: &mut Vec<Problem>) {
    let name = node.id.as_str().to_string();
    let Some(capability) = schema.capability(&node.tag) else {
        problems.push(Problem {
            node: Some(name),
            message: format!("node tag `{}` is not a schema capability", node.tag),
        });
        return;
    };
    for (attr, value) in &node.params {
        if let Err(error) = schema.validate_kind(&node.tag, attr, value) {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!("`<{}>`: {error}", node.tag),
            });
        }
    }
    for (attr, def) in &capability.attributes {
        if def.required && !node.params.contains_key(attr) {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!("`<{}>` is missing required attribute `{attr}`", node.tag),
            });
        }
    }
    for binding in &node.bindings {
        if !board.nodes.iter().any(|other| other.id == binding.provider) {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!(
                    "binding provider `{}` is not in the board",
                    binding.provider
                ),
            });
        }
        let Some(def) = schema.capability(&binding.capability) else {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!(
                    "binding capability `{}` is not a schema capability",
                    binding.capability
                ),
            });
            continue;
        };
        for (attr, value) in &binding.params {
            if let Err(error) = schema.validate_binding_value(&binding.capability, attr, value) {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!("`<{}>` binding: {error}", node.tag),
                });
            }
        }
        for (attr, def) in &def.binding_attributes {
            if def.required && !binding.params.contains_key(attr) {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!(
                        "`<{}>` binding is missing required attribute `{attr}`",
                        node.tag
                    ),
                });
            }
        }
        for (slot, number) in &binding.slots {
            if !def.slots.is_empty() && !def.slots.contains(slot) {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!(
                        "`<{}>` binds slot `{slot}`, which `{}` does not declare",
                        node.tag, binding.capability
                    ),
                });
            }
            let provider = board
                .nodes
                .iter()
                .find(|other| other.id == binding.provider);
            let pool =
                provider.and_then(|provider| provider.slots.iter().find(|spec| &spec.name == slot));
            if let Some(pool) = pool
                && !pool.slots.contains(number)
            {
                problems.push(Problem {
                    node: Some(name.clone()),
                    message: format!(
                        "`<{}>` allocates {slot} {number}, outside the provider pool",
                        node.tag
                    ),
                });
            }
        }
    }
    // A value that claims to be an Enum must use a token some contract allows.
    for (attr, value) in &node.params {
        if let Some(Value::Enum(token)) = Some(value)
            && let Some(def) = capability.attributes.get(attr)
            && !def.allowed.is_empty()
            && !def.allowed.contains(token)
        {
            problems.push(Problem {
                node: Some(name.clone()),
                message: format!(
                    "`<{}>` {attr} = `{token}` is not allowed by the schema",
                    node.tag
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_ir::model::{Binding, Init, InitStage, Meta, NodeId};
    use std::collections::BTreeMap;

    fn node(id: &str, tag: &str, params: &[(&str, Value)], bindings: Vec<Binding>) -> Node {
        Node {
            id: NodeId::new(id),
            tag: tag.to_string(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings,
            pins: BTreeMap::new(),
            params: params
                .iter()
                .map(|(name, value)| ((*name).to_string(), value.clone()))
                .collect(),
            slots: Vec::new(),
            init: Init::Boot,
        }
    }

    fn board(nodes: Vec<Node>) -> Board {
        Board {
            meta: Meta {
                name: "test".into(),
                description: None,
                chip: "esp32c3".into(),
            },
            options: Default::default(),
            reserves: Vec::new(),
            nodes,
        }
    }

    fn messages(problems: &[Problem]) -> String {
        problems
            .iter()
            .map(|problem| problem.message.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn valid_nodes_and_bindings_pass() {
        let schema = crate::schema::schema();
        let uart = node(
            "uart1",
            "uart",
            &[
                ("peripheral", Value::Text("UART1".into())),
                ("baud", Value::Int(115200)),
                ("parity", Value::Enum("none".into())),
                ("stop_bits", Value::Enum("1".into())),
                ("exec_mode", Value::Enum("blocking".into())),
            ],
            Vec::new(),
        );
        let i2c = node(
            "i2c0",
            "i2c",
            &[
                ("peripheral", Value::Text("I2C0".into())),
                ("frequency", Value::Int(100)),
                ("exec_mode", Value::Enum("blocking".into())),
            ],
            Vec::new(),
        );
        let binding = Binding {
            provider: NodeId::new("i2c0"),
            capability: "i2c".into(),
            slots: BTreeMap::new(),
            pins: BTreeMap::new(),
            params: BTreeMap::from([("address".to_string(), Value::Int(0x3C))]),
        };
        // A software node with no attributes beyond the required enum.
        let service = node(
            "station",
            "wifi_station",
            &[("exec_mode", Value::Enum("async".into()))],
            vec![Binding {
                provider: NodeId::new("i2c0"),
                capability: "i2c".into(),
                slots: BTreeMap::new(),
                pins: BTreeMap::new(),
                params: BTreeMap::from([("address".to_string(), Value::Int(0x10))]),
            }],
        );
        let problems = validate_board(&board(vec![uart, i2c, service]), schema);
        // The station is missing its own required fields, but every value it
        // has is a known capability/attribute.
        assert!(
            !messages(&problems).contains("not a schema capability"),
            "{problems:?}"
        );
        // With a complete node set the display binding passes cleanly.
        let problems = validate_board(
            &board(vec![
                node(
                    "i2c0",
                    "i2c",
                    &[
                        ("peripheral", Value::Text("I2C0".into())),
                        ("frequency", Value::Int(100)),
                        ("exec_mode", Value::Enum("blocking".into())),
                    ],
                    Vec::new(),
                ),
                node(
                    "oled",
                    "ssd1306",
                    &[
                        ("address", Value::Int(0x3C)),
                        ("size", Value::Text("128x32".into())),
                        ("rotation", Value::Text("0".into())),
                        ("init", Value::Text("boot".into())),
                        ("exec_mode", Value::Enum("blocking".into())),
                    ],
                    vec![binding],
                ),
            ]),
            schema,
        );
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn unknown_capability_and_attributes_are_reported() {
        let schema = crate::schema::schema();
        let problems = validate_board(
            &board(vec![node(
                "x",
                "not_a_node",
                &[("exec_mode", Value::Enum("blocking".into()))],
                Vec::new(),
            )]),
            schema,
        );
        assert!(messages(&problems).contains("`not_a_node` is not a schema capability"));
        let problems = validate_board(
            &board(vec![node(
                "g",
                "gpio",
                &[
                    ("exec_mode", Value::Enum("blocking".into())),
                    ("mystery", Value::Int(1)),
                ],
                Vec::new(),
            )]),
            schema,
        );
        assert!(messages(&problems).contains("has no sealed attribute `mystery`"));
    }

    #[test]
    fn wrong_kinds_enum_tokens_and_missing_required_attributes_are_reported() {
        let schema = crate::schema::schema();
        let problems = validate_board(
            &board(vec![node(
                "u",
                "uart",
                &[
                    ("peripheral", Value::Text("UART1".into())),
                    ("baud", Value::Text("fast".into())),
                    ("parity", Value::Enum("sideways".into())),
                    ("exec_mode", Value::Enum("blocking".into())),
                ],
                Vec::new(),
            )]),
            schema,
        );
        let text = messages(&problems);
        assert!(text.contains("expects Int"), "{text}");
        assert!(text.contains("is not one of"), "{text}");
        assert!(
            text.contains("missing required attribute `stop_bits`"),
            "{text}"
        );
    }

    #[test]
    fn duplicate_ids_missing_providers_and_binding_mistakes_are_reported() {
        let schema = crate::schema::schema();
        let display = node(
            "d",
            "gpio",
            &[("exec_mode", Value::Enum("blocking".into()))],
            Vec::new(),
        );
        let binding = Binding {
            provider: NodeId::new("missing"),
            capability: "i2c".into(),
            slots: BTreeMap::new(),
            pins: BTreeMap::new(),
            params: BTreeMap::from([
                ("address".to_string(), Value::Text("not an int".into())),
                ("unknown".to_string(), Value::Int(1)),
            ]),
        };
        let problems = validate_board(
            &board(vec![
                display.clone(),
                display,
                node(
                    "consumer",
                    "ssd1306",
                    &[("exec_mode", Value::Enum("blocking".into()))],
                    vec![binding],
                ),
            ]),
            schema,
        );
        let text = messages(&problems);
        assert!(text.contains("duplicate node id `d`"), "{text}");
        assert!(
            text.contains("binding provider `missing` is not in the board"),
            "{text}"
        );
        assert!(text.contains("expects Int"), "{text}");
        assert!(text.contains("has no sealed attribute `unknown`"), "{text}");
    }
}
