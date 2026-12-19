//! Lowering-only board graph, pin claims and coercion records.
//!
//! These types carry source spans and belong to `espforge-elements`. They are
//! converted into the sealed `crate::l0::Board` graph by `LowerCx::into_board`.

use crate::l0::consts::Init;
use crate::l0::consts::RuntimeKind as Runtime;
use crate::l0::pins::{Direction, Pin};
use crate::l1::schema::CsPolarity;
use crate::l2::core::{Framing, SpiConfig};
use std::collections::BTreeMap;
use std::ops::Range;

/// How one bus is driven: esp-hal `Blocking` or `Async`. Lowering-local.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BusMode {
    #[default]
    Blocking,
    Async,
}

impl BusMode {
    pub fn as_str(self) -> &'static str {
        match self {
            BusMode::Blocking => "blocking",
            BusMode::Async => "async",
        }
    }
}

/// An element id: the text as written, plus where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    /// The id exactly as written (`red-led`).
    pub raw: String,
    /// Span of the id attribute's value.
    pub span: Range<usize>,
}

impl Ident {
    pub fn new(raw: impl Into<String>, span: Range<usize>) -> Self {
        Self {
            raw: raw.into(),
            span,
        }
    }

    /// The id as written.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// The id as a Rust identifier (`red-led` -> `red_led`).
    pub fn rust_name(&self) -> String {
        self.raw.replace('-', "_")
    }

    /// The id as an UpperCamelCase Rust type name (`audio` -> `Audio`,
    /// `my-bus` -> `MyBus`): used for the generated `Reserved*` structs.
    pub fn type_name(&self) -> String {
        self.rust_name()
            .split('_')
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => {
                        first.to_ascii_uppercase().to_string()
                            + &chars.as_str().to_ascii_lowercase()
                    }
                    None => String::new(),
                }
            })
            .collect()
    }
}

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

    /// The RMT block's two channel pools.
    pub fn rmt_channels(tx: &[u8], rx: &[u8]) -> Vec<Self> {
        vec![
            Self::new("channel", "tx", tx),
            Self::new("channel", "rx", rx),
        ]
    }
}

/// One claimed piece of silicon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub id: Ident,
    /// The element family (`i2c`, `spi`, `uart`, `rmt`).
    pub class: String,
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
    /// The capabilities this resource provides.
    pub provides: Vec<String>,
    /// The mode the bus runs in, resolved after devices lower.
    pub mode: BusMode,
}

impl Resource {
    fn base(class: &str, id: Ident) -> Self {
        Self {
            id,
            class: class.to_string(),
            peripheral: None,
            pins: BTreeMap::new(),
            params: BTreeMap::new(),
            framing: None,
            slots: Vec::new(),
            provides: vec![class.to_string()],
            mode: BusMode::Blocking,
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

    /// The upper-cased esp-hal peripheral, when the class names one.
    pub fn peripheral(&self) -> Option<&str> {
        self.peripheral.as_deref()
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
        resource.pins.insert("tx".to_string(), tx);
        resource.pins.insert("rx".to_string(), rx);
        resource
            .params
            .insert("baud".to_string(), ResourceParam::Number(baud));
        resource.framing = Some(framing);
        resource
    }

    /// `<adc>`: one hardware ADC unit and the single analog pin it reads.
    pub fn adc(id: Ident, peripheral: String, pin: ClaimedPin, attenuation: &'static str) -> Self {
        let mut resource = Self::base("adc", id);
        resource.peripheral = Some(peripheral);
        resource.pins.insert("pin".to_string(), pin);
        resource
            .params
            .insert("attenuation".to_string(), ResourceParam::Text(attenuation));
        resource
    }

    /// `<rmt>`: one block, no pins, and its channel pools.
    pub fn rmt(id: Ident, peripheral: String, khz: u32, slots: Vec<SlotSpec>) -> Self {
        let mut resource = Self::base("rmt", id);
        resource.peripheral = Some(peripheral);
        resource.slots = slots;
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
/// the value its block declares. `<rmt>` keeps its typed channel record until
/// sealing converts it to the same named parameters.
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
}

impl ResourceBinding {
    fn base(class: &str, bus: BusId) -> Self {
        Self {
            bus,
            class: class.to_string(),
            slots: BTreeMap::new(),
            pins: BTreeMap::new(),
            transport: TransportBinding::Catalogue(BTreeMap::new()),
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
        if self.text("cs_polarity") == Some("active-high") {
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
    pub fn i2c(bus: BusId, address: u8) -> Self {
        let mut binding = Self::base("i2c", bus);
        let mut params = BTreeMap::new();
        params.insert(
            "address".to_string(),
            ResourceParam::Number(u32::from(address)),
        );
        binding.transport = TransportBinding::Catalogue(params);
        binding
    }

    /// A device on a UART port: it owns the whole port.
    pub fn uart(bus: BusId) -> Self {
        Self::base("uart", bus)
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
        cs: Option<ClaimedPin>,
        khz: u32,
        mode: u8,
        cs_polarity: CsPolarity,
    ) -> Self {
        let cs_mode = if cs.is_some() { "cs" } else { "none" };
        let mut binding = Self::base("spi", bus);
        if let Some(cs) = cs {
            binding.pins.insert("cs".to_string(), cs);
        }
        let mut params = BTreeMap::new();
        params.insert("spi_khz".to_string(), ResourceParam::Number(khz));
        params.insert(
            "spi_mode".to_string(),
            ResourceParam::Number(u32::from(mode)),
        );
        let (idle, polarity) = match cs_polarity {
            CsPolarity::ActiveLow => ("high", "active-low"),
            CsPolarity::ActiveHigh => ("low", "active-high"),
        };
        params.insert("cs_mode".to_string(), ResourceParam::Text(cs_mode));
        params.insert("cs_idle".to_string(), ResourceParam::Text(idle));
        params.insert("cs_polarity".to_string(), ResourceParam::Text(polarity));
        binding.transport = TransportBinding::Catalogue(params);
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
    ) -> Self {
        let mut binding = Self::base(class, bus);
        binding.slots.insert(slot.to_string(), number);
        // A pool whose slot is not a wire (`pcnt`'s counter units) owns no pin;
        // its driver claims the lines it reads as ordinary arguments.
        if let Some(pin) = pin {
            binding.pins.insert("pin".to_string(), pin);
        }
        binding.transport = TransportBinding::Catalogue(params);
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
        binding
    }
}

/// What a pin is asked to do. Two claims that demand opposite directions are a
/// wiring error; anything else on an occupied pin is a plain conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinUse {
    Input,
    Output,
    /// A bus pin that both sides drive (I2C SDA/SCL), a pin the peripheral
    /// samples at its own rate (SPI MISO), or a driver line that switches
    /// between driving and reading.
    Bidirectional,
    /// No declared direction (`<gpio>` without `direction`).
    Unspecified,
}

impl PinUse {
    /// Whether a claim for `self` and one for `other` cannot share a pin
    /// because one needs an input and the other an output.
    pub fn opposes(self, other: Self) -> bool {
        matches!(
            (self, other),
            (PinUse::Input, PinUse::Output) | (PinUse::Output, PinUse::Input)
        )
    }
}

/// The element kinds that can own a resource. The set is closed on purpose:
/// adding `<pwm>` adds one variant, not a string tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    Gpio,
    /// A pin device built from a recipe; carries its schema tag.
    ///
    /// Owned, not `&'static`: a project manifest's tag belongs to the session
    /// that composed it.
    Pin(String),
    I2c,
    Spi,
    Uart,
    /// A device driving its auxiliary pins (`<ili9341>`); carries its schema
    /// tag.
    Device(String),
    /// A peripheral lowered from a catalogue block; carries the capability it
    /// provides (`twai`).
    Peripheral(String),
    /// The on-chip Wi-Fi radio (`<wifi>`), which claims the `WIFI` block.
    Wifi,
    /// A `<reserve>` block, which claims raw silicon for the app itself.
    Reserve,
}

impl OwnerKind {
    /// The schema tag spelling.
    pub fn tag(&self) -> &str {
        match self {
            OwnerKind::Gpio => "gpio",
            OwnerKind::Pin(tag) => tag,
            OwnerKind::Reserve => "reserve",
            OwnerKind::I2c => "i2c",
            OwnerKind::Spi => "spi",
            OwnerKind::Uart => "uart",
            OwnerKind::Device(tag) => tag,
            OwnerKind::Peripheral(tag) => tag,
            OwnerKind::Wifi => "wifi",
        }
    }
}

/// Who claims a resource: its kind and its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub kind: OwnerKind,
    pub id: Ident,
}

impl Owner {
    pub fn new(kind: OwnerKind, id: Ident) -> Self {
        Self { kind, id }
    }
}

/// One recorded claim: the owner, the node span a diagnostic points at, and
/// what the pin is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub owner: Owner,
    /// The owning element's node span (`<led ...>`), not the id value.
    pub span: Range<usize>,
    pub need: PinUse,
}

/// A pin that is owned by exactly one claim.
///
/// Fields are private and there is no public constructor: the only way to get
/// one is [`ResourceGraph::claim`], which is what makes an invalid `Board`
/// unrepresentable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedPin {
    pin: Pin,
    claim: Claim,
}

impl ClaimedPin {
    pub fn pin(&self) -> Pin {
        self.pin
    }

    pub fn owner(&self) -> &Owner {
        &self.claim.owner
    }

    pub fn claim(&self) -> &Claim {
        &self.claim
    }
}

/// Why a second claim on one pin was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// Two elements want the same pin.
    Pin,
    /// One needs an input and the other an output.
    Direction,
    /// One element claims the same pin twice (a UART whose tx and rx match).
    SelfClash,
}

/// A refused pin claim, carrying both sides so the lowering code can keep the
/// exact wording users see today (which side is underlined, which is named
/// first) without re-checking ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub pin: Pin,
    /// The claim that already owns the pin.
    ///
    /// Boxed: a `Claim` is 72 bytes, and a `Result` that carries two of them
    /// by value is larger than `clippy::result_large_err` allows.
    pub existing: Box<Claim>,
    /// The claim that was refused.
    pub incoming: Box<Claim>,
}

/// Where a bus lives in [`ResourceGraph::buses`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BusId(pub usize);

/// One claim on a named hardware peripheral (`UART1`, `I2C0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralClaim {
    pub owner: Owner,
    /// The claiming element's node span.
    pub span: Range<usize>,
}

/// Two elements claiming the same hardware peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralClash {
    pub peripheral: String,
    pub existing: PeripheralClaim,
    pub incoming: PeripheralClaim,
}

/// A resource the generated runtime takes before any element is lowered.
///
/// The runtime's own `main()` binds things no element can see: the console's
/// UART and, under embassy, the timer group and interrupt line the scheduler
/// runs on. Recording them here turns a spec that asks for the same silicon
/// into a located error instead of two users of one peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldResource {
    /// Who holds it, in a diagnostic's words (`the log console`).
    pub holder: String,
    /// What the user can do instead, as the second half of the label.
    pub remedy: String,
}

/// One element's claim on a peripheral the generated runtime already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldClash {
    pub peripheral: String,
    pub held: HeldResource,
    /// The claim that was refused.
    pub owner: Owner,
}

/// Why a peripheral claim was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralRefusal {
    /// Another element named the same hardware peripheral.
    Clash(Box<PeripheralClash>),
    /// The generated runtime already holds it.
    Held(Box<HeldClash>),
}

/// The inverse of one recorded claim, pushed when the claim succeeds.
///
/// Kept private to this module: the journal is an implementation detail of
/// [`ResourceGraph::rollback`], not part of the board IR.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Undo {
    Pin(Pin),
    Peripheral(String),
    /// Buses are appended, so their ids are positional and the inverse of an
    /// append is a pop.
    Bus,
    /// Reserves are appended too.
    Reserve,
}

/// Pins, peripherals and buses: the resources a board owns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceGraph {
    pins: BTreeMap<Pin, Claim>,
    peripherals: BTreeMap<String, PeripheralClaim>,
    /// Names the generated runtime holds (`UART0`, `TIMG0.timer0`), which no
    /// element may claim. Not journaled: they are recorded before any element.
    held: BTreeMap<String, HeldResource>,
    buses: Vec<Resource>,
    reserves: Vec<ReserveDecl>,
    /// Inverses of the claims made so far, oldest first.
    undo: Vec<Undo>,
}

impl ResourceGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Index into the undo journal, for a later [`rollback`](Self::rollback).
    ///
    /// Take one immediately before lowering a single element, and roll back
    /// only on that element's error path. Any [`ClaimedPin`] produced after a
    /// checkpoint belongs to that element and must be dropped with it.
    pub fn checkpoint(&self) -> usize {
        self.undo.len()
    }

    /// Undo every claim recorded since `checkpoint`, newest first.
    ///
    /// A checkpoint past the end is a no-op, so rolling back twice is safe.
    pub fn rollback(&mut self, checkpoint: usize) {
        while self.undo.len() > checkpoint {
            match self.undo.pop() {
                Some(Undo::Pin(pin)) => {
                    self.pins.remove(&pin);
                }
                Some(Undo::Peripheral(peripheral)) => {
                    self.peripherals.remove(&peripheral);
                }
                Some(Undo::Bus) => {
                    self.buses.pop();
                }
                Some(Undo::Reserve) => {
                    self.reserves.pop();
                }
                None => break,
            }
        }
    }

    /// Drop the journal: a finished board has no elements left to undo.
    ///
    /// Keeps `PartialEq` about the resources a board owns rather than the
    /// history of how they were claimed.
    pub fn seal(mut self) -> Self {
        self.undo.clear();
        self
    }

    /// Claim `pin` for `owner`.
    ///
    /// A free pin is recorded and returned. An occupied one is refused, and
    /// the graph is unchanged: a failed claim never steals the pin from the
    /// first owner.
    pub fn claim(
        &mut self,
        pin: Pin,
        owner: Owner,
        span: Range<usize>,
        need: PinUse,
    ) -> Result<ClaimedPin, Conflict> {
        let incoming = Claim { owner, span, need };

        if let Some(existing) = self.pins.get(&pin) {
            let kind = if existing.owner.kind == incoming.owner.kind
                && existing.owner.id == incoming.owner.id
            {
                ConflictKind::SelfClash
            } else if existing.need.opposes(incoming.need) {
                ConflictKind::Direction
            } else {
                ConflictKind::Pin
            };
            return Err(Conflict {
                kind,
                pin,
                existing: Box::new(existing.clone()),
                incoming: Box::new(incoming),
            });
        }

        self.pins.insert(pin, incoming.clone());
        self.undo.push(Undo::Pin(pin));
        Ok(ClaimedPin {
            pin,
            claim: incoming,
        })
    }

    /// Claim a named hardware peripheral (`UART1`, `I2C0`) for `owner`.
    ///
    /// A second claim is the "peripheral clash" case: the board drives at
    /// most one device per physical peripheral. A name the generated runtime
    /// holds ([`Self::hold`]) is refused first, so the runtime's claim cannot
    /// be overwritten by an element.
    pub fn claim_peripheral(
        &mut self,
        peripheral: impl Into<String>,
        owner: Owner,
        span: Range<usize>,
    ) -> Result<(), PeripheralRefusal> {
        let peripheral = peripheral.into();
        if let Some(held) = self.held_for(&peripheral) {
            return Err(PeripheralRefusal::Held(Box::new(HeldClash {
                peripheral,
                held: held.clone(),
                owner,
            })));
        }
        let incoming = PeripheralClaim { owner, span };
        if let Some(existing) = self.peripherals.get(&peripheral) {
            return Err(PeripheralRefusal::Clash(Box::new(PeripheralClash {
                peripheral,
                existing: existing.clone(),
                incoming,
            })));
        }
        self.undo.push(Undo::Peripheral(peripheral.clone()));
        self.peripherals.insert(peripheral, incoming);
        Ok(())
    }

    /// Record a name the generated runtime holds, before any element lowers.
    ///
    /// Not journaled: what the runtime takes follows from the project meta, and
    /// no element would undo it. A later claim on the name is
    /// [`PeripheralRefusal::Held`].
    pub fn hold(
        &mut self,
        resource: impl Into<String>,
        holder: impl Into<String>,
        remedy: impl Into<String>,
    ) {
        self.held.insert(
            resource.into(),
            HeldResource {
                holder: holder.into(),
                remedy: remedy.into(),
            },
        );
    }

    /// What holds `peripheral`, if anything: an exact hold, or a hold on one
    /// of its parts (`TIMG0` is held by `TIMG0.timer0`).
    ///
    /// The prefix rule keeps `<reserve peripherals+="TIMG0">` from moving a
    /// block the embassy scheduler has already taken a timer out of.
    fn held_for(&self, peripheral: &str) -> Option<&HeldResource> {
        self.held.get(peripheral).or_else(|| {
            let prefix = format!("{peripheral}.");
            self.held
                .iter()
                .find_map(|(name, held)| name.starts_with(&prefix).then_some(held))
        })
    }

    /// What holds `resource`, if the generated runtime does.
    pub fn held(&self, resource: &str) -> Option<&HeldResource> {
        self.held.get(resource)
    }

    /// Every runtime-held resource, in name order.
    pub fn held_resources(&self) -> impl Iterator<Item = (&str, &HeldResource)> {
        self.held.iter().map(|(name, held)| (name.as_str(), held))
    }

    /// Append a bus and return its id. Bus ids are positional and assigned in
    /// construction order (source order).
    pub fn add_bus(&mut self, resource: Resource) -> BusId {
        let id = BusId(self.buses.len());
        self.buses.push(resource);
        self.undo.push(Undo::Bus);
        id
    }

    pub fn bus(&self, id: BusId) -> Option<&Resource> {
        self.buses.get(id.0)
    }

    pub fn bus_mut(&mut self, id: BusId) -> Option<&mut Resource> {
        self.buses.get_mut(id.0)
    }

    pub fn buses(&self) -> &[Resource] {
        &self.buses
    }

    pub fn buses_mut(&mut self) -> &mut [Resource] {
        &mut self.buses
    }

    /// Append a lowered `<reserve>`; its id is its `Context` field name.
    pub fn add_reserve(&mut self, reserve: ReserveDecl) {
        self.reserves.push(reserve);
        self.undo.push(Undo::Reserve);
    }

    /// Every lowered `<reserve>`, in source order.
    pub fn reserves(&self) -> &[ReserveDecl] {
        &self.reserves
    }

    /// The bus whose id is `name`, in declaration order.
    pub fn bus_by_name(&self, name: &str) -> Option<BusId> {
        self.buses
            .iter()
            .position(|bus| bus.id().as_str() == name)
            .map(BusId)
    }

    /// The claim on `pin`, if any.
    pub fn claim_of(&self, pin: Pin) -> Option<&Claim> {
        self.pins.get(&pin)
    }

    /// Whether `name` is already claimed by an element.
    pub fn claimed_peripheral(&self, name: &str) -> bool {
        self.peripherals.contains_key(name)
    }
}

/// One lowered `<reserve>`: raw silicon the app takes directly.
///
/// Nothing emits a `Devices` field for it. The handles live on the generated
/// `Context` (`ctx.audio`), because the app, not espforge, knows what the
/// block is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveDecl {
    pub id: Ident,
    /// Canonical peripheral names (`I2S0`, `DMA_CH0`), in declaration order.
    pub peripherals: Vec<String>,
    /// The pin numbers, in declaration order.
    pub pins: Vec<u8>,
}

/// A lowered `<gpio>`: an id, a pin, and the declared direction, if any.
///
/// It claims nothing; the first device that uses the pin does, as in the
/// legacy lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpioDecl {
    pub id: Ident,
    pub pin: u8,
    pub direction: Option<Direction>,
    /// The `<gpio ...>` node's span, for pin-conflict diagnostics.
    pub span: Range<usize>,
}

/// A GPIO-backed device lowered from `# devices` (`<led>`, `<button>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinDevice {
    pub id: Ident,
    /// The schema tag, which names the recipe that built this.
    pub tag: String,
    pub pin: ClaimedPin,
    /// The Rust type path, as the schema recipe spells it.
    pub runtime: String,
    /// The direction-specific configuration the recipe read.
    pub kind: PinDeviceKind,
    /// The capabilities this device provides.
    pub provides: Vec<String>,
    /// The execution mode the node carries.
    pub mode: BusMode,
}

/// The configuration a pin recipe reads from its boolean attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDeviceKind {
    Output { active_low: bool },
    Input { pull_up: bool },
}

/// A device lowered from `# devices`.
///
/// The transport split and the typed IR made the bus variant smaller but did
/// not lift the `large_enum_variant` note: `BusDevice` is still 592 bytes
/// against 168 for `PinDevice`, because the driver record itself is large.
/// That remaining size is recorded here rather than silenced with an `allow`;
/// boxing the record is a separate change.
/// A busless device: a driver whose transport is the pins it claimed.
///
/// `hx711`, `tm1637` and `dht11`/`dht22` talk over GPIO timing rather than a
/// silicon bus, so there is no `BusId` and no shared peripheral to build. The
/// claimed lines live in [`Driver::pins`], exactly as a bus device's
/// auxiliary lines do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinsDevice {
    pub id: Ident,
    /// The schema tag, which names the recipe that built this.
    pub tag: String,
    /// Everything that is independent of a transport.
    pub driver: Driver,
    /// The execution mode the node carries.
    pub mode: BusMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    /// A GPIO-backed device such as an LED or button.
    Pin(PinDevice),
    /// A driver bound to an I2C or SPI bus.
    Bus(BusDevice),
    /// A driver bound to pins only (`bus "none"`).
    Pins(PinsDevice),
}

impl Device {
    /// The device's id.
    pub fn id(&self) -> &Ident {
        match self {
            Device::Pin(device) => &device.id,
            Device::Bus(device) => &device.id,
            Device::Pins(device) => &device.id,
        }
    }

    /// The schema tag of the element this device came from.
    pub fn tag(&self) -> &str {
        match self {
            Device::Pin(device) => &device.tag,
            Device::Bus(device) => &device.tag,
            Device::Pins(device) => &device.tag,
        }
    }

    pub fn as_pin(&self) -> Option<&PinDevice> {
        match self {
            Device::Pin(device) => Some(device),
            Device::Bus(_) | Device::Pins(_) => None,
        }
    }

    pub fn as_bus(&self) -> Option<&BusDevice> {
        match self {
            Device::Bus(device) => Some(device),
            Device::Pin(_) | Device::Pins(_) => None,
        }
    }

    /// The driver record, for every device that is a driver: bus and busless.
    ///
    /// A `<led>` has none: its recipe names one runtime type, not a crate,
    /// a feature and a dependency set.
    pub fn driver(&self) -> Option<&Driver> {
        match self {
            Device::Bus(device) => Some(&device.driver),
            Device::Pins(device) => Some(&device.driver),
            Device::Pin(_) => None,
        }
    }
}

impl PinDevice {
    /// The value of `{{ <id>.<attr> }}` in an example overlay, when this
    /// device can answer `attr`.
    pub fn overlay_attr(&self, attr: &str) -> Option<String> {
        match attr {
            "pin" => Some(self.pin.pin().0.to_string()),
            _ => None,
        }
    }
}

impl Device {
    /// The value of `{{ <id>.<attr> }}` in an example overlay, when the device
    /// can answer `attr`.
    pub fn overlay_attr(&self, attr: &str) -> Option<String> {
        match self {
            Device::Pin(device) => device.overlay_attr(attr),
            Device::Bus(_) | Device::Pins(_) => None,
        }
    }
}

/// A service in the board: software that rides on a network provider, not a
/// pin. Lowered after the devices, so its `network=` can refer to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// The `<wifi_station>` provider.
    WifiStation(crate::l2::services::wifi_station::WifiStationService),
    /// A service built from a `service_recipe`.
    Protocol(ProtocolService),
}

/// A service built from a `service_recipe`.
///
/// Every `service_recipe` lowers to this shape: the values the spec wrote,
/// owned and located, plus the facts emission needs. The type, the
/// constructor, the storage and the config are filled from those values in
/// `espforge-emit`, so adding a service edits the runtime and the schema,
/// never this file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolService {
    pub id: Ident,
    /// The schema tag, which names the recipe that built this.
    pub tag: String,
    /// The service provider whose network stack the service rides on.
    pub network: Ident,
    /// The capabilities this service provides.
    pub provides: Vec<String>,
    /// The execution mode the node carries.
    pub mode: BusMode,
    /// The `espforge-runtime` feature the generated project names.
    pub feature: String,
    /// The heap the service needs in `main.rs`, in bytes.
    pub heap_bytes: Option<u32>,
    /// The coerced attribute values this service was built from, owned and
    /// located.
    pub attrs: BTreeMap<String, AttrValue>,
    /// The manifest file this service's element was read from, when it is not
    /// a bundled one.
    pub manifest: Option<String>,
}

impl ProtocolService {
    /// The service's id.
    pub fn id(&self) -> &Ident {
        &self.id
    }
}

impl Service {
    pub fn id(&self) -> &Ident {
        match self {
            Service::WifiStation(service) => &service.id,
            Service::Protocol(service) => &service.id,
        }
    }

    /// The `espforge-runtime` feature this service needs, if any.
    pub fn feature(&self) -> Option<&str> {
        match self {
            Service::WifiStation(_) => None,
            Service::Protocol(service) => Some(service.feature.as_str()),
        }
    }

    /// The heap this service needs, if any.
    pub fn heap_bytes(&self) -> Option<u32> {
        match self {
            Service::WifiStation(_) => None,
            Service::Protocol(service) => service.heap_bytes,
        }
    }
}

/// A bus-backed device: a driver for a specific part, plus one concrete bus
/// transport.
///
/// Every driver recipe lowers to this shape, and a hand-written `Element`
/// can build one too, so a driver that needs its own Rust file still emits its
/// `Devices` field and initialiser the same way. The recipe is data: the type,
/// the constructor and the arguments are strings the schema itself supplied.
///
/// The transport is a sum, not a set of independent optionals: an I2C device
/// has an address and the fields emission reads are the ones its transport
/// says are meaningful.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusDevice {
    pub id: Ident,
    /// The schema tag, which names the recipe that built this.
    pub tag: String,
    /// Everything that is independent of the bus kind.
    pub driver: Driver,
    /// The bus and the part's connection to it.
    pub transport: ResourceBinding,
}

/// One coerced attribute value, owned, as the board keeps it.
///
/// `dynamic_attrs::CoercedValue` borrows the text it was read from, and a
/// [`Board`] has no lifetime: lowering copies each value into this shape, and
/// the instantiation pass in `espforge-emit` reads it instead of the node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrKind {
    /// Text, a choice, a reference or a frequency, as written.
    Text(String),
    /// A number, or a byte.
    Number(u32),
    /// A flag.
    Flag(bool),
}

/// One coerced attribute value with the span that produced it.
///
/// The span is the written value's, or the node's when the value came from the
/// schema's default. It is what keeps a template hole the instantiation pass
/// cannot fill a located diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrValue {
    /// The coerced value.
    pub value: AttrKind,
    /// Where the value was written, or where it was defaulted.
    pub span: Range<usize>,
}

/// One auxiliary control line a driver claimed, as its recipe named it.
///
/// The claim itself (owner, use, conflict) is recorded in the resource graph;
/// this is the part emission needs to build the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedAuxPin {
    /// The recipe argument the line fills (`dc`, `reset`).
    pub name: String,
    /// The GPIO number.
    pub pin: u8,
    /// The wrapper direction the recipe declares.
    pub direction: Direction,
    /// The output level the line starts at (`Low`/`High`).
    pub level: Option<&'static str>,
    /// The input pull resistor (`None`/`Up`/`Down`).
    pub pull: Option<&'static str>,
    /// Whether the line is open-drain: high is *released*, not driven.
    pub open_drain: bool,
    /// Whether the line carries an interrupt: the driver gets an `IrqPin` with
    /// async edge-wait helpers instead of a plain `InputPin`.
    pub irq: bool,
    /// Whether the attribute is optional, so the driver takes an `Option`.
    pub optional: bool,
}

/// The codegen and lifecycle data every bus device has.
///
/// Every Rust fragment the recipe supplied is a parsed node, so emission
/// quotes it and never reparses schema text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Driver {
    /// The auxiliary pins it claimed, in recipe order.
    pub pins: Vec<ClaimedAuxPin>,
    /// The coerced attribute values this device was built from.
    ///
    /// Owned and located, so a later pass reads the board rather than the node,
    /// and a template hole it cannot fill stays a located diagnostic.
    pub attrs: BTreeMap<String, AttrValue>,
    /// The bus modes the driver's manifest declares it supports.
    pub runtimes: RuntimeSupport,
    /// When the device is brought up.
    pub init: Init,
    /// The packages whose blocking and async halves are one Cargo feature
    /// each, for the same-mode check.
    pub exclusive_crates: Vec<String>,
    /// The manifest file this driver's element was read from, when it is not a
    /// bundled one. A package's relative `path` resolves against it.
    pub manifest: Option<String>,
    /// The capabilities this driver provides.
    pub provides: Vec<String>,
}

/// Which way a raw RMT channel moves pulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtDirection {
    Tx,
    Rx,
}

impl RmtDirection {
    /// The schema tag and field prefix for this direction.
    pub fn tag(self) -> &'static str {
        match self {
            RmtDirection::Tx => "rmt_tx",
            RmtDirection::Rx => "rmt_rx",
        }
    }

    /// The channel numbers this direction can use on the chip.
    pub fn channels<'a>(self, tx: &'a [u8], rx: &'a [u8]) -> &'a [u8] {
        match self {
            RmtDirection::Tx => tx,
            RmtDirection::Rx => rx,
        }
    }
}

/// A channel's idle output level (TX only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtLevel {
    Low,
    High,
}

/// Carrier modulation for a raw TX channel.
///
/// Lowering resolves the block's source clock, the channel divider, the
/// requested frequency and duty into the high/low tick counts `esp-hal`
/// wants; emission prints the numbers and runtime never computes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carrier {
    pub high: u16,
    pub low: u16,
}

impl BusDevice {
    /// The device's id.
    pub fn id(&self) -> &Ident {
        &self.id
    }

    /// The bus this device binds to.
    pub fn bus(&self) -> BusId {
        self.transport.bus()
    }
}

/// What the drivers bound to one bus say about the mode it must run in.
///
/// Resolved once from the device list and then read by both lowering checks
/// (`E0909` and `E0911`), so the same question is never asked twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusModeState {
    /// No device binds to the bus, so it is exposed as a raw handle and
    /// follows the scheduler.
    Unbound,
    /// Every device on the bus needs this mode, so the bus cannot change.
    Forced(BusMode),
    /// Every device on the bus declares both modes, so the bus follows the
    /// scheduler.
    DualOnly,
    /// Blocking-only and async-only drivers share the bus. A controller has
    /// one mode, so lowering refuses this as `E0909`.
    Conflicting,
}

impl BusModeState {
    /// The mode to emit for, from the bus's state and the project's scheduler.
    ///
    /// An [`Self::Unbound`] or [`Self::DualOnly`] bus follows the scheduler: an
    /// embassy project can await its transfers, a blocking project keeps the
    /// bus blocking. [`Self::Conflicting`] never reaches emission, because
    /// lowering stops first; it resolves to blocking rather than guess one of
    /// the two devices' modes.
    pub fn resolve(self, runtime: Runtime) -> BusMode {
        match (self, runtime) {
            (Self::Forced(mode), _) => mode,
            (Self::Conflicting, _) => BusMode::Blocking,
            (_, Runtime::Embassy) => BusMode::Async,
            (_, Runtime::Blocking) => BusMode::Blocking,
        }
    }
}

/// Resolve the [`BusModeState`] of `bus` from the devices bound to it.
pub fn bus_mode_state(devices: &[Device], bus: BusId) -> BusModeState {
    let (mut blocking, mut asynchronous, mut bound) = (false, false, false);
    for device in devices
        .iter()
        .filter_map(Device::as_bus)
        .filter(|device| device.bus() == bus)
    {
        bound = true;
        match device.driver.runtimes {
            RuntimeSupport::BlockingOnly => blocking = true,
            RuntimeSupport::AsyncOnly => asynchronous = true,
            RuntimeSupport::DualMode => {}
        }
    }
    match (bound, blocking, asynchronous) {
        (false, _, _) => BusModeState::Unbound,
        (true, true, true) => BusModeState::Conflicting,
        (true, true, false) => BusModeState::Forced(BusMode::Blocking),
        (true, false, true) => BusModeState::Forced(BusMode::Async),
        (true, false, false) => BusModeState::DualOnly,
    }
}

/// The mode one bus is driven in, resolved from the drivers bound to it.
///
/// A free function, not only a [`Board`] method, so lowering resolves the mode
/// with the same rule before the board exists.
pub fn bus_mode_of(devices: &[Device], runtime: Runtime, bus: BusId) -> BusMode {
    bus_mode_state(devices, bus).resolve(runtime)
}

/// The bus modes a driver declares it can be used with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSupport {
    BlockingOnly,
    AsyncOnly,
    DualMode,
}

impl RuntimeSupport {
    pub const DEFAULT: Self = Self::BlockingOnly;

    pub fn supports(self, mode: BusMode) -> bool {
        match mode {
            BusMode::Blocking => self.blocking_only() || self == Self::DualMode,
            BusMode::Async => self.async_only() || self == Self::DualMode,
        }
    }

    pub fn async_only(self) -> bool {
        matches!(self, Self::AsyncOnly)
    }

    pub fn blocking_only(self) -> bool {
        matches!(self, Self::BlockingOnly)
    }
}

impl Default for RuntimeSupport {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The password as the generated Rust writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Password {
    Open,
    Literal(String),
}

/// One lowered `<wifi_station>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiStationService {
    pub id: Ident,
    pub radio: Ident,
    pub ssid: String,
    pub password: Password,
    /// The capabilities this station provides.
    pub provides: Vec<String>,
    /// The execution mode the node carries.
    pub mode: BusMode,
}
