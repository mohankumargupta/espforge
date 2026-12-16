//! The capability contract view: sealed node and binding attributes.
//!
//! [`AttributeDef`] here describes a value sealed onto `Node.params` or
//! `Binding.params`, not a source `.espf` attribute. The view is derived from
//! the same KDL the schema already loads (`peripherals.kdl` `param`, `slot`
//! and `device` blocks; `espf.schema.kdl` elements; driver and service
//! recipes), so the vocabulary has one source of truth.

use std::collections::BTreeMap;

use espforge_ir::Value;

use crate::catalogue::DeviceValueKind;
use crate::{AttrKind, Element, PeripheralDecl, Schema};

/// The kind of a sealed attribute value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Int,
    Text,
    Flag,
    Enum,
    Bytes,
}

/// One sealed attribute's contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeDef {
    pub name: String,
    pub kind: ValueKind,
    pub required: bool,
    pub default: Option<Value>,
    /// Allowed tokens for an `Enum` attribute, in schema order.
    pub allowed: Vec<String>,
    /// Inclusive numeric range for an `Int` attribute.
    pub range: Option<(u64, u64)>,
}

impl AttributeDef {
    pub fn int(name: &str) -> Self {
        Self {
            name: name.to_string(),
            kind: ValueKind::Int,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }

    pub fn text(name: &str) -> Self {
        Self {
            name: name.to_string(),
            kind: ValueKind::Text,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }

    pub fn flag(name: &str) -> Self {
        Self {
            name: name.to_string(),
            kind: ValueKind::Flag,
            required: false,
            default: None,
            allowed: Vec::new(),
            range: None,
        }
    }

    pub fn enumeration(name: &str, allowed: &[&str]) -> Self {
        Self {
            name: name.to_string(),
            kind: ValueKind::Enum,
            required: false,
            default: None,
            allowed: allowed.iter().map(|choice| choice.to_string()).collect(),
            range: None,
        }
    }

    pub fn required(mut self, value: bool) -> Self {
        self.required = value;
        self
    }
}

/// One capability's sealed contract: a node tag or a binding capability.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityDef {
    pub name: String,
    /// Attributes sealed onto a node of this capability.
    pub attributes: BTreeMap<String, AttributeDef>,
    /// Attributes sealed onto a binding for this capability.
    pub binding_attributes: BTreeMap<String, AttributeDef>,
    /// Slot names a binding for this capability may allocate.
    pub slots: Vec<String>,
    /// The interface this capability provides, when it provides one.
    pub provides: Option<String>,
}

/// One failed lookup or validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueError {
    UnknownCapability(String),
    UnknownAttribute {
        capability: String,
        attribute: String,
    },
    WrongKind {
        capability: String,
        attribute: String,
        expected: ValueKind,
        found: ValueKind,
    },
    NotAllowed {
        capability: String,
        attribute: String,
        value: String,
        allowed: Vec<String>,
    },
    OutOfRange {
        capability: String,
        attribute: String,
        value: u64,
        range: (u64, u64),
    },
    MissingRequired {
        capability: String,
        attribute: String,
    },
    InvalidCombination(String),
}

impl std::fmt::Display for ValueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValueError::UnknownCapability(name) => {
                write!(f, "unknown capability `{name}`")
            }
            ValueError::UnknownAttribute {
                capability,
                attribute,
            } => write!(f, "`{capability}` has no sealed attribute `{attribute}`"),
            ValueError::WrongKind {
                capability,
                attribute,
                expected,
                found,
            } => write!(
                f,
                "`{capability}.{attribute}` expects {expected:?}, found {found:?}"
            ),
            ValueError::NotAllowed {
                capability,
                attribute,
                value,
                allowed,
            } => write!(
                f,
                "`{capability}.{attribute}` = `{value}` is not one of: {}",
                allowed.join(", ")
            ),
            ValueError::OutOfRange {
                capability,
                attribute,
                value,
                range,
            } => write!(
                f,
                "`{capability}.{attribute}` = {value} is outside {}..={}",
                range.0, range.1
            ),
            ValueError::MissingRequired {
                capability,
                attribute,
            } => write!(
                f,
                "`{capability}` is missing required attribute `{attribute}`"
            ),
            ValueError::InvalidCombination(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ValueError {}

/// The kind of a sealed `Value`.
pub fn value_kind(value: &Value) -> ValueKind {
    match value {
        Value::Int(_) => ValueKind::Int,
        Value::Text(_) => ValueKind::Text,
        Value::Flag(_) => ValueKind::Flag,
        Value::Enum(_) => ValueKind::Enum,
        Value::Bytes(_) => ValueKind::Bytes,
    }
}

impl Schema {
    /// The contract for capability or node tag `name`.
    pub fn capability(&self, name: &str) -> Option<&CapabilityDef> {
        self.capabilities.get(name)
    }

    /// The node attribute contract on `capability`.
    pub fn attribute(&self, capability: &str, name: &str) -> Option<&AttributeDef> {
        self.capability(capability)?.attributes.get(name)
    }

    /// The binding attribute contract on `capability`.
    pub fn binding_attribute(&self, capability: &str, name: &str) -> Option<&AttributeDef> {
        self.capability(capability)?.binding_attributes.get(name)
    }

    /// The schema default for a sealed attribute, if it has one.
    pub fn default_value(&self, capability: &str, name: &str) -> Option<&Value> {
        self.capability(capability)?
            .attributes
            .get(name)?
            .default
            .as_ref()
    }

    /// Check a value's kind, allowed tokens and range against `capability`'s
    /// node attribute contract.
    pub fn validate_kind(
        &self,
        capability: &str,
        name: &str,
        value: &Value,
    ) -> Result<(), ValueError> {
        self.validate_in(capability, name, value, false)
    }

    /// Check a binding value against `capability`'s binding contract.
    pub fn validate_binding_value(
        &self,
        capability: &str,
        name: &str,
        value: &Value,
    ) -> Result<(), ValueError> {
        self.validate_in(capability, name, value, true)
    }

    /// Check one sealed value against its contract; a shorthand for
    /// [`Schema::validate_kind`].
    pub fn validate_value(
        &self,
        capability: &str,
        name: &str,
        value: &Value,
    ) -> Result<(), ValueError> {
        self.validate_kind(capability, name, value)
    }

    fn validate_in(
        &self,
        capability: &str,
        name: &str,
        value: &Value,
        binding: bool,
    ) -> Result<(), ValueError> {
        let def = self
            .capability(capability)
            .ok_or_else(|| ValueError::UnknownCapability(capability.to_string()))?;
        let attributes = if binding {
            &def.binding_attributes
        } else {
            &def.attributes
        };
        let attr = attributes
            .get(name)
            .ok_or_else(|| ValueError::UnknownAttribute {
                capability: capability.to_string(),
                attribute: name.to_string(),
            })?;
        let found = value_kind(value);
        if found != attr.kind {
            return Err(ValueError::WrongKind {
                capability: capability.to_string(),
                attribute: name.to_string(),
                expected: attr.kind,
                found,
            });
        }
        match value {
            Value::Enum(token) => {
                if !attr.allowed.is_empty() && !attr.allowed.contains(token) {
                    return Err(ValueError::NotAllowed {
                        capability: capability.to_string(),
                        attribute: name.to_string(),
                        value: token.clone(),
                        allowed: attr.allowed.clone(),
                    });
                }
            }
            Value::Int(number) => {
                if let Some(range) = attr.range
                    && !(range.0..=range.1).contains(number)
                {
                    return Err(ValueError::OutOfRange {
                        capability: capability.to_string(),
                        attribute: name.to_string(),
                        value: *number,
                        range,
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Build the capability contract view from the parsed schema.
pub(crate) fn build(schema: &Schema) -> BTreeMap<String, CapabilityDef> {
    let mut map: BTreeMap<String, CapabilityDef> = BTreeMap::new();
    for element in &schema.elements {
        let mut def = CapabilityDef {
            name: element.tag.clone(),
            provides: element.provides.clone(),
            ..CapabilityDef::default()
        };
        match element_role(element) {
            Role::Peripheral(Some(decl)) => build_peripheral(element, decl, &mut def),
            Role::Peripheral(None) => build_hand_written_peripheral(element, &mut def),
            Role::PinRecipe => {
                def.attributes.insert(
                    "runtime".into(),
                    AttributeDef::text("runtime").required(true),
                );
                for attr in &element.attrs {
                    if matches!(attr.kind, AttrKind::Bool) {
                        def.attributes.insert(
                            attr.name.clone(),
                            AttributeDef::flag(&attr.name).required(attr.required),
                        );
                    }
                }
            }
            Role::Driver => {
                for attr in &element.attrs {
                    def.attributes.insert(attr.name.clone(), sealed_attr(attr));
                }
            }
            Role::ServiceRecipe => {
                for attr in &element.attrs {
                    def.attributes.insert(attr.name.clone(), sealed_attr(attr));
                }
            }
            Role::HandWrittenService => {
                for attr in &element.attrs {
                    if matches!(attr.kind, AttrKind::Ident | AttrKind::Ref { .. }) {
                        continue;
                    }
                    def.attributes.insert(attr.name.clone(), sealed_attr(attr));
                }
            }
            Role::Other => {
                for attr in &element.attrs {
                    if matches!(
                        attr.kind,
                        AttrKind::Ident | AttrKind::Ref { .. } | AttrKind::Pin
                    ) {
                        continue;
                    }
                    def.attributes.insert(attr.name.clone(), sealed_attr(attr));
                }
            }
        }
        def.attributes.insert(
            "exec_mode".into(),
            AttributeDef::enumeration("exec_mode", &["blocking", "async"]).required(true),
        );
        map.insert(element.tag.clone(), def);
    }
    for element in &schema.elements {
        if let Some(interface) = &element.provides
            && !map.contains_key(interface)
        {
            map.insert(
                interface.clone(),
                CapabilityDef {
                    name: interface.clone(),
                    provides: Some(interface.clone()),
                    ..CapabilityDef::default()
                },
            );
        }
    }
    // Binding contracts come from the peripheral catalogue block only.
    for element in &schema.elements {
        let Some(decl) = element.peripheral.as_ref() else {
            continue;
        };
        let Some(def) = map.get_mut(&decl.tag) else {
            continue;
        };
        for slot in &decl.slots {
            if !def.slots.contains(&slot.name) {
                def.slots.push(slot.name.clone());
            }
        }
        if let Some(unique) = &decl.binding.unique_param {
            let mut attr = AttributeDef::int(&unique.name).required(true);
            attr.range = Some((0, 255));
            def.binding_attributes.insert(unique.name.clone(), attr);
        }
        if let Some(codegen) = &decl.codegen {
            for value in &codegen.device {
                match value.kind {
                    DeviceValueKind::Slot => {
                        if !def.slots.contains(&value.name) {
                            def.slots.push(value.name.clone());
                        }
                    }
                    DeviceValueKind::Pin => {}
                    DeviceValueKind::Param => {
                        let mut attr = AttributeDef::int(&value.name);
                        if let Some(from) = &value.from
                            && let Some(source) = decl
                                .attrs
                                .iter()
                                .chain(
                                    schema
                                        .element(&decl.tag)
                                        .map(|e| e.attrs.iter())
                                        .into_iter()
                                        .flatten(),
                                )
                                .find(|attr| attr.name == *from)
                        {
                            attr.range = source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
                            attr.default = source
                                .default
                                .as_deref()
                                .and_then(|text| text.parse::<u64>().ok().map(Value::Int));
                        }
                        def.binding_attributes.insert(value.name.clone(), attr);
                    }
                    DeviceValueKind::Text => {
                        let attr = if value.choices.is_empty() {
                            AttributeDef::text(&value.name)
                        } else {
                            let allowed: Vec<&str> =
                                value.choices.iter().map(String::as_str).collect();
                            AttributeDef::enumeration(&value.name, &allowed)
                        };
                        def.binding_attributes.insert(value.name.clone(), attr);
                    }
                    DeviceValueKind::Flag => {
                        def.binding_attributes
                            .insert(value.name.clone(), AttributeDef::flag(&value.name));
                    }
                }
            }
        }
    }
    map
}

enum Role<'a> {
    Peripheral(Option<&'a PeripheralDecl>),
    PinRecipe,
    Driver,
    ServiceRecipe,
    HandWrittenService,
    Other,
}

fn element_role(element: &Element) -> Role<'_> {
    if element.section == "peripherals" {
        return Role::Peripheral(element.peripheral.as_ref());
    }
    if element.recipe.is_some() && matches!(element.section.as_str(), "peripherals" | "devices") {
        return Role::PinRecipe;
    }
    if element.driver.is_some() {
        return Role::Driver;
    }
    if element.service_recipe.is_some() {
        return Role::ServiceRecipe;
    }
    if element.section == "services" {
        return Role::HandWrittenService;
    }
    Role::Other
}

fn build_peripheral(element: &Element, decl: &PeripheralDecl, def: &mut CapabilityDef) {
    def.attributes.insert(
        "peripheral".into(),
        AttributeDef::text("peripheral").required(true),
    );
    for param in &decl.params {
        let mut attr = AttributeDef::int(&param.name).required(true);
        if let Some(default) = param.default {
            attr.default = Some(Value::Int(u64::from(default)));
        }
        if let Some(source) = element
            .attrs
            .iter()
            .find(|a| a.name == param.attr || a.name == param.name)
        {
            attr.range = source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
        }
        def.attributes.insert(param.name.clone(), attr);
    }
}

fn build_hand_written_peripheral(element: &Element, def: &mut CapabilityDef) {
    if element.tag == "uart" {
        def.attributes.insert(
            "peripheral".into(),
            AttributeDef::text("peripheral").required(true),
        );
        let mut baud = AttributeDef::int("baud").required(true);
        if let Some(source) = element.attrs.iter().find(|a| a.name == "baud_rate") {
            baud.range = source.range.map(|(l, h)| (u64::from(l), u64::from(h)));
        }
        def.attributes.insert("baud".into(), baud);
        for name in ["parity", "stop_bits"] {
            if let Some(source) = element.attrs.iter().find(|a| a.name == name)
                && let AttrKind::Choice(choices) = &source.kind
            {
                let allowed: Vec<&str> = choices.iter().map(String::as_str).collect();
                def.attributes.insert(
                    name.into(),
                    AttributeDef::enumeration(name, &allowed).required(true),
                );
            }
        }
    }
}

fn sealed_attr(attr: &crate::AttrDef) -> AttributeDef {
    let mut out = match &attr.kind {
        AttrKind::Pin | AttrKind::Hex | AttrKind::U32 => AttributeDef::int(&attr.name),
        AttrKind::Bool => AttributeDef::flag(&attr.name),
        AttrKind::Choice(_)
        | AttrKind::Ident
        | AttrKind::Str
        | AttrKind::Freq
        | AttrKind::Ref { .. }
        | AttrKind::PinOrRef
        | AttrKind::List(_) => AttributeDef::text(&attr.name),
    };
    out.required = attr.required
        && !matches!(
            attr.kind,
            AttrKind::Ident | AttrKind::Ref { .. } | AttrKind::Pin
        );
    out.range = attr.range.map(|(l, h)| (u64::from(l), u64::from(h)));
    if let Some(default) = attr.default.as_deref() {
        out.default = match out.kind {
            ValueKind::Int => default.parse::<u64>().ok().map(Value::Int),
            ValueKind::Flag => match default {
                "true" => Some(Value::Flag(true)),
                "false" => Some(Value::Flag(false)),
                _ => None,
            },
            ValueKind::Enum => Some(Value::Enum(default.to_string())),
            ValueKind::Text => Some(Value::Text(default.to_string())),
            ValueKind::Bytes => None,
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AttrKind, PERIPHERALS_SCHEMA_KDL, SCHEMA_KDL, SERVICES_SCHEMA_KDL, load_all, load_composed,
        schema,
    };

    #[test]
    fn every_element_and_its_sealed_attributes_resolve() {
        let schema = schema();
        for element in &schema.elements {
            let def = schema
                .capability(&element.tag)
                .unwrap_or_else(|| panic!("`{}` has no capability contract", element.tag));
            assert!(
                def.attributes.contains_key("exec_mode"),
                "`{}` lacks exec_mode",
                element.tag
            );
            match element_role(element) {
                Role::Peripheral(Some(decl)) => {
                    for param in &decl.params {
                        assert!(
                            def.attributes.contains_key(&param.name),
                            "`{}` lacks param `{}`",
                            element.tag,
                            param.name
                        );
                    }
                    if let Some(codegen) = &decl.codegen {
                        for value in &codegen.device {
                            if matches!(value.kind, DeviceValueKind::Pin) {
                                continue;
                            }
                            assert!(
                                def.slots.contains(&value.name)
                                    || def.binding_attributes.contains_key(&value.name),
                                "`{}` lacks binding value `{}`",
                                element.tag,
                                value.name
                            );
                        }
                    }
                }
                Role::Peripheral(None) => {}
                Role::PinRecipe => {
                    assert!(def.attributes.contains_key("runtime"));
                    for attr in &element.attrs {
                        if matches!(attr.kind, AttrKind::Bool) {
                            assert!(def.attributes.contains_key(&attr.name), "{}", attr.name);
                        }
                    }
                }
                Role::Driver | Role::ServiceRecipe => {
                    for attr in &element.attrs {
                        assert!(
                            def.attributes.contains_key(&attr.name),
                            "`{}` lacks `{}`",
                            element.tag,
                            attr.name
                        );
                    }
                }
                Role::HandWrittenService => {
                    for attr in &element.attrs {
                        if matches!(attr.kind, AttrKind::Ident | AttrKind::Ref { .. }) {
                            continue;
                        }
                        assert!(
                            def.attributes.contains_key(&attr.name),
                            "`{}` lacks `{}`",
                            element.tag,
                            attr.name
                        );
                    }
                }
                Role::Other => {
                    for attr in &element.attrs {
                        if matches!(
                            attr.kind,
                            AttrKind::Ident | AttrKind::Ref { .. } | AttrKind::Pin
                        ) {
                            continue;
                        }
                        assert!(
                            def.attributes.contains_key(&attr.name),
                            "`{}` lacks `{}`",
                            element.tag,
                            attr.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn existing_defaults_are_preserved_in_schema_and_contracts() {
        let schema = schema();
        let expected = [
            ("runtime", "blocking"),
            ("console", "uart"),
            ("ota_flash_size", "4MB"),
            ("logger_level", "info"),
            ("logger_drivers", "inherit"),
            ("logger_network", "inherit"),
            ("logger_hal", "warn"),
        ];
        for (name, default) in expected {
            let option = schema
                .options
                .iter()
                .find(|option| option.name == name)
                .unwrap_or_else(|| panic!("option `{name}` is missing"));
            assert_eq!(
                option.default,
                Some(espforge_ir::options::OptValue::Str(default.into())),
                "option `{name}`"
            );
        }
        assert_eq!(
            schema
                .options
                .iter()
                .find(|o| o.name == "ota_rollback")
                .and_then(|o| o.default.clone()),
            Some(espforge_ir::options::OptValue::Bool(true))
        );
        assert_eq!(
            schema.default_value("ledc", "frequency"),
            Some(&Value::Int(1000))
        );
        assert_eq!(
            schema.default_value("ledc", "resolution"),
            Some(&Value::Int(10))
        );
        let uart = schema.capability("uart").expect("uart contract");
        assert_eq!(
            uart.attributes.get("parity").map(|a| a.kind),
            Some(ValueKind::Enum)
        );
        assert_eq!(
            uart.attributes.get("stop_bits").map(|a| a.kind),
            Some(ValueKind::Enum)
        );
    }

    #[test]
    fn every_enum_choice_is_accepted_and_unknown_choices_are_refused() {
        let schema = schema();
        for def in schema.capabilities.values() {
            for (name, attr) in def.attributes.iter().chain(def.binding_attributes.iter()) {
                if attr.kind != ValueKind::Enum {
                    continue;
                }
                assert!(
                    !attr.allowed.is_empty(),
                    "{}.{name} lists choices",
                    def.name
                );
                for choice in &attr.allowed {
                    let value = Value::Enum(choice.clone());
                    let result = if def.attributes.contains_key(name) {
                        schema.validate_value(&def.name, name, &value)
                    } else {
                        schema.validate_binding_value(&def.name, name, &value)
                    };
                    assert!(
                        result.is_ok(),
                        "{}.{name} accepts `{choice}`: {result:?}",
                        def.name
                    );
                }
                let value = Value::Enum("not-a-choice".into());
                let result = if def.attributes.contains_key(name) {
                    schema.validate_value(&def.name, name, &value)
                } else {
                    schema.validate_binding_value(&def.name, name, &value)
                };
                assert!(
                    matches!(result, Err(ValueError::NotAllowed { .. })),
                    "{}.{name} refuses an unknown choice: {result:?}",
                    def.name
                );
            }
        }
    }

    #[test]
    fn unknown_capability_lookups_and_values_fail_cleanly() {
        let schema = schema();
        assert!(schema.capability("no_such_capability").is_none());
        assert!(schema.attribute("no_such_capability", "x").is_none());
        assert!(
            schema
                .binding_attribute("no_such_capability", "x")
                .is_none()
        );
        assert!(schema.default_value("no_such_capability", "x").is_none());
        assert!(matches!(
            schema.validate_value("no_such_capability", "x", &Value::Int(1)),
            Err(ValueError::UnknownCapability(_))
        ));
        assert!(matches!(
            schema.validate_binding_value("no_such_capability", "x", &Value::Int(1)),
            Err(ValueError::UnknownCapability(_))
        ));
        assert!(matches!(
            schema.validate_value("uart", "no_such_attr", &Value::Int(1)),
            Err(ValueError::UnknownAttribute { .. })
        ));
    }

    #[test]
    fn load_and_load_composed_build_the_contract_view() {
        let loaded = load_all(&[SCHEMA_KDL, SERVICES_SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL])
            .expect("bundled schema loads");
        assert!(loaded.capabilities.contains_key("uart"));
        assert!(loaded.capabilities.contains_key("ledc"));
        let mut sources = vec![
            ("core.kdl".to_string(), SCHEMA_KDL.to_string()),
            ("services.kdl".to_string(), SERVICES_SCHEMA_KDL.to_string()),
            (
                "peripherals.kdl".to_string(),
                PERIPHERALS_SCHEMA_KDL.to_string(),
            ),
        ];
        sources.push((
            "test/extra.kdl".to_string(),
            r##"driver "contract_probe" {
    format_version 2
    summary "probe"
    category "sensor"
    bus "i2c" { address }
    codegen {
        feature "contract-probe"
        runtime "blocking" {
            type "probe::Probe"
            constructor "probe::Probe::new({bus_device}, {address})"
        }
    }
    example "minimal" #"<contract_probe id="p" bus="$i2c0" address="0x10" />"#
}
"##
            .to_string(),
        ));
        let composed = load_composed(&sources).expect("composed schema loads");
        let probe = composed
            .capability("contract_probe")
            .expect("composed capability has a contract");
        assert!(probe.attributes.contains_key("address"));
        assert!(probe.attributes.contains_key("exec_mode"));
        let i2c = composed.capability("i2c").expect("i2c binding contract");
        assert!(i2c.binding_attributes.contains_key("address"));
    }
}
