//! Filling a catalogue class's `codegen` templates.
//!
//! A template is Rust with `{holes}` (`{{`/`}}` are literal braces). The holes
//! are filled from the resource the element lowered and, for a bound device,
//! from the binding it holds. A hole that cannot be filled makes the whole
//! template unavailable, which is how a class offers more than one spelling
//! (SPI's full-duplex and write-only constructors) without branching in KDL.

use std::collections::BTreeSet;

use espforge_elements::{Resource, ResourceBinding, ResourceParam};
use proc_macro2::TokenStream;

/// Render `template` against `resource`.
///
/// `None` means a hole the template names is not available, so the caller
/// should try its next template (or emit no handle at all). The filled text
/// failing to parse is the same answer: that spelling does not apply. Every
/// template is `syn`-checked at load, so the fallback never hides a malformed
/// catalogue in practice, while emission still never aborts on one.
pub(crate) fn render(
    resource: &Resource,
    binding: Option<&ResourceBinding>,
    template: &str,
    claims: &mut BTreeSet<String>,
) -> Option<TokenStream> {
    let text = fill(template, &mut |hole| value(resource, binding, hole, claims))?;
    text.parse::<TokenStream>().ok()
}

/// The value one hole names.
///
/// A `{peripheral}` or `{pin:…}` hole is a `Peripherals` field moved into
/// `Devices::new`, so it renders as the bare local name and is recorded in
/// `claims` for the destructuring line.
fn value(
    resource: &Resource,
    binding: Option<&ResourceBinding>,
    hole: &str,
    claims: &mut BTreeSet<String>,
) -> Option<String> {
    match hole.split_once(':') {
        None => match hole {
            "handle" => Some(format!("{}_bus", resource.id().rust_name())),
            "storage" => Some(format!(
                "__{}_STORAGE",
                resource.id().rust_name().to_uppercase()
            )),
            "name" => Some(resource.id().rust_name()),
            "peripheral" => resource.peripheral().map(|name| claimed(name, claims)),
            _ => None,
        },
        Some(("pin", name)) => resource
            .pin(name)
            .map(|pin| claimed(&format!("GPIO{}", pin.pin().0), claims)),
        Some(("param", name)) => resource.params.get(name).and_then(param_value),
        Some(("bind", name)) => {
            binding.and_then(|binding| binding_value(resource, binding, name, claims))
        }
        Some(_) => None,
    }
}

/// A binding value: its pin, its own parameter, or the resource value its
/// `device` declaration falls back to (`spi_khz` -> `frequency`).
fn binding_value(
    resource: &Resource,
    binding: &ResourceBinding,
    name: &str,
    claims: &mut BTreeSet<String>,
) -> Option<String> {
    if let Some(pin) = binding.pin(name) {
        return Some(claimed(&format!("GPIO{}", pin.pin().0), claims));
    }
    if let Some(slot) = binding.slot(name) {
        return Some(slot.to_string());
    }
    if let Some(value) = binding.params.get(name).and_then(param_value) {
        return Some(value);
    }
    let from = resource
        .codegen
        .as_ref()?
        .device
        .iter()
        .find(|value| value.name == name)?;
    let from = from.from.as_deref()?;
    resource.params.get(from).and_then(param_value)
}

/// One recorded value as Rust tokens.
fn param_value(value: &ResourceParam) -> Option<String> {
    match value {
        ResourceParam::Number(number) => Some(number.to_string()),
        ResourceParam::Text(text) => Some((*text).to_string()),
        ResourceParam::Flag(flag) => Some(flag.to_string()),
        ResourceParam::Framing(_) => None,
    }
}

/// A `Peripherals` field, recorded as moved into `Devices::new`.
fn claimed(name: &str, claims: &mut BTreeSet<String>) -> String {
    claims.insert(name.to_string());
    name.to_string()
}

/// Substitute every hole; `None` when one of them cannot be filled.
pub(crate) fn fill(
    template: &str,
    value: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '{' => {
                let hole: String = chars.by_ref().take_while(|&c| c != '}').collect();
                out.push_str(&value(&hole)?);
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            other => out.push(other),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubled_braces_are_literal_rust_braces() {
        let filled = fill("SpiConfig {{ mode: {param:mode} }}", &mut |hole| {
            (hole == "param:mode").then(|| "0".to_string())
        });
        assert_eq!(
            filled.as_deref(),
            Some("SpiConfig { mode: 0 }"),
            "Rust braces survive and the hole is filled"
        );
    }

    #[test]
    fn a_hole_without_a_value_makes_the_template_unavailable() {
        assert!(fill("let x = {pin:miso};", &mut |_| None).is_none());
    }
}
