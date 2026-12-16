//! Convert lowering records into the sealed `espforge_ir::Board` graph.

use std::collections::{BTreeMap, BTreeSet};

use espforge_ir::model::{
    Binding, Board, Direction, Init, InitStage, Meta, Node, NodeId, PinLine, PinMode, PinTarget,
    ReserveDecl, SlotAlloc, Value,
};
use espforge_ir::options::ResolvedOptions;
use espforge_schema::{Parity, StopBits};

use crate::graph::{
    AttrValue, BusDevice, BusId, BusMode, ClaimedAuxPin, ClaimedPin, Device, GpioDecl, Ident,
    Password, PinDevice, PinDeviceKind, PinUse, PinsDevice, ProtocolService, Resource,
    ResourceBinding, ResourceGraph, ResourceParam, Service, TransportBinding, WifiStationService,
};

pub struct SealInput<'a> {
    pub meta: &'a Meta,
    pub options: ResolvedOptions,
    pub resources: &'a ResourceGraph,
    pub devices: &'a [Device],
    pub services: &'a [Service],
    pub gpios: &'a [GpioDecl],
    pub radios: &'a [(String, Option<String>)],
}

fn node_id(id: &Ident) -> NodeId {
    NodeId::new(&id.raw)
}

fn raw_node_id(raw: &str) -> NodeId {
    NodeId::new(raw)
}

fn pin_direction(use_kind: PinUse) -> Direction {
    match use_kind {
        PinUse::Input => Direction::Input,
        PinUse::Output => Direction::Output,
        PinUse::Bidirectional | PinUse::Unspecified => Direction::Bidirectional,
    }
}

fn claimed_line(pin: &ClaimedPin) -> PinLine {
    PinLine {
        target: PinTarget::Chip(pin.pin()),
        mode: PinMode {
            direction: pin_direction(pin.claim().need),
            open_drain: false,
        },
        optional: false,
        level: None,
        pull: None,
    }
}

fn aux_line(pin: &ClaimedAuxPin) -> PinLine {
    PinLine {
        target: PinTarget::Chip(espforge_ir::Pin(pin.pin)),
        mode: PinMode {
            direction: pin.direction,
            open_drain: pin.open_drain,
        },
        optional: pin.optional,
        level: pin.level.map(|value| value.to_ascii_lowercase()),
        pull: pin.pull.map(|value| value.to_ascii_lowercase()),
    }
}

fn param_value(param: &ResourceParam) -> Value {
    match param {
        ResourceParam::Number(value) => Value::Int(u64::from(*value)),
        ResourceParam::Text(value) => Value::Enum((*value).to_string()),
        ResourceParam::Flag(value) => Value::Flag(*value),
    }
}

fn attr_value(value: &AttrValue) -> Value {
    match &value.value {
        crate::graph::AttrKind::Text(text) => Value::Text(text.clone()),
        crate::graph::AttrKind::Number(number) => Value::Int(u64::from(*number)),
        crate::graph::AttrKind::Flag(flag) => Value::Flag(*flag),
    }
}

fn resource_node(resource: &Resource) -> Node {
    let mut params: BTreeMap<String, Value> = resource
        .params
        .iter()
        .map(|(name, value)| (name.clone(), param_value(value)))
        .collect();
    if let Some(peripheral) = &resource.peripheral {
        params.insert("peripheral".into(), Value::Text(peripheral.clone()));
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
        params.insert("parity".into(), Value::Enum(parity.into()));
        params.insert("stop_bits".into(), Value::Enum(stop_bits.into()));
    }
    params.insert(
        "exec_mode".into(),
        Value::Enum(resource.mode.as_str().into()),
    );
    let pins = resource
        .pins
        .iter()
        .map(|(name, pin)| (name.clone(), claimed_line(pin)))
        .collect();
    let slots = resource
        .slots
        .iter()
        .map(|spec| SlotAlloc {
            name: spec.name.clone(),
            capability: spec.capability.clone(),
            slots: spec.slots.clone(),
        })
        .collect();
    Node {
        id: node_id(&resource.id),
        tag: resource.class.clone(),
        stage: InitStage::Hardware,
        provides: resource.provides.clone(),
        bindings: Vec::new(),
        pins,
        params,
        slots,
        init: Init::Boot,
    }
}

fn binding_of(binding: &ResourceBinding, provider: NodeId, _resources: &ResourceGraph) -> Binding {
    let mut slots = binding.slots.clone();
    let mut pins: BTreeMap<String, PinLine> = binding
        .pins
        .iter()
        .map(|(name, pin)| (name.clone(), claimed_line(pin)))
        .collect();
    let mut params = BTreeMap::new();
    match &binding.transport {
        TransportBinding::Catalogue(values) => {
            for (name, value) in values {
                params.insert(name.clone(), param_value(value));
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
            params.insert(
                "direction".into(),
                Value::Enum(
                    match direction {
                        crate::graph::RmtDirection::Tx => "tx",
                        crate::graph::RmtDirection::Rx => "rx",
                    }
                    .into(),
                ),
            );
            params.insert("clk_divider".into(), Value::Int(u64::from(*clk_divider)));
            params.insert(
                "idle_level".into(),
                Value::Enum(
                    match idle_level {
                        crate::graph::RmtLevel::Low => "low",
                        crate::graph::RmtLevel::High => "high",
                    }
                    .into(),
                ),
            );
            if let Some(carrier) = carrier {
                params.insert("carrier_high".into(), Value::Int(u64::from(carrier.high)));
                params.insert("carrier_low".into(), Value::Int(u64::from(carrier.low)));
            }
        }
    }
    // A binding pin that also appeared in a catalogue field is kept in sync.
    for (name, pin) in binding.pins.iter() {
        pins.insert(name.clone(), claimed_line(pin));
    }
    Binding {
        provider,
        capability: binding.class.clone(),
        slots,
        pins,
        params,
    }
}

fn pin_device_node(device: &PinDevice) -> Node {
    let direction = match device.kind {
        PinDeviceKind::Output { .. } => Direction::Output,
        PinDeviceKind::Input { .. } => Direction::Input,
    };
    let mut params = BTreeMap::new();
    params.insert("runtime".into(), Value::Text(device.runtime.clone()));
    match device.kind {
        PinDeviceKind::Output { active_low } => {
            params.insert("active_low".into(), Value::Flag(active_low));
        }
        PinDeviceKind::Input { pull_up } => {
            params.insert("pull_up".into(), Value::Flag(pull_up));
        }
    }
    let pins = BTreeMap::from([(
        "pin".to_string(),
        PinLine {
            target: PinTarget::Chip(device.pin.pin()),
            mode: PinMode {
                direction,
                open_drain: false,
            },
            optional: false,
            level: None,
            pull: None,
        },
    )]);
    params.insert("exec_mode".into(), Value::Enum(device.mode.as_str().into()));
    Node {
        id: node_id(&device.id),
        tag: device.tag.clone(),
        stage: InitStage::Hardware,
        provides: device.provides.clone(),
        bindings: Vec::new(),
        pins,
        params,
        slots: Vec::new(),
        init: Init::Boot,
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
    binding: Option<Binding>,
    provides: Vec<String>,
) -> Node {
    let pins = pins
        .iter()
        .map(|pin| (pin.name.clone(), aux_line(pin)))
        .collect();
    let mut params: BTreeMap<String, Value> = attrs
        .iter()
        .map(|(name, value)| (name.clone(), attr_value(value)))
        .collect();
    params.insert("exec_mode".into(), Value::Enum(mode.as_str().into()));
    Node {
        id: node_id(id),
        tag: tag.to_string(),
        stage: InitStage::Hardware,
        provides,
        bindings: binding.into_iter().collect(),
        pins,
        params,
        slots: Vec::new(),
        init,
    }
}

fn bus_device_node(
    device: &BusDevice,
    resources: &ResourceGraph,
    provider_ids: &BTreeMap<BusId, NodeId>,
) -> Node {
    let provider = provider_ids
        .get(&device.transport.bus)
        .cloned()
        .unwrap_or_else(|| NodeId::new(""));
    let binding = binding_of(&device.transport, provider, resources);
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

fn pins_device_node(device: &PinsDevice) -> Node {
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

fn wifi_station_node(station: &WifiStationService) -> Node {
    let mut params = BTreeMap::new();
    params.insert("ssid".into(), Value::Text(station.ssid.clone()));
    if let Password::Literal(password) = &station.password {
        params.insert("password".into(), Value::Text(password.clone()));
    }
    let binding = Binding {
        provider: node_id(&station.radio),
        capability: "wifi".into(),
        slots: BTreeMap::new(),
        pins: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    params.insert(
        "exec_mode".into(),
        Value::Enum(station.mode.as_str().into()),
    );
    Node {
        id: node_id(&station.id),
        tag: "wifi_station".into(),
        stage: InitStage::Software,
        provides: station.provides.clone(),
        bindings: vec![binding],
        pins: BTreeMap::new(),
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

fn protocol_service_node(service: &ProtocolService) -> Node {
    let mut params: BTreeMap<String, Value> = service
        .attrs
        .iter()
        .map(|(name, value)| (name.clone(), attr_value(value)))
        .collect();
    params.insert(
        "exec_mode".into(),
        Value::Enum(service.mode.as_str().into()),
    );
    let binding = Binding {
        provider: node_id(&service.network),
        capability: "network".into(),
        slots: BTreeMap::new(),
        pins: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    Node {
        id: node_id(&service.id),
        tag: service.tag.clone(),
        stage: InitStage::Software,
        provides: service.provides.clone(),
        bindings: vec![binding],
        pins: BTreeMap::new(),
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

fn gpio_node(gpio: &GpioDecl) -> Node {
    let direction = gpio.direction.unwrap_or(Direction::Bidirectional);
    let pins = BTreeMap::from([(
        "pin".to_string(),
        PinLine {
            target: PinTarget::Chip(espforge_ir::Pin(gpio.pin)),
            mode: PinMode {
                direction,
                open_drain: false,
            },
            optional: false,
            level: None,
            pull: None,
        },
    )]);
    let params = BTreeMap::from([("exec_mode".to_string(), Value::Enum("blocking".into()))]);
    Node {
        id: node_id(&gpio.id),
        tag: "gpio".into(),
        stage: InitStage::Hardware,
        provides: Vec::new(),
        bindings: Vec::new(),
        pins,
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

/// Order one stage's nodes provider-before-consumer, keeping the earlier node
/// first whenever no edge forces an order; return the nodes on a cycle.
fn sort_stage(nodes: Vec<Node>) -> Result<Vec<Node>, Vec<NodeId>> {
    let count = nodes.len();
    let index: BTreeMap<NodeId, usize> = nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (node.id.clone(), position))
        .collect();
    let mut deps = vec![Vec::new(); count];
    let mut dependents = vec![Vec::new(); count];
    for (position, node) in nodes.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for binding in &node.bindings {
            if let Some(&provider) = index.get(&binding.provider)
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
    let mut slots: Vec<Option<Node>> = nodes.into_iter().map(Some).collect();
    let mut sorted = Vec::with_capacity(count);
    for position in order {
        if let Some(node) = slots[position].take() {
            sorted.push(node);
        }
    }
    Ok(sorted)
}

pub fn seal_board(input: SealInput<'_>) -> Result<Board, Vec<NodeId>> {
    let mut nodes = Vec::new();
    let mut provider_ids = BTreeMap::new();

    for (index, resource) in input.resources.buses().iter().enumerate() {
        let bus = BusId(index);
        let id = node_id(&resource.id);
        provider_ids.insert(bus, id);
        nodes.push(resource_node(resource));
    }

    for (raw, _station) in input.radios {
        let params = BTreeMap::from([("exec_mode".to_string(), Value::Enum("blocking".into()))]);
        nodes.push(Node {
            id: raw_node_id(raw),
            tag: "wifi".into(),
            stage: InitStage::Hardware,
            provides: vec!["wifi".into()],
            bindings: Vec::new(),
            pins: BTreeMap::new(),
            params,
            slots: Vec::new(),
            init: Init::Boot,
        });
    }

    for gpio in input.gpios {
        nodes.push(gpio_node(gpio));
    }

    for device in input.devices {
        match device {
            Device::Pin(device) => nodes.push(pin_device_node(device)),
            Device::Bus(device) => {
                nodes.push(bus_device_node(device, input.resources, &provider_ids));
            }
            Device::Pins(device) => nodes.push(pins_device_node(device)),
        }
    }

    for service in input.services {
        match service {
            Service::WifiStation(station) => nodes.push(wifi_station_node(station)),
            Service::Protocol(service) => nodes.push(protocol_service_node(service)),
        }
    }

    let reserves = input
        .resources
        .reserves()
        .iter()
        .map(|reserve| ReserveDecl {
            id: node_id(&reserve.id),
            peripherals: reserve.peripherals.clone(),
            pins: reserve.pins.clone(),
        })
        .collect();

    let mut hardware = Vec::new();
    let mut software = Vec::new();
    for node in nodes {
        if node.stage == InitStage::Hardware {
            hardware.push(node);
        } else {
            software.push(node);
        }
    }
    let mut sorted = sort_stage(hardware)?;
    sorted.extend(sort_stage(software)?);

    Ok(Board {
        meta: input.meta.clone(),
        options: input.options,
        reserves,
        nodes: sorted,
    })
}
