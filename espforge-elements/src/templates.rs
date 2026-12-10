//! Filling a catalogue class's `codegen` templates.
//!
//! A template is Rust with `{holes}` (`{{`/`}}` are literal braces). The holes
//! are filled from the resource the element lowered and, for a bound device,
//! from the binding it holds. A hole that cannot be filled makes the whole
//! template unavailable, which is how a class offers more than one spelling
//! (SPI's full-duplex and write-only constructors) without branching in KDL.

use proc_macro2::TokenStream;

use crate::model::{Resource, ResourceBinding};
use crate::resource::ResourceParam;

/// Render `template` against `resource`.
///
/// `None` means a hole the template names is not available, so the caller
/// should try its next template (or emit no handle at all).
pub(crate) fn render(
    resource: &Resource,
    binding: Option<&ResourceBinding>,
    template: &str,
) -> Option<TokenStream> {
    let text = fill(template, &|hole| value(resource, binding, hole))?;
    Some(text.parse::<TokenStream>().unwrap_or_else(|error| {
        panic!("`{template}` does not parse as Rust after filling its holes: {error}")
    }))
}

/// The value one hole names.
fn value(resource: &Resource, binding: Option<&ResourceBinding>, hole: &str) -> Option<String> {
    match hole.split_once(':') {
        None => match hole {
            "handle" => Some(format!("{}_bus", resource.id().rust_name())),
            "storage" => Some(format!(
                "__{}_STORAGE",
                resource.id().rust_name().to_uppercase()
            )),
            "name" => Some(resource.id().rust_name()),
            "peripheral" => Some(registered(resource.require_peripheral())),
            _ => None,
        },
        Some(("pin", name)) => resource
            .pin(name)
            .map(|pin| registered(&format!("GPIO{}", pin.pin().0))),
        Some(("param", name)) => resource.params.get(name).and_then(param_value),
        Some(("bind", name)) => binding.and_then(|binding| binding_value(resource, binding, name)),
        Some(_) => None,
    }
}

/// A binding value: its pin, its own parameter, or the resource value its
/// `device` declaration falls back to (`spi_khz` -> `frequency`).
fn binding_value(resource: &Resource, binding: &ResourceBinding, name: &str) -> Option<String> {
    if let Some(pin) = binding.pin(name) {
        return Some(registered(&format!("GPIO{}", pin.pin().0)));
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
        .find(|value| value.name == name)?
        .from
        .as_deref()?;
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

/// `unsafe { registry.peripherals.GPIO6.clone_unchecked() }`.
fn registered(name: &str) -> String {
    format!("unsafe {{ registry.peripherals.{name}.clone_unchecked() }}")
}

/// Substitute every hole; `None` when one of them cannot be filled.
fn fill(template: &str, value: &dyn Fn(&str) -> Option<String>) -> Option<String> {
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
        let filled = fill("SpiConfig {{ mode: {param:mode} }}", &|hole| {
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
        assert!(fill("let x = {pin:miso};", &|_| None).is_none());
    }
}
