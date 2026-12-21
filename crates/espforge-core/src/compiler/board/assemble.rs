//! Assembly: turn lowered records into one `ResolvedBoard`.
//!
//! This is the one conversion from the lowering sidecar (which keeps source
//! spans and owner records for diagnostics) into the span-free `L0` board:
//! interned strings, `Node`/`Binding` records, pin lines, parameters, slot
//! pools and reserves.

use std::collections::{BTreeMap, BTreeSet};

use crate::consts::{Init, InitStage, PinLevel, PinPull};
use crate::ids::{NodeId, Slice, StrId, StringTable};
use crate::options::Options;
use crate::pins::{Direction, Pin, PinLine, PinMode, PinTarget, SlotMask};
use crate::compiler::board::{
    Binding, Meta, Node, Param, PinEntry, ReserveDecl, ResolvedBoard, Scalar, SlotEntry, SlotValue,
};
use crate::compiler::core::{CoreSettings, Parity, StopBits};
use crate::compiler::records::{
    AttrValue, BusDevice, BusId, BusMode, ClaimedAuxPin, ClaimedPin, Device, GpioDecl, Ident,
    Password, PinDevice, PinDeviceKind, PinUse, PinsDevice, ProtocolService, Resource,
    ResourceBinding, ResourceGraph, ResourceParam, Service, TransportBinding, WifiStationService,
};

pub struct SealInput<'a> {
    pub meta: &'a CoreSettings,
    pub options: Options,
    pub resources: &'a ResourceGraph,
    pub devices: &'a [Device],
    pub services: &'a [Service],
    pub gpios: &'a [GpioDecl],
    pub radios: &'a [(String, Option<String>)],
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DraftScalar {
    Int(u64),
    Text(String),
    Enum(String),
    Flag(bool),
}

#[derive(Debug, Clone)]
struct DraftPin {
    role: String,
    line: PinLine,
}

#[derive(Debug, Clone)]
struct DraftParam {
    key: String,
    value: DraftScalar,
}

#[derive(Debug, Clone)]
struct DraftSlot {
    name: String,
    capability: String,
    mask: SlotMask,
}

#[derive(Debug, Clone)]
struct DraftSlotValue {
    name: String,
    slot: u8,
}

#[derive(Debug, Clone)]
struct DraftBinding {
    provider: String,
    capability: String,
    slots: Vec<DraftSlotValue>,
    pins: Vec<DraftPin>,
    params: Vec<DraftParam>,
}

#[derive(Debug, Clone)]
struct DraftNode {
    id: String,
    tag: String,
    stage: InitStage,
    init: Init,
    provides: Vec<String>,
    bindings: Vec<DraftBinding>,
    pins: Vec<DraftPin>,
    params: Vec<DraftParam>,
    slots: Vec<DraftSlot>,
}

fn pin_direction(use_kind: PinUse) -> Direction {
    match use_kind {
        PinUse::Input => Direction::Input,
        PinUse::Output => Direction::Output,
        PinUse::Bidirectional | PinUse::Unspecified => Direction::Bidirectional,
    }
}

fn claimed_line(pin: &ClaimedPin) -> PinLine {
    PinLine::new(
        PinTarget::Chip(pin.pin()),
        PinMode::new(pin_direction(pin.claim().need), false),
    )
}

fn level_of(value: Option<&str>) -> u8 {
    match value.map(str::to_ascii_lowercase).as_deref() {
        Some("low") => PinLevel::Low as u8,
        Some("high") => PinLevel::High as u8,
        _ => PinLevel::None as u8,
    }
}

fn pull_of(value: Option<&str>) -> u8 {
    match value.map(str::to_ascii_lowercase).as_deref() {
        Some("up") => PinPull::Up as u8,
        Some("down") => PinPull::Down as u8,
        _ => PinPull::None as u8,
    }
}

fn aux_line(pin: &ClaimedAuxPin) -> PinLine {
    PinLine {
        target: PinTarget::Chip(Pin(pin.pin)),
        mode: PinMode::new(pin.direction, pin.open_drain),
        optional: pin.optional,
        level: level_of(pin.level),
        pull: pull_of(pin.pull),
    }
}

fn param_value(param: &ResourceParam) -> DraftScalar {
    match param {
        ResourceParam::Number(value) => DraftScalar::Int(u64::from(*value)),
        ResourceParam::Text(value) => DraftScalar::Enum((*value).to_string()),
        ResourceParam::Flag(value) => DraftScalar::Flag(*value),
    }
}

fn attr_value(value: &AttrValue) -> DraftScalar {
    match &value.value {
        crate::compiler::records::AttrKind::Text(text) => DraftScalar::Text(text.clone()),
        crate::compiler::records::AttrKind::Number(number) => DraftScalar::Int(u64::from(*number)),
        crate::compiler::records::AttrKind::Flag(flag) => DraftScalar::Flag(*flag),
    }
}

fn sorted_pins(pins: &BTreeMap<String, ClaimedPin>) -> Vec<DraftPin> {
    pins.iter()
        .map(|(role, pin)| DraftPin {
            role: role.clone(),
            line: claimed_line(pin),
        })
        .collect()
}

fn resource_node(resource: &Resource) -> DraftNode {
    let mut params: BTreeMap<String, DraftScalar> = resource
        .params
        .iter()
        .map(|(name, value)| (name.clone(), param_value(value)))
        .collect();
    if let Some(peripheral) = &resource.peripheral {
        params.insert("peripheral".into(), DraftScalar::Text(peripheral.clone()));
    }
    if let Some(framing) = resource.framing {
        let parity = match framing.parity {
            Parity::None => "none",
            Parity::Even => "even",
            Parity::Odd => "odd",
        };
        let stop_bits = match framing.stop_bits {
            StopBits::One => "1",
            StopBits::Two => "2",
        };
        params.insert("parity".into(), DraftScalar::Enum(parity.into()));
        params.insert("stop_bits".into(), DraftScalar::Enum(stop_bits.into()));
    }
    params.insert(
        "exec_mode".into(),
        DraftScalar::Enum(resource.mode.as_str().into()),
    );
    let pins = sorted_pins(&resource.pins);
    let slots = resource
        .slots
        .iter()
        .map(|spec| {
            let mut mask = SlotMask::EMPTY;
            for slot in &spec.slots {
                mask.insert(*slot);
            }
            DraftSlot {
                name: spec.name.clone(),
                capability: spec.capability.clone(),
                mask,
            }
        })
        .collect();
    DraftNode {
        id: resource.id.raw.clone(),
        tag: resource.class.clone(),
        stage: InitStage::Hardware,
        init: Init::Boot,
        provides: resource.provides.clone(),
        bindings: Vec::new(),
        pins,
        params: params
            .into_iter()
            .map(|(k, v)| DraftParam { key: k, value: v })
            .collect(),
        slots,
    }
}

fn binding_of(binding: &ResourceBinding, provider: &str) -> DraftBinding {
    let mut slots: BTreeMap<String, u8> = binding.slots.clone();
    let mut pins: BTreeMap<String, PinLine> = BTreeMap::new();
    for (name, pin) in &binding.pins {
        pins.insert(name.clone(), claimed_line(pin));
    }
    let mut params = Vec::new();
    match &binding.transport {
        TransportBinding::Catalogue(values) => {
            for (name, value) in values {
                params.push(DraftParam {
                    key: name.clone(),
                    value: param_value(value),
                });
            }
        }
        TransportBinding::Rmt {
            channel,
            direction,
            clk_divider,
            idle_level,
            carrier,
        } => {
            slots.insert("channel".into(), *channel);
            params.push(DraftParam {
                key: "direction".into(),
                value: DraftScalar::Enum(
                    match direction {
                        crate::compiler::records::RmtDirection::Tx => "tx",
                        crate::compiler::records::RmtDirection::Rx => "rx",
                    }
                    .into(),
                ),
            });
            params.push(DraftParam {
                key: "clk_divider".into(),
                value: DraftScalar::Int(u64::from(*clk_divider)),
            });
            params.push(DraftParam {
                key: "idle_level".into(),
                value: DraftScalar::Enum(
                    match idle_level {
                        crate::compiler::records::RmtLevel::Low => "low",
                        crate::compiler::records::RmtLevel::High => "high",
                    }
                    .into(),
                ),
            });
            if let Some(carrier) = carrier {
                params.push(DraftParam {
                    key: "carrier_high".into(),
                    value: DraftScalar::Int(u64::from(carrier.high)),
                });
                params.push(DraftParam {
                    key: "carrier_low".into(),
                    value: DraftScalar::Int(u64::from(carrier.low)),
                });
            }
        }
    }
    let pins = pins
        .into_iter()
        .map(|(role, line)| DraftPin { role, line })
        .collect();
    let slots = slots
        .into_iter()
        .map(|(name, slot)| DraftSlotValue { name, slot })
        .collect();
    DraftBinding {
        provider: provider.to_string(),
        capability: binding.class.clone(),
        slots,
        pins,
        params,
    }
}

fn pin_device_node(device: &PinDevice) -> DraftNode {
    let direction = match device.kind {
        PinDeviceKind::Output { .. } => Direction::Output,
        PinDeviceKind::Input { .. } => Direction::Input,
    };
    let mut params = vec![DraftParam {
        key: "runtime".into(),
        value: DraftScalar::Text(device.runtime.clone()),
    }];
    match device.kind {
        PinDeviceKind::Output { active_low } => params.push(DraftParam {
            key: "active_low".into(),
            value: DraftScalar::Flag(active_low),
        }),
        PinDeviceKind::Input { pull_up } => params.push(DraftParam {
            key: "pull_up".into(),
            value: DraftScalar::Flag(pull_up),
        }),
    }
    params.push(DraftParam {
        key: "exec_mode".into(),
        value: DraftScalar::Enum(device.mode.as_str().into()),
    });
    let pin = DraftPin {
        role: "pin".into(),
        line: PinLine::new(
            PinTarget::Chip(device.pin.pin()),
            PinMode::new(direction, false),
        ),
    };
    DraftNode {
        id: device.id.raw.clone(),
        tag: device.tag.clone(),
        stage: InitStage::Hardware,
        init: Init::Boot,
        provides: device.provides.clone(),
        bindings: Vec::new(),
        pins: vec![pin],
        params,
        slots: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn driver_node(
    id: &Ident,
    tag: &str,
    pins: &[ClaimedAuxPin],
    attrs: &BTreeMap<String, AttrValue>,
    init: Init,
    mode: BusMode,
    binding: Option<DraftBinding>,
    provides: Vec<String>,
) -> DraftNode {
    let pins = pins
        .iter()
        .map(|pin| DraftPin {
            role: pin.name.clone(),
            line: aux_line(pin),
        })
        .collect();
    let mut params: Vec<DraftParam> = attrs
        .iter()
        .map(|(name, value)| DraftParam {
            key: name.clone(),
            value: attr_value(value),
        })
        .collect();
    params.push(DraftParam {
        key: "exec_mode".into(),
        value: DraftScalar::Enum(mode.as_str().into()),
    });
    DraftNode {
        id: id.raw.clone(),
        tag: tag.to_string(),
        stage: InitStage::Hardware,
        init,
        provides,
        bindings: binding.into_iter().collect(),
        pins,
        params,
        slots: Vec::new(),
    }
}

fn bus_device_node(
    device: &BusDevice,
    resources: &ResourceGraph,
    provider_ids: &BTreeMap<BusId, String>,
) -> DraftNode {
    let provider = provider_ids
        .get(&device.transport.bus)
        .cloned()
        .unwrap_or_default();
    let binding = binding_of(&device.transport, &provider);
    let mode = resources
        .bus(device.transport.bus)
        .map(|resource| resource.mode)
        .unwrap_or(BusMode::Blocking);
    driver_node(
        &device.id,
        &device.tag,
        &device.driver.pins,
        &device.driver.attrs,
        device.driver.init,
        mode,
        Some(binding),
        device.driver.provides.clone(),
    )
}

fn pins_device_node(device: &PinsDevice) -> DraftNode {
    driver_node(
        &device.id,
        &device.tag,
        &device.driver.pins,
        &device.driver.attrs,
        device.driver.init,
        device.mode,
        None,
        device.driver.provides.clone(),
    )
}

fn wifi_station_node(station: &WifiStationService) -> DraftNode {
    let mut params = vec![DraftParam {
        key: "ssid".into(),
        value: DraftScalar::Text(station.ssid.clone()),
    }];
    if let Password::Literal(password) = &station.password {
        params.push(DraftParam {
            key: "password".into(),
            value: DraftScalar::Text(password.clone()),
        });
    }
    params.push(DraftParam {
        key: "exec_mode".into(),
        value: DraftScalar::Enum(station.mode.as_str().into()),
    });
    let binding = DraftBinding {
        provider: station.radio.raw.clone(),
        capability: "wifi".into(),
        slots: Vec::new(),
        pins: Vec::new(),
        params: Vec::new(),
    };
    DraftNode {
        id: station.id.raw.clone(),
        tag: "wifi_station".into(),
        stage: InitStage::Software,
        init: Init::Boot,
        provides: station.provides.clone(),
        bindings: vec![binding],
        pins: Vec::new(),
        params,
        slots: Vec::new(),
    }
}

fn protocol_service_node(service: &ProtocolService) -> DraftNode {
    let mut params: Vec<DraftParam> = service
        .attrs
        .iter()
        .map(|(name, value)| DraftParam {
            key: name.clone(),
            value: attr_value(value),
        })
        .collect();
    params.push(DraftParam {
        key: "exec_mode".into(),
        value: DraftScalar::Enum(service.mode.as_str().into()),
    });
    let binding = DraftBinding {
        provider: service.network.raw.clone(),
        capability: "network".into(),
        slots: Vec::new(),
        pins: Vec::new(),
        params: Vec::new(),
    };
    DraftNode {
        id: service.id.raw.clone(),
        tag: service.tag.clone(),
        stage: InitStage::Software,
        init: Init::Boot,
        provides: service.provides.clone(),
        bindings: vec![binding],
        pins: Vec::new(),
        params,
        slots: Vec::new(),
    }
}

fn gpio_node(gpio: &GpioDecl) -> DraftNode {
    let direction = gpio.direction.unwrap_or(Direction::Bidirectional);
    let pin = DraftPin {
        role: "pin".into(),
        line: PinLine::new(
            PinTarget::Chip(Pin(gpio.pin)),
            PinMode::new(direction, false),
        ),
    };
    DraftNode {
        id: gpio.id.raw.clone(),
        tag: "gpio".into(),
        stage: InitStage::Hardware,
        init: Init::Boot,
        provides: Vec::new(),
        bindings: Vec::new(),
        pins: vec![pin],
        params: vec![DraftParam {
            key: "exec_mode".into(),
            value: DraftScalar::Enum("blocking".into()),
        }],
        slots: Vec::new(),
    }
}

/// Order one stage's nodes provider-before-consumer, keeping the earlier node
/// first whenever no edge forces an order; return the ids on a cycle.
fn sort_stage(nodes: Vec<DraftNode>) -> Result<Vec<DraftNode>, Vec<String>> {
    let count = nodes.len();
    let index: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (node.id.as_str(), position))
        .collect();
    let mut deps = vec![Vec::new(); count];
    let mut dependents = vec![Vec::new(); count];
    for (position, node) in nodes.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for binding in &node.bindings {
            if let Some(&provider) = index.get(binding.provider.as_str())
                && provider != position
                && seen.insert(provider)
            {
                deps[position].push(provider);
                dependents[provider].push(position);
            }
        }
    }
    let mut remaining: Vec<usize> = deps.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<usize> = remaining
        .iter()
        .enumerate()
        .filter(|(_, count)| **count == 0)
        .map(|(position, _)| position)
        .collect();
    let mut order = Vec::with_capacity(count);
    while let Some(position) = ready.pop_first() {
        order.push(position);
        for &consumer in &dependents[position] {
            remaining[consumer] -= 1;
            if remaining[consumer] == 0 {
                ready.insert(consumer);
            }
        }
    }
    if order.len() != count {
        let cycle = (0..count)
            .filter(|position| remaining[*position] > 0)
            .map(|position| nodes[position].id.clone())
            .collect();
        return Err(cycle);
    }
    let mut slots: Vec<Option<DraftNode>> = nodes.into_iter().map(Some).collect();
    let mut sorted = Vec::with_capacity(count);
    for position in order {
        if let Some(node) = slots[position].take() {
            sorted.push(node);
        }
    }
    Ok(sorted)
}

/// Convert drafts into the flat board arenas.
fn build_board(
    meta: &CoreSettings,
    options: Options,
    drafts: Vec<DraftNode>,
    reserves: &[crate::compiler::records::ReserveDecl],
) -> ResolvedBoard {
    let strings = StringTable::empty();
    let meta_ids = {
        // Built below via the board's own table; placeholders are replaced.
        (0u32, None::<u32>, 0u32)
    };
    let _ = meta_ids;
    let mut board = ResolvedBoard::new(
        strings,
        Meta {
            name: StrId(0),
            description: None,
            chip: StrId(0),
        },
        options,
    );
    let name = board.intern(&meta.name);
    let description = meta.description.as_deref().map(|text| board.intern(text));
    let chip = board.intern(&meta.chip);
    board.meta = Meta {
        name,
        description,
        chip,
    };

    // Provider ids are the node ids; the final order already respects them.
    let mut node_ids: BTreeMap<String, NodeId> = BTreeMap::new();
    for (index, draft) in drafts.iter().enumerate() {
        node_ids.insert(draft.id.clone(), NodeId(index as u32));
    }

    for draft in &drafts {
        let id = board.intern(&draft.id);
        let tag = board.intern(&draft.tag);

        let provides_start = board.str_values.len() as u32;
        for provided in &draft.provides {
            let id = board.intern(provided);
            board.str_values.push(id);
        }
        let provides = Slice::new(provides_start, draft.provides.len() as u32);

        let mut bindings = Vec::new();
        for binding in &draft.bindings {
            let provider = node_ids
                .get(&binding.provider)
                .copied()
                .unwrap_or(NodeId(0));
            let capability = board.intern(&binding.capability);

            let slots_start = board.slot_values.len() as u32;
            for slot in &binding.slots {
                let name = board.intern(&slot.name);
                board.slot_values.push(SlotValue {
                    name,
                    slot: slot.slot,
                });
            }
            let slots = Slice::new(slots_start, binding.slots.len() as u32);

            let pins_start = board.pins.len() as u32;
            for pin in &binding.pins {
                let role = board.intern(&pin.role);
                board.pins.push(PinEntry {
                    role,
                    line: pin.line,
                });
            }
            let pins = Slice::new(pins_start, binding.pins.len() as u32);

            let params_start = board.params.len() as u32;
            for param in &binding.params {
                push_param(&mut board, param);
            }
            let params = Slice::new(params_start, binding.params.len() as u32);

            bindings.push(Binding {
                provider,
                capability,
                slots,
                pins,
                params,
            });
        }
        let bindings_start = board.bindings.len() as u32;
        board.bindings.extend(bindings);
        let bindings = Slice::new(bindings_start, draft.bindings.len() as u32);

        let pins_start = board.pins.len() as u32;
        for pin in &draft.pins {
            let role = board.intern(&pin.role);
            board.pins.push(PinEntry {
                role,
                line: pin.line,
            });
        }
        let pins = Slice::new(pins_start, draft.pins.len() as u32);

        let params_start = board.params.len() as u32;
        for param in &draft.params {
            push_param(&mut board, param);
        }
        let params = Slice::new(params_start, draft.params.len() as u32);

        let slots_start = board.slots.len() as u32;
        for slot in &draft.slots {
            let name = board.intern(&slot.name);
            let capability = board.intern(&slot.capability);
            board.slots.push(SlotEntry {
                name,
                capability,
                mask: slot.mask,
            });
        }
        let slots = Slice::new(slots_start, draft.slots.len() as u32);

        board.nodes.push(Node {
            id,
            tag,
            stage: draft.stage,
            init: draft.init,
            provides,
            bindings,
            pins,
            params,
            slots,
        });
    }

    for reserve in reserves {
        let id = board.intern(&reserve.id.raw);
        let peripherals_start = board.str_values.len() as u32;
        for peripheral in &reserve.peripherals {
            let id = board.intern(peripheral);
            board.str_values.push(id);
        }
        let peripherals = Slice::new(peripherals_start, reserve.peripherals.len() as u32);
        let pins_start = board.bytes.len() as u32;
        board.bytes.extend_from_slice(&reserve.pins);
        let pins = Slice::new(pins_start, reserve.pins.len() as u32);
        board.reserves.push(ReserveDecl {
            id,
            peripherals,
            pins,
        });
    }

    board
}

fn push_param(board: &mut ResolvedBoard, param: &DraftParam) {
    let key = board.intern(&param.key);
    let value = match &param.value {
        DraftScalar::Int(value) => Scalar::Int(*value),
        DraftScalar::Text(text) => {
            let id = board.intern(text);
            Scalar::Text(id)
        }
        DraftScalar::Enum(text) => {
            let id = board.intern(text);
            Scalar::Enum(id)
        }
        DraftScalar::Flag(flag) => Scalar::Flag(*flag),
    };
    board.params.push(Param { key, value });
}

pub fn assemble_board(
    input: SealInput<'_>,
    config: crate::compiler::core::ProjectConfig,
    schema: &crate::schema::Schema,
) -> Result<ResolvedBoard, Vec<String>> {
    let mut drafts = Vec::new();
    let mut provider_ids = BTreeMap::new();

    for (index, resource) in input.resources.buses().iter().enumerate() {
        let bus = BusId(index);
        let id = resource.id.raw.clone();
        provider_ids.insert(bus, id);
        drafts.push(resource_node(resource));
    }

    for (raw, _station) in input.radios {
        drafts.push(DraftNode {
            id: raw.clone(),
            tag: "wifi".into(),
            stage: InitStage::Hardware,
            init: Init::Boot,
            provides: vec!["wifi".into()],
            bindings: Vec::new(),
            pins: Vec::new(),
            params: vec![DraftParam {
                key: "exec_mode".into(),
                value: DraftScalar::Enum("blocking".into()),
            }],
            slots: Vec::new(),
        });
    }

    for gpio in input.gpios {
        drafts.push(gpio_node(gpio));
    }

    for device in input.devices {
        match device {
            Device::Pin(device) => drafts.push(pin_device_node(device)),
            Device::Bus(device) => {
                drafts.push(bus_device_node(device, input.resources, &provider_ids))
            }
            Device::Pins(device) => drafts.push(pins_device_node(device)),
        }
    }

    for service in input.services {
        match service {
            Service::WifiStation(station) => drafts.push(wifi_station_node(station)),
            Service::Protocol(service) => drafts.push(protocol_service_node(service)),
        }
    }

    let mut hardware = Vec::new();
    let mut software = Vec::new();
    for node in drafts {
        if node.stage == InitStage::Hardware {
            hardware.push(node);
        } else {
            software.push(node);
        }
    }
    let mut sorted = sort_stage(hardware)?;
    sorted.extend(sort_stage(software)?);

    let mut board = build_board(
        input.meta,
        input.options,
        sorted,
        input.resources.reserves(),
    );
    board.config = config;
    board.elements = schema.elements.clone();
    board
        .compute_dependencies()
        .map_err(|message| vec![message])?;
    board.compute_features();
    Ok(board)
}
