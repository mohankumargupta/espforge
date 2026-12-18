//! Human diagnostics: rustc-style snippets with one title per problem.

use annotate_snippets::{AnnotationKind, Group, Level, Renderer, Snippet};

use crate::l0::diag::{Diagnostic, Severity};

/// Render each diagnostic as its own snippet group.
pub fn to_human(file_path: &str, src: &str, diagnostics: &[Diagnostic]) -> String {
    let styled = std::io::IsTerminal::is_terminal(&std::io::stderr());
    to_human_with(file_path, src, diagnostics, styled)
}

/// Render with an explicit style choice: `styled` adds terminal colors.
///
/// The caller decides `styled` from flags, `NO_COLOR`, and whether stderr is a
/// terminal, so this module never reads the environment.
pub fn to_human_with(
    file_path: &str,
    src: &str,
    diagnostics: &[Diagnostic],
    styled: bool,
) -> String {
    let starts = line_start_offsets(src);
    let mut out = String::new();
    for d in diagnostics {
        let group = render_group(file_path, src, &starts, d);
        let renderer = if styled {
            Renderer::styled()
        } else {
            Renderer::plain()
        };
        let rendered = renderer.term_width(100).render(&[group]);
        out.push_str(&rendered);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        if let Some(help) = &d.help {
            out.push_str(&format!("help: {help}\n"));
        }
    }
    out
}

fn render_group<'a>(
    file_path: &'a str,
    src: &'a str,
    starts: &[usize],
    d: &'a Diagnostic,
) -> Group<'a> {
    let level = match d.severity {
        Severity::Error => Level::ERROR,
        Severity::Warning => Level::WARNING,
        Severity::Note => Level::NOTE,
    };
    let mut group = Group::with_title(level.primary_title(d.message.clone()));

    let primary_line = line_bounds(src, starts, d.primary.start as usize).0;
    let mut lines = vec![primary_line];
    for label in &d.labels {
        let start = line_bounds(src, starts, label.span.start as usize).0;
        if !lines.contains(&start) {
            lines.push(start);
        }
    }

    for line_start in lines {
        let (_, line_end, line_number) = line_bounds(src, starts, line_start);
        let view = src[line_start..line_end].trim_end();
        let mut snippet = Snippet::source(view)
            .line_start(line_number)
            .path(file_path)
            .fold(true);

        let mut annotated = false;
        for label in &d.labels {
            let label_line = line_bounds(src, starts, label.span.start as usize).0;
            if label_line != line_start {
                continue;
            }
            let (col_start, col_end) = columns(
                label.span.start as usize,
                label.span.end as usize,
                line_start,
                view,
            );
            let annotation = if label.span == d.primary {
                AnnotationKind::Primary
                    .span(col_start..col_end)
                    .label(label.text.clone())
                    .highlight_source(true)
            } else {
                AnnotationKind::Context
                    .span(col_start..col_end)
                    .label(label.text.clone())
            };
            snippet = snippet.annotation(annotation);
            annotated = true;
        }

        if !annotated && line_start == primary_line {
            let (col_start, col_end) = columns(
                d.primary.start as usize,
                d.primary.end as usize,
                line_start,
                view,
            );
            snippet = snippet.annotation(
                AnnotationKind::Primary
                    .span(col_start..col_end)
                    .highlight_source(true),
            );
        }
        group = group.element(snippet);
    }

    group
}

fn columns(span_start: usize, span_end: usize, line_start: usize, view: &str) -> (usize, usize) {
    let start = char_floor(view, span_start.saturating_sub(line_start).min(view.len()));
    let mut end = char_floor(view, span_end.saturating_sub(line_start).min(view.len()));
    if end <= start {
        match view[start..].chars().next() {
            None => {
                let previous = view[..start].chars().next_back();
                return previous.map_or((start, start), |c| (start - c.len_utf8(), start));
            }
            Some(character) => end = start + character.len_utf8(),
        }
    }
    (start, end)
}

fn char_floor(text: &str, index: usize) -> usize {
    (0..=index)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0)
}

fn line_start_offsets(src: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            src.char_indices()
                .filter_map(|(i, c)| (c == '\n').then_some(i + 1)),
        )
        .collect()
}

fn line_bounds(src: &str, line_starts: &[usize], offset: usize) -> (usize, usize, usize) {
    let idx = line_starts.partition_point(|&start| start <= offset) - 1;
    let line_start = line_starts[idx];
    let line_end = src[line_start..]
        .find('\n')
        .map_or(src.len(), |i| line_start + i);
    (line_start, line_end, idx + 1)
}
