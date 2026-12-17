//! The `peripheral` catalog: one on-chip block, declared as data.
//!
//! A `peripheral "<tag>"` block adds the lowering facts an `element "<tag>"`
//! block cannot carry: which ids the tag accepts, which chip table bounds
//! them, how the esp-hal peripheral name is derived, which attributes claim
//! pins, and which attributes become the resource's values. The `element`
//! block stays the single source of truth for the attribute list itself; this
//! block is checked against it at load.
//!
//! The block is data, not code: no branch, no arithmetic, no Rust. Emission
//! reads the [`PeripheralDecl`] a lowering stored on the resource, so a new
//! class costs one catalog entry instead of a variant and a `match` arm in
//! every consumer.
//!
//! ```kdl
//! peripheral "i2c" {
//!     format_version 2
//!     provides "i2c"
//!     kind "singleton"
//!     exclusive #true
//!     ids "i2c" family="0..=2" instances="i2c"
//!     peripheral from="id"
//!     pin "sda" attr="sda" usage="bidirectional"
//!     param "frequency" attr="frequency" kind="khz"
//!     diagnostics invalid_id="E0504" invalid_pin="E0505" invalid_frequency="E0506" noun="I2C controller"
//!     binding {
//!         style "address"
//!         unique_param "address" code="E0708" noun="I2C address"
//!     }
//! }
//! ```

use std::ops::Range;

use espforge_diagnostics::DiagCode;

use crate::catalogue::{BindingContract, Codegen};
use crate::{AttrDef, Dependency, Example};

mod attach;
mod codegen;
mod parse;
#[cfg(test)]
mod tests;

pub(crate) use attach::attach;
pub(crate) use parse::parse_peripheral;

/// One peripheral block, attached to its `element` after every source is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralDecl {
    /// The schema tag this block describes (`i2c`).
    pub tag: String,
    /// The capability a driver binds to (`i2c`).
    pub provides: String,
    /// The element fields an external package may declare inline. A bundled
    /// catalogue block leaves these empty because its `element` block lives
    /// in `espf.schema.kdl`; a user package may put both in one block.
    pub summary: Option<String>,
    pub description: Option<String>,
    pub attrs: Vec<AttrDef>,
    pub examples: Vec<Example>,
    pub see_also: Vec<String>,
    pub dependencies: Vec<Dependency>,
    /// How many silicon instances the class has and who hands them out.
    pub kind: PeripheralKind,
    /// Whether an element claims the esp-hal peripheral name for itself.
    ///
    /// A `singleton` claims it; a `pool` does not, because several elements
    /// share one block (`<ledc>` timers). Declared rather than derived from
    /// `kind`: the two facts coincide today, but `kind` is about slot
    /// allocation and this is about ownership.
    pub exclusive: bool,
    /// The ids the tag accepts.
    pub ids: IdRule,
    /// How the esp-hal peripheral name is derived from the element.
    pub peripheral: PeripheralName,
    /// The pins the class claims, in catalogue order.
    pub pins: Vec<PeripheralPin>,
    /// The values the class records on its resource, in catalogue order.
    pub params: Vec<PeripheralParam>,
    /// The finite pools the class hands out, in catalogue order.
    ///
    /// A `pool` class declares at least one; a `singleton` class normally
    /// declares none.
    pub slots: Vec<PeripheralSlot>,
    /// How the class emits its bus and handles, when it declares templates.
    pub codegen: Option<Codegen>,
    /// The `soc_has_<gate>` symbol the class needs, without its prefix.
    ///
    /// `ledc` writes `ledc`, which is read as `soc_has_ledc`. A name that
    /// already carries the prefix is refused rather than stripped, so the
    /// catalogue cannot be written two ways.
    pub chip_gate: Option<String>,
    /// The `espforge-runtime` feature a project needs when it lowers `tag`.
    pub runtime_feature: Option<String>,
    /// What a device binding to this class must do that `codegen` cannot say.
    pub binding: BindingContract,
    /// The `DiagCode` for an id the class refuses.
    pub invalid_id: DiagCode,
    /// The `DiagCode` for a pin the class refuses.
    pub invalid_pin: DiagCode,
    /// The `DiagCode` for a frequency the class refuses.
    pub invalid_frequency: DiagCode,
    /// The code a chip-gate refusal reports (`E0530` for RMT), when it differs
    /// from the generic `E0522`.
    pub unsupported: Option<DiagCode>,
    /// The noun a missing chip table names (`RMT channel`).
    pub table_noun: Option<String>,
    /// The noun the instance-limit diagnostic uses (`I2C controller`).
    pub noun: String,
    /// The manifest label this block came from, when it was composed from a
    /// project file. A synthesized element inherits it, so the lockfile names
    /// the same source as a driver element does.
    pub source: Option<String>,
    /// Span of the `peripheral` node in the catalogue text.
    pub span: Range<usize>,
}

/// Which engine shape a class has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeripheralKind {
    /// One silicon block with a fixed set of pins (`i2c`, `spi`, `uart`).
    Singleton,
    /// One silicon block owning `N` finite slots (`rmt`, `ledc`).
    Pool,
}

/// The ids one tag accepts.
///
/// Exactly one of `family` and `fixed` is written. A family numbers the ids
/// (`i2c0`..`i2c2`) and, when `instances` names a chip table, the chip bounds
/// how many of them exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdRule {
    /// The id prefix (`i2c`, `spi`).
    pub prefix: String,
    /// The instance numbers the family defines, inclusive.
    pub family: Option<(u8, u8)>,
    /// The single id the tag accepts (`rmt0`).
    pub fixed: Option<String>,
    /// The chip capability that bounds the family (`i2c`, `spi`, `uart`).
    pub instances: Option<String>,
    /// Whether any identifier is legal (`ledc` names a timer, not a fixed
    /// instance). The class's chip gate still applies, and its slots bound what
    /// can be built.
    pub any: bool,
    /// How an id the chip's instance table does not offer is reported.
    pub limit: IdLimit,
}

/// How an id outside the chip's instance table is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdLimit {
    /// Name the chip and how many blocks it has
    /// (`esp32c3 has 1 I2C controller, so use i2c0`).
    Chip,
    /// List only the ids the chip offers (`the id must be spi2`).
    Offered,
}

/// How the esp-hal peripheral name is derived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralName {
    /// The upper-cased id (`i2c0` -> `I2C0`).
    Id,
    /// The `attr` when written, the upper-cased id otherwise.
    Attr(String),
    /// A name the element does not choose (`RMT`).
    Fixed(String),
}

/// One pin the class claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralPin {
    /// The resource key and codegen hole (`sda`).
    pub name: String,
    /// The element attribute carrying the GPIO number (`sda`).
    pub attr: String,
    /// How the line is used, which the chip's pin table checks.
    pub usage: PinUsage,
    /// Whether an omitted pin is legal (`miso`, `cs`).
    pub optional: bool,
}

/// The use a declared pin is claimed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinUsage {
    /// A line the class drives and reads (`sda`, `scl`, `sclk`).
    Bidirectional,
    /// A line the class uses without a direction rule (`tx`, `cs`).
    Unspecified,
}

/// One value the class records on its resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralParam {
    /// The resource key and codegen hole (`frequency`).
    pub name: String,
    /// The element attribute carrying the value (`frequency`).
    pub attr: String,
    /// How the value is coerced.
    pub kind: ParamKind,
    /// The value when the attribute is absent, in the class's own unit.
    pub default: Option<u32>,
    /// A chip-derived default (`rmt_base_khz`), resolved by lowering when the
    /// attribute is absent.
    pub default_from: Option<String>,
    /// The diagnostic an invalid value reports, when the class has its own
    /// (`mode` is not a pin). The schema's `range`/`choices` name the values
    /// the message lists.
    pub code: Option<DiagCode>,
}

/// One finite pool a `pool` class hands out (`ledc`'s timers and channels).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralSlot {
    /// The slot's binding name (`channel`) and the codegen hole suffix.
    pub name: String,
    /// The capability these slots serve (`pwm`).
    pub capability: String,
    /// The chip table the slot numbers come from (`ledc_channels`).
    pub table: String,
    /// Whether the element itself claims one slot (`<ledc>` claims a timer).
    pub unit: bool,
}

/// How a declared parameter is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A frequency in kHz (`100kHz`, `40MHz`).
    Khz,
    /// A frequency in hertz (`50Hz`, `24kHz`), kept in Hz for PWM periods.
    Hz,
    /// A plain number (`mode`, `baud`).
    Number,
    /// A duty resolution written as `8bit`, kept as the bit count.
    Bits,
}

impl PeripheralKind {
    /// The schema spelling (`singleton`/`pool`).
    pub fn word(self) -> &'static str {
        match self {
            PeripheralKind::Singleton => "singleton",
            PeripheralKind::Pool => "pool",
        }
    }
}

impl IdRule {
    /// Every id the family defines, in order.
    pub fn family_ids(&self) -> Vec<String> {
        match self.family {
            Some((first, last)) => (first..=last)
                .map(|instance| format!("{}{instance}", self.prefix))
                .collect(),
            None => Vec::new(),
        }
    }
}

