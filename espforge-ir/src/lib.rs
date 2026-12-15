//! The intermediate representation: the data a lowered board is.
//!
//! This crate is the seam between lowering and emission. `espforge-elements`
//! reads an ESPF file and fills these types in; `espforge-emit` reads them and
//! writes a project. Neither side needs the other to compile, and this crate
//! needs neither of them.
//!
//! The contents are data and the questions data can answer about itself: a
//! board's devices, a resource graph, a pin claim, a chip's metadata, the
//! option values the user chose. No KDL, no `syn`, no `quote!`, no filesystem.

pub mod catalogue;
pub mod chips;
pub mod model;
pub mod options;
pub mod pool;
pub mod resource;
pub mod services;

pub use catalogue::{
    BindingContract, BindingStyle, Codegen, CodegenMode, CodegenRuntime, DeviceValue,
    DeviceValueKind, PinDirection, UniqueParam,
};
pub use model::{
    Board, BusDevice, BusId, BusMode, Carrier, Claim, ClaimedPin, Conflict, ConflictKind, Console,
    Device, Direction, Driver, FlashSize, GpioDecl, HeldClash, HeldResource, Ident, LogLevel,
    LoggerConfig, LoweredBoard, Meta, OtaMeta, Owner, OwnerKind, PeripheralRefusal, Pin, PinDevice,
    PinDeviceKind, PinUse, ProtocolService, ReserveDecl, Resource, ResourceBinding, ResourceGraph,
    RmtChannelDevice, RmtDirection, RmtLevel, Runtime, RuntimeSupport, Service,
};
pub use options::{
    Answer, Answers, DerivedInputs, OptValue, OptionValueState, Origin, Resolved, ResolvedOptions,
    Why,
};
pub use resource::{ResourceParam, SlotSpec, TransportBinding};

/// The names the generated code already binds, so an id that matches one of
/// them would produce a `rustc` error in `main.rs`/`lib.rs` instead of a
/// located diagnostic.
///
/// The list is the contract between this check and the emitter: a new local in
/// `main()` or a new `Context` field must be added here, and a test in
/// `espforge-emit` fails until it is.
pub const RESERVED_IDENTS: &[&str] = &[
    // `main()` locals and `Context` fields.
    "registry",
    "peripherals",
    "logger",
    "delay",
    "ctx",
    "devices",
    "services",
    "spawner",
    // The `Context` field of a project with `<ota />`.
    "ota",
    // Crate items and the `app.rs` contract.
    "app",
    "main",
    "setup",
    "forever",
    "Context",
    "CTX",
];
