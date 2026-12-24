use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};

use crate::parse::Span;
use crate::source::clamp_span;

/// Stable diagnostic codes from `docs/001-espf-format.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticCode {
    E0101,
    E0102,
    E0103,
    E0104,
    E0105,
    E0106,
}

impl DiagnosticCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            DiagnosticCode::E0101 => "E0101",
            DiagnosticCode::E0102 => "E0102",
            DiagnosticCode::E0103 => "E0103",
            DiagnosticCode::E0104 => "E0104",
            DiagnosticCode::E0105 => "E0105",
            DiagnosticCode::E0106 => "E0106",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    pub label: String,
    pub span: Span,
}

impl Diagnostic {
    pub(crate) fn new(
        code: DiagnosticCode,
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
                .id(diagnostic.code.as_str())
                .element(snippet)
        })
        .collect();

    Renderer::plain().render(&groups)
}
