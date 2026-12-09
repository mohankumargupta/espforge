//! Hostile-input properties for the parser.
//!
//! The parser reads whatever a user typed, so its contract is not "parses this
//! example" but:
//!
//! * it returns a result on any UTF-8 input, never a panic;
//! * every span it publishes is a real slice of the source — `start <= end <=
//!   len`, both ends on a character boundary;
//! * rendering those spans (which is what the CLI does with them) cannot panic
//!   either, because `to_human` slices the source by them.
//!
//! A property that only fed the parser ESPF files would never reach the junk
//! paths; `any::<String>()` does, including text that is not a file at all.

use espf::parser::{Parsed, parse_espf};
use espforge_diagnostics::to_human;
use proptest::prelude::*;
use std::ops::Range;

/// Every span the parse hands out: nodes, keys, values, junk, structure errors.
fn spans(parsed: &Parsed<'_>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for node in parsed.sections.values().flatten() {
        out.push(node.offset..node.offset + 1 + node.tag_name.len());
        for attr in &node.attributes {
            out.push(attr.key_offset..attr.key_offset + attr.key.len());
            out.push(attr.val_span.clone());
        }
    }
    out.extend(
        parsed
            .header_offsets
            .values()
            .map(|offset| *offset..*offset),
    );
    out.extend(parsed.junk.iter().map(|junk| junk.offset..junk.offset));
    for diagnostic in &parsed.structure_errors {
        out.push(diagnostic.primary.clone());
        out.extend(diagnostic.labels.iter().map(|label| label.span.clone()));
    }
    out
}

fn assert_usable(src: &str, spans: &[Range<usize>]) {
    for span in spans {
        assert!(span.start <= span.end, "{span:?} is reversed in {src:?}");
        assert!(
            span.end <= src.len(),
            "{span:?} runs past {} bytes in {src:?}",
            src.len()
        );
        assert!(
            src.is_char_boundary(span.start) && src.is_char_boundary(span.end),
            "{span:?} splits a character in {src:?}"
        );
    }
}

proptest! {
    /// Arbitrary text: the parser and the value assembler agree that they
    /// return, and every span they return can be sliced out of the source.
    #[test]
    fn parsing_never_panics_and_never_leaves_an_impossible_span(text in any::<String>()) {
        let parsed = parse_espf(&text);
        assert_usable(&text, &spans(&parsed));

        let mut diagnostics = parsed.structure_errors.clone();
        diagnostics.extend(espf::diag::junk_diagnostics(&parsed.junk));
        for node in parsed.sections.values().flatten() {
            let Err(errors) = espf::value::assemble(node) else {
                continue;
            };
            for error in errors {
                assert_usable(&text, std::slice::from_ref(&error.primary));
                for label in &error.labels {
                    assert_usable(&text, std::slice::from_ref(&label.span));
                }
                diagnostics.push(error);
            }
        }

        // `to_human` slices the source by these spans: the consumer, not just
        // the producer, is what a bad span breaks.
        let _ = to_human("property.espf", &text, &diagnostics);
    }
}
