//! The element framework: what an element implements, and the contexts it gets.
//!
//! An [`Element`] owns one schema tag. It reads that tag's attributes through
//! [`crate::dynamic_attrs::coerce`], reports problems through [`LowerCx`], and
//! pushes a [`Device`] the emitter walks. This crate owns the IR, not the
//! Rust text: [`Lowered`] only names an element and answers overlay tokens.
//! Nothing here knows the name of a single element.
//!
//! Diagnostics are collected, not returned at the first one, like the core
//! reader: [`LowerCx::report`] pushes and returns the [`Reported`] marker an
//! element uses to stop its own lowering.

use std::ops::Range;

use espf::context::ParsedNode;
use espforge_diagnostics::codes;
use espforge_diagnostics::{DiagCode, Diagnostic};
use espforge_schema::Schema;

use crate::graph::{
    BusId, ClaimedPin, Conflict, ConflictKind, Device, GpioDecl, Ident, Owner, PeripheralRefusal,
    PinUse, ReserveDecl, Resource, ResourceGraph, Service,
};
use espforge_ir::model::{Board, Pin};
use espforge_ir::options::ResolvedOptions;
use espforge_schema::Runtime;

/// The source section a node was written in. Lowering-only: the sealed board
/// carries no source organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Peripherals,
    Devices,
    Services,
}

/// The names the generated code already binds, so an id that matches one of
/// them produces a located diagnostic at lowering instead of a `rustc` error.
pub const RESERVED_IDENTS: &[&str] = &[
    "registry",
    "peripherals",
    "logger",
    "delay",
    "ctx",
    "devices",
    "services",
    "spawner",
    "ota",
    "app",
    "main",
    "setup",
    "forever",
    "Context",
    "CTX",
];

/// Section wording used by lowering diagnostics.
trait SectionExt {
    fn reserved_id_code(self) -> DiagCode;
    fn noun(self) -> &'static str;
}

impl SectionExt for Section {
    fn reserved_id_code(self) -> DiagCode {
        match self {
            Section::Peripherals => codes::COMPONENT_RESERVED_ID,
            Section::Services => codes::SERVICE_RESERVED_ID,
            Section::Devices => codes::DEVICE_RESERVED_ID,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Section::Peripherals => "peripheral",
            Section::Devices => "device",
            Section::Services => "service",
        }
    }
}

/// One id [`LowerCx::checked_ident`] accepted, kept so a later element can be
/// told its id would be emitted as the same name.
#[derive(Debug, Clone)]
struct AcceptedId {
    /// The section the element came from: a duplicate field only clashes with
    /// another field of the same section.
    section: Section,
    /// The element's tag, for the diagnostic's "already used by" half.
    tag: String,
    id: Ident,
    /// Whether the id reaches generated code. A `<gpio>` id is a reference name
    /// only, so it cannot collide with a generated field or static.
    emits: bool,
}

/// One element tag: reads its node and lowers it onto the board.
pub trait Element: Sync {
    /// The schema tag this element implements (`gpio`). It must name an
    /// element in `espf.schema.kdl`.
    fn tag(&self) -> &str;

    /// Read `node` and record what it lowers to in `cx`. A failure has
    /// already been pushed into `cx` and is reported through [`Reported`].
    ///
    /// `definition` is this tag's schema block, passed in by the dispatcher.
    /// An element never looks itself up, so a tag cannot be lowered against a
    /// definition the dispatcher did not choose, and the "not in the session
    /// schema" branch has nothing left to report.
    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported>;
}

/// A registered element is a `&'static dyn Element`; a session's one table
/// owns `Box<dyn Element>`, so a reference forwards to the element behind it.
impl Element for &'static dyn Element {
    fn tag(&self) -> &str {
        (**self).tag()
    }

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        (**self).lower(node, definition, cx)
    }
}

/// A lowered element: it can name itself and answer the overlay's
/// `{{ <id>.<attr> }}` tokens.
///
/// Emission is not part of this trait: `espforge-emit` walks [`Device`] and
/// [`Service`] and builds the Rust there, so this crate never holds a token
/// stream.
pub trait OverlayLowered {
    /// The element's id.
    fn id(&self) -> &Ident;

    /// The value of `{{ <id>.<attr> }}` in an example overlay, if this
    /// element can answer `attr`.
    fn overlay_attr(&self, _attr: &str) -> Option<String> {
        None
    }
}

/// A lowered sealed board and the warnings collected while lowering it.
#[derive(Debug, Clone)]
pub struct Lowered {
    pub board: Board,
    pub warnings: Vec<Diagnostic>,
}

/// Proof that an element pushed a diagnostic into its [`LowerCx`].
///
/// Zero-sized on purpose: there is no way to fail lowering without saying
/// why, so a caller never sees a silent `Err`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reported;

/// Why a pin claim was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinRefusal {
    /// Another element owns the pin, or owns it for the opposite direction.
    ///
    /// Boxed: a `Conflict` carries two claims, and a `Result` that holds one
    /// by value is larger than `clippy::result_large_err` allows.
    Conflict(Box<Conflict>),
    /// The chip cannot do this on that pin. The diagnostic is already pushed.
    Capability,
}

impl PinRefusal {
    /// Push the refusal into `cx` and return the marker that stops the element.
    pub fn report(self, cx: &mut LowerCx<'_>) -> Reported {
        match self {
            PinRefusal::Conflict(conflict) => cx.report_conflict(&conflict),
            PinRefusal::Capability => Reported,
        }
    }
}

/// The lowering context: everything an element reads and everything it records.
///
/// It carries the schema this run lowers against, borrowed from the [`Session`]
/// that composed it — never a process global. A recipe element resolves its own
/// definition through [`Self::schema`], so two sessions own two different
/// definitions of one tag.
///
/// [`Session`]: crate::schema::Session
pub struct LowerCx<'s> {
    /// The schema this run lowers against: the bundled files plus the project's
    /// own drivers.
    schema: &'s Schema,
    errors: Vec<Diagnostic>,
    /// Warnings, kept apart from `errors` so they never stop lowering.
    warnings: Vec<Diagnostic>,
    gpios: Vec<GpioDecl>,
    resources: ResourceGraph,
    devices: Vec<Device>,
    services: Vec<Service>,
    /// `<wifi>` radio ids and the station riding on each, in source order.
    radios: Vec<(String, Option<String>)>,
    /// Every id [`Self::checked_ident`] accepted, in lowering order.
    idents: Vec<AcceptedId>,
    /// Interfaces each service provides, as `(interface, id)`
    /// (`provides "network"`): the things a service's `network=` reference can
    /// name. A tag is not recorded here — the reference resolves by capability.
    providers: Vec<(String, String)>,
    /// The chip and runtime the board is built for. A few element rules need
    /// them (a chip without a radio, a service under the blocking runtime).
    chip: String,
    runtime: Runtime,
    options: ResolvedOptions,
}

/// Everything one element changed, taken immediately before its `lower` call.
///
/// One element is one transaction: when it reports, [`LowerCx::rollback`]
/// undoes the claim journal, the ids it accepted, the gpios it declared, the
/// warnings it pushed, the providers it named and the radios it bound. Without
/// the whole snapshot, a refused element left a stray id, a warning for a
/// device that does not exist, or a station bound to a radio nobody built.
#[derive(Debug, Clone)]
pub struct Checkpoint {
    /// Index into the claim journal ([`ResourceGraph::checkpoint`]).
    undo: usize,
    idents: usize,
    gpios: usize,
    devices: usize,
    services: usize,
    warnings: usize,
    providers: usize,
    /// Restored, not truncated: `set_radio_station` rewrites an entry in place.
    radios: Vec<(String, Option<String>)>,
}

impl Default for LowerCx<'static> {
    fn default() -> Self {
        Self::new()
    }
}

impl LowerCx<'static> {
    /// The context for the bundled schema, which is what tests and hand-built
    /// boards lower against.
    pub fn new() -> Self {
        Self::with_schema(crate::schema::schema())
    }
}

impl<'s> LowerCx<'s> {
    /// The context for one run's schema.
    pub fn with_schema(schema: &'s Schema) -> Self {
        Self {
            schema,
            errors: Vec::new(),
            warnings: Vec::new(),
            gpios: Vec::new(),
            resources: ResourceGraph::default(),
            devices: Vec::new(),
            services: Vec::new(),
            radios: Vec::new(),
            idents: Vec::new(),
            providers: Vec::new(),
            chip: String::new(),
            runtime: Runtime::Blocking,
            options: ResolvedOptions::default(),
        }
    }

    /// Record the chip and runtime the board is built for.
    pub fn set_core(&mut self, core: &crate::core::CoreSettings) {
        self.chip = core.chip.clone();
        self.runtime = core.runtime;
    }

    /// Record the resolved options that travel with the sealed board.
    pub fn set_options(&mut self, options: ResolvedOptions) {
        self.options = options;
    }

    /// The chip the board is built for.
    pub fn chip(&self) -> &str {
        &self.chip
    }

    /// The async model the board is built for.
    pub fn runtime(&self) -> Runtime {
        self.runtime
    }

    /// The schema this run lowers against.
    pub fn schema(&self) -> &'s Schema {
        self.schema
    }

    /// Record a located problem and return the marker an element uses to stop.
    pub fn report(
        &mut self,
        code: DiagCode,
        span: Range<usize>,
        message: impl Into<String>,
        label: impl Into<String>,
    ) -> Reported {
        self.errors
            .push(Diagnostic::error(code, span, message, label));
        Reported
    }

    /// Record one internal bug (`E1301`): the catalogue and the lowering
    /// disagree about something an element relies on.
    ///
    /// The element skips what it cannot express and returns, so the run still
    /// reaches every other element and reports all the bugs at once. This is
    /// the panic-free replacement for an `expect` on a value the constructors
    /// "always" declare.
    pub fn internal(&mut self, span: Range<usize>, what: impl Into<String>) -> Reported {
        self.report(
            codes::INTERNAL,
            span,
            format!("espforge bug: {}", what.into()),
            "this is an espforge bug; please report it with the project that triggered it",
        )
    }

    /// Record a warning. It does not stop lowering and does not make the
    /// build fail; it rides on the board so the pipeline can print it.
    pub fn warn(
        &mut self,
        code: DiagCode,
        span: Range<usize>,
        message: impl Into<String>,
        label: impl Into<String>,
    ) {
        self.warnings
            .push(Diagnostic::warning(code, span, message, label));
    }

    /// Record a lowered `<wifi>` radio.
    pub fn add_radio(&mut self, id: impl Into<String>) {
        self.radios.push((id.into(), None));
    }

    /// Whether `<wifi id="name">` was lowered.
    pub fn has_radio(&self, name: &str) -> bool {
        self.radios.iter().any(|(radio, _)| radio == name)
    }

    /// The station already riding on `radio`, if any.
    pub fn radio_station(&self, radio: &str) -> Option<&str> {
        self.radios
            .iter()
            .find(|(id, _)| id == radio)
            .and_then(|(_, station)| station.as_deref())
    }

    /// Record the station riding on `radio`.
    pub fn set_radio_station(&mut self, radio: &str, station: impl Into<String>) {
        if let Some((_, slot)) = self.radios.iter_mut().find(|(id, _)| id == radio) {
            *slot = Some(station.into());
        }
    }

    /// Record that `id` provides `interface` (`provides "network"`), so a
    /// service's `network=` reference resolves by capability, not by tag.
    pub fn add_provider(&mut self, interface: &str, id: impl Into<String>) {
        self.providers.push((interface.to_string(), id.into()));
    }

    /// Whether `name` is a service that provides `interface`.
    pub fn has_provider(&self, interface: &str, name: &str) -> bool {
        self.providers
            .iter()
            .any(|(provided, id)| provided == interface && id == name)
    }

    /// The `<gpio>` a device refers to by id.
    pub fn gpio(&self, name: &str) -> Option<&GpioDecl> {
        self.gpios.iter().find(|gpio| gpio.id.raw == name)
    }

    /// Record a lowered `<gpio>`.
    pub fn add_gpio(&mut self, decl: GpioDecl) {
        self.gpios.push(decl);
    }

    /// Every lowered `<gpio>`, in source order.
    pub fn gpios(&self) -> &[GpioDecl] {
        &self.gpios
    }

    /// Append a bus and return its id.
    pub fn add_bus(&mut self, resource: Resource) -> BusId {
        self.resources.add_bus(resource)
    }

    pub fn bus(&self, id: BusId) -> Option<&Resource> {
        self.resources.bus(id)
    }

    pub fn bus_mut(&mut self, id: BusId) -> Option<&mut Resource> {
        self.resources.bus_mut(id)
    }

    pub fn bus_by_name(&self, name: &str) -> Option<BusId> {
        self.resources.bus_by_name(name)
    }

    pub fn buses(&self) -> &[Resource] {
        self.resources.buses()
    }

    /// Record a lowered `<reserve>`.
    pub fn add_reserve(&mut self, reserve: ReserveDecl) {
        self.resources.add_reserve(reserve);
    }

    /// Every lowered `<reserve>`, in source order.
    pub fn reserves(&self) -> &[ReserveDecl] {
        self.resources.reserves()
    }

    /// Whether a physical peripheral name is already claimed.
    ///
    /// The channel allocator asks before claiming a candidate so it can skip
    /// a used RMT channel without recording a conflict diagnostic for it.
    pub fn peripheral_claimed(&self, peripheral: &str) -> bool {
        self.resources.claimed_peripheral(peripheral)
    }

    /// Claim a physical peripheral name (`UART1`), reporting a refusal.
    ///
    /// Two refusals, two wordings: another element with the same name is the
    /// legacy `peripheral clash`, underlined at the first claim; a name the
    /// generated runtime holds is a located error on the element that cannot
    /// have it, naming the holder and the way out.
    pub fn claim_peripheral(
        &mut self,
        peripheral: impl Into<String>,
        owner: Owner,
        span: Range<usize>,
    ) -> Result<(), Reported> {
        let refusal = match self
            .resources
            .claim_peripheral(peripheral, owner, span.clone())
        {
            Ok(()) => return Ok(()),
            Err(refusal) => refusal,
        };
        Err(match refusal {
            PeripheralRefusal::Clash(clash) => self.report(
                codes::CONFLICT_PERIPHERAL,
                clash.existing.span.clone(),
                "peripheral clash",
                format!(
                    "{} and {} both use {}",
                    element_name(&clash.existing.owner, false),
                    element_name(&clash.incoming.owner, false),
                    clash.peripheral
                ),
            ),
            PeripheralRefusal::Held(clash) => self.report(
                codes::CONFLICT_RUNTIME_HELD,
                span,
                format!("{} is held by {}", clash.peripheral, clash.held.holder),
                format!(
                    "{} cannot use it; {}",
                    element_name(&clash.owner, false),
                    clash.held.remedy
                ),
            ),
        })
    }

    /// Record a resource the generated runtime already holds (`UART0`).
    pub fn hold(
        &mut self,
        resource: impl Into<String>,
        holder: impl Into<String>,
        remedy: impl Into<String>,
    ) {
        self.resources.hold(resource, holder, remedy);
    }

    /// Whether anything has been reported so far.
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// The mode one bus is driven in, by the same rule the finished board uses
    /// ([`Board::bus_mode`]), so a lowering check sees what emission will.
    pub fn bus_mode(&self, bus: BusId) -> crate::graph::BusMode {
        self.bus_mode_state(bus).resolve(self.runtime)
    }

    /// What the drivers bound to one bus say about its mode. The lowering
    /// checks read this instead of walking the device list again.
    pub fn bus_mode_state(&self, bus: BusId) -> crate::graph::BusModeState {
        crate::graph::bus_mode_state(&self.devices, bus)
    }

    /// Snapshot the whole context, taken immediately before one element's
    /// lowering call. See [`ResourceGraph::checkpoint`].
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            undo: self.resources.checkpoint(),
            idents: self.idents.len(),
            gpios: self.gpios.len(),
            devices: self.devices.len(),
            services: self.services.len(),
            warnings: self.warnings.len(),
            providers: self.providers.len(),
            radios: self.radios.clone(),
        }
    }

    /// Undo everything recorded since `checkpoint`: every claim, newest first,
    /// and every id, gpio, device, service, warning, provider and radio.
    /// Errors stay: they are why the element was rolled back.
    pub fn rollback(&mut self, checkpoint: Checkpoint) {
        self.resources.rollback(checkpoint.undo);
        self.idents.truncate(checkpoint.idents);
        self.gpios.truncate(checkpoint.gpios);
        self.devices.truncate(checkpoint.devices);
        self.services.truncate(checkpoint.services);
        self.warnings.truncate(checkpoint.warnings);
        self.providers.truncate(checkpoint.providers);
        self.radios = checkpoint.radios;
    }

    /// Claim `pin` for `owner`, after the chip's own pin rules.
    ///
    /// A refusal is either the graph's conflict (both sides carried, so the
    /// element can keep its own wording) or a hardware capability problem,
    /// which is reported here and leaves no claim behind.
    pub fn claim_pin(
        &mut self,
        pin: Pin,
        owner: Owner,
        span: Range<usize>,
        need: PinUse,
    ) -> Result<ClaimedPin, PinRefusal> {
        if self.check_pin_caps(pin, &span, need) {
            return Err(PinRefusal::Capability);
        }
        self.resources
            .claim(pin, owner, span, need)
            .map_err(|conflict| PinRefusal::Conflict(Box::new(conflict)))
    }

    /// Apply the chip's pin table to one claim, reporting what it forbids.
    ///
    /// Returns whether the claim was refused. The checks run before the graph
    /// records anything, so a refused pin is never left claimed and there is
    /// nothing for the element's rollback to undo.
    fn check_pin_caps(&mut self, pin: Pin, span: &Range<usize>, need: PinUse) -> bool {
        let Some(caps) = espforge_schema::chips::caps(&self.chip) else {
            self.report(
                codes::PIN_CAPS_MISSING,
                span.clone(),
                format!("no pin table for chip `{}`", self.chip),
                "espforge does not know this chip's pins, and will not guess",
            );
            return true;
        };
        if pin.0 >= caps.pins {
            self.report(
                codes::GPIO_NOT_ON_CHIP,
                span.clone(),
                format!("GPIO{} does not exist on {}", pin.0, self.chip),
                format!("this chip has GPIO0..GPIO{}", caps.pins - 1),
            );
            return true;
        }
        if caps.flash.contains(&pin.0) {
            self.report(
                codes::GPIO_RESERVED_FLASH,
                span.clone(),
                format!("GPIO{} is reserved for SPI flash on {}", pin.0, self.chip),
                "this pin is wired to the flash/PSRAM bus; pick another GPIO",
            );
            return true;
        }
        if matches!(need, PinUse::Output | PinUse::Bidirectional)
            && caps.input_only.contains(&pin.0)
        {
            self.report(
                codes::GPIO_NOT_OUTPUT_CAPABLE,
                span.clone(),
                format!("GPIO{} is input-only on {}", pin.0, self.chip),
                "drive this pin as an input, or pick an output-capable GPIO",
            );
            return true;
        }
        if caps.strapping.contains(&pin.0) {
            self.warn(
                codes::GPIO_STRAPPING,
                span.clone(),
                format!("GPIO{} is a strapping pin on {}", pin.0, self.chip),
                "its level at boot selects a boot mode; check the board before driving it",
            );
        }
        false
    }

    /// Report a refused pin claim in the corpus wording.
    pub fn report_conflict(&mut self, conflict: &Conflict) -> Reported {
        let report = conflict_diagnostic(conflict);
        self.report(report.code, report.span, report.message, report.label)
    }

    /// Record a lowered device.
    pub fn push_device(&mut self, device: Device) {
        self.devices.push(device);
    }

    /// Every lowered device, in source order.
    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// Record a lowered service.
    pub fn push_service(&mut self, service: Service) {
        self.services.push(service);
    }

    /// Every lowered service, in source order.
    pub fn services(&self) -> &[Service] {
        &self.services
    }

    /// The node's id, with the span of the id attribute's value.
    ///
    /// Raw: it says nothing about whether the id can be bound in generated
    /// code. Elements that do bind it call [`Self::checked_ident`].
    pub fn ident(&self, node: &ParsedNode<'_>) -> Ident {
        let span = node
            .get_attr_spanned("id")
            .map(|attr| attr.val_span.clone())
            .unwrap_or(node.offset..node.offset);
        Ident::new(node.id.as_ref(), span)
    }

    /// [`Self::ident`], or one diagnostic when the id names something the
    /// generated code already binds.
    ///
    /// Three spellings are refused: a name from [`RESERVED_IDENTS`], a leading
    /// `__` (the prefix the generated storage statics use), and a Rust 2024
    /// keyword. The diagnostic points at the id value, not the node, so the fix
    /// is a rename of exactly that text. An id that is not an identifier at all
    /// is left to the section's own rule, which already words it for its
    /// section (a `9led` reads as an invalid device id, not a reserved one).
    pub fn checked_ident(
        &mut self,
        node: &ParsedNode<'_>,
        section: Section,
    ) -> Result<Ident, Reported> {
        let id = self.ident(node);
        let name = id.rust_name();
        let problem = if RESERVED_IDENTS.contains(&name.as_str()) {
            Some(format!(
                "`{name}` is a name the generated code binds; rename the id"
            ))
        } else if name.starts_with("__") {
            Some(
                "ids starting with `__` are reserved for the generated storage; rename the id"
                    .to_string(),
            )
        } else if is_rust_ident(&name) && crate::keywords::is_rust_keyword(&name) {
            Some(format!("`{name}` is a Rust keyword; rename the id"))
        } else {
            None
        };

        if let Some(label) = problem {
            return Err(self.report(
                section.reserved_id_code(),
                id.span.clone(),
                format!("reserved {} id", section.noun()),
                format!("<{} id=\"{}\">: {label}", node.tag_name, id.raw),
            ));
        }
        if let Some(earlier) = self.duplicate_of(&id, section, node.tag_name) {
            let where_else = if earlier.section == section {
                ""
            } else {
                " in another section"
            };
            return Err(self.report(
                codes::ID_DUPLICATE,
                id.span.clone(),
                format!("duplicate {} id", section.noun()),
                format!(
                    "<{} id=\"{}\">: `{}` is already the id of <{} id=\"{}\">{where_else}",
                    node.tag_name,
                    id.raw,
                    id.rust_name(),
                    earlier.tag,
                    earlier.id.raw
                ),
            ));
        }
        self.idents.push(AcceptedId {
            section,
            tag: node.tag_name.to_string(),
            id: id.clone(),
            emits: node.tag_name != "gpio",
        });
        Ok(id)
    }

    /// The accepted id that would be emitted as the same name, if any.
    ///
    /// Two spellings of one name collide even when the raw ids differ: the
    /// emitter binds the field with [`Ident::rust_name`] (`my-led` and `my_led`
    /// both become `my_led`) and upper-cases it for the storage statics
    /// (`__MY_LED_STORAGE`). A same-section match is always reported; across
    /// sections only when both ids reach generated code, because a `<gpio>` id
    /// is only a reference name.
    fn duplicate_of(&self, id: &Ident, section: Section, tag: &str) -> Option<&AcceptedId> {
        let name = id.rust_name();
        let storage = format!("__{}_STORAGE", name.to_uppercase());
        let emits = tag != "gpio";
        self.idents.iter().find(|earlier| {
            let earlier_name = earlier.id.rust_name();
            if earlier.section == section {
                earlier_name == name
            } else {
                emits
                    && earlier.emits
                    && format!("__{}_STORAGE", earlier_name.to_uppercase()) == storage
            }
        })
    }

    /// Test-only snapshot of the internal graph before sealing.
    #[cfg(test)]
    pub fn snapshot(
        &self,
    ) -> (
        Vec<Device>,
        ResourceGraph,
        Vec<Service>,
        Vec<Diagnostic>,
        ResolvedOptions,
    ) {
        (
            self.devices.clone(),
            self.resources.clone(),
            self.services.clone(),
            self.warnings.clone(),
            self.options.clone(),
        )
    }

    /// Resolve each bus's execution mode from the devices bound to it and
    /// store it on the resource record before sealing.
    pub fn resolve_bus_modes(&mut self) {
        let runtime = self.runtime;
        let modes: Vec<crate::graph::BusMode> = self
            .resources
            .buses()
            .iter()
            .enumerate()
            .map(|(index, _)| crate::graph::bus_mode_of(&self.devices, runtime, BusId(index)))
            .collect();
        for (resource, mode) in self.resources.buses_mut().iter_mut().zip(modes) {
            resource.mode = mode;
        }
    }

    /// Source spans of the lowered nodes, keyed by their raw id.
    fn node_spans(&self) -> std::collections::BTreeMap<String, Range<usize>> {
        let mut spans = std::collections::BTreeMap::new();
        for gpio in &self.gpios {
            spans.insert(gpio.id.raw.clone(), gpio.span.clone());
        }
        for resource in self.resources.buses() {
            spans.insert(resource.id.raw.clone(), resource.id.span.clone());
        }
        for device in &self.devices {
            spans.insert(device.id().raw.clone(), device.id().span.clone());
        }
        for service in &self.services {
            spans.insert(service.id().raw.clone(), service.id().span.clone());
        }
        spans
    }

    /// Finish lowering. Every collected problem is returned together; a board
    /// is only built when there are none.
    pub fn into_board(
        mut self,
        meta: crate::core::CoreSettings,
    ) -> Result<Lowered, Vec<Diagnostic>> {
        if self.errors.is_empty() {
            let options = std::mem::take(&mut self.options);
            let board = crate::seal::seal_board(crate::seal::SealInput {
                meta: &meta.meta(),
                options,
                resources: &self.resources,
                devices: &self.devices,
                services: &self.services,
                gpios: &self.gpios,
                radios: &self.radios,
            });
            match board {
                Ok(board) => {
                    let problems = crate::validate::validate_board(&board, self.schema);
                    if !problems.is_empty() {
                        let spans = self.node_spans();
                        let errors = problems
                            .into_iter()
                            .map(|problem| {
                                let span = spans
                                    .get(problem.node.as_deref().unwrap_or(""))
                                    .cloned()
                                    .unwrap_or(0..0);
                                Diagnostic::error(
                                    codes::INTERNAL,
                                    span,
                                    format!("espforge bug: {}", problem.message),
                                    "this is an espforge bug; please report it with the project that triggered it",
                                )
                            })
                            .collect::<Vec<_>>();
                        return Err(errors);
                    }
                    Ok(Lowered {
                        board,
                        warnings: self.warnings,
                    })
                }
                Err(cycle) => {
                    let names = cycle
                        .iter()
                        .map(|id| format!("<{}>", id.as_str()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    Err(vec![Diagnostic::error(
                        codes::INTERNAL,
                        0..0,
                        "board dependency cycle",
                        format!("{names} form a provider cycle"),
                    )])
                }
            }
        } else {
            Err(self.errors)
        }
    }
}

/// A refused claim in the wording the diagnostics corpus pins: the code, the
/// title, the label and which span is underlined.
pub struct ConflictReport {
    pub code: DiagCode,
    pub message: &'static str,
    pub label: String,
    pub span: Range<usize>,
}

/// One element's name in a claim diagnostic: `<uart id="gps">`.
///
/// `slug` asks for the name the generated code binds ([`Ident::rust_name`])
/// instead of the name as written. One wording, one place: the claim labels and
/// the peripheral labels both call this.
fn element_name(owner: &Owner, slug: bool) -> String {
    let id = if slug {
        owner.id.rust_name()
    } else {
        owner.id.raw.clone()
    };
    format!("<{} id=\"{id}\">", owner.kind.tag())
}

/// The legacy wording for a refused claim, kept with the graph so every
/// element reports conflicts the same way.
///
/// The blame order and primary span follow the legacy `conflicts.rs` loops for
/// the cases the corpus pins. The corpus fixes each word: never rewrite one of
/// these labels without re-running it.
pub fn conflict_diagnostic(conflict: &Conflict) -> ConflictReport {
    let pin = conflict.pin.0;
    let existing = &conflict.existing;
    let incoming = &conflict.incoming;

    match conflict.kind {
        ConflictKind::Direction => ConflictReport {
            code: espforge_diagnostics::codes::CONFLICT_DIRECTION,
            message: "pin direction clash",
            label: format!(
                "{} and {}: one pin cannot be both input and output",
                element_name(&existing.owner, true),
                element_name(&incoming.owner, false)
            ),
            span: incoming.span.clone(),
        },
        ConflictKind::SelfClash => match existing.owner.kind {
            crate::graph::OwnerKind::I2c => ConflictReport {
                code: espforge_diagnostics::codes::CONFLICT_I2C_WIRING,
                message: "i2c wiring",
                label: format!(
                    "{} sda and scl cannot both be GPIO{pin}",
                    element_name(&existing.owner, false)
                ),
                span: incoming.span.clone(),
            },
            crate::graph::OwnerKind::Spi => ConflictReport {
                code: espforge_diagnostics::codes::CONFLICT_SPI_WIRING,
                message: "spi wiring",
                label: format!(
                    "{} sclk and mosi cannot both be GPIO{pin}",
                    element_name(&existing.owner, false)
                ),
                span: incoming.span.clone(),
            },
            crate::graph::OwnerKind::Uart => ConflictReport {
                code: espforge_diagnostics::codes::CONFLICT_UART_WIRING,
                message: "uart wiring",
                label: format!(
                    "{} tx and rx cannot both be GPIO{pin}",
                    element_name(&existing.owner, false)
                ),
                span: incoming.span.clone(),
            },
            _ => ConflictReport {
                code: espforge_diagnostics::codes::CONFLICT_PIN_USED,
                message: "pin already used",
                label: format!(
                    "{} claims GPIO{pin} twice",
                    element_name(&existing.owner, false)
                ),
                span: incoming.span.clone(),
            },
        },
        ConflictKind::Pin => pin_conflict(conflict),
    }
}

fn pin_conflict(conflict: &Conflict) -> ConflictReport {
    use crate::graph::OwnerKind::*;

    let pin = conflict.pin.0;
    let existing = &conflict.existing;
    let incoming = &conflict.incoming;
    let (code, message, label, span) = match (&existing.owner.kind, &incoming.owner.kind) {
        (Pin(a), Pin(b)) if a == b => (
            espforge_diagnostics::codes::CONFLICT_PIN_USED,
            "pin already used",
            format!(
                "{} and {} both use GPIO{pin}",
                element_name(&existing.owner, true),
                element_name(&incoming.owner, false)
            ),
            incoming.span.clone(),
        ),
        (I2c, Uart) | (Uart, I2c) => {
            let (i2c, uart) = if existing.owner.kind == I2c {
                (existing, incoming)
            } else {
                (incoming, existing)
            };
            (
                espforge_diagnostics::codes::CONFLICT_PIN,
                "pin conflict",
                format!(
                    "{} and {} both use GPIO{pin}",
                    element_name(&i2c.owner, false),
                    element_name(&uart.owner, false)
                ),
                i2c.span.clone(),
            )
        }
        (_, Pin(_)) => (
            espforge_diagnostics::codes::CONFLICT_PIN,
            "pin conflict",
            format!(
                "{} and {} both use GPIO{pin}",
                element_name(&incoming.owner, true),
                element_name(&existing.owner, false)
            ),
            incoming.span.clone(),
        ),
        (Pin(_), _) => (
            espforge_diagnostics::codes::CONFLICT_PIN,
            "pin conflict",
            format!(
                "{} and {} both use GPIO{pin}",
                element_name(&existing.owner, true),
                element_name(&incoming.owner, false)
            ),
            existing.span.clone(),
        ),
        _ => (
            espforge_diagnostics::codes::CONFLICT_PIN,
            "pin conflict",
            format!(
                "{} and {} both use GPIO{pin}",
                element_name(&existing.owner, false),
                element_name(&incoming.owner, false)
            ),
            existing.span.clone(),
        ),
    };
    ConflictReport {
        code,
        message,
        label,
        span,
    }
}

/// The Rust-identifier rule every device id must satisfy.
pub fn is_rust_ident(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(|c: char| c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::OwnerKind;
    use espforge_ir::model::Direction;
    use espforge_schema::Console;

    fn core() -> crate::core::CoreSettings {
        crate::core::CoreSettings {
            name: "rollback".into(),
            description: None,
            chip: "esp32c3".into(),
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
        }
    }

    fn owner(id: &str) -> Owner {
        Owner::new(OwnerKind::Pin("led".into()), Ident::new(id, 0..0))
    }

    /// One element is one transaction. A device that claims a pin, warns,
    /// accepts an id, declares a gpio, names a provider and binds a station,
    /// then reports, must leave the context exactly as it found it: without
    /// the whole snapshot the next element saw an id or a pin nobody owns.
    #[test]
    fn a_refused_element_leaves_nothing_behind() {
        let mut cx = LowerCx::new();
        cx.set_core(&core());
        cx.add_radio("wifi0");
        let before = cx.checkpoint();

        cx.warn(codes::INTERNAL, 0..0, "warning", "label");
        cx.idents.push(AcceptedId {
            section: Section::Devices,
            tag: "led".into(),
            id: Ident::new("red", 0..0),
            emits: true,
        });
        cx.add_gpio(GpioDecl {
            id: Ident::new("gpio18", 0..0),
            pin: 18,
            direction: Some(Direction::Output),
            span: 0..0,
        });
        cx.add_provider("network", "net");
        cx.set_radio_station("wifi0", "sta");
        cx.add_radio("wifi1");
        cx.claim_pin(Pin(4), owner("red"), 0..0, PinUse::Output)
            .expect("an output on a free GPIO");

        cx.rollback(before);

        assert!(cx.idents.is_empty(), "no id left accepted");
        assert!(cx.gpios.is_empty(), "no gpio left declared");
        assert!(cx.warnings.is_empty(), "no warning left behind");
        assert!(cx.providers.is_empty(), "no provider left named");
        assert_eq!(cx.radios.len(), 1, "the before-checkpoint radio stays");
        assert_eq!(cx.radios[0].0, "wifi0");
        assert!(
            cx.radio_station("wifi0").is_none(),
            "the station is unbound"
        );
        assert!(cx.gpio("gpio18").is_none());
        // The pin is free again: the next element claims it without a conflict.
        cx.claim_pin(Pin(4), owner("red"), 0..0, PinUse::Output)
            .expect("the rolled-back pin is free");
    }
}
