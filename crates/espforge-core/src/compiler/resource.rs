//! Resources: the IR types come from `espforge-ir`; the constructors that
//! need the schema session live here.

use std::collections::BTreeMap;

use crate::schema::{BindingContract, Schema};
use crate::compiler::records::{BusMode, ClaimedPin, Ident};
use crate::compiler::records::{Resource, ResourceParam};

/// A resource whose shape a catalogue block declared.
///
/// The engine fills `pins`/`params` from the block, so the class has no
/// constructor here: the tag is the class.
pub fn declared(
    decl: &crate::schema::PeripheralDecl,
    id: Ident,
    peripheral: String,
) -> Resource {
    let mut resource = base(&decl.tag, id);
    resource.peripheral = Some(peripheral);
    resource
}

/// A resource with only its class and id set.
fn base(class: &str, id: Ident) -> Resource {
    Resource {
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

/// The binding contract a device on `tag` must honour.
///
/// A catalogued class publishes its contract in the schema. The one
/// hand-written class (`uart`) keeps its contract here until it moves into
/// the catalog.
pub(crate) fn binding_contract(schema: &Schema, tag: &str) -> Option<BindingContract> {
    if let Some(peripheral) = schema
        .element(tag)
        .and_then(|element| element.peripheral.as_ref())
    {
        return Some(peripheral.binding.clone());
    }
    match tag {
        "uart" => Some(BindingContract {
            single_peer: true,
            match_project_runtime: true,
            ..Default::default()
        }),
        _ => None,
    }
}

/// `<i2c>`: one controller and the two pins it owns.
pub fn i2c(id: Ident, peripheral: String, sda: ClaimedPin, scl: ClaimedPin, khz: u32) -> Resource {
    let mut resource = base("i2c", id);
    resource.peripheral = Some(peripheral);
    resource.pins.insert("sda".to_string(), sda);
    resource.pins.insert("scl".to_string(), scl);
    resource
        .params
        .insert("frequency".to_string(), ResourceParam::Number(khz));
    resource
}

/// `<spi>`: one controller, its clock and mode, and its control lines.
#[allow(clippy::too_many_arguments)]
pub fn spi(
    id: Ident,
    peripheral: String,
    sclk: ClaimedPin,
    mosi: ClaimedPin,
    miso: Option<ClaimedPin>,
    khz: u32,
    mode: u8,
    cs: Option<ClaimedPin>,
) -> Resource {
    let mut resource = base("spi", id);
    resource.peripheral = Some(peripheral);
    resource.pins.insert("sclk".to_string(), sclk);
    resource.pins.insert("mosi".to_string(), mosi);
    if let Some(miso) = miso {
        resource.pins.insert("miso".to_string(), miso);
    }
    if let Some(cs) = cs {
        resource.pins.insert("cs".to_string(), cs);
    }
    resource
        .params
        .insert("frequency".to_string(), ResourceParam::Number(khz));
    resource
        .params
        .insert("mode".to_string(), ResourceParam::Number(u32::from(mode)));
    resource
}

/// Test-only accessors: a fixture knows the value is there, and a missing one
/// is a broken fixture rather than a user's mistake.
///
/// Production code uses `pin()`/`number()`/`peripheral()` and handles the
/// `None` (emission records it as `E1301`). Traits, not inherent methods,
/// because the types now live in `espforge-ir`; they are `#[cfg(test)]`, so
/// the panic ratchet never sees them.
#[cfg(test)]
pub(crate) trait ResourceRequire {
    /// The peripheral name a fixture declared.
    fn require_peripheral(&self) -> &str;

    /// The pin a fixture declared under `name`.
    fn require_pin(&self, name: &str) -> &ClaimedPin;

    /// The number a fixture declared under `name`.
    fn require_number(&self, name: &str) -> u32;
}

#[cfg(test)]
impl ResourceRequire for Resource {
    fn require_peripheral(&self) -> &str {
        self.peripheral()
            .expect("a fixture resource declares its peripheral")
    }

    fn require_pin(&self, name: &str) -> &ClaimedPin {
        self.pin(name)
            .unwrap_or_else(|| panic!("a fixture resource declares its `{name}` pin"))
    }

    fn require_number(&self, name: &str) -> u32 {
        self.number(name)
            .unwrap_or_else(|| panic!("a fixture resource declares its `{name}`"))
    }
}

/// Test-only accessors for [`ResourceBinding`], for the same reason.
#[cfg(test)]
pub(crate) trait ResourceBindingRequire {
    /// The pin a fixture binding declared under `name`.
    fn require_pin(&self, name: &str) -> &ClaimedPin;

    /// The slot a fixture binding declared under `name`.
    fn require_slot(&self, name: &str) -> u8;
}

#[cfg(test)]
use crate::compiler::records::ResourceBinding;

#[cfg(test)]
impl ResourceBindingRequire for ResourceBinding {
    fn require_pin(&self, name: &str) -> &ClaimedPin {
        self.pin(name)
            .unwrap_or_else(|| panic!("a fixture binding declares its `{name}` pin"))
    }

    fn require_slot(&self, name: &str) -> u8 {
        self.slot(name)
            .unwrap_or_else(|| panic!("a fixture binding declares its `{name}` slot"))
    }
}
