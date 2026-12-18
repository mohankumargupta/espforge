//! Flat board arenas: the one data model every stage reads and writes.
//!
//! Nodes, bindings, pins, params, slots, reserves and string ids all live in
//! flat `Vec` arenas on one `Board`. Accessors are structure-only: they look
//! names up and never apply meaning or defaults.

use std::fmt::Write as _;

use super::consts::{Init, InitStage, PinLevel, PinPull, ValueKind};
use super::ids::{NodeId, Slice, StrId, StringTable};
use super::options::Options;
use super::pins::{PinLine, PinTarget, SlotMask};

/// Contents of the `# espforge` section that describe the board itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Meta {
    pub name: StrId,
    pub description: Option<StrId>,
    pub chip: StrId,
}

/// One generic resolved value. The schema owns what a key means and which
/// enum tokens are legal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scalar {
    Int(u64),
    Text(StrId),
    Flag(bool),
    Enum(StrId),
}

impl Scalar {
    /// The generic kind of the value.
    pub const fn kind(&self) -> ValueKind {
        match self {
            Scalar::Int(_) => ValueKind::Int,
            Scalar::Text(_) => ValueKind::Text,
            Scalar::Flag(_) => ValueKind::Flag,
            Scalar::Enum(_) => ValueKind::Enum,
        }
    }

    /// The integer value, when this is an `Int`.
    pub const fn int(&self) -> Option<u64> {
        match self {
            Scalar::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// The boolean value, when this is a `Flag`.
    pub const fn flag(&self) -> Option<bool> {
        match self {
            Scalar::Flag(value) => Some(*value),
            _ => None,
        }
    }

    /// The text id for `Text` or `Enum`.
    pub const fn text_id(&self) -> Option<StrId> {
        match self {
            Scalar::Text(id) | Scalar::Enum(id) => Some(*id),
            _ => None,
        }
    }
}

/// One key/value parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Param {
    pub key: StrId,
    pub value: Scalar,
}

/// One pin line owned by a node or a binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PinEntry {
    pub role: StrId,
    pub line: PinLine,
}

/// One finite slot pool a provider node hands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SlotEntry {
    pub name: StrId,
    pub capability: StrId,
    pub mask: SlotMask,
}

/// One slot a binding took from its provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SlotValue {
    pub name: StrId,
    pub slot: u8,
}

/// One device or service binding to a provider node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Binding {
    /// Index into `Board.nodes`.
    pub provider: NodeId,
    pub capability: StrId,
    /// Slice into `Board.slot_values`.
    pub slots: Slice,
    /// Slice into `Board.pins`.
    pub pins: Slice,
    /// Slice into `Board.params`.
    pub params: Slice,
}

impl Binding {
    /// The binding's pinned lines.
    pub fn pins<'a>(&self, board: &'a Board) -> &'a [PinEntry] {
        self.pins.get(&board.pins)
    }

    /// The binding's parameters.
    pub fn params<'a>(&self, board: &'a Board) -> &'a [Param] {
        self.params.get(&board.params)
    }

    /// The binding's slot choices.
    pub fn slots<'a>(&self, board: &'a Board) -> &'a [SlotValue] {
        self.slots.get(&board.slot_values)
    }

    /// The pin line under `role`.
    pub fn pin<'a>(&self, board: &'a Board, role: StrId) -> Option<&'a PinLine> {
        self.pins(board)
            .iter()
            .find(|entry| entry.role == role)
            .map(|entry| &entry.line)
    }

    /// The parameter under `key`.
    pub fn param<'a>(&self, board: &'a Board, key: StrId) -> Option<&'a Scalar> {
        self.params(board)
            .iter()
            .find(|param| param.key == key)
            .map(|param| &param.value)
    }

    /// The slot under `name`.
    pub fn slot(&self, board: &Board, name: StrId) -> Option<u8> {
        self.slots(board)
            .iter()
            .find(|slot| slot.name == name)
            .map(|slot| slot.slot)
    }
}

/// One node in the sealed board graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Node {
    pub id: StrId,
    pub tag: StrId,
    pub stage: InitStage,
    pub init: Init,
    /// Slice into `Board.str_values`.
    pub provides: Slice,
    /// Slice into `Board.bindings`.
    pub bindings: Slice,
    /// Slice into `Board.pins`.
    pub pins: Slice,
    /// Slice into `Board.params`.
    pub params: Slice,
    /// Slice into `Board.slots`.
    pub slots: Slice,
}

impl Node {
    /// The capabilities this node provides.
    pub fn provides<'a>(&self, board: &'a Board) -> &'a [StrId] {
        self.provides.get(&board.str_values)
    }

    /// The bindings this node holds.
    pub fn bindings<'a>(&self, board: &'a Board) -> &'a [Binding] {
        self.bindings.get(&board.bindings)
    }

    /// The node's pinned lines.
    pub fn pins<'a>(&self, board: &'a Board) -> &'a [PinEntry] {
        self.pins.get(&board.pins)
    }

    /// The node's parameters.
    pub fn params<'a>(&self, board: &'a Board) -> &'a [Param] {
        self.params.get(&board.params)
    }

    /// The node's slot pools.
    pub fn slots<'a>(&self, board: &'a Board) -> &'a [SlotEntry] {
        self.slots.get(&board.slots)
    }

    /// The pin line under `role`.
    pub fn pin<'a>(&self, board: &'a Board, role: StrId) -> Option<&'a PinLine> {
        self.pins(board)
            .iter()
            .find(|entry| entry.role == role)
            .map(|entry| &entry.line)
    }

    /// The parameter under `key`.
    pub fn param<'a>(&self, board: &'a Board, key: StrId) -> Option<&'a Scalar> {
        self.params(board)
            .iter()
            .find(|param| param.key == key)
            .map(|param| &param.value)
    }

    /// The slot pool named `name`.
    pub fn slot<'a>(&self, board: &'a Board, name: StrId) -> Option<&'a SlotEntry> {
        self.slots(board).iter().find(|slot| slot.name == name)
    }

    /// The slot pool that provides `capability`.
    pub fn slot_spec<'a>(&self, board: &'a Board, capability: StrId) -> Option<&'a SlotEntry> {
        self.slots(board)
            .iter()
            .find(|slot| slot.capability == capability)
    }
}

/// One lowered `<reserve>`: raw silicon the app takes directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReserveDecl {
    pub id: StrId,
    /// Slice into `Board.str_values` for peripheral names.
    pub peripherals: Slice,
    /// Slice into `Board.bytes` for pin numbers.
    pub pins: Slice,
}

/// Everything emission reads: board metadata, options, flat node arenas and
/// reserves.
#[derive(Debug, Clone)]
pub struct Board {
    pub strings: StringTable,
    pub meta: Meta,
    pub options: Options,
    pub nodes: Vec<Node>,
    pub bindings: Vec<Binding>,
    pub pins: Vec<PinEntry>,
    pub params: Vec<Param>,
    pub slots: Vec<SlotEntry>,
    pub slot_values: Vec<SlotValue>,
    pub reserves: Vec<ReserveDecl>,
    /// String-id values for `Node.provides` and `ReserveDecl.peripherals`.
    pub str_values: Vec<StrId>,
    /// Raw bytes for `ReserveDecl.pins`.
    pub bytes: Vec<u8>,
}

impl Board {
    /// An empty board with metadata and options.
    pub fn new(strings: StringTable, meta: Meta, options: Options) -> Self {
        Self {
            strings,
            meta,
            options,
            nodes: Vec::new(),
            bindings: Vec::new(),
            pins: Vec::new(),
            params: Vec::new(),
            slots: Vec::new(),
            slot_values: Vec::new(),
            reserves: Vec::new(),
            str_values: Vec::new(),
            bytes: Vec::new(),
        }
    }

    /// Intern text into this board's string table.
    pub fn intern(&mut self, text: &str) -> StrId {
        self.strings.intern(text)
    }

    /// The text for an id, when it is in this board's table.
    pub fn text(&self, id: StrId) -> Option<&str> {
        self.strings.get(id)
    }

    /// The node at `id`, when the index is in bounds.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0 as usize)
    }

    /// A deterministic text dump of the whole board, for tests and debug.
    pub fn dump_text(&self) -> String {
        let mut out = String::new();
        let name = |id: StrId| self.text_or_id(id);
        let _ = writeln!(out, "board");
        let _ = writeln!(out, "  name: {}", name(self.meta.name));
        let _ = writeln!(out, "  chip: {}", name(self.meta.chip));
        let description = match self.meta.description {
            Some(id) => name(id),
            None => "-".to_string(),
        };
        let _ = writeln!(out, "  description: {description}");
        let _ = writeln!(
            out,
            "  options: flags=0x{:08x} runtime={} console={} flash={} ota_rollback={} logger={}/{}/{}/{}",
            self.options.flags,
            self.options.runtime_name(),
            self.options.console_name(),
            self.options.flash_size_name(),
            self.options.ota_rollback,
            self.options.logger_level_name(),
            self.options.logger_drivers_name(),
            self.options.logger_network_name(),
            self.options.logger_hal_name(),
        );
        let _ = writeln!(
            out,
            "  strings: static={} dynamic={}",
            self.strings.static_len(),
            self.strings.dynamic_len()
        );
        let _ = writeln!(out, "  nodes: {}", self.nodes.len());
        for (index, node) in self.nodes.iter().enumerate() {
            let provides = node
                .provides(self)
                .iter()
                .map(|id| name(*id))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "  node {index}: id={} tag={} stage={} init={}",
                name(node.id),
                name(node.tag),
                node.stage.as_str(),
                node.init.as_str()
            );
            let _ = writeln!(out, "    provides: [{provides}]");
            let bindings = node.bindings(self);
            let _ = writeln!(out, "    bindings: {}", bindings.len());
            for (binding_index, binding) in bindings.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "    binding {binding_index}: provider={} capability={}",
                    binding.provider.0,
                    name(binding.capability)
                );
                let slots = binding
                    .slots(self)
                    .iter()
                    .map(|slot| format!("{}={}", name(slot.name), slot.slot))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(out, "      slots: [{slots}]");
                let pins = binding
                    .pins(self)
                    .iter()
                    .map(|entry| {
                        format!("{}={}", name(entry.role), self.format_pin_line(&entry.line))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(out, "      pins: [{pins}]");
                let params = binding
                    .params(self)
                    .iter()
                    .map(|param| {
                        format!("{}={}", name(param.key), self.format_scalar(&param.value))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(out, "      params: [{params}]");
            }
            let pins = node
                .pins(self)
                .iter()
                .map(|entry| format!("{}={}", name(entry.role), self.format_pin_line(&entry.line)))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "    pins: [{pins}]");
            let params = node
                .params(self)
                .iter()
                .map(|param| format!("{}={}", name(param.key), self.format_scalar(&param.value)))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "    params: [{params}]");
            let slots = node
                .slots(self)
                .iter()
                .map(|slot| {
                    format!(
                        "{}:{} = 0x{:02X}",
                        name(slot.name),
                        name(slot.capability),
                        slot.mask.bits()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "    slots: [{slots}]");
        }
        let _ = writeln!(out, "  reserves: {}", self.reserves.len());
        for (index, reserve) in self.reserves.iter().enumerate() {
            let peripherals = reserve
                .peripherals
                .get(&self.str_values)
                .iter()
                .map(|id| name(*id))
                .collect::<Vec<_>>()
                .join(", ");
            let pins = reserve
                .pins
                .get(&self.bytes)
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "  reserve {index}: id={} peripherals=[{peripherals}] pins=[{pins}]",
                name(reserve.id)
            );
        }
        out
    }

    fn text_or_id(&self, id: StrId) -> String {
        match self.text(id) {
            Some(text) => text.to_string(),
            None => format!("#{}", id.0),
        }
    }

    fn format_pin_line(&self, line: &PinLine) -> String {
        let target = match line.target {
            PinTarget::Chip(pin) => format!("chip:{}", pin.0),
            PinTarget::Provider { node, pin } => {
                format!("provider:{}:{}", node.0, self.text_or_id(pin))
            }
            PinTarget::Deferred => "deferred".to_string(),
        };
        let level = PinLevel::from_u8(line.level).map_or("unset", PinLevel::as_str);
        let pull = PinPull::from_u8(line.pull).map_or("unset", PinPull::as_str);
        format!(
            "{target} direction={} open_drain={} optional={} level={level} pull={pull}",
            line.mode.direction.as_str(),
            line.mode.open_drain,
            line.optional
        )
    }

    fn format_scalar(&self, scalar: &Scalar) -> String {
        match scalar {
            Scalar::Int(value) => format!("int:{value}"),
            Scalar::Text(id) => format!("text:{}", self.text_or_id(*id)),
            Scalar::Flag(value) => format!("flag:{value}"),
            Scalar::Enum(id) => format!("enum:{}", self.text_or_id(*id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l0::consts::{PinLevel, PinPull};
    use crate::l0::pins::{Direction, Pin, PinMode};
    use std::mem::size_of;

    const STATIC_BLOB: &str = "blinkesp32c3gpio";
    const STATIC_OFFSETS: &[u32] = &[0, 5, 12, 16];

    fn sample_board() -> (Board, StrId, StrId, StrId, StrId, StrId) {
        let mut strings = StringTable::new(STATIC_BLOB.as_bytes(), STATIC_OFFSETS);
        let gpio9 = strings.intern("gpio9");
        let red = strings.intern("red");
        let irq = strings.intern("irq");
        let cs = strings.intern("cs");
        let pull_up = strings.intern("pull_up");
        let frequency = strings.intern("frequency");
        let mode = strings.intern("mode");
        let label = strings.intern("label");
        let fast = strings.intern("fast");
        let pwm = strings.intern("pwm");
        let ledc = strings.intern("ledc");
        let channel = strings.intern("channel");
        let raw = strings.intern("raw");
        let i2s0 = strings.intern("I2S0");
        let description = strings.intern("a blinking led");
        let meta = Meta {
            name: StrId::new(0),
            description: Some(description),
            chip: StrId::new(1),
        };
        let mut options = Options::default();
        options.set(Options::WOKWI, true);
        let mut board = Board::new(strings, meta, options);
        let gpio = StrId::new(2);
        let blink = StrId::new(0);
        let led = board.intern("led");

        // Node 0: a provider with two pins, one param and one slot pool.
        board.str_values.push(gpio);
        let node0_provides = Slice::new(0, 1);
        board.pins.push(PinEntry {
            role: red,
            line: PinLine::new(
                PinTarget::Chip(Pin(9)),
                PinMode::new(Direction::Output, false),
            ),
        });
        board.pins.push(PinEntry {
            role: irq,
            line: PinLine::new(
                PinTarget::Deferred,
                PinMode::new(Direction::Bidirectional, false),
            )
            .with_optional(true),
        });
        let node0_pins = Slice::new(0, 2);
        board.params.push(Param {
            key: pull_up,
            value: Scalar::Flag(true),
        });
        let node0_params = Slice::new(0, 1);
        board.slots.push(SlotEntry {
            name: pwm,
            capability: ledc,
            mask: SlotMask(0x3F),
        });
        let node0_slots = Slice::new(0, 1);

        // Binding arena entries used by node 1.
        board.slot_values.push(SlotValue {
            name: channel,
            slot: 2,
        });
        let binding_slots = Slice::new(0, 1);
        board.pins.push(PinEntry {
            role: cs,
            line: PinLine::new(
                PinTarget::Provider {
                    node: NodeId(0),
                    pin: red,
                },
                PinMode::new(Direction::Input, true),
            )
            .with_optional(true)
            .with_level(PinLevel::High)
            .with_pull(PinPull::Up),
        });
        let binding_pins = Slice::new(2, 1);
        board.params.push(Param {
            key: frequency,
            value: Scalar::Int(400_000),
        });
        board.params.push(Param {
            key: mode,
            value: Scalar::Enum(fast),
        });
        board.params.push(Param {
            key: label,
            value: Scalar::Text(blink),
        });
        let binding_params = Slice::new(1, 3);
        board.bindings.push(Binding {
            provider: NodeId(0),
            capability: gpio,
            slots: binding_slots,
            pins: binding_pins,
            params: binding_params,
        });

        board.nodes.push(Node {
            id: gpio9,
            tag: gpio,
            stage: InitStage::Hardware,
            init: Init::Boot,
            provides: node0_provides,
            bindings: Slice::EMPTY,
            pins: node0_pins,
            params: node0_params,
            slots: node0_slots,
        });
        board.nodes.push(Node {
            id: led,
            tag: led,
            stage: InitStage::Software,
            init: Init::Boot,
            provides: Slice::EMPTY,
            bindings: Slice::new(0, 1),
            pins: Slice::EMPTY,
            params: Slice::EMPTY,
            slots: Slice::EMPTY,
        });

        board.str_values.push(i2s0);
        let reserve_peripherals = Slice::new(1, 1);
        board.bytes.extend_from_slice(&[1, 2]);
        board.reserves.push(ReserveDecl {
            id: raw,
            peripherals: reserve_peripherals,
            pins: Slice::new(0, 2),
        });

        (board, gpio9, red, pull_up, cs, channel)
    }

    #[test]
    fn accessors_read_structure_only() {
        let (board, gpio9, red, pull_up, cs, channel) = sample_board();
        let gpio = StrId::new(2);
        let ledc = board.strings.lookup("ledc").unwrap();
        let pwm = board.strings.lookup("pwm").unwrap();
        let frequency = board.strings.lookup("frequency").unwrap();
        let mode = board.strings.lookup("mode").unwrap();
        let fast = board.strings.lookup("fast").unwrap();
        let blink = StrId::new(0);

        let node0 = board.node(NodeId(0)).expect("node 0");
        assert_eq!(node0.id, gpio9);
        assert_eq!(node0.stage, InitStage::Hardware);
        assert_eq!(node0.provides(&board), &[gpio]);
        assert!(node0.bindings(&board).is_empty());
        assert_eq!(node0.pins(&board).len(), 2);
        assert_eq!(node0.slots(&board).len(), 1);
        let line = node0.pin(&board, red).expect("red pin");
        assert_eq!(line.pin(), Some(Pin(9)));
        assert_eq!(line.direction(), Direction::Output);
        assert_eq!(node0.param(&board, pull_up), Some(&Scalar::Flag(true)));
        assert_eq!(node0.param(&board, red), None);
        assert_eq!(
            node0.slot(&board, pwm).map(|slot| slot.mask),
            Some(SlotMask(0x3F))
        );
        assert_eq!(
            node0.slot_spec(&board, ledc).map(|slot| slot.name),
            Some(pwm)
        );

        let node1 = board.node(NodeId(1)).expect("node 1");
        assert_eq!(node1.stage, InitStage::Software);
        let bindings = node1.bindings(&board);
        assert_eq!(bindings.len(), 1);
        let binding = &bindings[0];
        assert_eq!(binding.provider, NodeId(0));
        assert_eq!(binding.capability, gpio);
        assert_eq!(binding.slot(&board, channel), Some(2));
        let cs_line = binding.pin(&board, cs).expect("cs pin");
        assert_eq!(
            cs_line.target,
            PinTarget::Provider {
                node: NodeId(0),
                pin: red
            }
        );
        assert_eq!(
            binding.param(&board, frequency),
            Some(&Scalar::Int(400_000))
        );
        assert_eq!(binding.param(&board, mode), Some(&Scalar::Enum(fast)));
        assert_eq!(
            binding.param(&board, board.strings.lookup("label").unwrap()),
            Some(&Scalar::Text(blink))
        );
        assert_eq!(binding.params(&board).len(), 3);

        assert_eq!(board.node(NodeId(99)), None);
        assert_eq!(board.text(StrId(999)), None);
        assert_eq!(board.text(gpio9), Some("gpio9"));
        assert_eq!(Scalar::Int(7).kind(), ValueKind::Int);
        assert_eq!(Scalar::Text(blink).kind(), ValueKind::Text);
        assert_eq!(Scalar::Flag(false).kind(), ValueKind::Flag);
        assert_eq!(Scalar::Enum(fast).kind(), ValueKind::Enum);
        assert_eq!(Scalar::Int(7).int(), Some(7));
        assert_eq!(Scalar::Flag(true).flag(), Some(true));
        assert_eq!(Scalar::Enum(fast).text_id(), Some(fast));
        assert_eq!(Scalar::Int(7).text_id(), None);
        assert_eq!(Slice::new(99, 3).get(&board.nodes), &[] as &[Node]);
    }

    #[test]
    fn dump_is_deterministic_and_shows_every_arena() {
        let (first, ..) = sample_board();
        let (second, ..) = sample_board();
        let dump = first.dump_text();
        assert_eq!(dump, second.dump_text());
        assert!(dump.starts_with("board\n  name: blink\n"));
        assert!(dump.contains("  chip: esp32c3\n"), "{dump}");
        assert!(dump.contains("  description: a blinking led\n"), "{dump}");
        assert!(
            dump.contains(
                "  options: flags=0x00000080 runtime=blocking console=uart flash=4MB ota_rollback=true logger=info/inherit/inherit/inherit\n"
            ),
            "{dump}"
        );
        assert!(dump.contains("  strings: static=3 dynamic="), "{dump}");
        assert!(dump.contains("  nodes: 2\n"), "{dump}");
        assert!(
            dump.contains("  node 0: id=gpio9 tag=gpio stage=hardware init=boot\n"),
            "{dump}"
        );
        assert!(dump.contains("    provides: [gpio]\n"), "{dump}");
        assert!(
            dump.contains("  node 1: id=led tag=led stage=software init=boot\n"),
            "{dump}"
        );
        assert!(
            dump.contains("    binding 0: provider=0 capability=gpio\n"),
            "{dump}"
        );
        assert!(dump.contains("      slots: [channel=2]\n"), "{dump}");
        assert!(
            dump.contains(
                "      pins: [cs=provider:0:red direction=input open_drain=true optional=true level=high pull=up]\n"
            ),
            "{dump}"
        );
        assert!(
            dump.contains(
                "      params: [frequency=int:400000, mode=enum:fast, label=text:blink]\n"
            ),
            "{dump}"
        );
        assert!(
            dump.contains(
                "    pins: [red=chip:9 direction=output open_drain=false optional=false level=none pull=none, irq=deferred direction=bidirectional open_drain=false optional=true level=none pull=none]\n"
            ),
            "{dump}"
        );
        assert!(dump.contains("    params: [pull_up=flag:true]\n"), "{dump}");
        assert!(dump.contains("    slots: [pwm:ledc = 0x3F]\n"), "{dump}");
        assert!(
            dump.contains("  reserve 0: id=raw peripherals=[I2S0] pins=[1, 2]\n"),
            "{dump}"
        );
    }

    #[test]
    fn dimensions_stay_in_the_budget() {
        assert_eq!(size_of::<StrId>(), 4);
        assert_eq!(size_of::<NodeId>(), 4);
        assert_eq!(size_of::<Slice>(), 8);
        assert!(size_of::<Node>() <= 64);
        assert!(size_of::<Binding>() <= 32);
        assert!(size_of::<Meta>() <= 16);
        fn assert_copy<T: Copy>() {}
        assert_copy::<Node>();
        assert_copy::<Binding>();
        assert_copy::<Param>();
        assert_copy::<Scalar>();
        assert_copy::<PinEntry>();
        assert_copy::<SlotEntry>();
        assert_copy::<SlotValue>();
        assert_copy::<ReserveDecl>();
        assert_copy::<Meta>();
    }

    /// Parse every `pub struct` body and collect its field types.
    fn struct_fields(source: &str) -> Vec<(String, String, String)> {
        let mut fields = Vec::new();
        let mut current: Option<String> = None;
        for line in source.lines() {
            let trimmed = line.trim();
            if current.is_none() {
                if let Some(rest) = trimmed.strip_prefix("pub struct ")
                    && let Some(end) = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                {
                    let name = &rest[..end];
                    if rest[end..].contains('{') {
                        current = Some(name.to_string());
                    }
                }
                continue;
            }
            if trimmed.starts_with('}') {
                current = None;
                continue;
            }
            if let Some(field_line) = trimmed.strip_prefix("pub ")
                && let Some(colon) = field_line.find(':')
            {
                let field = field_line[..colon].trim().to_string();
                let ty = field_line[colon + 1..]
                    .trim()
                    .trim_end_matches(',')
                    .trim()
                    .to_string();
                fields.push((current.clone().unwrap_or_default(), field, ty));
            }
        }
        fields
    }

    #[test]
    fn board_and_chip_have_no_forbidden_field_types() {
        let forbidden = ["String", "BTreeMap", "HashMap", "Box", "Rc", "Arc", "dyn"];
        let mut seen: Vec<(String, String, String)> = Vec::new();
        for source in [include_str!("board.rs"), include_str!("chip.rs")] {
            seen.extend(struct_fields(source));
        }
        assert!(seen.iter().any(|(name, _, _)| name == "Board"));
        assert!(seen.iter().any(|(name, _, _)| name == "Node"));
        assert!(seen.iter().any(|(name, _, _)| name == "Binding"));
        assert!(seen.iter().any(|(name, _, _)| name == "ChipDef"));
        for (name, field, ty) in &seen {
            for word in ty.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                assert!(
                    !forbidden.contains(&word),
                    "{name}.{field} uses forbidden field type `{word}` in `{ty}`"
                );
            }
        }
        let chip_fields: Vec<&str> = seen
            .iter()
            .filter(|(name, _, _)| name == "ChipDef")
            .map(|(_, field, _)| field.as_str())
            .collect();
        for expected in [
            "description",
            "wokwi_board",
            "target",
            "is_xtensa",
            "pin_count",
            "input_only",
            "flash",
            "strapping",
            "i2c_count",
            "spi_count",
            "uart_count",
            "ledc_timers",
            "ledc_channels",
            "ledc_max_duty_bits",
            "pcnt_units",
            "rmt_tx",
            "rmt_rx",
            "rmt_base_mhz",
        ] {
            assert!(chip_fields.contains(&expected), "missing field {expected}");
        }
    }
}
