#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::string_slice,
    reason = "integration test harness"
)]

use std::fs;
use std::path::PathBuf;

use espforge_core::diagnostic::{render_plain, render_plain_with_path};
use espforge_core::parse::{AttrOperator, RawProject, SectionKind, parse};

fn example(name: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join("examples").join(name)).expect("example file must exist")
}

fn valid_document(devices: &str) -> String {
    format!(
        "# espforge\n  <project name=\"test\" />\n\n# peripherals\n\n# devices\n{devices}\n# services\n"
    )
}

fn parse_example(name: &str) -> RawProject {
    let source = example(name);
    parse(&source).expect("example must parse")
}

#[test]
fn parses_minimal_example() {
    let project = parse_example("01.Basics/minimal/example.espf.txt");

    let names: Vec<&str> = project
        .espforge
        .elements
        .iter()
        .map(|element| element.name.as_str())
        .collect();
    assert_eq!(names, ["project", "chip", "runtime"]);
    assert_eq!(project.devices.elements.len(), 0);
    assert_eq!(project.peripherals.elements.len(), 0);
    assert_eq!(project.services.elements.len(), 0);
}

#[test]
fn parses_blink_example() {
    let project = parse_example("01.Basics/blink/example.espf.txt");

    assert_eq!(project.espforge.kind, SectionKind::Espforge);
    assert_eq!(project.espforge.elements[0].name, "project");
    assert_eq!(project.espforge.elements[0].attributes[0].key, "name");
    assert_eq!(project.espforge.elements[0].attributes[0].value, "blink");

    let gpio = &project.peripherals.elements[0];
    assert_eq!(gpio.name, "gpio");
    assert_eq!(gpio.attributes[0].value, "gpio2");
    assert_eq!(gpio.attributes[1].value, "2");

    let led = &project.devices.elements[0];
    assert_eq!(led.name, "led");
    let keys: Vec<&str> = led
        .attributes
        .iter()
        .map(|attribute| attribute.key.as_str())
        .collect();
    assert_eq!(keys, ["id", "gpio"]);
    assert_eq!(led.attributes[1].value, "$gpio2");
}

#[test]
fn preserves_attribute_order_and_duplicate_keys() {
    let source = valid_document("  <led pin=\"2\" pin=\"4\" active_low=\"true\" />\n");
    let project = parse(&source).expect("duplicate keys are syntactically valid");

    let attributes = &project.devices.elements[0].attributes;
    assert_eq!(attributes.len(), 3);
    assert_eq!(attributes[0].key, "pin");
    assert_eq!(attributes[0].value, "2");
    assert_eq!(attributes[1].key, "pin");
    assert_eq!(attributes[1].value, "4");
    assert_eq!(attributes[2].key, "active_low");
    assert_eq!(attributes[2].value, "true");
    assert_eq!(&source[attributes[0].span.clone()], "pin=\"2\"");
    assert_eq!(&source[attributes[1].span.clone()], "pin=\"4\"");
}

#[test]
fn preserves_dotted_keys_and_append_attributes() {
    let source = valid_document(
        "  <ntp id=\"ntp\" network1.ssid=\"boo\" servers+=\"a\" servers+=\"b\" />\n",
    );
    let project = parse(&source).expect("document must parse");

    let attributes = &project.devices.elements[0].attributes;
    assert_eq!(attributes.len(), 4);
    assert_eq!(attributes[1].key, "network1.ssid");
    assert_eq!(attributes[2].operator, AttrOperator::Append);
    assert_eq!(attributes[3].operator, AttrOperator::Append);
    assert_eq!(attributes[2].value, "a");
    assert_eq!(attributes[3].value, "b");
}

#[test]
fn spans_slice_the_original_source() {
    let source = example("01.Basics/blink/example.espf.txt");
    let project = parse(&source).expect("document must parse");

    let section = &project.peripherals;
    assert_eq!(&source[section.header_span.clone()], "# peripherals");
    let section_text = &source[section.span.clone()];
    assert!(section_text.starts_with("# peripherals"));
    assert!(section_text.contains("<gpio id=\"gpio2\" pin=\"2\" direction=\"output\" />"));

    let element = &section.elements[0];
    assert_eq!(
        &source[element.span.clone()],
        "<gpio id=\"gpio2\" pin=\"2\" direction=\"output\" />"
    );
    assert_eq!(&source[element.name_span.clone()], "gpio");

    let pin = &element.attributes[1];
    assert_eq!(&source[pin.span.clone()], "pin=\"2\"");
    assert_eq!(&source[pin.key_span.clone()], "pin");
    assert_eq!(&source[pin.value_span.clone()], "2");

    for span in [
        section.header_span.clone(),
        section.span.clone(),
        element.span.clone(),
        element.name_span.clone(),
        pin.span.clone(),
        pin.key_span.clone(),
        pin.value_span.clone(),
    ] {
        assert!(span.start <= span.end);
        assert!(span.end <= source.len());
        assert!(source.is_char_boundary(span.start));
        assert!(source.is_char_boundary(span.end));
    }
}

#[test]
fn accepts_multiline_tags_comments_and_crlf() {
    let source = "==== BLINK ====\r\nTitle line\r\n====\r\n\r\n#espforge\r\n  <project name=\"x\" />\r\n\r\n# peripherals\r\n# devices\r\n  <wifi id=\"wifi\"\r\n      network1.ssid=\"boo\" network1.password=\"123\"\r\n      network2.ssid=\"moo\" network2.password=\"\" /> // trailing\r\n\r\n# services\r\n";
    let project = parse(source).expect("document must parse");

    let wifi = &project.devices.elements[0];
    assert_eq!(wifi.attributes.len(), 5);
    assert_eq!(
        &source[wifi.attributes[2].key_span.clone()],
        "network1.password"
    );
    assert_eq!(&source[wifi.attributes[2].value_span.clone()], "123");
}

#[test]
fn accepts_non_ascii_inside_values() {
    let source = valid_document("  <led id=\"café\" note=\"日本語\" />\n");
    let project = parse(&source).expect("non-ASCII values must parse");

    let attributes = &project.devices.elements[0].attributes;
    assert_eq!(attributes[0].value, "café");
    assert_eq!(&source[attributes[0].value_span.clone()], "café");
    assert_eq!(&source[attributes[1].value_span.clone()], "日本語");
}

#[test]
fn reports_broken_syntax_with_plain_diagnostics() {
    let source = "# espforge\n\n# peripherals\n\n# devices\n  <led pin=\"2\" >\n# services\n";
    let diagnostics = parse(source).expect_err("broken tag must fail");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code.as_str(), "E0101");
    assert_eq!(
        &source[diagnostics[0].span.clone()].to_owned(),
        "  <led pin=\"2\" >"
    );

    let rendered = render_plain(source, &diagnostics);
    assert!(rendered.contains("error[E0101]"), "{rendered}");
    assert!(
        rendered.contains("invalid line inside section"),
        "{rendered}"
    );
    assert!(rendered.contains("<led pin="), "{rendered}");

    let with_path = render_plain_with_path(source, &diagnostics, Some("broken.espf.txt"));
    assert!(with_path.contains("broken.espf.txt"), "{with_path}");
}

#[test]
fn reports_non_ascii_syntax_error_without_panic() {
    let source = valid_document("  <led namé=\"x\" />\n");
    let diagnostics = parse(&source).expect_err("invalid identifier must fail");
    assert_eq!(diagnostics[0].code.as_str(), "E0101");

    let rendered = render_plain(&source, &diagnostics);
    assert!(rendered.contains("error[E0101]"), "{rendered}");
    assert!(rendered.contains("namé"), "{rendered}");
}

#[test]
fn reports_section_structure_diagnostics() {
    let duplicates = "# espforge\n# espforge\n# peripherals\n# devices\n# services\n";
    let diagnostics = parse(duplicates).expect_err("duplicate section must fail");
    assert_eq!(diagnostics[0].code.as_str(), "E0103");
    assert_eq!(&duplicates[diagnostics[0].span.clone()], "# espforge");

    let unknown = "# espforge\n# peripherals\n# devices\n# services\n# components\n";
    let diagnostics = parse(unknown).expect_err("unknown section must fail");
    assert_eq!(diagnostics[0].code.as_str(), "E0105");
    assert_eq!(&unknown[diagnostics[0].span.clone()], "# components");

    let missing = "# espforge\n# peripherals\n# devices\n";
    let diagnostics = parse(missing).expect_err("missing section must fail");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code.as_str(), "E0104");
    assert!(diagnostics[0].message.contains("# services"));

    let rendered = render_plain(missing, &diagnostics);
    assert!(rendered.contains("error[E0104]"), "{rendered}");
}

#[test]
fn reports_line_before_first_section() {
    let source = "  <led />\n# espforge\n# peripherals\n# devices\n# services\n";
    let diagnostics = parse(source).expect_err("element before section must fail");
    assert_eq!(diagnostics[0].code.as_str(), "E0102");
    assert_eq!(&source[diagnostics[0].span.clone()], "  <led />");

    let rendered = render_plain(source, &diagnostics);
    assert!(rendered.contains("error[E0102]"), "{rendered}");
}
