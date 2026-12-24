#![expect(clippy::string_slice, reason = "integration test harness")]

use espforge_core::diagnostic::{Diagnostic, render_plain};
use espforge_core::parse::{RawProject, parse};
use proptest::prelude::*;

fn assert_diagnostics(source: &str, diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        let span = &diagnostic.span;
        assert!(span.start <= span.end, "reversed span in {source:?}");
        assert!(span.end <= source.len(), "span past end in {source:?}");
        assert!(
            source.is_char_boundary(span.start),
            "start not boundary in {source:?}"
        );
        assert!(
            source.is_char_boundary(span.end),
            "end not boundary in {source:?}"
        );
    }
    let rendered = render_plain(source, diagnostics);
    assert!(!rendered.is_empty() || diagnostics.is_empty());
}

fn assert_spans(source: &str, project: &RawProject) {
    let mut spans = Vec::new();
    for section in [
        &project.espforge,
        &project.peripherals,
        &project.devices,
        &project.services,
    ] {
        spans.push(section.header_span.clone());
        spans.push(section.span.clone());
        assert!(source[section.header_span.clone()].starts_with('#'));
        for element in &section.elements {
            spans.push(element.span.clone());
            spans.push(element.name_span.clone());
            assert!(source[element.span.clone()].starts_with('<'));
            assert!(source[element.span.clone()].ends_with("/>"));
            assert_eq!(&source[element.name_span.clone()], element.name);
            for attribute in &element.attributes {
                spans.push(attribute.span.clone());
                spans.push(attribute.key_span.clone());
                spans.push(attribute.value_span.clone());
                assert_eq!(&source[attribute.key_span.clone()], attribute.key);
                assert_eq!(&source[attribute.value_span.clone()], attribute.value);
                let operator = match attribute.operator {
                    espforge_core::parse::AttrOperator::Assign => "=",
                    espforge_core::parse::AttrOperator::Append => "+=",
                };
                let expected = format!("{}{}=\"{}\"", attribute.key, operator, attribute.value);
                assert_eq!(&source[attribute.span.clone()], expected);
            }
        }
    }
    for span in spans {
        assert!(span.start <= span.end, "reversed span in {source:?}");
        assert!(span.end <= source.len(), "span past end in {source:?}");
        assert!(
            source.is_char_boundary(span.start),
            "start not boundary in {source:?}"
        );
        assert!(
            source.is_char_boundary(span.end),
            "end not boundary in {source:?}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn parse_never_panics(source in "\\PC*") {
        match parse(&source) {
            Ok(project) => assert_spans(&source, &project),
            Err(diagnostics) => assert_diagnostics(&source, &diagnostics),
        }
    }
}
