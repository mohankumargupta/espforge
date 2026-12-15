//! Resources: the IR types come from `espforge-ir`; the constructors that
//! need the schema session live here.

use std::collections::BTreeMap;

use espforge_ir::catalogue::{BindingContract, Codegen};
use espforge_ir::model::{ClaimedPin, Ident};
use espforge_ir::resource::{Resource, ResourceParam};

/// A resource whose shape a catalogue block declared.
///
/// The engine fills `pins`/`params` from the block, so the class has no
/// constructor here: the tag is the class and the capability is the one
/// the block provides.
pub fn declared(decl: &espforge_schema::PeripheralDecl, id: Ident, peripheral: String) -> Resource {
    let mut resource = base(&decl.tag, id);
    resource.provides = decl.provides.clone();
    resource.peripheral = Some(peripheral);
    resource.codegen = decl.codegen.clone();
    resource.binding = decl.binding.clone();
    resource.runtime_feature = decl.runtime_feature.clone();
    resource
}

/// A resource with only its class and id set.
fn base(class: &str, id: Ident) -> Resource {
    Resource {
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

/// `<i2c>`: one controller and the two pins it owns.
pub fn i2c(id: Ident, peripheral: String, sda: ClaimedPin, scl: ClaimedPin, khz: u32) -> Resource {
    let mut resource = base("i2c", id);
    resource.codegen = bundled_codegen("i2c");
    resource.binding = bundled_binding("i2c");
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
    resource.codegen = bundled_codegen("spi");
    resource.binding = bundled_binding("spi");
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

/// The bundled catalogue's emission templates for `tag`.
///
/// The hand-written constructors exist only so a test (or a legacy in-tree
/// caller) can build a resource without a schema session. They still emit
/// through the catalogue, so they carry the same templates the engine attaches
/// when it lowers `<tag>`.
fn bundled_codegen(tag: &str) -> Option<Codegen> {
    crate::schema::schema()
        .element(tag)?
        .peripheral
        .as_ref()?
        .codegen
        .clone()
}

/// The bundled catalogue's binding contract for `tag`, or the default when the
/// tag is hand-written rather than declared.
fn bundled_binding(tag: &str) -> BindingContract {
    crate::schema::schema()
        .element(tag)
        .and_then(|element| element.peripheral.as_ref())
        .map(|peripheral| peripheral.binding.clone())
        .unwrap_or_default()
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
use espforge_ir::resource::ResourceBinding;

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
