//! The schema error type shared by every loader pass.

use std::ops::Range;

/// One problem with the schema text, located in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// Short summary.
    pub message: String,
    /// Explanation shown at the span.
    pub label: String,
    /// Byte span of the offending node or argument.
    pub span: Range<usize>,
}

pub(crate) fn err(
    span: Range<usize>,
    message: impl Into<String>,
    label: impl Into<String>,
) -> SchemaError {
    SchemaError {
        message: message.into(),
        label: label.into(),
        span,
    }
}
