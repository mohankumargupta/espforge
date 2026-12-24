//! Shared source-text helpers for span clamping and slicing.

use crate::parse::Span;

/// Clamp `span` into `source` and snap both ends to UTF-8 character boundaries.
pub(crate) fn clamp_span(source: &str, span: &Span) -> Span {
    let len = source.len();
    let start = clamp_boundary(source, span.start.min(len));
    let end = clamp_boundary(source, span.end.min(len));
    if end < start {
        start..start
    } else {
        start..end
    }
}

/// Return the text covered by `span`, clamped into `source`.
pub(crate) fn slice<'a>(source: &'a str, span: &Span) -> &'a str {
    source.get(clamp_span(source, span)).unwrap_or("")
}

fn clamp_boundary(source: &str, mut index: usize) -> usize {
    while index > 0 && !source.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Byte span of the full line that contains `offset`.
pub(crate) fn line_span_at(source: &str, offset: usize) -> Span {
    let mut position = offset.min(source.len());
    while position > 0 && !source.is_char_boundary(position) {
        position -= 1;
    }

    let bytes = source.as_bytes();
    let mut start = position;
    while start > 0 && !bytes.get(start - 1).copied().is_some_and(is_newline_byte) {
        start -= 1;
    }
    let mut end = position;
    while end < bytes.len() && !bytes.get(end).copied().is_some_and(is_newline_byte) {
        end += 1;
    }
    start..end
}

fn is_newline_byte(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r'
}
