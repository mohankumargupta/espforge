//! Attaching parsed peripheral blocks to their `element` blocks.

use super::*;
use crate::*;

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
        let has_element_fields = decl.summary.is_some()
            || decl.description.is_some()
            || !decl.attrs.is_empty()
            || !decl.examples.is_empty()
            || !decl.see_also.is_empty();
        if schema.element(&decl.tag).is_none() {
            if decl.summary.is_none() {
                errors.push(err(
                    decl.span.clone(),
                    format!("peripheral `{}` has no `element` block", decl.tag),
                    "an `element` block declares its attributes and examples; \
                     the peripheral block adds its lowering",
                ));
                continue;
            }
            if decl.examples.is_empty() {
                errors.push(err(
                    decl.span.clone(),
                    format!("element `{}` has no example", decl.tag),
                    "write `example \"minimal\" #\"<tag ... />\"#`",
                ));
                continue;
            }
            schema.elements.push(Element {
                tag: decl.tag.clone(),
                section: "peripherals".to_string(),
                summary: decl.summary.clone().unwrap_or_default(),
                description: decl.description.clone(),
                attrs: decl.attrs.clone(),
                examples: decl.examples.clone(),
                see_also: decl.see_also.clone(),
                provides: (!decl.provides.is_empty()).then(|| decl.provides.clone()),
                recipe: None,
                driver: None,
                peripheral: None,
                service_recipe: None,
                implementation: None,
                dependencies: Vec::new(),
                source: decl.source.clone(),
                span: decl.span.clone(),
            });
        } else if has_element_fields {
            errors.push(err(
                decl.span.clone(),
                format!(
                    "peripheral `{}` declares element fields beside an existing `element` block",
                    decl.tag
                ),
                "keep the attributes and examples in one place: the element block or the peripheral block",
            ));
            continue;
        }
        let Some(element) = schema.element_mut(&decl.tag) else {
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
            for dependency in &decl.dependencies {
                if element
                    .dependencies
                    .iter()
                    .any(|known| known.package == dependency.package)
                {
                    errors.push(err(
                        decl.span.clone(),
                        format!(
                            "peripheral `{}` declares duplicate dependency `{}`",
                            decl.tag, dependency.package
                        ),
                        "each crate is declared once",
                    ));
                } else {
                    element.dependencies.push(dependency.clone());
                }
            }
            element.peripheral = Some(decl);
        }
    }
}

