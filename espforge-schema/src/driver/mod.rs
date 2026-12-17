//! The `driver` manifest: a typed front end for the same model.
//!
//! A `driver "<tag>"` file carries no raw Rust. Its `codegen` block names a
//! type and a constructor as templates whose only holes are the manifest's own
//! `attr`/`pin` names plus `{bus_device}`, `{cs_pin}`, `{spi_device}` and
//! `{address}`. Every template is parsed with `syn` after the holes are
//! replaced by sentinel identifiers, so a typo is a manifest error at load
//! rather than a `rustc` error in a generated project.
//!
//! The parser compiles the result into the shared [`Element`] shape: a
//! [`DriverRecipe`] plus `AttrDef`s. Lowering and emission therefore keep one
//! interpreter for manifest-declared and hand-written drivers alike, and the

use std::collections::BTreeMap;
use std::ops::Range;

use crate::{CsPolarity, Dependency, PinDirection, RustExpr, syntax};

mod blocks;
mod bus;
mod codegen;
mod compile;
mod parse;
mod template;

#[cfg(test)]
mod tests;

pub(crate) use parse::parse_driver;

// ------------------------------------------------------------ internal model

/// One `transport "<kind>" { bus { .. } codegen { .. } }` block.
struct TransportDecl {
    kind: String,
    bus: BusDecl,
    codegen: CodegenDecl,
    /// `dependency` blocks that amend the driver's crates for this transport.
    dependencies: Vec<Dependency>,
    span: Range<usize>,
}

/// One `bus "<kind>"` block.
struct BusDecl {
    kind: String,
    /// What a bus of this kind accepts, resolved once from the catalogue (or
    /// the hand-written table) instead of matched by name at every use.
    binding: BusBinding,
    address: AddressNeed,
    address_default: Option<u8>,
    address_allowed: Option<(u8, u8)>,
    spi_config: bool,
    mode: Option<String>,
    frequency: Option<String>,
    cs_polarity: CsPolarity,
    /// `bus "rmt"` settings; `None` for every other bus kind.
    rmt: Option<RmtBusConfig>,
    /// `bus "ledc"` settings; `None` for every other bus kind.
    pool: Option<PoolBus>,
    /// Where `direction` was written, so a missing one is located at the block
    /// and a TX-only child on an RX bus at that child.
    rmt_direction_span: Option<Range<usize>>,
    rmt_idle_span: Option<Range<usize>>,
    rmt_carrier_span: Option<Range<usize>>,
    rmt_duty_span: Option<Range<usize>>,
    span: Range<usize>,
}

/// One declarative `pin "<name>"` line.
struct PinDecl {
    name: String,
    direction: PinDirection,
    /// The output level the line starts at; unused for an input.
    level: Level,
    /// The input's internal pull resistor; unused for an output.
    pull: Pull,
    optional: bool,
    /// `via="ref"`: the pin must be a `$<gpio>` reference, not a bare number.
    /// The default (`pin_or_ref`) also accepts `clk="6"`, which is how a
    /// busless driver names the lines it owns.
    ref_only: bool,
    span: Range<usize>,
}

#[derive(Clone, Copy)]
enum Level {
    Low,
    High,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Low => "Low",
            Level::High => "High",
        }
    }
}

/// One `pull="up|down|none"` on an input pin.
#[derive(Clone, Copy, PartialEq)]
enum Pull {
    None,
    Up,
    Down,
}

impl Pull {
    fn word(self) -> &'static str {
        match self {
            Pull::None => "None",
            Pull::Up => "Up",
            Pull::Down => "Down",
        }
    }
}

/// One `runtime "blocking"` or `runtime "async"` block.
#[derive(Default)]
struct RuntimeDecl {
    ty: Option<(String, Range<usize>)>,
    constructor: Option<(String, Range<usize>)>,
    endpoint: Option<String>,
    feature: Option<String>,
    /// `awaits #false`: the constructor is a plain `fn` on the async path.
    awaits: Option<bool>,
    /// `then { call ".." }` steps, in written order.
    steps: Vec<StepDecl>,
    span: Range<usize>,
}

/// One `then` step: a call the device runs after its constructor.
///
/// `call "init({delay})"` plus its flags: `awaits #false` on the async path,
/// `rebind #true` when the call hands back the device it consumed, and
/// `fallible #false` when it returns `()` or `&mut Self`.
struct StepDecl {
    text: String,
    awaits: bool,
    rebind: bool,
    fallible: bool,
    span: Range<usize>,
}

/// The `codegen` block.
#[derive(Default)]
struct CodegenDecl {
    feature: Option<String>,
    blocking: Option<RuntimeDecl>,
    asynchronous: Option<RuntimeDecl>,
    maps: Vec<MapDecl>,
    /// Whether the constructor returns `Result` (`fallible #false` names a
    /// crate whose `new()` returns the device directly).
    fallible: bool,
    /// Whether the bus endpoint itself is the device (`rmt_tx`/`rmt_rx`).
    passthrough: bool,
    span: Range<usize>,
}

struct MapDecl {
    name: String,
    entries: Vec<(String, MapValue)>,
    span: Range<usize>,
}

enum MapValue {
    Type(String),
    Expr(String),
}

/// What a `bus "<kind>"` accepts, resolved in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BusBinding {
    /// `bus "none"`: the driver's own pins are its transport.
    Busless,
    /// A device that only needs the bus handle (`uart`).
    Handle,
    /// A per-device address (`i2c`).
    Address,
    /// A per-device clock and mode (`spi`).
    SpiConfig,
    /// One slot from the resource's finite pool (`ledc`, later `pcnt`).
    Pool,
    /// One channel and a direction (`rmt`).
    Rmt,
}


// -------------------------------------------------------------- public model

/// A driver recipe: how to build a driver from one bus, its auxiliary pins and
/// its value slots, with no Rust file of its own.
///
/// The recipe carries data, not code. Each [`DeviceArg`] either maps an ESPF
/// spelling to the Rust expression it emits, or templates a claimed pin, so the
/// generic lowerer never parses a Rust expression to fill a placeholder.
/// The bus modes a driver recipe declares it supports.
///
/// One `runtime "blocking"` / `runtime "async"` line per mode. A recipe with
/// no line is blocking, which is every driver today; a driver that gains an
/// async body declares both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runtimes {
    pub blocking: bool,
    pub asynchronous: bool,
}

impl Runtimes {
    pub const fn blocking() -> Self {
        Self {
            blocking: true,
            asynchronous: false,
        }
    }

    /// Declares `async` and not `blocking`.
    pub fn async_only(self) -> bool {
        self.asynchronous && !self.blocking
    }

    /// Declares `blocking` and not `async`.
    pub fn blocking_only(self) -> bool {
        self.blocking && !self.asynchronous
    }
}

impl Default for Runtimes {
    fn default() -> Self {
        Self::blocking()
    }
}

/// The `runtime "async"` block: the type, constructor and feature that replace
/// the blocking ones when the device's bus resolves async.
///
/// The type and constructor are a pair: half a block is a load error, and a
/// block is only legal beside `runtime "async"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncMode {
    /// The field's Rust type on an async bus.
    pub ty: Option<String>,
    /// The Rust path of the async constructor.
    pub new: Option<String>,
    /// The `espforge-drivers` feature the async type needs, when it differs
    /// from the recipe's own (`ssd1306-async`).
    pub feature: Option<String>,
    /// The endpoint type the async constructor takes, for a deferred factory.
    pub endpoint: Option<String>,
    /// The `then` steps the async constructor's device runs, in order.
    pub steps: Vec<Step>,
    /// Whether the async constructor is an `async fn` that must be awaited.
    ///
    /// `runtime "async" { awaits #false }` names a crate whose `new()` is a
    /// plain `fn` even on the async path (most sensor crates); the deferred
    /// factory then calls it without `.await`.
    pub awaits: bool,
}

impl Default for AsyncMode {
    fn default() -> Self {
        Self {
            ty: None,
            new: None,
            feature: None,
            endpoint: None,
            steps: Vec::new(),
            // A driver with no async block never calls an async constructor,
            // so `true` is the value that changes nothing.
            awaits: true,
        }
    }
}

/// Which way a `bus "rmt"` driver moves pulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtBusDirection {
    Tx,
    Rx,
}

impl RmtBusDirection {
    /// The schema spelling (`tx`/`rx`).
    pub fn word(self) -> &'static str {
        match self {
            RmtBusDirection::Tx => "tx",
            RmtBusDirection::Rx => "rx",
        }
    }
}

/// The idle output level of an RMT bus driver's channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RmtBusIdle {
    Low,
    High,
}

/// The `bus "rmt"` block of a driver manifest.
///
/// RMT is not one of the address/chip-select buses: a driver states the
/// direction its channel moves, and the element synthesizes only `pin` and
/// `channel`. Timings are facts of the driver, not project attributes, so the
/// block is the one place they can be declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmtBusConfig {
    /// Required: a driver that does not say TX or RX cannot allocate a channel.
    pub direction: RmtBusDirection,
    /// The channel divider, 1..=255.
    pub clk_divider: u8,
    /// TX only: the level the line idles at.
    pub idle_level: RmtBusIdle,
    /// TX only: carrier modulation frequency, when the driver needs one.
    pub carrier_hz: Option<u32>,
    /// Carrier duty cycle percentage, 1..=100; ignored without `carrier_hz`.
    pub duty: u8,
}

impl Default for RmtBusConfig {
    fn default() -> Self {
        Self {
            direction: RmtBusDirection::Tx,
            clk_divider: 1,
            idle_level: RmtBusIdle::Low,
            carrier_hz: None,
            duty: 50,
        }
    }
}

/// The `bus "ledc"` block of a driver manifest: a pooled bus binding.
///
/// A pool bus has no address or chip select. The device allocates one slot from
/// the peripheral's published pool (`channel`), claims the pool's pin when it
/// publishes one, and records the connection values the manifest names (`duty`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolBus {
    /// The resource slot the device allocates (`channel`).
    pub slot: String,
    /// The pin attribute the device claims (`pin`), when the pool has one.
    ///
    /// A class whose slot is not wired (`pcnt`'s counter units) publishes no
    /// pin: its driver declares the lines it reads through ordinary `pin`
    /// arguments, and lowering allocates the slot alone.
    pub pin: Option<String>,
    /// The direction the pool's pin is claimed with.
    pub pin_direction: PinDirection,
    /// The attributes the binding records as its own values (`duty`).
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverRecipe {
    /// The bus kind the device binds to: `i2c`, `spi`, `uart` or `rmt`.
    ///
    /// The element carries a `bus="$<peripheral id>"` attribute; this word is
    /// the peripheral tag that reference must name, so a display on an SPI bus
    /// is refused at lowering instead of failing in `rustc`.
    pub bus: String,
    /// The channel settings a `bus "rmt"` driver declared, `None` on every
    /// other bus kind.
    pub rmt: Option<RmtBusConfig>,
    /// The pooled binding a `bus "ledc"` driver declared, `None` on every
    /// other bus kind.
    pub pool: Option<PoolBus>,
    /// The `espforge-drivers` feature the generated project names.
    pub feature: String,
    /// The kind word the diagnostics use ("display").
    pub kind: String,
    /// The field's Rust type, with `{slot}` placeholders for `arg` values.
    pub ty: String,
    /// The Rust path of the constructor, called with the bus and every `arg`
    /// in declared order.
    pub new: String,
    /// Whether the constructor returns a `Result`.
    ///
    /// `codegen { fallible #false }` names a crate whose `new()` returns the
    /// device directly, so the generated call maps no error. A recipe that
    /// omits the line is fallible.
    pub fallible: bool,
    /// Crates the generated project must name because of this driver
    /// (`embedded-graphics`).
    pub deps: Vec<String>,
    /// The constructor's arguments after the bus, in the order the manifest
    /// wrote them.
    ///
    /// One list holds the address, the slots and the fixed expressions, so
    /// nothing downstream has to insert an argument at a remembered index.
    pub args: Vec<CtorArg>,
    /// The `then` steps the blocking constructor's device runs, in order.
    ///
    /// Empty for every recipe that is one call, which is nearly all of them.
    pub steps: Vec<Step>,
    /// The bus modes the driver supports (`runtime "blocking"`).
    pub runtimes: Runtimes,
    /// The async half of the recipe (`runtime "async" { .. }`).
    pub async_mode: AsyncMode,
    /// The bus endpoint type the blocking constructor takes. Needed only to
    /// name the field of a deferred device's factory.
    pub endpoint: Option<String>,
    /// Whether the device's `mode`/`frequency` attributes are its own transfer
    /// configuration, applied before each transaction.
    pub spi_config: bool,
    /// The chip-select polarity the part needs.
    pub cs_polarity: CsPolarity,
    /// What the device needs of the I2C address it declares itself.
    ///
    /// `None` for a device on a non-I2C bus; `Any` when the project's `.espf`
    /// chooses the address; `Fixed` when the part answers at one address only.
    pub address: AddressNeed,
    /// The address used when the spec omits `address=` (v2 `bus` default).
    pub address_default: Option<u8>,
    /// The inclusive range the address must fall in (v2 `bus` allowed).
    pub address_allowed: Option<(u8, u8)>,
    /// `map "address"`: the crate's own value for each address the bus
    /// allows, keyed by byte. `None` passes the address as a number.
    pub address_map: Option<Vec<(u8, String)>>,
    /// The companion drivers this one composes (`compose "<tag>" { .. }`).
    ///
    /// A composite is a driver plus its sub-chips: the parent's own device and
    /// one device per part, all on the parent's bus. Empty for every driver
    /// that is one part.
    pub parts: Vec<RecipePart>,
    /// The crates this transport's codegen needs, with the driver's own
    /// `dependency` blocks amended by the transport's.
    ///
    /// Empty for every single-transport manifest, where
    /// [`crate::Element::dependencies`] is the whole list. A multi-transport driver
    /// fills it per transport so only the selected transport's Cargo features
    /// are emitted.
    pub dependencies: Vec<Dependency>,
    /// One recipe per bus kind, for a multi-transport `driver`.
    ///
    /// Empty for a single-transport element, which this recipe alone
    /// describes. When non-empty every transport is present, including this
    /// recipe's own, and lowering selects one by the `bus=` reference's kind
    /// (or by its absence, for a `bus "none"` variant).
    pub transports: Vec<DriverRecipe>,
    /// Whether the bus endpoint itself is the device (`<rmt_tx>`, `<rmt_rx>`):
    /// no wrapper constructor runs and no driver crate is needed.
    pub passthrough: bool,
    /// Span of the `driver` node in the schema text.
    pub span: Range<usize>,
}

/// One `compose` block of a [`DriverRecipe`]: a companion driver on the
/// composite's bus, with its attributes filled from the composite's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipePart {
    /// The tag of the driver being composed.
    pub tag: String,
    /// The part's attributes, each filled from the composite or a literal.
    pub attrs: Vec<PartAttr>,
    /// Span of the `compose` node in the schema text.
    pub span: Range<usize>,
}

/// One `attr "<name>" from=".."` / `value=".."` line of a `compose` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartAttr {
    /// The part's attribute this fills (`cs`, `irq`, `address`).
    pub name: String,
    /// Where the value comes from.
    pub source: PartSource,
    /// Span of the `attr` node in the schema text.
    pub span: Range<usize>,
}

/// Where one composed attribute's value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartSource {
    /// `from="touch_cs"`: one of the composite's own attributes.
    From(String),
    /// `value="0x48"`: a literal the spec does not write.
    Value(String),
}

/// One positional argument of a driver's constructor, after the bus.
///
/// Position is the manifest's: boot, deferred and async emission all read this
/// list and pass its entries in order, so no feature needs to know where the
/// address or a fixed value sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtorArg {
    /// `{bus_device}`/`{spi_device}`: the bus endpoint as its own argument.
    ///
    /// It keeps the position the manifest wrote it in, so a crate that takes
    /// the bus after another argument (`Sen6x::new(&mut timer, i2c)`) needs no
    /// glue crate either.
    Bus,
    /// `{address}`: the element's I2C address, passed as a number.
    Address,
    /// `{name}`: a slot filled by an attribute's spelling or a claimed pin.
    Slot(DeviceArg),
    /// A fixed Rust expression the manifest writes verbatim
    /// (`ads111x::Ads111xConfig::default()`).
    ///
    /// It may carry `{bus_device}`, `{spi_device}` and `{address}`: a driver
    /// that takes a wrapper around the bus
    /// (`I2CExpander::new({bus_device}, {address})`) is still manifest-only.
    Fixed {
        /// The expression, as Rust tokens.
        text: String,
        /// Span of the constructor that carries it.
        span: Range<usize>,
    },
}

impl CtorArg {
    /// The slot this argument fills, for an argument that has one.
    pub fn slot(&self) -> Option<&DeviceArg> {
        match self {
            CtorArg::Slot(arg) => Some(arg),
            CtorArg::Bus | CtorArg::Address | CtorArg::Fixed { .. } => None,
        }
    }

    /// What this argument contributes, for comparing two constructors: a slot
    /// name or a fixed expression. The bus and the address are supplied by the
    /// element, not a per-mode choice.
    pub(crate) fn shape(&self) -> Option<(Option<&str>, Option<&str>)> {
        match self {
            CtorArg::Bus | CtorArg::Address => None,
            CtorArg::Slot(arg) => Some((Some(arg.name.as_str()), None)),
            CtorArg::Fixed { text, .. } => Some((None, Some(text.as_str()))),
        }
    }
}

/// One `then { call ".." }` step: a method call the device runs after its
/// constructor returns.
///
/// A step names no receiver: the generated code calls it on the value it just
/// built, so a manifest can order calls but cannot reach any other object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The call as the manifest wrote it, holes as `{name}` (`init({delay})`).
    pub text: String,
    /// Whether the call is awaited. Always `#false` on a blocking runtime.
    pub awaits: bool,
    /// Whether the call's return value replaces the device (`rebind #true`).
    ///
    /// A typestate `init(self) -> Result<Ready, E>` hands back the value the
    /// `Devices` field stores; without this the step's return value is lost.
    pub rebind: bool,
    /// Whether the call returns a `Result` (`fallible #false`).
    ///
    /// `#false` names a setup method that returns `()` or `&mut Self`, so
    /// emission must not map an error that does not exist.
    pub fallible: bool,
    /// Span of the `then` node in the schema text.
    pub span: Range<usize>,
}

impl Step {
    /// The step as a parsed method call on the device placeholder.
    ///
    /// Lowering splices the argument holes and leaves the receiver for
    /// emission, which knows the local the device was built into.
    pub fn call(&self) -> Result<RustExpr, String> {
        syntax::step_call(&self.text).map_err(|(message, _)| message)
    }
}

/// One `arg` of a [`DriverRecipe`]: a slot the constructor takes, either a
/// value mapped from the attribute's spelling or a claimed auxiliary pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceArg {
    /// The element attribute this slot reads.
    pub name: String,
    /// `Some` for a `map` slot: the ESPF spelling to the Rust expression it
    /// emits. Every value the attribute allows has an entry.
    pub map: Option<Vec<(String, String)>>,
    /// `Some` for a `pin` slot: the Rust expression with `{n}` where the pin
    /// number goes.
    pub pin: Option<String>,
    /// The direction the referenced `<gpio>` must declare (pin slots).
    pub direction: PinDirection,
    /// Whether the line is open-drain (`direction="open_drain"`): the wrapper
    /// releases for high instead of driving it, and the claimed use is
    /// bidirectional either way.
    pub open_drain: bool,
    /// The output level a pin slot starts at (`Low`/`High`), for a deferred
    /// factory that must build the line after boot.
    pub level: Option<&'static str>,
    /// The input pull resistor a pin slot uses (`None`/`Up`/`Down`).
    pub pull: Option<&'static str>,
    /// Span of the `arg` node in the schema text.
    pub span: Range<usize>,
}

/// What a device needs of the I2C address of the component it binds.
///
/// The address itself always lives on the device: this says only
/// whether the device needs one, and whether the part fixes its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressNeed {
    /// The device does not need an address (an SPI device).
    None,
    /// Any usable address; the project's `.espf` decides (a display).
    Any,
    /// The part's own fixed address; a device declaring another is a
    /// wiring error.
    Fixed(u8),
}

/// The usable 7-bit I2C addresses: the specification reserves `0x00..=0x07`
/// (general call, CBUS) and `0x78..=0x7F` (10-bit prefixes, reserved).
pub const USABLE_I2C_ADDRESSES: std::ops::RangeInclusive<u8> = 0x08..=0x77;

