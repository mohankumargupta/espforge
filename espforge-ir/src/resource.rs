//! The `Resource` IR: one claimed piece of silicon, described as data.
//!
//! A [`Resource`] replaces the closed `Bus` enum. `class` says what family the
//! peripheral belongs to (`i2c`, `spi`, `uart`, `rmt`), `provides` is the
//! capability a driver binds to, and everything else a class needs — its
//! physical peripheral, its pins, its frequency, its finite slots — is a named
//! entry in `pins` / `params` / `slots`.
//!
//! Because the shape is data, a new peripheral class costs one constructor here
//! plus its emission; it no longer costs a variant and a `match` arm in every
//! consumer. The constructors are the one place that knows which named values a
//! class must carry, so emission reads them through the typed accessors and a
//! value a class should have declared but did not is a `None` the emitter
//! records as its own bug, never a panic.

use std::collections::BTreeMap;

use crate::catalogue::{BindingContract, BindingStyle, Codegen};
use crate::model::{
    BusId, Carrier, ClaimedPin, CsPolarity, Framing, Ident, RmtDirection, RmtLevel, SpiConfig,
};

/// One named value a resource or a binding carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceParam {
    /// A count, pin number or frequency in the unit the class documents (kHz).
    Number(u32),
    /// A symbolic choice (`direction="tx"`, `idle_level="high"`).
    Text(&'static str),
    /// A boolean switch (`cs_active_high`).
    Flag(bool),
}

impl ResourceParam {
    fn number(&self) -> Option<u32> {
        match self {
            ResourceParam::Number(value) => Some(*value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&'static str> {
        match self {
            ResourceParam::Text(value) => Some(value),
            _ => None,
        }
    }
}

/// One finite pool a resource hands out: the slots of one capability.
///
/// `<rmt>` publishes two of these (`tx` and `rx` channels). A `pool` peripheral
/// in a catalog publishes one per capability it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSpec {
    /// The slot's name in a binding (`channel`).
    pub name: String,
    /// The capability these slots serve (`tx`, `rx`).
    pub capability: String,
    /// The slot numbers this capability can use, in allocation order.
    pub slots: Vec<u8>,
}

impl SlotSpec {
    pub fn new(name: &str, capability: &str, slots: &[u8]) -> Self {
        Self {
            name: name.to_string(),
            capability: capability.to_string(),
            slots: slots.to_vec(),
        }
    }

    /// The RMT block's two channel pools, in the order `RmtCaps` lists them.
    pub fn rmt_channels(caps: &crate::chips::RmtCaps) -> Vec<Self> {
        vec![
            Self::new("channel", "tx", caps.tx_channels),
            Self::new("channel", "rx", caps.rx_channels),
        ]
    }
}

/// One claimed piece of silicon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub id: Ident,
    /// The element family (`i2c`, `spi`, `uart`, `rmt`).
    pub class: String,
    /// The capability a driver binds to (`i2c`, `spi`, `uart`, `rmt`).
    pub provides: String,
    /// The upper-cased esp-hal peripheral (`I2C0`, `RMT`), when the class names
    /// one.
    pub peripheral: Option<String>,
    /// The pins the resource owns, by the name the class gives them.
    pub pins: BTreeMap<String, ClaimedPin>,
    /// The class's named values (`frequency`, `mode`, `baud`).
    pub params: BTreeMap<String, ResourceParam>,
    /// The UART framing. `<uart>` is the only class that sets it.
    pub framing: Option<Framing>,
    /// The finite pools the resource hands out.
    pub slots: Vec<SlotSpec>,
    /// The catalogue's emission templates, when the class declares them.
    pub codegen: Option<Codegen>,
    /// The contract a device binding to this resource must honour.
    pub binding: BindingContract,
    /// The `espforge-runtime` feature a project needs to use this resource.
    pub runtime_feature: Option<String>,
}

impl Resource {
    fn base(class: &str, id: Ident) -> Self {
        Self {
            id,
            class: class.to_string(),
            provides: class.to_string(),
            peripheral: None,
            pins: BTreeMap::new(),
            params: BTreeMap::new(),
            framing: None,
            slots: Vec::new(),
            codegen: None,
            binding: BindingContract::default(),
            runtime_feature: None,
        }
    }

    /// The bus id as the user wrote it.
    pub fn id(&self) -> &Ident {
        &self.id
    }

    /// The element family (`i2c`, `spi`, `uart`, `rmt`).
    pub fn class(&self) -> &str {
        &self.class
    }

    /// The capability a driver binds to.
    pub fn provides(&self) -> &str {
        &self.provides
    }

    /// The upper-cased esp-hal peripheral, when the class names one.
    pub fn peripheral(&self) -> Option<&str> {
        self.peripheral.as_deref()
    }

    /// The contract a device binding to this resource must honour.
    pub fn binding(&self) -> &BindingContract {
        &self.binding
    }

    /// The `espforge-runtime` feature this resource needs, if any.
    ///
    /// Read from the class's catalogue block; the hand-written `<rmt>` sets it
    /// on the resource it builds.
    pub fn runtime_feature(&self) -> Option<&str> {
        self.runtime_feature.as_deref()
    }

    /// The pin this resource owns under `name`.
    pub fn pin(&self, name: &str) -> Option<&ClaimedPin> {
        self.pins.get(name)
    }

    /// Every pin the resource owns, by name.
    pub fn pins(&self) -> impl Iterator<Item = (&str, &ClaimedPin)> {
        self.pins.iter().map(|(name, pin)| (name.as_str(), pin))
    }

    /// The number under `name` (`frequency`, `mode`, `baud`).
    pub fn number(&self, name: &str) -> Option<u32> {
        self.params.get(name).and_then(ResourceParam::number)
    }

    /// The symbolic value under `name` (`direction`, `idle_level`).
    pub fn text(&self, name: &str) -> Option<&'static str> {
        self.params.get(name).and_then(ResourceParam::text)
    }

    /// The UART framing, on a `uart` resource.
    pub fn framing(&self) -> Option<&Framing> {
        self.framing.as_ref()
    }

    /// The pool that serves `capability`, if the resource has one.
    pub fn slot_spec(&self, capability: &str) -> Option<&SlotSpec> {
        self.slots.iter().find(|spec| spec.capability == capability)
    }

    /// `<uart>`: one port, its pins and its framing.
    pub fn uart(
        id: Ident,
        peripheral: String,
        tx: ClaimedPin,
        rx: ClaimedPin,
        baud: u32,
        framing: Framing,
    ) -> Self {
        let mut resource = Self::base("uart", id);
        resource.peripheral = Some(peripheral);
        // The hand-written port declares its own contract: one peer, and a
        // driver whose mode must follow the project's runtime (the runtime
        // compiles one `UartDevice` flavour per build). It moves into the
        // catalogue with the rest of `uart`.
        resource.binding = BindingContract {
            single_peer: true,
            match_project_runtime: true,
            ..Default::default()
        };
        resource.pins.insert("tx".to_string(), tx);
        resource.pins.insert("rx".to_string(), rx);
        resource
            .params
            .insert("baud".to_string(), ResourceParam::Number(baud));
        resource.framing = Some(framing);
        resource
    }

    /// `<rmt>`: one block, no pins, and its channel pools.
    pub fn rmt(id: Ident, peripheral: String, khz: u32, slots: Vec<SlotSpec>) -> Self {
        let mut resource = Self::base("rmt", id);
        resource.peripheral = Some(peripheral);
        resource.slots = slots;
        resource.runtime_feature = Some("rmt".to_string());
        // The hand-written block declares its own contract: a device takes a
        // channel and a direction, and the whole block is switched to async at
        // boot rather than deferred. It moves into the catalogue with `rmt`.
        resource.binding = BindingContract {
            style: BindingStyle::Rmt,
            ..Default::default()
        };
        resource
            .params
            .insert("frequency".to_string(), ResourceParam::Number(khz));
        resource
    }

    /// The service-clock frequency every class carries in kHz.
    ///
    /// `None` means this class does not publish one; every emitting class
    /// does, so a caller records it as an emitter bug rather than guessing.
    pub fn khz(&self) -> Option<u32> {
        self.number("frequency")
    }
}

/// The connection's own values, typed where the class is not catalogued.
///
/// The catalogue buses (`i2c`, `spi`, `ledc`, `pcnt`, `uart`) keep a named map,
/// because a template hole (`{bind:spi_khz}`, `{bind:cs_idle}`) names exactly
/// the value its block declares. `<rmt>` is hand-written, so its values are
/// typed here and emission reads the arm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportBinding {
    /// A catalogued class: the connection's own named values.
    Catalogue(BTreeMap<String, ResourceParam>),
    /// `<rmt>`: one channel, its direction, and its channel settings.
    Rmt {
        channel: u8,
        direction: RmtDirection,
        clk_divider: u8,
        idle_level: RmtLevel,
        carrier: Option<Carrier>,
    },
}

impl TransportBinding {
    /// The catalogue value under `name`.
    ///
    /// A typed arm keeps no map, so its values are read through the binding's
    /// own accessors (`channel()`, `direction()`, ...).
    pub fn param(&self, name: &str) -> Option<&ResourceParam> {
        match self {
            TransportBinding::Catalogue(params) => params.get(name),
            TransportBinding::Rmt { .. } => None,
        }
    }
}

/// One device's binding to a resource: which block, which slot, which pins.
///
/// A binding replaces the closed `BusTransport` enum. `class` names the
/// capability it binds for, `slots` holds the number it allocated, `pins` the
/// control lines it owns, and `transport` the connection's own values (an I2C
/// address, an SPI mode, an RMT direction).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBinding {
    /// The resource this device binds to.
    pub bus: BusId,
    /// The capability the binding is for (`i2c`, `spi`, `uart`, `rmt`).
    pub class: String,
    /// The slot numbers the device allocated, by slot name.
    pub slots: BTreeMap<String, u8>,
    /// The pins the binding owns (`cs`, `pin`).
    pub pins: BTreeMap<String, ClaimedPin>,
    /// The connection's own values.
    pub transport: TransportBinding,
    /// The endpoint type a deferred factory stores (blocking half), as Rust
    /// type text.
    pub endpoint: Option<String>,
    /// The endpoint type a deferred async factory stores, as Rust type text.
    pub async_endpoint: Option<String>,
}

impl ResourceBinding {
    fn base(class: &str, bus: BusId) -> Self {
        Self {
            bus,
            class: class.to_string(),
            slots: BTreeMap::new(),
            pins: BTreeMap::new(),
            transport: TransportBinding::Catalogue(BTreeMap::new()),
            endpoint: None,
            async_endpoint: None,
        }
    }

    /// The catalogued map, when this binding has one.
    fn catalogue(&self) -> Option<&BTreeMap<String, ResourceParam>> {
        match &self.transport {
            TransportBinding::Catalogue(params) => Some(params),
            TransportBinding::Rmt { .. } => None,
        }
    }

    /// The bus this device binds to.
    pub fn bus(&self) -> BusId {
        self.bus
    }

    /// The capability this binding is for.
    pub fn class(&self) -> &str {
        &self.class
    }

    /// The pin this binding owns under `name` (`cs`, `pin`).
    pub fn pin(&self, name: &str) -> Option<&ClaimedPin> {
        self.pins.get(name)
    }

    /// The slot number under `name` (`channel`).
    pub fn slot(&self, name: &str) -> Option<u8> {
        self.slots.get(name).copied()
    }

    /// The number under `name` (`address`, `spi_khz`, `spi_mode`, ...).
    pub fn number(&self, name: &str) -> Option<u32> {
        self.catalogue()?.get(name).and_then(ResourceParam::number)
    }

    /// The symbolic value under `name` (`cs_idle`, `cs_polarity`).
    pub fn text(&self, name: &str) -> Option<&'static str> {
        self.catalogue()?.get(name).and_then(ResourceParam::text)
    }

    /// The boolean switch under `name` (`cs_active_high`).
    pub fn flag(&self, name: &str) -> bool {
        matches!(
            self.catalogue().and_then(|params| params.get(name)),
            Some(ResourceParam::Flag(true))
        )
    }

    /// The endpoint type for the resolved bus mode. An async device falls back
    /// to its blocking endpoint only when the driver declared no async one.
    pub fn endpoint(&self, asynchronous: bool) -> Option<&str> {
        if asynchronous {
            self.async_endpoint.as_deref().or(self.endpoint.as_deref())
        } else {
            self.endpoint.as_deref()
        }
    }

    /// The I2C address, on an `i2c` binding.
    pub fn address(&self) -> Option<u8> {
        self.number("address").map(|address| address as u8)
    }

    /// The device's own SPI clock and mode, when its recipe declares
    /// `spi_config`.
    pub fn spi_config(&self) -> Option<SpiConfig> {
        Some(SpiConfig {
            khz: self.number("spi_khz")?,
            mode: self.number("spi_mode")? as u8,
        })
    }

    /// The level that asserts this device's chip select.
    pub fn cs_polarity(&self) -> CsPolarity {
        if self.text("cs_polarity") == Some("ActiveHigh") {
            CsPolarity::ActiveHigh
        } else {
            CsPolarity::ActiveLow
        }
    }

    /// The RMT channel this binding allocated.
    pub fn channel(&self) -> Option<u8> {
        match &self.transport {
            TransportBinding::Rmt { channel, .. } => Some(*channel),
            TransportBinding::Catalogue(_) => self.slot("channel"),
        }
    }

    /// Which way this RMT channel moves pulses.
    pub fn direction(&self) -> RmtDirection {
        match &self.transport {
            TransportBinding::Rmt { direction, .. } => *direction,
            TransportBinding::Catalogue(_) => {
                debug_assert!(false, "only an rmt binding declares a direction");
                RmtDirection::Tx
            }
        }
    }

    /// The channel's clock divider.
    pub fn clk_divider(&self) -> Option<u8> {
        match &self.transport {
            TransportBinding::Rmt { clk_divider, .. } => Some(*clk_divider),
            TransportBinding::Catalogue(_) => None,
        }
    }

    /// A channel's idle output level (TX only).
    pub fn idle_level(&self) -> RmtLevel {
        match &self.transport {
            TransportBinding::Rmt { idle_level, .. } => *idle_level,
            TransportBinding::Catalogue(_) => {
                debug_assert!(false, "only an rmt binding declares an idle level");
                RmtLevel::Low
            }
        }
    }

    /// The TX carrier modulation, when one was requested.
    pub fn carrier(&self) -> Option<Carrier> {
        match &self.transport {
            TransportBinding::Rmt { carrier, .. } => *carrier,
            TransportBinding::Catalogue(_) => None,
        }
    }

    /// A device on an I2C bus: the address is part of the connection.
    pub fn i2c(
        bus: BusId,
        address: u8,
        endpoint: Option<String>,
        async_endpoint: Option<String>,
    ) -> Self {
        let mut binding = Self::base("i2c", bus);
        let mut params = BTreeMap::new();
        params.insert(
            "address".to_string(),
            ResourceParam::Number(u32::from(address)),
        );
        binding.transport = TransportBinding::Catalogue(params);
        binding.endpoint = endpoint;
        binding.async_endpoint = async_endpoint;
        binding
    }

    /// A device on a UART port: it owns the whole port.
    pub fn uart(bus: BusId, endpoint: Option<String>, async_endpoint: Option<String>) -> Self {
        let mut binding = Self::base("uart", bus);
        binding.endpoint = endpoint;
        binding.async_endpoint = async_endpoint;
        binding
    }

    /// A device on an SPI bus: it owns its chip select and its transfer mode.
    ///
    /// The clock and mode are always recorded, because the catalogue endpoint
    /// reads them from the binding: a recipe that declares no `spi_config`
    /// inherits the bus's boot values, which its lowering resolves before it
    /// builds this binding.
    #[allow(clippy::too_many_arguments)]
    pub fn spi(
        bus: BusId,
        cs: ClaimedPin,
        khz: u32,
        mode: u8,
        cs_polarity: CsPolarity,
        endpoint: Option<String>,
        async_endpoint: Option<String>,
    ) -> Self {
        let mut binding = Self::base("spi", bus);
        binding.pins.insert("cs".to_string(), cs);
        let mut params = BTreeMap::new();
        params.insert("spi_khz".to_string(), ResourceParam::Number(khz));
        params.insert(
            "spi_mode".to_string(),
            ResourceParam::Number(u32::from(mode)),
        );
        let (idle, polarity) = match cs_polarity {
            CsPolarity::ActiveLow => ("High", "ActiveLow"),
            CsPolarity::ActiveHigh => ("Low", "ActiveHigh"),
        };
        params.insert("cs_idle".to_string(), ResourceParam::Text(idle));
        params.insert("cs_polarity".to_string(), ResourceParam::Text(polarity));
        binding.transport = TransportBinding::Catalogue(params);
        binding.endpoint = endpoint;
        binding.async_endpoint = async_endpoint;
        binding
    }

    /// A device on a pooled bus (`bus "ledc"`): one slot, the pin the pool
    /// publishes (when it publishes one) and the connection's own values, all
    /// read from the resource's catalogue tables.
    ///
    /// The class word is the bus kind the manifest declared, so emission asks
    /// the resource's `codegen` block rather than a Rust enum.
    #[allow(clippy::too_many_arguments)]
    pub fn pool(
        bus: BusId,
        class: &str,
        slot: &str,
        number: u8,
        pin: Option<ClaimedPin>,
        params: BTreeMap<String, ResourceParam>,
        endpoint: Option<String>,
        async_endpoint: Option<String>,
    ) -> Self {
        let mut binding = Self::base(class, bus);
        binding.slots.insert(slot.to_string(), number);
        // A pool whose slot is not a wire (`pcnt`'s counter units) owns no pin;
        // its driver claims the lines it reads as ordinary arguments.
        if let Some(pin) = pin {
            binding.pins.insert("pin".to_string(), pin);
        }
        binding.transport = TransportBinding::Catalogue(params);
        binding.endpoint = endpoint;
        binding.async_endpoint = async_endpoint;
        binding
    }

    /// A raw RMT channel: one channel number, one pin, one direction.
    #[allow(clippy::too_many_arguments)]
    pub fn rmt(
        bus: BusId,
        channel: u8,
        direction: RmtDirection,
        pin: ClaimedPin,
        clk_divider: u8,
        idle_level: RmtLevel,
        carrier: Option<Carrier>,
        endpoint: Option<String>,
        async_endpoint: Option<String>,
    ) -> Self {
        let mut binding = Self::base("rmt", bus);
        binding.pins.insert("pin".to_string(), pin);
        binding.transport = TransportBinding::Rmt {
            channel,
            direction,
            clk_divider,
            idle_level,
            carrier,
        };
        binding.endpoint = endpoint;
        binding.async_endpoint = async_endpoint;
        binding
    }
}
