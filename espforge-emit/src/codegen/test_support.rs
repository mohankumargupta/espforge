//! Fixtures shared by the codegen backends' unit tests.

use std::collections::BTreeMap;

use espforge_elements::schema::schema;
use espforge_elements::{Answers, CoreSettings, DerivedInputs, apply_flag, resolve};
use espforge_ir::{
    Binding, Board, Direction, Init, InitStage, Meta, Node, NodeId, Pin, PinLine, PinMode,
    PinTarget, ResolvedOptions, Value,
};
use espforge_schema::{Console, Runtime};

use crate::codegen::emit::{EmitParts, collect};
pub use crate::codegen::values::ExecRuntime as BusMode;
use crate::instantiate::{DriverPlan, EmitPlan, ServicePlan};

use super::chip::Chip;

pub struct Case {
    pub meta: Meta,
    pub core: CoreSettings,
    pub opts: ResolvedOptions,
}

/// A resolved project: `hello world` on `chip`, with `flags` applied.
pub fn case(
    chip: &str,
    runtime: Runtime,
    defaults: bool,
    flags: &[(&str, &str)],
    peripherals: &[&str],
) -> Case {
    let meta = meta(chip);
    let core = CoreSettings {
        name: meta.name.clone(),
        description: meta.description.clone(),
        chip: meta.chip.clone(),
        runtime,
        console: Console::Uart,
        ota: None,
        logger: None,
    };
    let opts = resolve_with_flags(&core, defaults, flags, peripherals);
    Case { meta, core, opts }
}

/// Resolve options for a `CoreSettings` plus explicit answers.
pub fn resolve_with_flags(
    core: &CoreSettings,
    defaults: bool,
    flags: &[(&str, &str)],
    peripherals: &[&str],
) -> ResolvedOptions {
    let mut answers = Answers::empty(0..0);
    answers.defaults = defaults;
    for (name, value) in flags {
        apply_flag(&mut answers, schema(), name, value)
            .unwrap_or_else(|e| panic!("option `{name}={value}`: {e:?}"));
    }
    let derived = DerivedInputs {
        peripherals: peripherals
            .iter()
            .map(|name| (name.to_string(), 0..1))
            .collect(),
        console_span: None,
    };
    resolve(core, &answers, &derived).unwrap_or_else(|e| panic!("resolving the fixture: {e:?}"))
}

pub fn chip(name: &str) -> Chip {
    Chip::resolve(name).unwrap()
}

/// A board with no hardware: enough for a backend that only reads `meta`.
pub fn board() -> Board {
    let case = case("esp32c3", Runtime::Blocking, true, &[], &[]);
    Board {
        meta: case.meta,
        options: case.opts,
        reserves: Vec::new(),
        nodes: Vec::new(),
    }
}

pub fn empty_board(case: &Case) -> Board {
    Board {
        meta: case.meta.clone(),
        options: case.opts.clone(),
        reserves: Vec::new(),
        nodes: Vec::new(),
    }
}

pub fn pin_line(pin: u8, direction: Direction) -> PinLine {
    PinLine {
        target: PinTarget::Chip(Pin(pin)),
        mode: PinMode {
            direction,
            open_drain: false,
        },
        optional: false,
        level: None,
        pull: None,
    }
}

pub fn binding(
    provider: &str,
    capability: &str,
    slots: BTreeMap<String, u8>,
    pins: BTreeMap<String, PinLine>,
    params: BTreeMap<String, Value>,
) -> Binding {
    Binding {
        provider: NodeId::new(provider),
        capability: capability.into(),
        slots,
        pins,
        params,
    }
}

fn exec_mode(mode: BusMode) -> Value {
    Value::Enum(
        match mode {
            BusMode::Blocking => "blocking",
            BusMode::Async => "async",
        }
        .into(),
    )
}

pub fn i2c_provider(mode: BusMode) -> Node {
    let params = BTreeMap::from([
        ("peripheral".to_string(), Value::Text("I2C0".into())),
        ("frequency".to_string(), Value::Int(400)),
        ("exec_mode".to_string(), exec_mode(mode)),
    ]);
    let pins = BTreeMap::from([
        ("sda".to_string(), pin_line(6, Direction::Bidirectional)),
        ("scl".to_string(), pin_line(7, Direction::Bidirectional)),
    ]);
    Node {
        id: NodeId::new("i2c0"),
        tag: "i2c".into(),
        stage: InitStage::Hardware,
        provides: vec!["i2c".into()],
        bindings: Vec::new(),
        pins,
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

pub fn spi_provider(mode: BusMode) -> Node {
    let params = BTreeMap::from([
        ("peripheral".to_string(), Value::Text("SPI2".into())),
        ("frequency".to_string(), Value::Int(100)),
        ("mode".to_string(), Value::Int(0)),
        ("exec_mode".to_string(), exec_mode(mode)),
    ]);
    let pins = BTreeMap::from([
        ("sclk".to_string(), pin_line(8, Direction::Output)),
        ("mosi".to_string(), pin_line(7, Direction::Output)),
        ("miso".to_string(), pin_line(6, Direction::Input)),
    ]);
    Node {
        id: NodeId::new("spi2"),
        tag: "spi".into(),
        stage: InitStage::Hardware,
        provides: vec!["spi".into()],
        bindings: Vec::new(),
        pins,
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

pub fn uart_provider(mode: BusMode) -> Node {
    let params = BTreeMap::from([
        ("peripheral".to_string(), Value::Text("UART1".into())),
        ("baud".to_string(), Value::Int(9600)),
        ("parity".to_string(), Value::Enum("none".into())),
        ("stop_bits".to_string(), Value::Enum("1".into())),
        ("exec_mode".to_string(), exec_mode(mode)),
    ]);
    let pins = BTreeMap::from([
        ("tx".to_string(), pin_line(6, Direction::Output)),
        ("rx".to_string(), pin_line(5, Direction::Input)),
    ]);
    Node {
        id: NodeId::new("uart1"),
        tag: "uart".into(),
        stage: InitStage::Hardware,
        provides: vec!["uart".into()],
        bindings: Vec::new(),
        pins,
        params,
        slots: Vec::new(),
        init: Init::Boot,
    }
}

/// One lowered device, and the plan emission reads for it.
pub struct Fixture {
    pub device: Node,
    pub plan: DriverPlan,
}

/// A driver plan with the fixture's own defaults.
pub fn driver_plan(ty: &str, new: &str) -> DriverPlan {
    DriverPlan {
        ty: espforge_schema::RustType::parse(ty).expect("a fixture device type"),
        async_ty: None,
        new: espforge_schema::RustPath::parse(new).expect("a fixture constructor"),
        passthrough: false,
        async_new: None,
        external: false,
        fallible: true,
        args: vec![espforge_schema::RustExpr::number(0x3C)],
        bus_index: Some(0),
        factory_args: Vec::new(),
        steps: Vec::new(),
        async_steps: Vec::new(),
        async_awaits: true,
        tag: String::new(),
        deps: Vec::new(),
        manifest: None,
        asynchronous: false,
        dependencies: Vec::new(),
    }
}

/// One lowered device, as a driver recipe builds it.
pub fn device(feature: &'static str, _deps: &[&str]) -> Fixture {
    let binding = binding(
        "i2c0",
        "i2c",
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::from([("address".to_string(), Value::Int(0x3C))]),
    );
    Fixture {
        device: Node {
            id: NodeId::new(feature),
            tag: feature.into(),
            stage: InitStage::Hardware,
            provides: Vec::new(),
            bindings: vec![binding],
            pins: BTreeMap::new(),
            params: BTreeMap::from([
                ("exec_mode".to_string(), Value::Enum("blocking".into())),
                ("address".to_string(), Value::Int(0x3C)),
            ]),
            slots: Vec::new(),
            init: Init::Boot,
        },
        plan: driver_plan(
            &format!("espforge_drivers::{feature}"),
            &format!("espforge_drivers::{feature}::new"),
        ),
    }
}

/// A service fixture: the lowered service and the plan emission reads.
pub struct ServiceFixture {
    pub service: Node,
    pub plan: ServicePlan,
}

pub fn service(tag: &str, feature: &str, heap_bytes: Option<u32>) -> ServiceFixture {
    let name = tag.replace('-', "_");
    let _ = (feature, heap_bytes);
    let binding = binding(
        "home",
        "network",
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
    );
    ServiceFixture {
        service: Node {
            id: NodeId::new(tag),
            tag: tag.into(),
            stage: InitStage::Software,
            provides: Vec::new(),
            bindings: vec![binding],
            pins: BTreeMap::new(),
            params: BTreeMap::from([("exec_mode".to_string(), Value::Enum("blocking".into()))]),
            slots: Vec::new(),
            init: Init::Boot,
        },
        plan: ServicePlan {
            ty: espforge_schema::RustType::parse(&format!("espforge_runtime::{name}"))
                .expect("a fixture service type"),
            new: espforge_schema::RustPath::parse(&format!("espforge_runtime::{name}::new"))
                .expect("a fixture constructor"),
            storage: None,
            config: None,
            config_fields: Vec::new(),
            extra_args: Vec::new(),
        },
    }
}

/// A test board and the plans emission reads for it.
pub struct FixtureBoard {
    board: Board,
    drivers: BTreeMap<String, DriverPlan>,
    services: BTreeMap<String, ServicePlan>,
    order: Vec<String>,
}

impl FixtureBoard {
    pub fn of(board: Board) -> Self {
        Self {
            board,
            drivers: BTreeMap::new(),
            services: BTreeMap::new(),
            order: Vec::new(),
        }
    }

    pub fn push(&mut self, fixture: Fixture) -> &mut Self {
        let id = fixture.id();
        self.plan_driver(&id, fixture.plan);
        self.board.nodes.push(fixture.device);
        self
    }

    pub fn push_node(&mut self, node: Node) -> &mut Self {
        self.board.nodes.push(node);
        self
    }

    pub fn plan_driver(&mut self, id: &str, mut plan: DriverPlan) -> &mut Self {
        if plan.tag.is_empty() {
            plan.tag = id.to_string();
        }
        if self.drivers.insert(id.to_string(), plan).is_none() {
            self.order.push(id.to_string());
        }
        self
    }

    pub fn push_service(&mut self, fixture: ServiceFixture) -> &mut Self {
        self.services
            .insert(fixture.service.id.as_str().to_string(), fixture.plan);
        self.board.nodes.push(fixture.service);
        self
    }

    pub fn plan_service(&mut self, id: &str, plan: ServicePlan) -> &mut Self {
        self.services.insert(id.to_string(), plan);
        self
    }

    pub fn plan(&self) -> EmitPlan {
        let mut plan = EmitPlan::default();
        for id in &self.order {
            if let Some(driver) = self.drivers.get(id) {
                plan.insert_driver(id.clone(), driver.clone());
            }
        }
        for (id, service) in &self.services {
            plan.insert_service(id.clone(), service.clone());
        }
        plan
    }

    pub fn parts(&self) -> EmitParts {
        collect(&self.board, schema(), &self.board.options, &self.plan())
    }
}

impl std::ops::Deref for FixtureBoard {
    type Target = Board;

    fn deref(&self) -> &Board {
        &self.board
    }
}

impl std::ops::DerefMut for FixtureBoard {
    fn deref_mut(&mut self) -> &mut Board {
        &mut self.board
    }
}

impl Fixture {
    pub fn id(&self) -> String {
        self.device.id.as_str().to_string()
    }
}

/// The project identity every fixture starts from.
pub fn meta(chip: &str) -> Meta {
    Meta {
        name: "hello world".into(),
        description: Some("demo".into()),
        chip: chip.into(),
    }
}

/// The project settings every fixture starts from.
pub fn core(chip: &str) -> CoreSettings {
    CoreSettings {
        name: "hello world".into(),
        description: Some("demo".into()),
        chip: chip.into(),
        runtime: Runtime::Blocking,
        console: Console::Uart,
        ota: None,
        logger: None,
    }
}
