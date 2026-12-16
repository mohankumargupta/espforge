//! Decoding neutral IR values against schema contracts.
//!
//! The sealed board records canonical schema tokens. Emission turns them into
//! Rust tokens through this module; a missing or wrongly-kinded value is an
//! emitter bug, never a hidden default.

use espforge_ir::{ResolvedOptions, Value};
use espforge_schema::{FlashSize, LogLevel, LoggerConfig, Runtime, Schema, ValueKind};

/// One decoded value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decoded<'a> {
    Int(u64),
    Text(&'a str),
    Flag(bool),
    Enum(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> Decoded<'a> {
    /// The textual rendering: ints as decimal, flags as `true`/`false`, text
    /// and enum tokens verbatim.
    pub fn text(&self) -> Option<String> {
        match self {
            Decoded::Int(number) => Some(number.to_string()),
            Decoded::Text(text) | Decoded::Enum(text) => Some((*text).to_string()),
            Decoded::Flag(flag) => Some(flag.to_string()),
            Decoded::Bytes(_) => None,
        }
    }
}

/// Decode `value` as `expected`, naming the attribute in errors.
pub fn decode<'a>(
    value: Option<&'a Value>,
    expected: ValueKind,
    what: &str,
) -> Result<Decoded<'a>, String> {
    let value = value.ok_or_else(|| format!("`{what}` is required but missing"))?;
    let decoded = match value {
        Value::Int(number) => Decoded::Int(*number),
        Value::Text(text) => Decoded::Text(text),
        Value::Flag(flag) => Decoded::Flag(*flag),
        Value::Enum(token) => Decoded::Enum(token),
        Value::Bytes(bytes) => Decoded::Bytes(bytes),
    };
    let matches = matches!(
        (expected, &decoded),
        (ValueKind::Int, Decoded::Int(_))
            | (ValueKind::Text, Decoded::Text(_))
            | (ValueKind::Flag, Decoded::Flag(_))
            | (ValueKind::Enum, Decoded::Enum(_))
            | (ValueKind::Bytes, Decoded::Bytes(_))
    );
    if matches {
        Ok(decoded)
    } else {
        Err(format!(
            "`{what}` has the wrong kind: expected {expected:?}, found {value:?}"
        ))
    }
}

/// Decode a node or binding attribute using its schema contract.
pub fn attr<'a>(
    schema: &Schema,
    capability: &str,
    binding: bool,
    attrs: &'a std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<Option<Decoded<'a>>, String> {
    let contract = schema
        .capability(capability)
        .ok_or_else(|| format!("no schema contract for capability `{capability}`"))?;
    let Some(def) = (if binding {
        contract.binding_attributes.get(name)
    } else {
        contract.attributes.get(name)
    }) else {
        return Err(format!(
            "`{capability}` has no {} attribute `{name}`",
            if binding { "binding" } else { "node" }
        ));
    };
    if !attrs.contains_key(name) {
        if def.required {
            return Err(format!(
                "`{capability}` attribute `{name}` is required but missing"
            ));
        }
        return Ok(None);
    }
    decode(attrs.get(name), def.kind, name).map(Some)
}

/// A required integer attribute.
pub fn int(
    schema: &Schema,
    capability: &str,
    binding: bool,
    attrs: &std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<u64, String> {
    match attr(schema, capability, binding, attrs, name)? {
        Some(Decoded::Int(number)) => Ok(number),
        Some(other) => Err(format!("`{name}` is not an integer: {other:?}")),
        None => Err(format!("`{name}` is required but absent")),
    }
}

/// A required text/enum token attribute.
pub fn token<'a>(
    schema: &Schema,
    capability: &str,
    binding: bool,
    attrs: &'a std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<&'a str, String> {
    match attr(schema, capability, binding, attrs, name)? {
        Some(Decoded::Enum(token)) => Ok(token),
        Some(Decoded::Text(text)) => Ok(text),
        Some(other) => Err(format!("`{name}` is not a token: {other:?}")),
        None => Err(format!("`{name}` is required but absent")),
    }
}

/// A required boolean attribute.
pub fn flag(
    schema: &Schema,
    capability: &str,
    binding: bool,
    attrs: &std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<bool, String> {
    match attr(schema, capability, binding, attrs, name)? {
        Some(Decoded::Flag(flag)) => Ok(flag),
        Some(other) => Err(format!("`{name}` is not a flag: {other:?}")),
        None => Err(format!("`{name}` is required but absent")),
    }
}

/// Map a canonical level token to a `Level` variant name.
pub fn level_variant(token: &str) -> Result<&'static str, String> {
    match token {
        "low" => Ok("Low"),
        "high" => Ok("High"),
        other => Err(format!("`{other}` is not a level token (`low` or `high`)")),
    }
}

/// Map a canonical pull token to a `Pull` variant name.
pub fn pull_variant(token: &str) -> Result<&'static str, String> {
    match token {
        "none" => Ok("None"),
        "up" => Ok("Up"),
        "down" => Ok("Down"),
        other => Err(format!(
            "`{other}` is not a pull token (`none`, `up` or `down`)"
        )),
    }
}

/// Map a canonical CS polarity token to a `CsPolarity` variant name.
pub fn cs_polarity_variant(token: &str) -> Result<&'static str, String> {
    match token {
        "active-low" => Ok("ActiveLow"),
        "active-high" => Ok("ActiveHigh"),
        other => Err(format!(
            "`{other}` is not a CS polarity token (`active-low` or `active-high`)"
        )),
    }
}

/// Map a canonical execution mode token to its `ExecRuntime` name.
pub fn exec_mode(token: &str) -> Result<ExecRuntime, String> {
    match token {
        "blocking" => Ok(ExecRuntime::Blocking),
        "async" => Ok(ExecRuntime::Async),
        other => Err(format!(
            "`{other}` is not an execution mode (`blocking` or `async`)"
        )),
    }
}

/// Emission-local execution runtime, decoded from `exec_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecRuntime {
    Blocking,
    Async,
}

/// The project runtime from `ResolvedOptions`.
pub fn runtime(opts: &ResolvedOptions) -> Result<Runtime, String> {
    let value = match opts.get("runtime") {
        Some(espforge_ir::options::OptValue::Str(text)) => text.as_str(),
        Some(espforge_ir::options::OptValue::List(items)) if !items.is_empty() => items[0].as_str(),
        _ => return Err("`runtime` is missing from the resolved options".into()),
    };
    Runtime::parse(value).ok_or_else(|| format!("`{value}` is not a runtime"))
}

/// The project logger configuration from `ResolvedOptions`: `None` when
/// `<logger>` is absent, `Some` when it is present.
pub fn logger_config(opts: &ResolvedOptions) -> Result<Option<LoggerConfig>, String> {
    if !opts.is_on("logger") {
        return Ok(None);
    }
    let level = option_level(opts, "logger_level")?
        .ok_or_else(|| "`logger_level` is missing while `logger` is on".to_string())?;
    Ok(Some(LoggerConfig {
        level,
        drivers: option_rule(opts, "logger_drivers")?,
        network: option_rule(opts, "logger_network")?,
        hal: option_rule(opts, "logger_hal")?,
    }))
}

fn option_level(opts: &ResolvedOptions, name: &str) -> Result<Option<LogLevel>, String> {
    match opts.get(name) {
        Some(espforge_ir::options::OptValue::Str(text)) => LogLevel::parse(text)
            .map(Some)
            .ok_or_else(|| format!("`{name}` = `{text}` is not a log level")),
        Some(_) | None => Ok(None),
    }
}

fn option_rule(opts: &ResolvedOptions, name: &str) -> Result<Option<LogLevel>, String> {
    match opts.get(name) {
        Some(espforge_ir::options::OptValue::Str(text)) if text == "inherit" => Ok(None),
        Some(espforge_ir::options::OptValue::Str(text)) => LogLevel::parse(text)
            .map(Some)
            .ok_or_else(|| format!("`{name}` = `{text}` is not a log level")),
        Some(_) => Err(format!("`{name}` is not a text option")),
        None => Ok(None),
    }
}

/// The OTA flash size from `ResolvedOptions`, when OTA is on.
pub fn flash_size(opts: &ResolvedOptions) -> Result<Option<FlashSize>, String> {
    if !opts.is_on("ota") {
        return Ok(None);
    }
    match opts.get("ota_flash_size") {
        Some(espforge_ir::options::OptValue::Str(text)) => FlashSize::parse(text)
            .map(Some)
            .ok_or_else(|| format!("`ota_flash_size` = `{text}` is not a flash size")),
        _ => Err("`ota_flash_size` is missing while `ota` is on".into()),
    }
}

/// A node's execution mode, decoded from its `exec_mode` attribute.
pub fn node_exec_mode(
    schema: &Schema,
    capability: &str,
    attrs: &std::collections::BTreeMap<String, Value>,
) -> Result<ExecRuntime, String> {
    let token = token(schema, capability, false, attrs, "exec_mode")?;
    exec_mode(token)
}

/// The textual rendering of a sealed value, for template holes.
pub fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::Int(number) => Some(number.to_string()),
        Value::Text(text) | Value::Enum(text) => Some(text.clone()),
        Value::Flag(flag) => Some(flag.to_string()),
        Value::Bytes(_) => None,
    }
}
