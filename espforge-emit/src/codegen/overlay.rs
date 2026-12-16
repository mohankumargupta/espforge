//! Example overlay placeholders: a fixed token set, not a template language.
//!
//! An example may ship its own `diagram.json` (and, in principle, its own
//! `wokwi.toml`). This module accepts exactly the forms the examples use and
//! rejects anything else by name:
//!
//! | token | value |
//! |---|---|
//! | `{{ board }}` | the Wokwi board id for the project's chip |
//! | `{{ serialMonitor }}` | `$serialMonitor` |
//! | `{{ chip }}` | the custom chip's name from the example's `chip.json` |
//! | `{{ <id>.<pin> }}` | any node's named GPIO pin (for example `led.pin` or `i2c0.sda`) |
//!
//! A `{{ ... }}` that is not one of those is an [`OverlayError`], which the CLI
//! reports as a user error rather than an internal one.

use crate::naming;
use anyhow::Result;
use espforge_ir::Board;
use std::fmt;

use super::chip::Chip;
use super::wokwi;

/// A placeholder an example's file uses that espforge cannot resolve.
#[derive(Debug)]
pub struct OverlayError {
    /// The example file, as the CLI names it (`diagram.json`).
    pub file: String,
    pub message: String,
}

impl OverlayError {
    fn unknown(file: &str, token: &str) -> Self {
        Self {
            file: file.to_string(),
            message: format!(
                "unknown placeholder `{{{{ {token} }}}}` (supported: `{{{{ board }}}}`, \
                 `{{{{ serialMonitor }}}}`, `{{{{ chip }}}}`, `{{{{ <id>.<pin> }}}}`)"
            ),
        }
    }

    fn unclosed(file: &str) -> Self {
        Self {
            file: file.to_string(),
            message: "a `{{` is never closed".to_string(),
        }
    }

    fn missing_chip(file: &str) -> Self {
        Self {
            file: file.to_string(),
            message: "`{{ chip }}` needs a `chip.json` next to it to know the chip's name"
                .to_string(),
        }
    }
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`: {}", self.file, self.message)
    }
}

impl std::error::Error for OverlayError {}

/// Replace every placeholder in `text`. `file` only names the file in errors;
/// `chip` is the custom chip's name when the example ships a `chip.json`.
pub fn render(text: &str, file: &str, board: &Board, chip: Option<&str>) -> Result<String> {
    let board_chip = Chip::resolve(&board.meta.chip)?;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(OverlayError::unclosed(file).into());
        };
        out.push_str(&resolve_token(
            after[..end].trim(),
            file,
            board,
            &board_chip,
            chip,
        )?);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn resolve_token(
    token: &str,
    file: &str,
    board: &Board,
    board_chip: &Chip,
    custom_chip: Option<&str>,
) -> Result<String> {
    match token {
        "board" => {
            return wokwi::board(&board_chip.name)
                .map(str::to_string)
                .ok_or_else(|| anyhow::anyhow!("`{}` has no Wokwi board", board_chip.name));
        }
        "serialMonitor" => return Ok(wokwi::SERIAL_MONITOR.to_string()),
        "chip" => {
            return custom_chip
                .map(str::to_string)
                .ok_or_else(|| OverlayError::missing_chip(file).into());
        }
        _ => {}
    }
    // `{{ <id>.<pin> }}`: match any node by either spelling of its sealed id,
    // then resolve the named pin role. No per-element `match` here.
    let Some((name, attr)) = token.rsplit_once('.') else {
        return Err(OverlayError::unknown(file, token).into());
    };
    let (name, attr) = (name.trim(), attr.trim());
    let Some(node) = board
        .nodes
        .iter()
        .find(|node| node.id.as_str() == name || naming::rust_ident(node.id.as_str()) == name)
    else {
        return Err(OverlayError::unknown(file, token).into());
    };
    match resolve_pin(board, node, attr) {
        Some(pin) => Ok(pin.to_string()),
        None => Err(OverlayError::unknown(file, token).into()),
    }
}

/// Resolve a named pin role to its chip GPIO number, following a provider pin
/// to the node that owns it.
fn resolve_pin(board: &Board, node: &espforge_ir::Node, role: &str) -> Option<u8> {
    let line = node.pin(role)?;
    match &line.target {
        espforge_ir::PinTarget::Chip(pin) => Some(pin.0),
        espforge_ir::PinTarget::Provider {
            node: provider,
            pin,
        } => board
            .nodes
            .iter()
            .find(|candidate| &candidate.id == provider)
            .and_then(|candidate| resolve_pin(board, candidate, pin)),
        espforge_ir::PinTarget::Deferred => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_ir::model::{
        Direction, Init, InitStage, Meta, Node, NodeId, Pin, PinLine, PinMode, PinTarget,
    };

    fn board() -> Board {
        Board {
            meta: Meta {
                name: "hello world".into(),
                description: None,
                chip: "esp32c3".into(),
            },
            options: Default::default(),
            reserves: Vec::new(),
            nodes: Vec::new(),
        }
    }

    #[test]
    fn the_two_built_in_tokens_resolve() {
        assert_eq!(
            render("{{ board }}", "diagram.json", &board(), None).unwrap(),
            "board-esp32-c3-devkitm-1"
        );
        assert_eq!(
            render("{{ serialMonitor }}", "diagram.json", &board(), None).unwrap(),
            "$serialMonitor"
        );
    }

    #[test]
    fn the_chip_token_is_the_name_the_example_declares() {
        assert_eq!(
            render(
                "chip-{{ chip }}",
                "diagram.json",
                &board(),
                Some("i2cscanner")
            )
            .unwrap(),
            "chip-i2cscanner"
        );
    }

    #[test]
    fn the_chip_token_without_a_chip_json_is_an_error() {
        let err = render("chip-{{ chip }}", "diagram.json", &board(), None).unwrap_err();
        let overlay = err.downcast_ref::<OverlayError>().expect("typed error");
        assert!(overlay.message.contains("`chip.json`"), "{overlay}");
    }

    #[test]
    fn a_whole_diagram_keeps_everything_else_verbatim() {
        let text = "{\n  \"type\": \"{{ board }}\",\n  \"c\": [\"esp:TX\", \"{{ serialMonitor }}:RX\"]\n}\n";
        let out = render(text, "diagram.json", &board(), None).unwrap();
        assert!(
            out.contains("\"type\": \"board-esp32-c3-devkitm-1\""),
            "{out}"
        );
        assert!(out.contains("\"$serialMonitor:RX\""), "{out}");
        assert!(!out.contains("{{"), "{out}");
    }

    #[test]
    fn an_unknown_token_is_an_error_that_lists_the_supported_set() {
        let err = render("{{ opt.wifi }}", "diagram.json", &board(), None).unwrap_err();
        let overlay = err.downcast_ref::<OverlayError>().expect("typed error");
        assert_eq!(overlay.file, "diagram.json");
        assert!(overlay.message.contains("unknown placeholder"), "{overlay}");
        assert!(overlay.message.contains("{{ board }}"), "{overlay}");
        assert!(overlay.message.contains("{{ <id>.<pin> }}"), "{overlay}");
    }

    /// `blink`: one LED whose id is written `red-led`.
    fn blink_board() -> Board {
        let mut board = board();
        board.meta.name = "blink".into();
        board.nodes.push(Node {
            id: NodeId::new("red-led"),
            tag: "led".into(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings: Vec::new(),
            pins: std::collections::BTreeMap::from([(
                "pin".to_string(),
                PinLine {
                    target: PinTarget::Chip(Pin(18)),
                    mode: PinMode {
                        direction: Direction::Output,
                        open_drain: false,
                    },
                    optional: false,
                    level: None,
                    pull: None,
                },
            )]),
            params: std::collections::BTreeMap::new(),
            slots: Vec::new(),
            init: Init::Boot,
        });
        board
    }

    #[test]
    fn a_device_pin_resolves_under_both_id_spellings() {
        let board = blink_board();
        assert_eq!(
            render("{{ red-led.pin }}", "d.json", &board, None).unwrap(),
            "18"
        );
        assert_eq!(
            render("{{ red_led.pin }}", "d.json", &board, None).unwrap(),
            "18"
        );
    }

    #[test]
    fn an_unsupported_device_attribute_is_an_unknown_token() {
        let err = render("{{ red_led.color }}", "diagram.json", &blink_board(), None).unwrap_err();
        let overlay = err.downcast_ref::<OverlayError>().expect("typed error");
        assert!(overlay.message.contains("unknown placeholder"), "{overlay}");
        assert!(overlay.message.contains("{{ <id>.<pin> }}"), "{overlay}");
    }

    #[test]
    fn pins_resolve_on_devices_and_peripherals() {
        let mut board = blink_board();
        board.nodes.push(Node {
            id: NodeId::new("hx711"),
            tag: "hx711".into(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings: Vec::new(),
            pins: std::collections::BTreeMap::from([
                (
                    "sck".to_string(),
                    PinLine {
                        target: PinTarget::Chip(Pin(5)),
                        mode: PinMode {
                            direction: Direction::Output,
                            open_drain: false,
                        },
                        optional: false,
                        level: None,
                        pull: None,
                    },
                ),
                (
                    "dout".to_string(),
                    PinLine {
                        target: PinTarget::Chip(Pin(4)),
                        mode: PinMode {
                            direction: Direction::Input,
                            open_drain: false,
                        },
                        optional: false,
                        level: None,
                        pull: None,
                    },
                ),
            ]),
            params: std::collections::BTreeMap::new(),
            slots: Vec::new(),
            init: Init::Boot,
        });
        board.nodes.push(Node {
            id: NodeId::new("i2c0"),
            tag: "i2c".into(),
            stage: InitStage::Hardware,
            provides: vec!["i2c".into()],
            bindings: Vec::new(),
            pins: std::collections::BTreeMap::from([
                (
                    "sda".to_string(),
                    PinLine {
                        target: PinTarget::Chip(Pin(6)),
                        mode: PinMode {
                            direction: Direction::Bidirectional,
                            open_drain: true,
                        },
                        optional: false,
                        level: None,
                        pull: None,
                    },
                ),
                (
                    "scl".to_string(),
                    PinLine {
                        target: PinTarget::Chip(Pin(7)),
                        mode: PinMode {
                            direction: Direction::Bidirectional,
                            open_drain: true,
                        },
                        optional: false,
                        level: None,
                        pull: None,
                    },
                ),
            ]),
            params: std::collections::BTreeMap::new(),
            slots: Vec::new(),
            init: Init::Boot,
        });
        assert_eq!(
            render("{{ hx711.sck }}", "d.json", &board, None).unwrap(),
            "5"
        );
        assert_eq!(
            render("{{ hx711.dout }}", "d.json", &board, None).unwrap(),
            "4"
        );
        assert_eq!(
            render("{{ i2c0.sda }}", "d.json", &board, None).unwrap(),
            "6"
        );
        assert_eq!(
            render("{{ i2c0.scl }}", "d.json", &board, None).unwrap(),
            "7"
        );
    }

    #[test]
    fn a_provider_pin_follows_to_the_pin_it_targets() {
        let mut board = blink_board();
        board.nodes.push(Node {
            id: NodeId::new("expander"),
            tag: "mcp23017".into(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings: Vec::new(),
            pins: std::collections::BTreeMap::from([(
                "p0".to_string(),
                PinLine {
                    target: PinTarget::Chip(Pin(10)),
                    mode: PinMode {
                        direction: Direction::Output,
                        open_drain: false,
                    },
                    optional: false,
                    level: None,
                    pull: None,
                },
            )]),
            params: std::collections::BTreeMap::new(),
            slots: Vec::new(),
            init: Init::Boot,
        });
        board.nodes.push(Node {
            id: NodeId::new("led2"),
            tag: "led".into(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings: Vec::new(),
            pins: std::collections::BTreeMap::from([(
                "pin".to_string(),
                PinLine {
                    target: PinTarget::Provider {
                        node: NodeId::new("expander"),
                        pin: "p0".to_string(),
                    },
                    mode: PinMode {
                        direction: Direction::Output,
                        open_drain: false,
                    },
                    optional: false,
                    level: None,
                    pull: None,
                },
            )]),
            params: std::collections::BTreeMap::new(),
            slots: Vec::new(),
            init: Init::Boot,
        });
        assert_eq!(
            render("{{ led2.pin }}", "d.json", &board, None).unwrap(),
            "10"
        );
    }

    #[test]
    fn a_device_that_is_not_on_the_board_is_an_unknown_token() {
        let err = render("{{ red_led.pin }}", "d.json", &board(), None).unwrap_err();
        let overlay = err.downcast_ref::<OverlayError>().expect("typed error");
        assert!(overlay.message.contains("unknown placeholder"), "{overlay}");
    }

    #[test]
    fn an_unclosed_placeholder_is_an_error() {
        let err = render("{{ board", "d.json", &board(), None).unwrap_err();
        assert!(
            err.downcast_ref::<OverlayError>()
                .expect("typed error")
                .message
                .contains("never closed")
        );
    }

    #[test]
    fn text_without_placeholders_is_unchanged() {
        let text = "{\n  \"version\": 1\n}\n";
        assert_eq!(render(text, "d.json", &board(), None).unwrap(), text);
    }
}
