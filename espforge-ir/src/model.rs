//! The board IR: what the `# espforge` section says, and what lowering built.
//!
//! A [`Board`] carries its [`Meta`], the [`ResourceGraph`] of pins it owns and
//! the devices on them. A [`ClaimedPin`] can only be made by
//! [`ResourceGraph::claim`], so a board that holds one cannot have a pin
//! conflict: validation and construction are the same act.
//!
//! That act is **transactional**: a claim is staged, not immediately permanent.
//! [`ResourceGraph`] keeps a journal of inverses, so the lowering dispatch can
//! [`ResourceGraph::checkpoint`] before one element and [`ResourceGraph::rollback`]
//! when that element fails. Without it, the first pin of a two-pin bus that
//! conflicts with its second stayed claimed after the error, and every later
//! element reported a phantom conflict on a pin nobody actually uses. Rolling
//! back keeps "one error per mistake" true: the claims of a failed element are
//! never visible to the next one.
//!
//! The graph is cut to what the elements need. Buses (`add_bus`, `bus`,
//! `bus_by_name`) return in phase 3, shared peripherals (`claim_peripheral`) with
//! the elements that share them, and the bus kinds join [`OwnerKind`] with
//! their buses. Pin devices share the one [`OwnerKind::Pin`] variant.

use espforge_diagnostics::Diagnostic;
use std::collections::BTreeMap;
use std::ops::Range;

pub use crate::resource::{Resource, ResourceBinding};

/// Which async model the generated project uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    Blocking,
    Embassy,
}

impl Runtime {
    /// The spelling `<runtime type="...">` and the machine format use.
    pub fn as_str(self) -> &'static str {
        match self {
            Runtime::Blocking => "blocking",
            Runtime::Embassy => "embassy",
        }
    }
}

/// How one bus is driven: esp-hal `Blocking` or `Async`.
///
/// The scheduler and the bus mode are different decisions. A project may be
/// `runtime="embassy"` (Wi-Fi needs it) while a display on an I2C bus talks
/// over a blocking bus, before the executor starts. Phase 4 resolves the mode
/// per bus from the drivers bound to it instead of from the crate feature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BusMode {
    /// esp-hal `Blocking`, shared through a `RefCell`.
    #[default]
    Blocking,
    /// esp-hal `Async`, shared through an `embassy_sync::Mutex`.
    Async,
}

/// The bus modes a driver declares it can be used with (its manifest's
/// `runtime` lines).
///
/// An enum, not two flags: a driver with no `runtime` line is
/// [`Self::BlockingOnly`], so the impossible "no mode at all" state cannot be
/// built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSupport {
    /// Declares `blocking` and not `async`.
    BlockingOnly,
    /// Declares `async` and not `blocking`.
    AsyncOnly,
    /// Declares both, so the driver follows its bus's mode.
    DualMode,
}

impl RuntimeSupport {
    /// A driver that declares no `runtime` line: every bundled driver so far.
    pub const DEFAULT: Self = Self::BlockingOnly;

    pub fn supports(self, mode: BusMode) -> bool {
        match mode {
            BusMode::Blocking => self.blocking_only() || self == Self::DualMode,
            BusMode::Async => self.async_only() || self == Self::DualMode,
        }
    }

    /// Declares `async` and not `blocking`.
    pub fn async_only(self) -> bool {
        matches!(self, Self::AsyncOnly)
    }

    /// Declares `blocking` and not `async`.
    pub fn blocking_only(self) -> bool {
        matches!(self, Self::BlockingOnly)
    }
}

impl Default for RuntimeSupport {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where `print!`/log output goes (esp-println's backend).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Console {
    /// Plain UART. Works on every chip.
    #[default]
    Uart,
    /// Built-in USB-Serial-JTAG peripheral (not on the original ESP32).
    JtagSerial,
}

/// The flash chip size a `<ota>` element lays its partition table out for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FlashSize {
    /// 2 MiB of flash: two 960 KiB app slots.
    Mb2,
    /// 4 MiB of flash: two ~1.94 MiB app slots.
    #[default]
    Mb4,
    /// 8 MiB of flash: two ~3.94 MiB app slots.
    Mb8,
    /// 16 MiB of flash: two ~7.94 MiB app slots.
    Mb16,
}

impl FlashSize {
    /// Every spelling `<ota flash_size>` accepts, in schema order.
    pub const CHOICES: [&'static str; 4] = ["2MB", "4MB", "8MB", "16MB"];

    /// The size in bytes.
    pub const fn bytes(self) -> u32 {
        match self {
            FlashSize::Mb2 => 2 * 1024 * 1024,
            FlashSize::Mb4 => 4 * 1024 * 1024,
            FlashSize::Mb8 => 8 * 1024 * 1024,
            FlashSize::Mb16 => 16 * 1024 * 1024,
        }
    }

    /// The size an `<ota flash_size>` names (`"2MB"`, `"4MB"`, `"8MB"`, `"16MB"`).
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "2MB" => Some(FlashSize::Mb2),
            "4MB" => Some(FlashSize::Mb4),
            "8MB" => Some(FlashSize::Mb8),
            "16MB" => Some(FlashSize::Mb16),
            _ => None,
        }
    }
}

/// What `<ota />` asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtaMeta {
    /// The physical flash size the default partition table is laid out for.
    pub flash_size: FlashSize,
    /// Whether a freshly booted image must call `mark_app_valid()`.
    pub rollback: bool,
}

/// A log level, in the `<logger>` element's vocabulary.
///
/// The order is verbosity, least first: `Off` disables logging and `Trace` is
/// the most detailed. The emitter prints a level as
/// `log::LevelFilter::<Variant>`, and `ESP_LOG` spells `Off` as `off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    /// Every spelling `<logger level>` accepts, in schema order.
    pub const CHOICES: [&'static str; 6] = ["none", "error", "warn", "info", "debug", "trace"];

    /// The level an attribute value names (`"none"` is [`LogLevel::Off`]).
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => LogLevel::Off,
            "error" => LogLevel::Error,
            "warn" => LogLevel::Warn,
            "info" => LogLevel::Info,
            "debug" => LogLevel::Debug,
            "trace" => LogLevel::Trace,
            _ => return None,
        })
    }

    /// The spelling `ESP_LOG` uses (`off`, not `none`).
    pub fn esp_log(self) -> &'static str {
        match self {
            LogLevel::Off => "off",
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    /// The `log::LevelFilter` variant the generated code names.
    pub fn variant(self) -> &'static str {
        match self {
            LogLevel::Off => "Off",
            LogLevel::Error => "Error",
            LogLevel::Warn => "Warn",
            LogLevel::Info => "Info",
            LogLevel::Debug => "Debug",
            LogLevel::Trace => "Trace",
        }
    }
}

/// What `<logger>` asked for.
///
/// `None` on [`Meta`] means the project did not declare the element: the
/// generated `main()` keeps esp-println's `ESP_LOG` logger, which is what
/// every project had before `<logger>` existed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggerConfig {
    /// The level for the app and anything no category rule overrides.
    pub level: LogLevel,
    /// `espforge-drivers` and the vendor crates they wrap; `None` inherits
    /// [`Self::level`].
    pub drivers: Option<LogLevel>,
    /// The network stack (`esp-radio`, `smoltcp`, `embassy-net`, the Wi-Fi
    /// station); `None` inherits.
    pub network: Option<LogLevel>,
    /// The silicon layer (`esp-hal`, `esp-rtos`, the bootloader, esp-println);
    /// `None` inherits.
    pub hal: Option<LogLevel>,
}

impl Default for LoggerConfig {
    /// The schema's defaults: `level="info"`, `drivers`/`network="inherit"`,
    /// `hal="warn"`.
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            drivers: None,
            network: None,
            hal: Some(LogLevel::Warn),
        }
    }
}

impl LoggerConfig {
    /// Whether `<logger level="none" />` asked for silence: the emitter strips
    /// `log` at compile time and installs no logger at all.
    pub fn silenced(self) -> bool {
        self.level == LogLevel::Off
    }
}

/// Contents of the `# espforge` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub name: String,
    pub description: Option<String>,
    pub chip: String,
    pub runtime: Runtime,
    pub console: Console,
    /// `Some` when the project asked for `<ota />`.
    pub ota: Option<OtaMeta>,
    /// `Some` when the project declared `<logger>`.
    pub logger: Option<LoggerConfig>,
}

impl Meta {
    /// The project name as a valid crate/package identifier
    /// (`"example project"` -> `example_project`).
    pub fn crate_name(&self) -> String {
        let slug: String = self
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let slug = slug.trim_matches('_').to_string();
        if slug.is_empty() {
            "espforge_project".to_string()
        } else if slug.starts_with(|c: char| c.is_ascii_digit()) {
            format!("p_{slug}")
        } else {
            slug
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

/// A GPIO number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pin(pub u8);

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
    /// The RMT pulse block (`<rmt>`), which claims the single `RMT` peripheral.
    Rmt,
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
            OwnerKind::Rmt => "rmt",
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

/// The `direction` a `<gpio>` declared, or a device's pin needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Output,
    Input,
    /// A line the driver switches between driving and reading.
    Bidirectional,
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

/// UART parity, in the IR's own vocabulary. The lowering maps the generated
/// schema choice onto this; the emitter maps it onto esp-hal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Parity {
    #[default]
    None,
    Even,
    Odd,
}

/// UART stop bits, in the IR's own vocabulary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StopBits {
    #[default]
    One,
    Two,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Framing {
    pub parity: Parity,
    pub stop_bits: StopBits,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    /// A GPIO-backed device such as an LED or button.
    Pin(PinDevice),
    /// A driver bound to an I2C or SPI bus.
    Bus(BusDevice),
    /// A driver bound to pins only (`bus "none"`).
    Pins(PinsDevice),
    /// A raw RMT pulse channel (`<rmt_tx>` / `<rmt_rx>`).
    ///
    /// It is neither a driver nor a bus: it owns one channel and one pin, and
    /// the endpoint it becomes is named by an alias, not a recipe.
    Rmt(RmtChannelDevice),
}

impl Device {
    /// The device's id.
    pub fn id(&self) -> &Ident {
        match self {
            Device::Pin(device) => &device.id,
            Device::Bus(device) => &device.id,
            Device::Pins(device) => &device.id,
            Device::Rmt(device) => &device.id,
        }
    }

    /// The schema tag of the element this device came from.
    pub fn tag(&self) -> &str {
        match self {
            Device::Pin(device) => &device.tag,
            Device::Bus(device) => &device.tag,
            Device::Pins(device) => &device.tag,
            Device::Rmt(device) => &device.tag,
        }
    }

    pub fn as_pin(&self) -> Option<&PinDevice> {
        match self {
            Device::Pin(device) => Some(device),
            Device::Bus(_) | Device::Pins(_) | Device::Rmt(_) => None,
        }
    }

    pub fn as_bus(&self) -> Option<&BusDevice> {
        match self {
            Device::Bus(device) => Some(device),
            Device::Pin(_) | Device::Pins(_) | Device::Rmt(_) => None,
        }
    }

    /// The driver record, for every device that is a driver: bus and busless.
    ///
    /// A `<led>` has none: its recipe names one runtime type, not a crate,
    /// a feature and a dependency set. A raw RMT channel has none either: it
    /// is an endpoint, not a part driver.
    pub fn driver(&self) -> Option<&Driver> {
        match self {
            Device::Bus(device) => Some(&device.driver),
            Device::Pins(device) => Some(&device.driver),
            Device::Pin(_) | Device::Rmt(_) => None,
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
            Device::Bus(_) | Device::Pins(_) | Device::Rmt(_) => None,
        }
    }
}

/// A service in the board: software that rides on a network provider, not a
/// pin. Lowered after the devices, so its `network=` can refer to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// The `<wifi_station>` provider.
    WifiStation(crate::services::wifi_station::WifiStationService),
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

/// When a device is brought up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Init {
    /// Built and initialised in `Devices::new`, before `app::setup`.
    #[default]
    Boot,
    /// Built after boot, when the app calls `Deferred::init`.
    Deferred,
}

/// A device's own SPI transfer configuration: the mode and clock it needs,
/// applied by its endpoint before every transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpiConfig {
    /// Clock in kHz.
    pub khz: u32,
    /// SPI mode, `0..=3`.
    pub mode: u8,
}

/// Which level asserts an SPI device's chip select.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CsPolarity {
    #[default]
    ActiveLow,
    ActiveHigh,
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
    /// Whether the attribute is optional, so the driver takes an `Option`.
    pub optional: bool,
}

/// The codegen and lifecycle data every bus device has.
///
/// Every Rust fragment the recipe supplied is a parsed node, so emission
/// quotes it and never reparses schema text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Driver {
    /// The `espforge-drivers` feature the generated project names.
    pub feature: String,
    /// Crates the generated project must name because of this driver.
    pub deps: Vec<String>,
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
    /// The `espforge-drivers` feature the async type needs.
    pub async_feature: Option<String>,
    /// Whether an external crate implements this driver rather than the
    /// bundled `espforge-drivers` feature. Its error type is then a foreign
    /// one, so a constructor failure reports as `Init`.
    pub external: bool,
    /// The packages whose blocking and async halves are one Cargo feature
    /// each, for the same-mode check.
    pub exclusive_crates: Vec<String>,
    /// The manifest file this driver's element was read from, when it is not a
    /// bundled one. A package's relative `path` resolves against it.
    pub manifest: Option<String>,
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

    /// The channel numbers this direction can use on `caps`.
    pub fn channels(self, caps: &crate::chips::RmtCaps) -> &'static [u8] {
        match self {
            RmtDirection::Tx => caps.tx_channels,
            RmtDirection::Rx => caps.rx_channels,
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
/// The lowering validates and keeps the requested frequency and duty; emission
/// turns them into the high/low tick counts `esp-hal` wants, using the block's
/// source clock and the channel divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carrier {
    pub hz: u32,
    pub duty: u8,
}

/// A raw RMT channel device (`<rmt_tx>` / `<rmt_rx>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RmtChannelDevice {
    pub id: Ident,
    /// The schema tag that built this (`rmt_tx` or `rmt_rx`).
    pub tag: String,
    pub transport: ResourceBinding,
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

/// Everything the emitters need: the project settings, the resources it owns,
/// the pin devices and bus devices on them, and the services.
#[derive(Debug, Clone)]
pub struct Board {
    pub meta: Meta,
    pub resources: ResourceGraph,
    /// Pin devices (`<led>`, `<button>`) and bus devices.
    pub devices: Vec<Device>,
    pub services: Vec<Service>,
}

/// A lowered board and the warnings that came with it.
///
/// Warnings never stop the build, so they are not in the error list. They are
/// also not part of the board: the hardware and the notes about it have
/// different readers.
#[derive(Debug, Clone)]
pub struct LoweredBoard {
    pub board: Board,
    /// Warnings collected while lowering.
    pub warnings: Vec<Diagnostic>,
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

impl Board {
    /// Distinct service features requested by the board, in declaration order
    /// and without duplicates: what the generated `Cargo.toml` asks
    /// `espforge-runtime` for.
    ///
    /// Source order, not sorted: the emitted feature array keeps the order the
    /// services were declared in, which is what makes a golden diff readable.
    /// The feature is the recipe's own, so adding a service never edits the
    /// manifest backend.
    pub fn service_features(&self) -> Vec<&str> {
        self.services
            .iter()
            .filter_map(Service::feature)
            .fold(Vec::new(), |mut out, feature| {
                if !out.contains(&feature) {
                    out.push(feature);
                }
                out
            })
    }

    /// The largest heap any service needs (`embedded-tls` scratch), in bytes.
    pub fn max_service_heap(&self) -> Option<u32> {
        self.services.iter().filter_map(Service::heap_bytes).max()
    }

    /// The driver features the project needs, in declaration order and without
    /// duplicates: what the generated `Cargo.toml` asks `espforge-drivers` for.
    ///
    /// Source order, not sorted: the emitted feature array keeps the order the
    /// devices were declared in, which is what makes a golden diff readable.
    pub fn driver_features(&self) -> Vec<&str> {
        self.devices
            .iter()
            .filter_map(|device| {
                let driver = device.driver()?;
                // An external package names its own crate in `Cargo.toml`; its
                // feature belongs to that crate, not to `espforge-drivers`.
                if driver.external {
                    return None;
                }
                Some(if self.device_is_async(device) {
                    driver.async_feature.as_deref().unwrap_or(&driver.feature)
                } else {
                    driver.feature.as_str()
                })
            })
            .fold(Vec::new(), |mut out, feature| {
                if !out.contains(&feature) {
                    out.push(feature);
                }
                out
            })
    }

    /// Whether a device resolves to its async half: an async bus, or the
    /// project's scheduler for a busless driver, which has no bus to ask.
    pub fn device_is_async(&self, device: &Device) -> bool {
        match device {
            Device::Bus(bus) => self.bus_mode(bus.bus()) == BusMode::Async,
            Device::Rmt(rmt) => self.bus_mode(rmt.transport.bus) == BusMode::Async,
            Device::Pin(_) => false,
            Device::Pins(_) => self.meta.runtime == Runtime::Embassy,
        }
    }

    /// The `espforge-runtime` features the project's buses need.
    ///
    /// A class names its own feature in the peripheral catalogue
    /// (`runtime_feature "rmt"`); the hand-written `<rmt>` sets it on the
    /// resource. The generated `Cargo.toml` enables them in this order, so a
    /// new class adds a feature without editing emission — and a project that
    /// only has `<rmt>` still names it, so the gate is exercised before a
    /// channel exists.
    pub fn runtime_features(&self) -> Vec<&str> {
        let mut features: Vec<&str> = Vec::new();
        for resource in self.resources.buses() {
            if let Some(feature) = resource.runtime_feature()
                && !features.contains(&feature)
            {
                features.push(feature);
            }
        }
        features
    }

    /// The mode one bus is driven in, resolved from the drivers bound to it.
    ///
    /// A blocking-only driver forces a blocking bus; an async-only one forces
    /// an async bus (a mix is refused by lowering as `E0909`). A bus no device
    /// binds to follows the scheduler, because it is exposed as a direct raw
    /// handle: an embassy project's `<i2c>` is async, a blocking project's is
    /// blocking.
    pub fn bus_mode(&self, bus: BusId) -> BusMode {
        bus_mode_state(&self.devices, bus).resolve(self.meta.runtime)
    }

    /// Crates the declared drivers need the project to name, in declaration
    /// order and without duplicates (`embedded-graphics` for a display). A
    /// device whose recipe names no dependency adds none.
    pub fn driver_deps(&self) -> Vec<&str> {
        self.devices
            .iter()
            .filter_map(Device::driver)
            .flat_map(|driver| driver.deps.iter().map(String::as_str))
            .fold(Vec::new(), |mut out, dep| {
                if !out.contains(&dep) {
                    out.push(dep);
                }
                out
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str, at: usize) -> Ident {
        Ident::new(raw, at..at + raw.len())
    }

    fn owner(kind: OwnerKind, raw: &str, at: usize) -> Owner {
        Owner::new(kind, id(raw, at))
    }

    fn meta(name: &str) -> Meta {
        Meta {
            name: name.into(),
            description: None,
            chip: "esp32c3".into(),
            runtime: Runtime::Blocking,
            console: Console::default(),
            ota: None,
            logger: None,
        }
    }

    /// `<led ...>` at `at` as the diagnostics corpus would see it.
    fn led_claim(
        g: &mut ResourceGraph,
        pin: u8,
        name: &str,
        at: usize,
    ) -> Result<ClaimedPin, Conflict> {
        g.claim(
            Pin(pin),
            owner(OwnerKind::Pin("led".into()), name, at + 1),
            at..at + 4 + name.len(),
            PinUse::Output,
        )
    }

    #[test]
    fn crate_name_is_slugged() {
        assert_eq!(meta("example project").crate_name(), "example_project");
        assert_eq!(meta("Hello-World").crate_name(), "hello_world");
        assert_eq!(meta("3d").crate_name(), "p_3d");
        assert_eq!(meta("!!!").crate_name(), "espforge_project");
    }

    #[test]
    fn console_defaults_to_uart() {
        assert_eq!(Console::default(), Console::Uart);
    }

    #[test]
    fn ident_rust_name_replaces_dashes() {
        assert_eq!(Ident::new("red-led", 0..0).rust_name(), "red_led");
        assert_eq!(Ident::new("status", 0..0).as_str(), "status");
    }

    #[test]
    fn claiming_a_free_pin_records_its_owner_and_span() {
        let mut g = ResourceGraph::new();
        let p = led_claim(&mut g, 18, "red-led", 40).unwrap();

        assert_eq!(p.pin(), Pin(18));
        assert_eq!(p.owner().kind, OwnerKind::Pin("led".into()));
        assert_eq!(p.owner().id.raw, "red-led");
        assert_eq!(p.owner().id.span, 41..48);
        assert_eq!(p.claim().span, 40..51);
        assert_eq!(p.claim().need, PinUse::Output);
        assert_eq!(g.claim_of(Pin(18)).unwrap().owner.id.raw, "red-led");
    }

    #[test]
    fn a_second_claim_names_both_owners_and_keeps_the_first() {
        let mut g = ResourceGraph::new();
        led_claim(&mut g, 18, "red_led", 10).unwrap();
        let conflict = led_claim(&mut g, 18, "other", 50).unwrap_err();

        assert_eq!(conflict.kind, ConflictKind::Pin);
        assert_eq!(conflict.pin, Pin(18));
        assert_eq!(conflict.existing.owner.id.raw, "red_led");
        assert_eq!(conflict.incoming.owner.id.raw, "other");
        assert_eq!(conflict.existing.span, 10..21);
        assert_eq!(conflict.incoming.span, 50..59);
        // The failed claim did not steal the pin.
        assert_eq!(g.claim_of(Pin(18)).unwrap().owner.id.raw, "red_led");
    }

    #[test]
    fn a_runtime_held_peripheral_cannot_be_claimed() {
        let mut g = ResourceGraph::new();
        g.hold("UART0", "the log console", "use another UART");
        let refusal = g
            .claim_peripheral("UART0", owner(OwnerKind::Uart, "gps", 10), 10..30)
            .expect_err("the console has it");
        let PeripheralRefusal::Held(clash) = refusal else {
            panic!("a held resource is not an element clash");
        };
        assert_eq!(clash.peripheral, "UART0");
        assert_eq!(clash.held.holder, "the log console");
    }

    /// A block whose timer the runtime holds is itself unavailable: reserving
    /// `TIMG0` on an embassy board would move a block in use.
    #[test]
    fn a_held_part_holds_the_whole_block() {
        let mut g = ResourceGraph::new();
        g.hold("TIMG0.timer0", "the embassy tick", "use another timer");
        let refusal = g
            .claim_peripheral("TIMG0", owner(OwnerKind::Reserve, "audio", 0), 0..0)
            .expect_err("the scheduler holds one of its timers");
        assert!(matches!(refusal, PeripheralRefusal::Held(_)));
        g.claim_peripheral("TIMG1", owner(OwnerKind::Reserve, "audio", 0), 0..0)
            .expect("another block is still free");
    }

    #[test]
    fn held_resources_are_listed_by_name() {
        let mut g = ResourceGraph::new();
        g.hold("TIMG0.timer0", "the embassy tick", "use another timer");
        g.hold("UART0", "the log console", "use another UART");
        assert_eq!(
            g.held_resources().map(|(name, _)| name).collect::<Vec<_>>(),
            ["TIMG0.timer0", "UART0"]
        );
        assert_eq!(g.held("UART0").unwrap().holder, "the log console");
        assert!(g.held("UART1").is_none());
    }

    #[test]
    fn opposite_directions_are_a_direction_clash() {
        let mut g = ResourceGraph::new();
        led_claim(&mut g, 18, "red_led", 10).unwrap();
        let conflict = g
            .claim(
                Pin(18),
                owner(OwnerKind::Gpio, "input_gpio", 40),
                40..47,
                PinUse::Input,
            )
            .unwrap_err();

        assert_eq!(conflict.kind, ConflictKind::Direction);
        assert_eq!(conflict.existing.owner.kind, OwnerKind::Pin("led".into()));
        assert_eq!(conflict.incoming.owner.kind, OwnerKind::Gpio);
    }

    #[test]
    fn one_element_claiming_the_same_pin_twice_is_a_self_clash() {
        let mut g = ResourceGraph::new();
        let owner = owner(OwnerKind::Gpio, "gpio5", 10);
        g.claim(Pin(5), owner.clone(), 10..35, PinUse::Unspecified)
            .unwrap();
        let conflict = g
            .claim(Pin(5), owner, 10..35, PinUse::Unspecified)
            .unwrap_err();

        assert_eq!(conflict.kind, ConflictKind::SelfClash);
        assert_eq!(conflict.existing.owner.id.raw, "gpio5");
        assert_eq!(conflict.incoming.owner.id.raw, "gpio5");
    }

    /// The two ownership cases `blink` can reach, expressed as claims. The
    /// graph detects them and keeps both sides; the element's wording stays
    /// with the lowering that knows the element.
    #[test]
    fn led_conflicts_are_expressed_as_claims() {
        let mut g = ResourceGraph::new();
        led_claim(&mut g, 18, "red_led", 10).unwrap();
        let conflict = led_claim(&mut g, 18, "other", 50).unwrap_err();

        assert_eq!(conflict.kind, ConflictKind::Pin);
        assert_eq!(
            (
                conflict.existing.owner.kind,
                conflict.existing.owner.id.raw.as_str()
            ),
            (OwnerKind::Pin("led".into()), "red_led")
        );
        assert_eq!(
            (
                conflict.incoming.owner.kind,
                conflict.incoming.owner.id.raw.as_str()
            ),
            (OwnerKind::Pin("led".into()), "other")
        );
    }

    #[test]
    fn a_board_holds_its_resources() {
        let mut resources = ResourceGraph::new();
        led_claim(&mut resources, 18, "red-led", 10).unwrap();
        let board = Board {
            meta: meta("blink"),
            resources,
            devices: Vec::new(),
            services: Vec::new(),
        };

        assert!(board.devices.is_empty());
        assert_eq!(board.resources.claim_of(Pin(18)).unwrap().span, 10..21);
    }
}
