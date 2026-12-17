//! Loading, composing and cross-checking schema sources.

use kdl::KdlDocument;

use crate::schema::{parse_element, parse_section};
use crate::{
    AttrDef, AttrKind, PartSource, Schema, SchemaError, capability, driver, err, hex_byte,
    node_range, parse_options, peripheral,
};


/// Parse one schema source, such as `espf.schema.kdl`. All problems are
/// reported, each with the byte span of the offending KDL node or argument.
/// Checks include reserved names, tag uniqueness across sections, every `to=`
/// and `see_also` target, and that every element has a summary and at least one
/// example.
pub fn load(src: &str) -> Result<Schema, Vec<SchemaError>> {
    load_all(&[src])
}

/// Parse several schema sources into one schema.
///
/// The core vocabulary lives in `espforge-schema`; a driver crate co-locates
/// its own `# devices` elements beside its code. Composing is the caller's
/// job, so that every crate owns the file it embeds and no crate reaches into
/// a sibling checkout with `include_str!`. Cross-source checks (tag uniqueness,
/// `to=` and `see_also` targets) run once, after every source is parsed, so a
/// fragment may refer to an element declared in another one.
pub fn load_all(sources: &[&str]) -> Result<Schema, Vec<SchemaError>> {
    let mut schema = Schema::new();
    let mut errors = Vec::new();
    for src in sources {
        parse_into(&mut schema, src, &mut errors);
    }
    peripheral::attach(&mut schema, &mut errors);
    schema.capabilities = capability::build(&schema);

    check_references(&schema, &mut errors);
    check_compositions(&schema, &mut errors);

    if errors.is_empty() {
        Ok(schema)
    } else {
        errors.sort_by_key(|e| e.span.start);
        Err(errors)
    }
}

/// Parse several **named** sources into one schema, recording where each
/// element came from and refusing a tag declared twice.
///
/// This is the runtime-composition entry point: the caller supplies the
/// bundled files first, then project manifests in precedence order. The label
/// is the path a user can open, so a duplicate names both files instead of
/// silently shadowing one. Unlike [`load_all`], a later source may only add
/// elements: sections it does not redeclare are borrowed from the sources
/// before it, which is what a one-element driver manifest needs.
pub fn load_composed(sources: &[(String, String)]) -> Result<Schema, Vec<SchemaError>> {
    let mut schema = Schema::new();
    let mut errors = Vec::new();
    for (label, text) in sources {
        // A fragment may name a section declared by an earlier source, so the
        // temp schema starts with what is already there. Its elements start
        // empty: duplicates are `extend`'s business, with both labels.
        let mut one = Schema::new();
        one.sections = schema.sections.clone();
        // The catalogue is visible while this source's drivers parse, so a
        // `bus "<kind>"` resolves against the peripherals read so far. The
        // clone is a lookup copy: draining the inherited prefix leaves only
        // the blocks this source declares for `extend` to append.
        let inherited = schema.peripherals.len();
        one.peripherals = schema.peripherals.clone();
        parse_into(&mut one, text, &mut errors);
        one.peripherals.drain(..inherited);
        if let Err(duplicates) = schema.extend(one, label) {
            errors.extend(duplicates);
        }
    }

    peripheral::attach(&mut schema, &mut errors);
    schema.capabilities = capability::build(&schema);
    check_references(&schema, &mut errors);
    check_compositions(&schema, &mut errors);

    if errors.is_empty() {
        Ok(schema)
    } else {
        errors.sort_by_key(|e| e.span.start);
        Err(errors)
    }
}

impl Schema {
    /// Add `other`'s sections, options and elements to this schema.
    ///
    /// A section already present is kept (a driver fragment reuses the core's
    /// `devices` section); an option or element tag already present is a
    /// conflict, refused with both sources named. `source` labels the elements
    /// this call adds, so a later duplicate can say where the first one came
    /// from.
    pub fn extend(&mut self, other: Schema, source: &str) -> Result<(), Vec<SchemaError>> {
        let mut errors = Vec::new();
        for section in other.sections {
            if self.section_named(&section.name).is_none() {
                self.sections.push(section);
            }
        }
        for mut decl in other.peripherals {
            if decl.source.is_none() {
                decl.source = Some(source.to_string());
            }
            self.peripherals.push(decl);
        }
        for option in other.options {
            if self.get(&option.name).is_some() {
                errors.push(err(
                    option.span.clone(),
                    format!("duplicate option `{}`", option.name),
                    format!("`{source}` declares it too; each option is defined once"),
                ));
            } else {
                self.options.push(option);
            }
        }
        for mut element in other.elements {
            if let Some(existing) = self.element(&element.tag) {
                let first = existing.source.as_deref().unwrap_or("an earlier source");
                errors.push(err(
                    element.span.clone(),
                    format!("duplicate tag `{}`: `{source}` and `{first}`", element.tag),
                    format!(
                        "`<{}>` is already declared by `{first}`; a driver tag has one source",
                        element.tag
                    ),
                ));
            } else {
                element.source = Some(source.to_string());
                self.elements.push(element);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Parse one source into `schema`, reporting every problem in it.
fn parse_into(schema: &mut Schema, src: &str, errors: &mut Vec<SchemaError>) {
    let doc = match KdlDocument::parse_v2(src) {
        Ok(d) => d,
        Err(e) => {
            let syntax: Vec<SchemaError> = e
                .diagnostics
                .iter()
                .map(|d| {
                    let s = d.span;
                    err(
                        s.offset()..s.offset() + s.len(),
                        "invalid KDL",
                        d.message.as_deref().unwrap_or("syntax error"),
                    )
                })
                .collect();
            if syntax.is_empty() {
                errors.push(err(0..0, "invalid KDL", "the file is not valid KDL v2"));
            } else {
                errors.extend(syntax);
            }
            return;
        }
    };

    for node in doc.nodes() {
        match node.name().value() {
            "section" => parse_section(node, schema, errors),
            "element" => parse_element(node, schema, errors),
            "driver" => driver::parse_driver(node, schema, errors),
            "peripheral" => peripheral::parse_peripheral(node, schema, errors),
            "required" | "options" => parse_options(node, schema, errors),
            other => errors.push(err(
                node_range(node),
                format!("unknown top-level node `{other}`"),
                "expected `section`, `element` or `options`",
            )),
        }
    }
}

/// Check `to=` and `see_also` targets after every node is known.
fn check_references(schema: &Schema, errors: &mut Vec<SchemaError>) {
    for element in &schema.elements {
        for attr in &element.attrs {
            if let AttrKind::Ref { to } = &attr.kind {
                for target in to {
                    let known = schema.element(target).is_some()
                        || schema
                            .elements
                            .iter()
                            .any(|element| element.provides.as_deref() == Some(target.as_str()));
                    if !known {
                        errors.push(err(
                            attr.span.clone(),
                            format!(
                                "`{}` refers to unknown element or interface `{target}`",
                                attr.name
                            ),
                            "`to=` must name an element in this file, or an interface one provides",
                        ));
                    }
                }
            }
        }
        for target in &element.see_also {
            let known = target.split_once('/').is_some_and(|(section, tag)| {
                schema.section_named(section).is_some() && schema.element(tag).is_some()
            });
            if !known {
                errors.push(err(
                    element.span.clone(),
                    format!("`see_also \"{target}\"` names no element"),
                    "write `section/tag` for an element defined in this file",
                ));
            }
        }
    }
}

/// Check `compose` blocks after every node is known.
///
/// A part is a driver on the composite's bus, mapped attribute by attribute.
/// The expansion is one level deep, so a part's pin mapping always names a
/// name the spec element writes.
fn check_compositions(schema: &Schema, errors: &mut Vec<SchemaError>) {
    for element in &schema.elements {
        let Some(recipe) = &element.driver else {
            continue;
        };
        for part in &recipe.parts {
            let Some(part_element) = schema.element(&part.tag) else {
                errors.push(err(
                    part.span.clone(),
                    format!("`compose` names unknown driver `{}`", part.tag),
                    "`compose` names a `driver` declared in this schema or a project manifest",
                ));
                continue;
            };
            let Some(part_recipe) = &part_element.driver else {
                errors.push(err(
                    part.span.clone(),
                    format!("`<{}>` is not a driver", part.tag),
                    "`compose` builds a device, so the tag must declare a driver recipe",
                ));
                continue;
            };
            if part_recipe.bus != recipe.bus {
                errors.push(err(
                    part.span.clone(),
                    format!(
                        "`<{}>` drives an <{}> bus, but `{}` composes it on <{}>",
                        part.tag, part_recipe.bus, element.tag, recipe.bus
                    ),
                    "a part rides the composite's bus; a part on another bus is a separate element",
                ));
                continue;
            }
            if let Some(inner) = part_recipe.parts.first() {
                errors.push(err(
                    part.span.clone(),
                    format!(
                        "`<{}>` composes `<{}>` too, so `{}` would nest two levels",
                        part.tag, inner.tag, element.tag
                    ),
                    "a composed driver must not compose: the pin mapping would name a name the \
                     spec does not write",
                ));
                continue;
            }

            for attr in &part.attrs {
                let Some(declared) = part_element
                    .attrs
                    .iter()
                    .find(|known| known.name == attr.name)
                else {
                    let known: Vec<&str> = part_element
                        .attrs
                        .iter()
                        .map(|known| known.name.as_str())
                        .collect();
                    errors.push(err(
                        attr.span.clone(),
                        format!("`<{}>` has no attribute `{}`", part.tag, attr.name),
                        format!("the part declares: {}", known.join(", ")),
                    ));
                    continue;
                };
                match &attr.source {
                    PartSource::From(name) => {
                        if !element.attrs.iter().any(|known| known.name == *name) {
                            errors.push(err(
                                attr.span.clone(),
                                format!("`{name}` is not an attribute of `{}`", element.tag),
                                "`from=` names one of the composite's own `attr`s or `pin`s",
                            ));
                        }
                    }
                    // A `value=` literal stands where a spec attribute would,
                    // so it must be one of that attribute's values: otherwise
                    // lowering's `unwrap_or(0)` turns `mode="fast"` into the
                    // first mode instead of refusing it.
                    PartSource::Value(value) => {
                        if !literal_fits(declared, value) {
                            errors.push(err(
                                attr.span.clone(),
                                format!(
                                    "`value=\"{value}\"` is not a valid `{}` for `<{}>`",
                                    attr.name, part.tag
                                ),
                                format!("`{}` takes {}", attr.name, declared.kind.display()),
                            ));
                        }
                    }
                }
            }

            for attr in &part_element.attrs {
                if !attr.required || matches!(attr.name.as_str(), "id" | "bus") {
                    continue;
                }
                if !part.attrs.iter().any(|mapped| mapped.name == attr.name) {
                    errors.push(err(
                        part.span.clone(),
                        format!("`compose \"{}\"` does not fill `{}`", part.tag, attr.name),
                        format!(
                            "`<{}>` requires `{}`, and the part declares no default for it",
                            part.tag, attr.name
                        ),
                    ));
                }
            }
        }
    }
}

/// Whether `value` is a value of `attr`'s kind, as a `compose` literal must be.
///
/// The same rules the readers apply, read from the schema: free text and
/// references are accepted as written, a `list` cannot be a literal, and a
/// `u32` honours the attribute's `range`.
fn literal_fits(attr: &AttrDef, value: &str) -> bool {
    match &attr.kind {
        AttrKind::Str | AttrKind::Freq | AttrKind::Ref { .. } | AttrKind::PinOrRef => true,
        AttrKind::Ident => !value.is_empty(),
        AttrKind::Pin => value.parse::<u8>().is_ok(),
        AttrKind::Hex => hex_byte(value).is_some(),
        AttrKind::U32 => value.parse::<u32>().is_ok_and(|number| {
            attr.range
                .is_none_or(|(low, high)| (low..=high).contains(&number))
        }),
        AttrKind::Bool => matches!(value, "true" | "false"),
        AttrKind::Choice(choices) => choices.iter().any(|choice| choice == value),
        AttrKind::List(_) => false,
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DRIVER_MANIFESTS, OptValue, PERIPHERALS_SCHEMA_KDL, SCHEMA_KDL, SERVICES_SCHEMA_KDL};

    fn schema() -> &'static Schema {
        crate::schema()
    }

/// The core schema, services, catalogue and every bundled driver manifest
/// compose into one schema without an error.
#[test]
fn the_bundled_schema_and_manifests_compose() {
    let mut sources = vec![SCHEMA_KDL, SERVICES_SCHEMA_KDL, PERIPHERALS_SCHEMA_KDL];
    sources.extend(DRIVER_MANIFESTS.iter().map(|(_, text)| *text));
    let schema = load_all(&sources).expect("the bundled schema and manifests compose");
    assert!(schema.element("gpio").is_some());
    assert!(schema.element("led").is_some());
    assert!(
        schema.element("ssd1306").is_some(),
        "bundled manifests add devices"
    );
    assert!(schema.elements.len() > 24);
}

#[test]
fn the_embedded_schema_loads_and_has_the_phase_one_vocabulary() {
    let schema = schema();
    for section in ["espforge", "peripherals", "devices", "services"] {
        assert!(schema.section_named(section).is_some(), "{section}");
    }
    // The `# devices` elements live beside the drivers that implement
    // them (`espforge-schema/manifests/*.kdl`), so this file is the core
    // vocabulary only: 24 elements.
    assert_eq!(schema.elements.len(), 24);
    for tag in [
        "project",
        "chip",
        "runtime",
        "console",
        "ota",
        "logger",
            "options",
        "gpio",
        "i2c",
        "spi",
        "uart",
        "ledc",
        "pcnt",
        "rmt",
        "reserve",
        "wifi",
        "led",
        "button",
        "wifi_station",
        "http_client",
        "https_client",
        "ws_client",
        "wss_client",
        "ntp",
    ] {
        assert!(schema.element(tag).is_some(), "{tag}");
    }
    assert_eq!(schema.elements_in("peripherals").count(), 9);
    assert_eq!(schema.elements_in("devices").count(), 2);
    assert_eq!(schema.elements_in("services").count(), 6);

    // A provider declares the interface; a client names it, not a tag.
    let station = schema.element("wifi_station").unwrap();
    assert_eq!(station.provides.as_deref(), Some("network"));
    let http = schema.element("http_client").unwrap();
    let network = http.attrs.iter().find(|a| a.name == "network").unwrap();
    assert_eq!(
        network.kind,
        AttrKind::Ref {
            to: vec!["network".into()]
        }
    );

    let gpio = schema.element("gpio").unwrap();
    assert_eq!(gpio.section, "peripherals");
    let names: Vec<&str> = gpio.attrs.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["id", "pin", "direction"]);
    assert!(gpio.attrs[0].required);
    assert!(gpio.attrs[1].required);
    assert!(!gpio.attrs[2].required);
    assert_eq!(
        gpio.attrs[2].kind,
        AttrKind::Choice(vec![
            "output".into(),
            "input".into(),
            "bidirectional".into()
        ])
    );

    let led = schema.element("led").unwrap();
    assert_eq!(led.section, "devices");
    assert_eq!(led.see_also, ["peripherals/gpio"]);
    let gpio_attr = led.attrs.iter().find(|a| a.name == "gpio").unwrap();
    assert_eq!(
        gpio_attr.kind,
        AttrKind::Ref {
            to: vec!["gpio".into()]
        }
    );
    // `pin="18"` stands alone, so neither pin named is required.
    assert!(!gpio_attr.required);
    let pin_attr = led.attrs.iter().find(|a| a.name == "pin").unwrap();
    assert_eq!(pin_attr.kind, AttrKind::Pin);
    assert!(!pin_attr.required);

    let button = schema.element("button").unwrap();
    assert_eq!(button.section, "devices");
    assert_eq!(button.see_also, ["peripherals/gpio"]);
    let button_gpio = button.attrs.iter().find(|a| a.name == "gpio").unwrap();
    assert_eq!(
        button_gpio.kind,
        AttrKind::Ref {
            to: vec!["gpio".into()]
        }
    );
    assert!(!button_gpio.required);
    let pull_up = button.attrs.iter().find(|a| a.name == "pull_up").unwrap();
    assert_eq!(pull_up.kind, AttrKind::Bool);
    assert!(!pull_up.required);
    assert_eq!(pull_up.default.as_deref(), Some("false"));
    // Only the options helloworld depends on; `wifi` arrives with the
    // radio that computes it.
    let names: Vec<&str> = schema.options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "unstable-hal",
            "alloc",
            "embassy",
            "wifi",
            "ota",
            "runtime",
            "console",
            "ota_flash_size",
            "ota_rollback",
            "logger",
                "logger_level",
            "logger_drivers",
            "logger_network",
            "logger_hal",
            "probe-rs",
            "stack-smashing-protection",
            "wokwi",
            "keep-zig-source"
        ]
    );
    let wifi = schema.get("wifi").unwrap();
    assert!(wifi.derived, "`wifi` follows the radio, not <options>");
    assert_eq!(wifi.requires.options, ["alloc", "unstable-hal", "embassy"]);
    assert!(
        wifi.compat.chips.is_none(),
        "a chip without a radio is refused by <wifi>, not by an option list"
    );
    assert_eq!(
        schema.get("unstable-hal").unwrap().default,
        Some(OptValue::Bool(true))
    );
    assert_eq!(
        schema.get("alloc").unwrap().default,
        Some(OptValue::Bool(true))
    );
    assert!(schema.get("embassy").unwrap().derived);
    assert_eq!(
        schema.get("wokwi").unwrap().default,
        Some(OptValue::Bool(true))
    );
    assert_eq!(
        schema.get("probe-rs").unwrap().default,
        Some(OptValue::Bool(false))
    );
    assert_eq!(
        schema.get("keep-zig-source").unwrap().default,
        Some(OptValue::Bool(false))
    );
}

#[test]
fn every_example_fragment_parses_with_espf() {
    // A fragment is the element's own lines; the contract test wraps each
    // one in the five required sections, so this does too.
    fn wrapped(fragment: &str) -> String {
        if fragment.trim_start().starts_with('#') {
            fragment.to_string()
        } else {
            format!("# espforge\n{fragment}\n# peripherals\n# devices\n# services\n")
        }
    }

    let schema = schema();
    for element in &schema.elements {
        for example in &element.examples {
            let source = wrapped(&example.fragment);
            let parsed = espf::parser::parse_espf(&source);
            assert!(
                parsed.structure_errors.is_empty(),
                "`{}` example `{}` has structure errors: {:?}",
                element.tag,
                example.title,
                parsed.structure_errors
            );
            assert!(
                parsed.junk.is_empty(),
                "`{}` example `{}` has junk: {:?}",
                element.tag,
                example.title,
                parsed.junk
            );
        }
    }
}

#[test]
fn bad_schemas_report_every_problem_with_a_span() {
    let src = r##"
section "peripherals" { summary "s"; description "d" }
element "led" section="peripherals" {
    summary "An LED"
    attr "gpio" kind="ref" to="gpio"
    example "one" #"<led id="l" />"#
}
"##;
    let errors = load(src).unwrap_err();
    let messages: Vec<&str> = errors.iter().map(|e| e.message.as_str()).collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unknown element or interface `gpio`")),
        "{messages:?}"
    );
    assert!(
        errors.iter().all(|e| !e.label.is_empty()),
        "every error explains itself"
    );
}

#[test]
fn see_also_must_name_an_existing_element() {
    let src = r##"
section "devices" { summary "s"; description "d" }
element "led" section="devices" {
    summary "An LED"
    example "e" #"<led id="l" />"#
    see_also "peripherals/nope"
}
"##;
    let errors = load(src).unwrap_err();
    assert!(errors[0].message.contains("names no element"), "{errors:?}");
}
}
