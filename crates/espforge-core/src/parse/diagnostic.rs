use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};

use super::ast::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable diagnostic code, for example `E0101`.
    pub code: &'static str,
    pub message: String,
    pub label: String,
    pub span: Span,
}

impl Diagnostic {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        label: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            label: label.into(),
            span,
        }
    }
}

/// Render diagnostics with `annotate-snippets` in plain text mode.
pub fn render_plain(source: &str, diagnostics: &[Diagnostic]) -> String {
    render_plain_with_path(source, diagnostics, None)
}

/// Render diagnostics with an optional source path in the snippet header.
pub fn render_plain_with_path(
    source: &str,
    diagnostics: &[Diagnostic],
    path: Option<&str>,
) -> String {
    let groups: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| {
            let span = clamp_span(source, &diagnostic.span);
            let mut snippet = Snippet::source(source);
            if let Some(path) = path {
                snippet = snippet.path(path);
            }
            let snippet = snippet.annotation(
                AnnotationKind::Primary
                    .span(span)
                    .label(diagnostic.label.as_str()),
            );
            Level::ERROR
                .primary_title(diagnostic.message.as_str())
                .id(diagnostic.code)
                .element(snippet)
        })
        .collect();

    Renderer::plain().render(&groups)
}

fn clamp_span(source: &str, span: &Span) -> Span {
    let len = source.len();
    let start = clamp_boundary(source, span.start.min(len));
    let end = clamp_boundary(source, span.end.min(len));
    if end < start {
        start..start
    } else {
        start..end
    }
}

fn clamp_boundary(source: &str, mut index: usize) -> usize {
    while index > 0 && !source.is_char_boundary(index) {
        index -= 1;
    }
    index
}
