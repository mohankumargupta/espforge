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

/// The chip slot tables a `slot` may name.
///
/// The parser is where the name is validated, so the list lives here. The
/// numbers behind each table come from `chips.kdl`, projected by
/// `espforge-elements/src/chips.rs`; that crate asserts this list and its own are
/// identical (`the_slot_tables_match_the_schema`).
pub const SLOT_TABLES: &[&str] = &["ledc_timers", "ledc_channels", "pcnt_units"];

use std::ops::Range;

use espforge_diagnostics::{DiagCode, codes};

use super::*;

/// One peripheral block, attached to its `element` after every source is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralDecl {
    /// The schema tag this block describes (`i2c`).
    pub tag: String,
    /// The capability a driver binds to (`i2c`).
    pub provides: String,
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
    /// The noun the instance-limit diagnostic uses (`I2C controller`).
    pub noun: String,
    /// Span of the `peripheral` node in the catalogue text.
    pub span: Range<usize>,
}

/// What a device binding to this class has to do that its `codegen` block
/// cannot say.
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
    /// The endpoint expression a bound device receives.
    pub endpoint: String,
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

impl CodegenRuntime {
    /// Every template this block carries, constructors first.
    pub fn templates(&self) -> Vec<&str> {
        let mut templates: Vec<&str> = self.constructors.iter().map(String::as_str).collect();
        templates.extend(self.storage.as_deref());
        templates.extend(self.shared_storage.as_deref());
        templates.extend(self.shared_prelude.as_deref());
        templates.push(&self.endpoint);
        templates.extend(self.raw_type.as_deref());
        templates.extend(self.raw.as_deref());
        templates
    }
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

/// Parse one top-level `peripheral` node into `schema`.
///
/// The declaration is checked against its `element` block once every source is
/// read ([`attach`]), because a composed schema may declare the element in an
/// earlier file than the catalogue.
pub(crate) fn parse_peripheral(node: &KdlNode, schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "peripheral has no tag",
            "write `peripheral \"i2c\" { .. }`",
        ));
        return;
    }
    let (tag, _) = names.remove(0);

    let mut format_version = None;
    let mut provides = None;
    let mut kind = None;
    let mut exclusive = None;
    let mut chip_gate = None;
    let mut runtime_feature = None;
    let mut binding = None;
    let mut ids = None;
    let mut peripheral = None;
    let mut pins: Vec<PeripheralPin> = Vec::new();
    let mut params: Vec<PeripheralParam> = Vec::new();
    let mut slots: Vec<PeripheralSlot> = Vec::new();
    let mut codegen = None;
    let mut invalid_id = None;
    let mut invalid_pin = None;
    let mut invalid_frequency = None;
    let mut noun = None;

    for child in children(node) {
        match child.name().value() {
            "format_version" => match child
                .entries()
                .iter()
                .find(|entry| entry.name().is_none())
                .and_then(|entry| {
                    entry
                        .value()
                        .as_integer()
                        .or_else(|| entry.value().as_string().and_then(|s| s.parse().ok()))
                }) {
                Some(2) => format_version = Some(2),
                _ => errors.push(err(
                    node_range(child),
                    "`format_version` must be 2",
                    "a peripheral declares `format_version 2`",
                )),
            },
            "provides" => {
                let value = positional_strings(child, errors).into_iter().next();
                match value {
                    Some((value, _)) if is_interface_name(&value) => provides = Some(value),
                    Some((value, value_span)) => errors.push(err(
                        value_span,
                        format!("`{value}` is not an interface name"),
                        "lowercase letters, digits and `_`",
                    )),
                    None => errors.push(err(
                        node_range(child),
                        "`provides` takes a string",
                        "write `provides \"i2c\"`",
                    )),
                }
            }
            "kind" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "singleton" => kind = Some(PeripheralKind::Singleton),
                    "pool" => kind = Some(PeripheralKind::Pool),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a peripheral kind"),
                        "write `kind \"singleton\"` or `kind \"pool\"`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`kind` takes a string",
                    "write `kind \"singleton\"`",
                )),
            },
            "exclusive" => {
                if exclusive.is_some() {
                    errors.push(err(node_range(child), "`exclusive` given twice", "keep one"));
                } else {
                    exclusive = flag_node(child, errors);
                }
            }
            "chip_gate" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if value.starts_with("soc_has_") || !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a chip gate"),
                            "write the symbol without its `soc_has_` prefix (`ledc`)",
                        ));
                    } else {
                        chip_gate = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`chip_gate` takes the symbol",
                    "write `chip_gate \"ledc\"`",
                )),
            },
            "runtime_feature" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => {
                    if !is_interface_name(&value) {
                        errors.push(err(
                            value_span,
                            format!("`{value}` is not a runtime feature"),
                            "lowercase letters, digits and `_`",
                        ));
                    } else {
                        runtime_feature = Some(value);
                    }
                }
                None => errors.push(err(
                    node_range(child),
                    "`runtime_feature` takes the feature name",
                    "write `runtime_feature \"rmt\"`",
                )),
            },
            "binding" => {
                if binding.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`binding` given twice",
                        "keep one",
                    ));
                } else {
                    binding = parse_binding(child, errors);
                }
            }
            "ids" => {
                if ids.is_some() {
                    errors.push(err(node_range(child), "`ids` given twice", "keep one"));
                } else {
                    ids = parse_ids(child, errors);
                }
            }
            "peripheral" => {
                if peripheral.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`peripheral` given twice",
                        "keep one",
                    ));
                } else {
                    peripheral = parse_peripheral_name(child, errors);
                }
            }
            "pin" => {
                if let Some((pin, pin_span)) = parse_pin(child, errors) {
                    if pins.iter().any(|known| known.name == pin.name) {
                        errors.push(err(
                            pin_span,
                            format!("duplicate `pin` `{}`", pin.name),
                            "each pin is declared once",
                        ));
                    } else {
                        pins.push(pin);
                    }
                }
            }
            "param" => {
                if let Some((param, param_span)) = parse_param(child, errors) {
                    if params.iter().any(|known| known.name == param.name) {
                        errors.push(err(
                            param_span,
                            format!("duplicate `param` `{}`", param.name),
                            "each parameter is declared once",
                        ));
                    } else {
                        params.push(param);
                    }
                }
            }
            "slot" => {
                if let Some((slot, slot_span)) = parse_slot(child, errors) {
                    if slots.iter().any(|known| known.name == slot.name) {
                        errors.push(err(
                            slot_span,
                            format!("duplicate `slot` `{}`", slot.name),
                            "each pool is declared once",
                        ));
                    } else {
                        slots.push(slot);
                    }
                }
            }
            "codegen" => {
                if codegen.is_some() {
                    errors.push(err(
                        node_range(child),
                        "`codegen` given twice",
                        "keep one",
                    ));
                } else {
                    codegen = parse_codegen(child, errors);
                }
            }
            "diagnostics" => {
                invalid_id = code_prop(child, "invalid_id", errors);
                invalid_pin = code_prop(child, "invalid_pin", errors);
                invalid_frequency = code_prop(child, "invalid_frequency", errors);
                noun = prop(child, "noun", errors).map(|(value, _)| value);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in peripheral `{tag}`"),
                "expected format_version, provides, kind, exclusive, chip_gate, runtime_feature, ids, peripheral, pin, param, slot, codegen, binding or diagnostics",
            )),
        }
    }

    if format_version.is_none() {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `format_version`"),
            "write `format_version 2`",
        ));
    }
    let Some(exclusive) = exclusive else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `exclusive`"),
            "write `exclusive #true` or `exclusive #false`",
        ));
        return;
    };
    let Some(ids) = ids else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `ids`"),
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return;
    };
    let Some(peripheral) = peripheral else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `peripheral`"),
            "write `peripheral from=\"id\"`",
        ));
        return;
    };
    let Some(invalid_id) = invalid_id else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_id` code"),
            "name the diagnostic an invalid id reports",
        ));
        return;
    };
    let Some(invalid_pin) = invalid_pin else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_pin` code"),
            "name the diagnostic an invalid pin reports",
        ));
        return;
    };
    let Some(invalid_frequency) = invalid_frequency else {
        errors.push(err(
            span.clone(),
            format!("peripheral `{tag}` has no `invalid_frequency` code"),
            "name the diagnostic an invalid frequency reports",
        ));
        return;
    };

    if let Some(codegen) = &codegen {
        validate_codegen(codegen, &pins, &params, span.clone(), errors);
    }

    schema.peripherals.push(PeripheralDecl {
        tag,
        provides: provides.unwrap_or_default(),
        kind: kind.unwrap_or(PeripheralKind::Singleton),
        ids,
        peripheral,
        pins,
        params,
        slots,
        codegen,
        chip_gate,
        runtime_feature,
        binding: binding.unwrap_or_default(),
        exclusive,
        invalid_id,
        invalid_pin,
        invalid_frequency,
        noun: noun.unwrap_or_default(),
        span,
    });
}

/// One `ids` line.
fn parse_ids(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<IdRule> {
    let span = node_range(node);
    let prefix = positional_strings(node, errors)
        .into_iter()
        .next()
        .map(|(value, _)| value);
    let family =
        prop(node, "family", errors).and_then(|(text, text_span)| match parse_range(&text) {
            Some(range) => Some(range),
            None => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not an id range"),
                    "write `family=\"0..=2\"`",
                ));
                None
            }
        });
    let fixed = prop(node, "fixed", errors).map(|(value, _)| value);
    let instances = prop(node, "instances", errors).map(|(value, _)| value);
    let limit = match prop(node, "limit", errors) {
        None => IdLimit::Chip,
        Some((value, value_span)) => match value.as_str() {
            "chip" => IdLimit::Chip,
            "offered" => IdLimit::Offered,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not an id limit"),
                    "write `limit=\"chip\"` or `limit=\"offered\"`",
                ));
                return None;
            }
        },
    };
    let Some(prefix) = prefix else {
        errors.push(err(
            span,
            "`ids` takes its prefix as a string",
            "write `ids \"i2c\" family=\"0..=2\"`",
        ));
        return None;
    };
    let any = flag_prop(node, "any", errors).unwrap_or(false);
    let chosen = usize::from(family.is_some()) + usize::from(fixed.is_some()) + usize::from(any);
    if chosen != 1 {
        errors.push(err(
            span,
            "`ids` needs exactly one of `family`, `fixed` and `any`",
            "a family numbers its ids; a fixed rule names the one id; `any=#true` accepts a label",
        ));
        return None;
    }
    if let Some(instances) = &instances
        && !matches!(instances.as_str(), "i2c" | "spi" | "uart")
    {
        errors.push(err(
            node_range(node),
            format!("`{instances}` is not a chip instance table"),
            "use `i2c`, `spi` or `uart`",
        ));
        return None;
    }
    Some(IdRule {
        prefix,
        family,
        fixed,
        instances,
        any,
        limit,
    })
}

/// `0..=2` -> `(0, 2)`.
fn parse_range(text: &str) -> Option<(u8, u8)> {
    let (first, last) = text.split_once("..=")?;
    let first: u8 = first.trim().parse().ok()?;
    let last: u8 = last.trim().parse().ok()?;
    (first <= last).then_some((first, last))
}

/// One `peripheral from=...` line.
fn parse_peripheral_name(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<PeripheralName> {
    let span = node_range(node);
    if let Some((name, _)) = prop(node, "fixed", errors) {
        return Some(PeripheralName::Fixed(name));
    }
    match prop(node, "from", errors) {
        Some((value, _)) if value == "id" => Some(PeripheralName::Id),
        Some((value, _)) if value == "attr" => match prop(node, "attr", errors) {
            Some((attr, _)) => Some(PeripheralName::Attr(attr)),
            None => {
                errors.push(err(
                    span,
                    "`from=\"attr\"` needs `attr=\"..\"`",
                    "name the attribute that carries the peripheral name",
                ));
                None
            }
        },
        Some((value, value_span)) => {
            errors.push(err(
                value_span,
                format!("`{value}` is not a peripheral source"),
                "write `from=\"id\"`, `from=\"attr\"` or `fixed=\"RMT\"`",
            ));
            None
        }
        None => {
            errors.push(err(
                span,
                "`peripheral` needs a source",
                "write `peripheral from=\"id\"`",
            ));
            None
        }
    }
}

/// One `pin "<name>"` line.
fn parse_pin(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralPin, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`pin` takes its name",
            "write `pin \"sda\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`pin \"{name}\"` has no `attr`"),
            "name the element attribute that carries its GPIO number",
        ));
        return None;
    };
    let usage = match prop(node, "usage", errors) {
        None => PinUsage::Bidirectional,
        Some((value, value_span)) => match value.as_str() {
            "bidirectional" => PinUsage::Bidirectional,
            "unspecified" => PinUsage::Unspecified,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a pin usage"),
                    "write `usage=\"bidirectional\"` or `usage=\"unspecified\"`",
                ));
                return None;
            }
        },
    };
    let optional = flag_prop(node, "optional", errors).unwrap_or(false);
    Some((
        PeripheralPin {
            name,
            attr,
            usage,
            optional,
        },
        span,
    ))
}

/// One `param "<name>"` line.
fn parse_param(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralParam, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`param` takes its name",
            "write `param \"frequency\"`",
        ));
        return None;
    };
    let Some((attr, _)) = prop(node, "attr", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `attr`"),
            "name the element attribute that carries its value",
        ));
        return None;
    };
    let Some((kind, kind_span)) = prop(node, "kind", errors) else {
        errors.push(err(
            span.clone(),
            format!("`param \"{name}\"` has no `kind`"),
            "write `kind=\"khz\"` or `kind=\"number\"`",
        ));
        return None;
    };
    let kind = match kind.as_str() {
        "khz" => ParamKind::Khz,
        "hz" => ParamKind::Hz,
        "number" => ParamKind::Number,
        "bits" => ParamKind::Bits,
        other => {
            errors.push(err(
                kind_span,
                format!("`{other}` is not a parameter kind"),
                "write `kind=\"khz\"`, `\"hz\"`, `\"number\"` or `\"bits\"`",
            ));
            return None;
        }
    };
    let code = code_prop(node, "code", errors);
    let default = match prop(node, "default", errors) {
        None => None,
        Some((text, text_span)) => match text.parse::<u32>() {
            Ok(value) => Some(value),
            Err(_) => {
                errors.push(err(
                    text_span,
                    format!("`{text}` is not a number"),
                    "write the default as a bare integer",
                ));
                None
            }
        },
    };
    Some((
        PeripheralParam {
            name,
            attr,
            kind,
            default,
            code,
        },
        span,
    ))
}

/// One `slot "<name>" capability=".." table=".."` line.
fn parse_slot(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<(PeripheralSlot, Range<usize>)> {
    let span = node_range(node);
    let Some((name, _)) = positional_strings(node, errors).into_iter().next() else {
        errors.push(err(
            span.clone(),
            "`slot` takes its name",
            "write `slot \"channel\"`",
        ));
        return None;
    };
    let Some((capability, _)) = prop(node, "capability", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `capability`"),
            "name the capability it serves (`pwm`)",
        ));
        return None;
    };
    let Some((table, _)) = prop(node, "table", errors) else {
        errors.push(err(
            span.clone(),
            format!("`slot \"{name}\"` has no `table`"),
            "name the chip table its slot numbers come from",
        ));
        return None;
    };
    if !SLOT_TABLES.contains(&table.as_str()) {
        errors.push(err(
            node_range(node),
            format!("`{table}` is not a chip slot table"),
            format!("use one of: {}", SLOT_TABLES.join(", ")),
        ));
        return None;
    }
    let unit = flag_prop(node, "unit", errors).unwrap_or(false);
    Some((
        PeripheralSlot {
            name,
            capability,
            table,
            unit,
        },
        span,
    ))
}

/// One `binding` block: how a device attaches to this class.
fn parse_binding(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<BindingContract> {
    let span = node_range(node);
    let mut contract = BindingContract::default();
    let mut style = None;

    for child in children(node) {
        match child.name().value() {
            "style" => match positional_strings(child, errors).into_iter().next() {
                Some((value, value_span)) => match value.as_str() {
                    "none" => style = Some(BindingStyle::None),
                    "address" => style = Some(BindingStyle::Address),
                    "spi_config" => style = Some(BindingStyle::SpiConfig),
                    "pool" => style = Some(BindingStyle::Pool),
                    "rmt" => style = Some(BindingStyle::Rmt),
                    other => errors.push(err(
                        value_span,
                        format!("`{other}` is not a binding style"),
                        "write `address`, `spi_config`, `pool`, `rmt` or `none`",
                    )),
                },
                None => errors.push(err(
                    node_range(child),
                    "`style` takes a name",
                    "write `style \"address\"`",
                )),
            },
            "unique_param" => {
                let Some((name, _)) = positional_strings(child, errors).into_iter().next() else {
                    errors.push(err(
                        node_range(child),
                        "`unique_param` takes the value it names",
                        "write `unique_param \"address\" code=\"E0708\"`",
                    ));
                    continue;
                };
                let Some(code) = code_prop(child, "code", errors) else {
                    errors.push(err(
                        node_range(child),
                        format!("`unique_param \"{name}\"` has no `code`"),
                        "name the diagnostic a duplicate reports",
                    ));
                    continue;
                };
                let noun = prop(child, "noun", errors)
                    .map(|(value, _)| value)
                    .unwrap_or_else(|| name.clone());
                contract.unique_param = Some(UniqueParam { name, code, noun });
            }
            "single_peer" => {
                contract.single_peer = flag_node(child, errors).unwrap_or(false);
            }
            "match_project_runtime" => {
                contract.match_project_runtime = flag_node(child, errors).unwrap_or(false);
            }
            "whole_block_mode" => {
                contract.whole_block_mode = flag_node(child, errors).unwrap_or(false);
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `binding`"),
                "expected style, unique_param, single_peer, match_project_runtime or whole_block_mode",
            )),
        }
    }

    let Some(style) = style else {
        errors.push(err(
            span,
            "`binding` has no `style`",
            "write `style \"address\"`",
        ));
        return None;
    };
    contract.style = style;
    Some(contract)
}

/// One `codegen` block: a `runtime` per driver mode and the values a device
/// may name.
fn parse_codegen(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<Codegen> {
    let mut runtimes: Vec<CodegenRuntime> = Vec::new();
    let mut device: Vec<DeviceValue> = Vec::new();

    for child in children(node) {
        match child.name().value() {
            "runtime" => {
                if let Some(runtime) = parse_codegen_runtime(child, errors) {
                    if runtimes.iter().any(|known| known.mode == runtime.mode) {
                        errors.push(err(
                            node_range(child),
                            format!("duplicate `{}` runtime", runtime.mode.word()),
                            "each driver mode has one codegen block",
                        ));
                    } else {
                        runtimes.push(runtime);
                    }
                }
            }
            "device" => {
                for value in children(child) {
                    let kind = value.name().value();
                    if !matches!(kind, "pin" | "param" | "slot" | "text" | "flag") {
                        errors.push(err(
                            node_range(value),
                            format!("unknown node `{kind}` in `device`"),
                            "expected pin, param, slot, text or flag",
                        ));
                        continue;
                    }
                    let Some((name, name_span)) =
                        positional_strings(value, errors).into_iter().next()
                    else {
                        errors.push(err(
                            node_range(value),
                            "`device` value has no name",
                            "write `pin \"cs\"`",
                        ));
                        continue;
                    };
                    let from = prop(value, "from", errors).map(|(from, _)| from);
                    let direction = match prop(value, "direction", errors) {
                        None => None,
                        Some((text, text_span)) => match kind {
                            "pin" => match text.as_str() {
                                "input" => Some(PinDirection::Input),
                                "output" => Some(PinDirection::Output),
                                "bidirectional" => Some(PinDirection::Bidirectional),
                                "open_drain" | "open-drain" => Some(PinDirection::OpenDrain),
                                other => {
                                    errors.push(err(
                                        text_span,
                                        format!("`{other}` is not a pin direction"),
                                        "write `direction=\"input\"` or `direction=\"output\"`",
                                    ));
                                    None
                                }
                            },
                            _ => {
                                errors.push(err(
                                    text_span,
                                    format!("`{name}` is a `{kind}`, so it takes no `direction`"),
                                    "only a `pin` has a direction",
                                ));
                                None
                            }
                        },
                    };
                    if from.is_some() && kind != "param" {
                        errors.push(err(
                            name_span.clone(),
                            format!("`{name}` is a `{kind}`, so it takes no `from`"),
                            "only a `param` falls back to a resource value",
                        ));
                    }
                    if device.iter().any(|known| known.name == name) {
                        errors.push(err(
                            name_span,
                            format!("duplicate `device` value `{name}`"),
                            "each binding value is declared once",
                        ));
                    } else {
                        device.push(DeviceValue {
                            name,
                            kind: match kind {
                                "slot" => DeviceValueKind::Slot,
                                "param" => DeviceValueKind::Param,
                                "pin" => DeviceValueKind::Pin,
                                "text" => DeviceValueKind::Text,
                                _ => DeviceValueKind::Flag,
                            },
                            from,
                            direction,
                        });
                    }
                }
            }
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `codegen`"),
                "expected `runtime` or `device`",
            )),
        }
    }

    if runtimes.is_empty() {
        errors.push(err(
            node_range(node),
            "`codegen` has no `runtime` block",
            "write `runtime \"blocking\" { .. }`",
        ));
        return None;
    }
    Some(Codegen { runtimes, device })
}

/// One `runtime "blocking" { .. }` block.
fn parse_codegen_runtime(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<CodegenRuntime> {
    let span = node_range(node);
    let mode = match positional_strings(node, errors).into_iter().next() {
        Some((value, value_span)) => match value.as_str() {
            "blocking" => CodegenMode::Blocking,
            "async" => CodegenMode::Async,
            other => {
                errors.push(err(
                    value_span,
                    format!("`{other}` is not a driver mode"),
                    "write `runtime \"blocking\"` or `runtime \"async\"`",
                ));
                return None;
            }
        },
        None => {
            errors.push(err(
                span,
                "`runtime` takes its mode",
                "write `runtime \"blocking\" { .. }`",
            ));
            return None;
        }
    };

    let mut constructors: Vec<String> = Vec::new();
    let mut storage = None;
    let mut shared_storage = None;
    let mut shared_prelude = None;
    let mut endpoint = None;
    let mut raw_type = None;
    let mut raw = None;
    for child in children(node) {
        let key = child.name().value();
        let Some((text, text_span)) = positional_strings(child, errors).into_iter().next() else {
            errors.push(err(
                node_range(child),
                format!("`{key}` takes its template as a string"),
                "write it as a raw string: `constructor #\"..\"#`",
            ));
            continue;
        };
        match key {
            // Repeated, most specific first: the first spelling whose holes
            // all resolve is the one emitted.
            "constructor" => constructors.push(text),
            "storage" => set_once(&mut storage, text, key, text_span, errors),
            "shared_storage" => set_once(&mut shared_storage, text, key, text_span, errors),
            "shared_prelude" => set_once(&mut shared_prelude, text, key, text_span, errors),
            "endpoint" => set_once(&mut endpoint, text, key, text_span, errors),
            "raw_type" => set_once(&mut raw_type, text, key, text_span, errors),
            "raw" => set_once(&mut raw, text, key, text_span, errors),
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `runtime`"),
                "expected constructor, storage, shared_storage, shared_prelude, endpoint, \
                 raw_type or raw",
            )),
        }
    }

    if constructors.is_empty() {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `constructor` template", mode.word()),
            "name how the bus is built",
        ));
        return None;
    }
    let Some(endpoint) = endpoint else {
        errors.push(err(
            span.clone(),
            format!("`{}` has no `endpoint` template", mode.word()),
            "name the expression a bound device receives",
        ));
        return None;
    };
    if raw_type.is_some() != raw.is_some() {
        errors.push(err(
            span.clone(),
            format!("`{}` declares `raw_type` and `raw` separately", mode.word()),
            "a raw handle needs both its type and its value, or neither",
        ));
        return None;
    }
    Some(CodegenRuntime {
        mode,
        constructors,
        storage,
        shared_storage,
        shared_prelude,
        endpoint,
        raw_type,
        raw,
    })
}

/// Store one template, refusing a second spelling of the same key.
fn set_once(
    slot: &mut Option<String>,
    text: String,
    key: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    if slot.is_some() {
        errors.push(err(span, format!("`{key}` given twice"), "keep one"));
    } else {
        *slot = Some(text);
    }
}

/// Check every hole a class's templates name against what the class declares.
fn validate_codegen(
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    for runtime in &codegen.runtimes {
        for template in runtime.templates() {
            for hole in template_holes(template) {
                check_hole(&hole, codegen, pins, params, &span, errors);
            }
        }
    }
    for value in &codegen.device {
        if let Some(from) = &value.from
            && !params.iter().any(|param| param.name == *from)
        {
            errors.push(err(
                span.clone(),
                format!(
                    "`{}` reads `from=\"{from}\"`, which this peripheral does not declare",
                    value.name
                ),
                "name a declared `param`",
            ));
        }
    }
}

/// One hole: a synthetic name, a pin, a parameter or a binding value.
fn check_hole(
    hole: &str,
    codegen: &Codegen,
    pins: &[PeripheralPin],
    params: &[PeripheralParam],
    span: &Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let known = match hole.split_once(':') {
        None => matches!(hole, "handle" | "storage" | "name" | "peripheral"),
        Some(("pin", name)) => pins.iter().any(|pin| pin.name == name),
        Some(("param", name)) => params.iter().any(|param| param.name == name),
        Some(("bind", name)) => codegen.device.iter().any(|value| value.name == name),
        Some(_) => false,
    };
    if !known {
        errors.push(err(
            span.clone(),
            format!("`{{{hole}}}` is not a codegen hole this peripheral can fill"),
            "use {handle}, {storage}, {name}, {peripheral}, {pin:<pin>}, {param:<param>} or {bind:<value>}",
        ));
    }
}

/// Every hole a template names, with `{{`/`}}` read as literal braces.
fn template_holes(template: &str) -> Vec<String> {
    let mut holes = Vec::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '{' => {
                let key: String = chars.by_ref().take_while(|&c| c != '}').collect();
                holes.push(key);
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            _ => {}
        }
    }
    holes
}

/// One `invalid_..="E0504"` property, resolved against the workspace codes.
fn code_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<DiagCode> {
    let (code, code_span) = prop(node, key, errors)?;
    match codes::ALL.iter().find(|known| known.as_str() == code) {
        Some(known) => Some(*known),
        None => {
            errors.push(err(
                code_span,
                format!("`{code}` is not a diagnostic code this workspace defines"),
                "see espforge-diagnostics/src/codes.rs",
            ));
            None
        }
    }
}

/// The `#true`/`#false` argument of a flag node (`exclusive #true`).
fn flag_node(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node.entries().iter().find(|entry| entry.name().is_none())?;
    let value = entry.value().as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{}` takes `#true` or `#false`", node.name().value()),
            "write it as a KDL boolean",
        ));
    }
    value
}

/// A `#true`/`#false` property.
fn flag_prop(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<bool> {
    let entry = node
        .entries()
        .iter()
        .find(|entry| entry.name().is_some_and(|name| name.value() == key))?;
    let value = entry.value().as_bool();
    if value.is_none() {
        errors.push(err(
            entry_range(entry),
            format!("`{key}` must be `#true` or `#false`"),
            "write it as a KDL boolean",
        ));
    }
    value
}

/// Attach every parsed peripheral block to the element it describes.
///
/// Runs once, after every source is composed, so a catalogue may name an
/// element declared in another file. Every contract this block makes with the
/// `element` block is checked here: the tag exists in `# peripherals`, the
/// block is declared once, and every pin and parameter it reads is a declared
/// attribute.
pub(crate) fn attach(schema: &mut Schema, errors: &mut Vec<SchemaError>) {
    let decls = std::mem::take(&mut schema.peripherals);
    for decl in decls {
        let Some(element) = schema.element_mut(&decl.tag) else {
            errors.push(err(
                decl.span.clone(),
                format!("peripheral `{}` has no `element` block", decl.tag),
                "an `element` block declares its attributes and examples; \
                 the peripheral block adds its lowering",
            ));
            continue;
        };
        if element.section != "peripherals" {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "peripheral `{}` names an element in `# {}`",
                    decl.tag, element.section
                ),
                "a peripheral block describes a `# peripherals` element",
            ));
            continue;
        }
        if element.peripheral.is_some() {
            errors.push(err(
                decl.span.clone(),
                format!("duplicate peripheral `{}`", decl.tag),
                "each element has one peripheral block",
            ));
            continue;
        }
        let mut consistent = true;
        for pin in &decl.pins {
            if !element.attrs.iter().any(|attr| attr.name == pin.attr) {
                errors.push(err(
                    decl.span.clone(),
                    format!(
                        "`pin \"{}\"` reads `attr=\"{}\"`, which `{}` does not declare",
                        pin.name, pin.attr, decl.tag
                    ),
                    "add the attribute to the element block, or fix the name",
                ));
                consistent = false;
            }
        }
        for param in &decl.params {
            if !element.attrs.iter().any(|attr| attr.name == param.attr) {
                errors.push(err(
                    decl.span.clone(),
                    format!(
                        "`param \"{}\"` reads `attr=\"{}\"`, which `{}` does not declare",
                        param.name, param.attr, decl.tag
                    ),
                    "add the attribute to the element block, or fix the name",
                ));
                consistent = false;
            }
        }
        if let PeripheralName::Attr(attr) = &decl.peripheral
            && !element.attrs.iter().any(|known| known.name == *attr)
        {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "`peripheral from=\"attr\"` reads `{attr}`, which `{}` does not declare",
                    decl.tag
                ),
                "name a declared attribute, or use `from=\"id\"`",
            ));
            consistent = false;
        }
        if consistent {
            element.peripheral = Some(decl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_with(catalogue: &str) -> Result<Schema, Vec<SchemaError>> {
        load_all(&[SCHEMA_KDL, catalogue])
    }

    #[test]
    fn the_bundled_catalogue_attaches_i2c() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let decl = schema
            .element("i2c")
            .expect("`<i2c>` is a schema element")
            .peripheral
            .as_ref()
            .expect("`<i2c>` has a catalogue block");
        assert_eq!(decl.provides, "i2c");
        assert_eq!(decl.kind, PeripheralKind::Singleton);
        assert_eq!(decl.ids.family_ids(), ["i2c0", "i2c1", "i2c2"]);
        assert_eq!(decl.invalid_id, codes::I2C_INVALID_ID);
        assert_eq!(decl.pins[0].name, "sda");
        assert_eq!(decl.pins[0].usage, PinUsage::Bidirectional);
        assert_eq!(decl.params[0].kind, ParamKind::Khz);
    }

    #[test]
    fn the_bundled_catalogue_attaches_spi() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let decl = schema
            .element("spi")
            .expect("`<spi>` is a schema element")
            .peripheral
            .as_ref()
            .expect("`<spi>` has a catalogue block");
        assert_eq!(decl.ids.family_ids(), ["spi2", "spi3"]);
        assert_eq!(decl.ids.limit, IdLimit::Offered);
        assert_eq!(decl.invalid_id, codes::SPI_INVALID_ID);
        let miso = decl.pins.iter().find(|pin| pin.name == "miso").unwrap();
        assert!(miso.optional, "a display bus omits MISO");
        let mode = decl
            .params
            .iter()
            .find(|param| param.name == "mode")
            .unwrap();
        assert_eq!(mode.code, Some(codes::SPI_INVALID_MODE));
        let frequency = decl
            .params
            .iter()
            .find(|param| param.name == "frequency")
            .unwrap();
        assert_eq!(frequency.default, Some(1000), "the runtime's 1MHz");
    }

    #[test]
    fn the_bundled_catalogue_attaches_emission_templates() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let i2c = schema
            .element("i2c")
            .and_then(|element| element.peripheral.as_ref())
            .and_then(|decl| decl.codegen.as_ref())
            .expect("`<i2c>` declares codegen");
        assert_eq!(i2c.runtimes.len(), 2, "one block per driver mode");
        assert!(i2c.device.is_empty(), "an I2C device names no bus value");
        let blocking = i2c
            .runtimes
            .iter()
            .find(|runtime| runtime.mode == CodegenMode::Blocking)
            .expect("a blocking block");
        assert_eq!(blocking.constructors.len(), 1);
        assert!(blocking.storage.is_some(), "the bus borrows a static");

        let spi = schema
            .element("spi")
            .and_then(|element| element.peripheral.as_ref())
            .and_then(|decl| decl.codegen.as_ref())
            .expect("`<spi>` declares codegen");
        let blocking = spi
            .runtimes
            .iter()
            .find(|runtime| runtime.mode == CodegenMode::Blocking)
            .expect("a blocking block");
        assert_eq!(
            blocking.constructors.len(),
            2,
            "full duplex first, then write-only"
        );
        assert!(
            blocking.constructors[0].contains("{pin:miso}"),
            "the first spelling is the one that needs MISO"
        );
        let names: Vec<&str> = spi.device.iter().map(|value| value.name.as_str()).collect();
        assert_eq!(
            names,
            ["cs", "spi_khz", "spi_mode", "cs_idle", "cs_polarity"]
        );
        assert_eq!(spi.device[1].from.as_deref(), Some("frequency"));
    }

    fn declared<'a>(schema: &'a Schema, tag: &str) -> &'a PeripheralDecl {
        schema
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is a schema element"))
            .peripheral
            .as_ref()
            .unwrap_or_else(|| panic!("`<{tag}>` has a catalogue block"))
    }

    /// The contract a device binding reads instead of string-matching a class:
    /// one bundled style per class and, for I2C, the value that makes two
    /// devices distinct.
    #[test]
    fn the_bundled_catalogue_declares_its_binding_contracts() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");

        let i2c = declared(&schema, "i2c");
        assert!(i2c.exclusive, "one element owns the I2C controller");
        assert_eq!(i2c.binding.style, BindingStyle::Address);
        let address = i2c
            .binding
            .unique_param
            .as_ref()
            .expect("i2c names the value that makes two devices distinct");
        assert_eq!(address.name, "address");
        assert_eq!(address.code, codes::CONFLICT_I2C_ADDRESS);
        assert_eq!(address.noun, "I2C address");
        assert!(!i2c.binding.single_peer, "an I2C bus takes many devices");

        let ledc = declared(&schema, "ledc");
        assert!(!ledc.exclusive, "several <ledc> timers share one LEDC");
        assert_eq!(ledc.chip_gate.as_deref(), Some("ledc"));
        assert_eq!(ledc.binding.style, BindingStyle::Pool);
        assert!(ledc.binding.unique_param.is_none());

        let spi = declared(&schema, "spi");
        assert!(spi.exclusive);
        assert_eq!(spi.binding.style, BindingStyle::SpiConfig);
        assert!(
            spi.chip_gate.is_none(),
            "spi is bounded by its instance table"
        );
        assert!(
            spi.runtime_feature.is_none(),
            "spi needs no runtime feature"
        );
    }

    /// A pooled class exposes no raw handle: an unbound `<ledc>` is a bucket
    /// of timers, not something a device can talk through.
    #[test]
    fn a_pooled_class_declares_no_raw_handle() {
        let schema = load_all(&[SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL]).expect("the catalogue loads");
        let ledc = declared(&schema, "ledc").codegen.as_ref().unwrap();
        for runtime in &ledc.runtimes {
            assert!(runtime.raw.is_none(), "{}", runtime.mode.word());
            assert!(runtime.raw_type.is_none(), "{}", runtime.mode.word());
        }
        let i2c = declared(&schema, "i2c").codegen.as_ref().unwrap();
        assert!(i2c.runtimes.iter().all(|runtime| runtime.raw.is_some()));
    }

    #[test]
    fn a_half_declared_raw_handle_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replacen("            raw \"{handle}\"\n", "", 1);
        let errors = load_with(&catalogue).expect_err("`raw_type` without `raw` is half a handle");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("separately")),
            "{errors:?}"
        );
    }

    #[test]
    fn an_unknown_slot_table_is_refused() {
        let catalogue =
            PERIPHERALS_SCHEMA_KDL.replace("table=\"ledc_channels\"", "table=\"counter_units\"");
        let errors = load_with(&catalogue).expect_err("`counter_units` is not a chip slot table");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("is not a chip slot table")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_peripheral_without_exclusive_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("    exclusive #false\n", "");
        let errors = load_with(&catalogue).expect_err("`ledc` lost its `exclusive`");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("has no `exclusive`")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_chip_gate_carrying_its_prefix_is_refused() {
        let catalogue =
            PERIPHERALS_SCHEMA_KDL.replace("chip_gate \"ledc\"", "chip_gate \"soc_has_ledc\"");
        let errors = load_with(&catalogue).expect_err("the prefix is not written twice");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("is not a chip gate")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_hole_naming_an_undeclared_pin_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("{pin:sda}", "{pin:data}");
        let errors = load_with(&catalogue).expect_err("`data` is not a declared pin");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("not a codegen hole")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_bind_hole_without_a_device_value_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("{bind:cs_idle}", "{bind:cs_level}");
        let errors = load_with(&catalogue).expect_err("`cs_level` is not a device value");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("not a codegen hole")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_pin_reading_an_undeclared_attribute_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("attr=\"sda\"", "attr=\"data\"");
        let errors = load_with(&catalogue).expect_err("`data` is not an i2c attribute");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("does not declare")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_block_for_an_unknown_element_is_refused() {
        let catalogue = PERIPHERALS_SCHEMA_KDL.replace("peripheral \"i2c\"", "peripheral \"twai\"");
        let errors = load_with(&catalogue).expect_err("there is no `<twai>` element");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("has no `element` block")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_second_block_for_one_element_is_refused() {
        let twice = format!("{PERIPHERALS_SCHEMA_KDL}\n{PERIPHERALS_SCHEMA_KDL}");
        let errors = load_with(&twice).expect_err("one block per element");
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("duplicate peripheral")),
            "{errors:?}"
        );
    }
}
