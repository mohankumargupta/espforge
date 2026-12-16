//! Catalogue templates and binding contracts: data the schema parses and
//! emission reads.
//!
//! Nothing here is Rust syntax: every template is text with `{holes}`, filled
//! by emission.

use espforge_diagnostics::DiagCode;

/// What a device binding to a class has to do that its `codegen` block cannot
/// say.
///
/// The binding's attributes stay in `codegen { device { .. } }`: one list of
/// holes, one source of truth. This block answers the questions that are about
/// the *bus* rather than about a hole — which connection value makes two
/// devices distinct, whether the bus takes one peer, and whether a driver's
/// mode follows the project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindingContract {
    /// How the device is attached.
    pub style: BindingStyle,
    /// The value that makes two devices on one bus distinct (`i2c` address).
    pub unique_param: Option<UniqueParam>,
    /// Whether the bus accepts at most one device (`uart`).
    pub single_peer: bool,
    /// Whether the driver must support the project's runtime, not the bus's.
    ///
    /// `espforge-runtime` compiles one flavour of some ports per build, so the
    /// driver's own mode decides rather than the other devices on the bus.
    pub match_project_runtime: bool,
    /// Whether the device's mode applies to the whole block it binds to.
    pub whole_block_mode: bool,
}

/// How a device is bound to a class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BindingStyle {
    /// No connection value: the device only needs the bus handle (`uart`).
    #[default]
    None,
    /// A per-device address (`i2c`).
    Address,
    /// A per-device clock and mode (`spi`).
    SpiConfig,
    /// One slot from the resource's finite pool (`ledc`).
    Pool,
    /// One channel and a direction (`rmt`).
    Rmt,
}

/// The binding value that makes two devices on one bus distinct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueParam {
    /// The binding value's name (`address`).
    pub name: String,
    /// The diagnostic a duplicate reports.
    pub code: DiagCode,
    /// The noun the diagnostic uses (`I2C address`).
    pub noun: String,
}

/// A class's emission templates, one block per driver mode.
///
/// The templates are Rust with `{holes}`: `{{`/`}}` are literal braces, and a
/// hole is filled from the resource the element lowered (`{pin:sda}`,
/// `{param:frequency}`, `{handle}`) or from the binding a device holds
/// (`{bind:cs}`). A template whose holes cannot all be filled is not used:
/// that is how a full-duplex SPI bus is chosen only when `miso` is wired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Codegen {
    /// One block per driver mode; emission picks the project's.
    pub runtimes: Vec<CodegenRuntime>,
    /// The values a bound device's `{bind:..}` holes may name.
    pub device: Vec<DeviceValue>,
}

/// One mode's templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenRuntime {
    /// Which driver mode this block emits.
    pub mode: CodegenMode,
    /// Bus constructions, most specific first: the first whose holes all
    /// resolve wins (a full-duplex SPI bus names `{pin:miso}`, the write-only
    /// spelling does not).
    pub constructors: Vec<String>,
    /// The `static` storage statement the constructor borrows, if any.
    pub storage: Option<String>,
    /// A module-scope statement shared by every bus of this class, emitted
    /// once per project: the controller block a pooled class's buses take
    /// their slots from (`static __LEDC_STORAGE: …`).
    pub shared_storage: Option<String>,
    /// The statement `Devices::new` runs once per project before the first bus
    /// of this class: it moves `{peripheral}` into the shared block and binds
    /// the local the constructors name.
    pub shared_prelude: Option<String>,
    /// The endpoint expressions a bound device may receive, in order.
    ///
    /// A selector (`when="direction" value="tx"`) limits a template to one
    /// binding value, and the first template whose selector and holes match is
    /// emitted. A template with a missing hole falls through to the next.
    pub endpoints: Vec<EndpointTemplate>,
    /// The raw handle's type, for a bus no device binds.
    ///
    /// Both this and [`Self::raw`] are declared or both are absent: a class
    /// whose block is a bucket of unconfigured slots (`ledc`, and later `pcnt`)
    /// exposes no meaningful unbound handle.
    pub raw_type: Option<String>,
    /// The raw handle's value expression.
    pub raw: Option<String>,
}

/// Which driver mode a codegen block emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodegenMode {
    Blocking,
    Async,
}

/// One endpoint template, optionally selected by a binding value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointTemplate {
    /// `(binding value name, expected text)` when the template applies only to
    /// one binding; `None` applies to every binding.
    pub when: Option<(String, String)>,
    /// The Rust expression, with `{holes}`.
    pub template: String,
}

impl CodegenRuntime {
    /// Every template this block carries, constructors first.
    pub fn templates(&self) -> Vec<&str> {
        let mut templates: Vec<&str> = self.constructors.iter().map(String::as_str).collect();
        templates.extend(self.storage.as_deref());
        templates.extend(self.shared_storage.as_deref());
        templates.extend(self.shared_prelude.as_deref());
        templates.extend(
            self.endpoints
                .iter()
                .map(|endpoint| endpoint.template.as_str()),
        );
        templates.extend(self.raw_type.as_deref());
        templates.extend(self.raw.as_deref());
        templates
    }
}

impl CodegenMode {
    /// The schema spelling (`blocking`, `async`).
    pub fn word(self) -> &'static str {
        match self {
            CodegenMode::Blocking => "blocking",
            CodegenMode::Async => "async",
        }
    }
}

/// Which `codegen { device { .. } }` line declared a [`DeviceValue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceValueKind {
    /// `slot "<name>"`: a finite-pool allocation.
    Slot,
    /// `param "<name>"`: a value the binding records.
    Param,
    /// `pin "<name>"`: a line the binding claims.
    Pin,
    /// `text "<name>"`: a literal the binding names.
    Text,
    /// `flag "<name>"`: a boolean the binding names.
    Flag,
}

/// One value a bound device's template may name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceValue {
    /// The binding key the template names (`cs`, `spi_khz`).
    pub name: String,
    /// How the value is bound, so a pooled bus can be reconstructed from it.
    pub kind: DeviceValueKind,
    /// The resource value the binding omits the key for (`frequency`).
    pub from: Option<String>,
    /// The direction a `pin` value is claimed with; `None` means output.
    pub direction: Option<PinDirection>,
    /// Allowed tokens for a `text` value; empty for free text.
    pub choices: Vec<String>,
}

/// Which way a v2 manifest's pin line is driven.
///
/// A [`Direction`](espforge_ir::model::Direction) is what a pin *device* recipe
/// declares: an LED is an output and a button an input, and the runtime type
/// owns no switching method. A bus device's pin slot can also name a line the
/// driver switches between the two, so it needs one value more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDirection {
    Input,
    Output,
    /// A line the driver drives and reads (`espforge_runtime::Bidirectional`).
    Bidirectional,
    /// A line the driver only ever pulls low or releases, letting an external
    /// pull-up supply the high level (`tm1637`, `dht11`/`dht22`, 1-Wire).
    ///
    /// A claimed `open_drain` line is a bidirectional one: the driver both
    /// drives and reads it, and the difference from [`Self::Bidirectional`] is
    /// which wrapper the constructor receives.
    OpenDrain,
}

impl PinDirection {
    /// The ESPF spelling, as written in `direction=".."`.
    pub fn as_str(self) -> &'static str {
        match self {
            PinDirection::Input => "input",
            PinDirection::Output => "output",
            PinDirection::Bidirectional => "bidirectional",
            PinDirection::OpenDrain => "open_drain",
        }
    }
}
