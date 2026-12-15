//! Fixtures shared by the codegen backends' unit tests.
//!
//! `wifi` and `embassy` are derived flags: they follow `# peripherals` and the
//! runtime, and setting them by hand is a resolver error. So the fixture takes
//! the runtime and the peripheral list, not an option flag for them.

use std::collections::BTreeMap;

use espforge_elements::{apply_flag, resolve};
use espforge_ir::{
    Answers, Board, BusDevice, BusId, Console, DerivedInputs, Device, Driver, Ident, Meta,
    ProtocolService, ResolvedOptions, ResourceBinding, ResourceGraph, Runtime, Service,
};
use espforge_schema::schema;

use crate::codegen::emit::{EmitParts, collect};
use crate::instantiate::{DriverPlan, EmitPlan, ServicePlan};

use super::chip::Chip;

pub struct Case {
    pub meta: Meta,
    pub opts: ResolvedOptions,
}

/// A resolved project: `hello world` on `chip`, with `flags` applied.
///
/// `defaults` is the `<options defaults=...>` switch; `peripherals` are the
/// tags in `# peripherals` (a `<wifi>` there is the only way to turn `wifi`
/// on).
pub fn case(
    chip: &str,
    runtime: Runtime,
    defaults: bool,
    flags: &[(&str, &str)],
    peripherals: &[&str],
) -> Case {
    let meta = Meta {
        runtime,
        ..meta(chip)
    };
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
    let opts = resolve(&meta, &answers, &derived)
        .unwrap_or_else(|e| panic!("resolving the fixture: {e:?}"));
    Case { meta, opts }
}

pub fn chip(name: &str) -> Chip {
    Chip::resolve(name).unwrap()
}

/// A board with no hardware: enough for a backend that only reads `meta`.
pub fn board() -> Board {
    Board {
        meta: meta("esp32c3"),
        resources: ResourceGraph::default(),
        devices: Vec::new(),
        services: Vec::new(),
    }
}

/// One lowered device, and the plan emission reads for it.
pub struct Fixture {
    pub device: Device,
    pub plan: DriverPlan,
}

/// A driver plan with the fixture's own defaults: fallible, taking the slot-0
/// address, with the bus at argument 0.
pub fn driver_plan(ty: &str, new: &str) -> DriverPlan {
    DriverPlan {
        ty: espforge_schema::RustType::parse(ty).expect("a fixture device type"),
        async_ty: None,
        new: espforge_schema::RustPath::parse(new).expect("a fixture constructor"),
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
///
/// Only the two fields a manifest reads are interesting here: the feature the
/// project asks `espforge-drivers` for, and the crates the driver needs named.
/// The device sits on an I2C bus at slot 0; a test that emits its field must
/// put that bus on the board.
pub fn device(feature: &'static str, deps: &[&str]) -> Fixture {
    Fixture {
        device: Device::Bus(BusDevice {
            id: Ident::new(feature, 0..0),
            tag: feature.into(),
            driver: Driver {
                feature: feature.to_string(),
                deps: deps.iter().map(|dep| (*dep).to_string()).collect(),
                pins: Vec::new(),
                attrs: std::collections::BTreeMap::new(),
                runtimes: espforge_ir::RuntimeSupport::BlockingOnly,
                init: espforge_ir::model::Init::Boot,
                async_feature: None,
                external: false,
                exclusive_crates: Vec::new(),
                manifest: None,
            },
            transport: ResourceBinding::i2c(BusId(0), 0x3C, None, None),
        }),
        plan: driver_plan(
            &format!("espforge_drivers::{feature}"),
            &format!("espforge_drivers::{feature}::new"),
        ),
    }
}

/// A service fixture: the lowered service and the plan emission reads.
///
/// Only the fields a backend reads are interesting here: the runtime feature
/// the manifest asks for, and the heap the service needs.
pub struct ServiceFixture {
    pub service: Service,
    pub plan: ServicePlan,
}

pub fn service(tag: &'static str, feature: &str, heap_bytes: Option<u32>) -> ServiceFixture {
    // A fixture tag mirrors a manifest tag, which may carry a hyphen; a Rust
    // type path may not.
    let name = tag.replace('-', "_");
    ServiceFixture {
        service: Service::Protocol(ProtocolService {
            id: Ident::new(tag, 0..0),
            tag: tag.into(),
            network: Ident::new("home", 0..0),
            feature: feature.to_string(),
            heap_bytes,
            attrs: std::collections::BTreeMap::new(),
            manifest: None,
        }),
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
///
/// The fixtures below build devices and services by hand rather than running
/// the pass, so each one carries its own plan and this records them. It reads
/// as a `Board` for everything else.
pub struct FixtureBoard {
    board: Board,
    drivers: BTreeMap<String, DriverPlan>,
    services: BTreeMap<String, ServicePlan>,
    /// The driver ids in the order the test pushed them.
    order: Vec<String>,
}

impl FixtureBoard {
    /// Wrap a board a test helper built.
    pub fn of(board: Board) -> Self {
        Self {
            board,
            drivers: BTreeMap::new(),
            services: BTreeMap::new(),
            order: Vec::new(),
        }
    }

    /// Add a device fixture and record its plan.
    pub fn push(&mut self, fixture: Fixture) -> &mut Self {
        let id = fixture.id();
        self.plan_driver(&id, fixture.plan);
        self.board.devices.push(fixture.device);
        self
    }

    /// Record the plan for a device the test built by hand.
    pub fn plan_driver(&mut self, id: &str, mut plan: DriverPlan) -> &mut Self {
        if plan.tag.is_empty() {
            plan.tag = id.to_string();
        }
        if self.drivers.insert(id.to_string(), plan).is_none() {
            self.order.push(id.to_string());
        }
        self
    }

    /// Add a service fixture and record its plan.
    pub fn push_service(&mut self, fixture: ServiceFixture) -> &mut Self {
        self.services
            .insert(fixture.service.id().raw.clone(), fixture.plan);
        self.board.services.push(fixture.service);
        self
    }

    /// Record the plan for a service the test built by hand.
    pub fn plan_service(&mut self, id: &str, plan: ServicePlan) -> &mut Self {
        self.services.insert(id.to_string(), plan);
        self
    }

    /// The plan, as emission takes it.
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

    /// What this board emits.
    pub fn parts(&self) -> EmitParts {
        collect(&self.board, &self.plan())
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
    /// The device id its plan is keyed by.
    pub fn id(&self) -> String {
        self.device.id().raw.clone()
    }
}

/// The project settings every fixture starts from.
pub fn meta(chip: &str) -> Meta {
    Meta {
        name: "hello world".into(),
        description: Some("demo".into()),
        chip: chip.into(),
        runtime: Runtime::Blocking,
        console: Console::Uart,
        ota: None,
        logger: None,
    }
}
