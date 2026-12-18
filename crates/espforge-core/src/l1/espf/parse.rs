//! The hand-written ESPF parser.
//!
//! It keeps the exact line-oriented grammar of the old parser: four sections,
//! self-closing tags on one line, dotted attribute keys, `+=` appends, `=`-run
//! banner comments, and one junk span per line that does not fit.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use crate::l0::diag::{Diagnostic, Span, codes};

pub const REQUIRED_SECTIONS: [&str; 4] = ["espforge", "peripherals", "devices", "services"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOp {
    Set,
    Append,
}

#[derive(Debug, Clone)]
pub struct TagAttribute<'a> {
    pub key: &'a str,
    pub op: AttrOp,
    pub key_offset: usize,
    pub val: Cow<'a, str>,
    pub val_offset: usize,
    pub val_span: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct ParsedNode<'a> {
    pub tag_name: &'a str,
    pub id: Cow<'a, str>,
    pub attributes: Vec<TagAttribute<'a>>,
    pub offset: usize,
}

impl<'a> ParsedNode<'a> {
    pub fn get_attr(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.key == key)
            .map(|a| a.val.as_ref())
    }

    pub fn get_attr_spanned(&self, key: &str) -> Option<&TagAttribute<'a>> {
        self.attributes.iter().find(|a| a.key == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JunkKind {
    NodeLine,
    SectionHeader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JunkSpan {
    pub offset: usize,
    pub line: usize,
    pub kind: JunkKind,
}

/// The whole parse: sections, junk lines, header offsets and structural errors.
#[derive(Debug)]
pub struct Ast<'a> {
    pub sections: HashMap<String, Vec<ParsedNode<'a>>>,
    pub junk: Vec<JunkSpan>,
    pub header_offsets: HashMap<String, usize>,
    pub structure_errors: Vec<Diagnostic>,
}

pub fn parse_espf(input: &str) -> Ast<'_> {
    parse_impl(input)
}

fn parse_impl(input: &str) -> Ast<'_> {
    let full = input;
    let mut pos = 0usize;
    let mut junk = Vec::new();
    let mut header_offsets: HashMap<String, usize> = HashMap::new();
    let mut structure_errors = Vec::new();
    let mut sections: HashMap<String, Vec<ParsedNode<'_>>> = HashMap::new();

    skip_trivia(full, &mut pos);

    while pos < full.len() {
        skip_trivia(full, &mut pos);
        if pos >= full.len() {
            break;
        }

        let header_offset = pos;
        let Some((section_name, header_end)) = section_header(full, &mut pos) else {
            junk.push(JunkSpan {
                offset: header_offset,
                line: line_number_for_offset(full, header_offset),
                kind: JunkKind::SectionHeader,
            });
            skip_line(full, &mut pos);
            continue;
        };

        skip_trivia(full, &mut pos);
        let nodes = section_content(full, &mut pos, &mut junk);

        if let Some(&first) = header_offsets.get(section_name) {
            structure_errors.push(Diagnostic::error(
                codes::STRUCTURE_DUPLICATE_SECTION,
                span_of(header_offset..header_end),
                format!("duplicate section `# {section_name}`"),
                format!(
                    "`# {section_name}` is already defined on line {}; merge the two sections",
                    line_number_for_offset(full, first)
                ),
            ));
        } else if !REQUIRED_SECTIONS.contains(&section_name) {
            structure_errors.push(Diagnostic::error(
                codes::STRUCTURE_UNKNOWN_SECTION,
                span_of(header_offset..header_end),
                format!("unknown section `# {section_name}`"),
                format!(
                    "the grammar has four sections: {}; move these elements into `# devices`",
                    REQUIRED_SECTIONS.join(", ")
                ),
            ));
        } else {
            header_offsets.insert(section_name.to_string(), header_offset);
            sections.insert(section_name.to_string(), nodes);
        }
    }

    let anchor = header_offsets.values().copied().max().unwrap_or(0);
    for name in REQUIRED_SECTIONS {
        if !sections.contains_key(name) {
            structure_errors.push(Diagnostic::error(
                codes::STRUCTURE_MISSING_SECTION,
                span_of(anchor..anchor),
                format!("missing section `# {name}`"),
                format!("every ESPF file needs a `# {name}` section (it may be empty)"),
            ));
        }
    }

    Ast {
        sections,
        junk,
        header_offsets,
        structure_errors,
    }
}

fn section_content<'a>(
    full: &'a str,
    pos: &mut usize,
    junk: &mut Vec<JunkSpan>,
) -> Vec<ParsedNode<'a>> {
    let mut nodes = Vec::new();
    loop {
        skip_trivia(full, pos);
        if *pos >= full.len() {
            break;
        }
        if peek_section_header(full, *pos) {
            break;
        }
        let checkpoint = *pos;
        if let Some((node, end)) = parse_node(full, *pos) {
            let mut after = end;
            let rest = &full[after..];
            let first_non_blank = rest
                .find(|c: char| c != ' ' && c != '\t')
                .unwrap_or(rest.len());
            let tail = &rest[first_non_blank..];
            let is_whole_line = tail.is_empty() || tail.starts_with('\r') || tail.starts_with('\n');
            if is_whole_line {
                *pos = after;
                nodes.push(node);
                continue;
            }
            if tail.starts_with("//") {
                after += first_non_blank;
                // Swallow the inline comment to end of line and its newline.
                skip_line_no_reset(full, &mut after);
                *pos = after;
                nodes.push(node);
                continue;
            }
        }
        *pos = checkpoint;
        let junk_offset = *pos;
        junk.push(JunkSpan {
            offset: junk_offset,
            line: line_number_for_offset(full, junk_offset),
            kind: JunkKind::NodeLine,
        });
        skip_line(full, pos);
    }
    nodes
}

/// Skip one line ending and the line's content up to the line terminator.
fn skip_line(full: &str, pos: &mut usize) {
    let rest = &full[*pos..];
    let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
    *pos += end;
    consume_newline(full, pos);
}

/// Like [`skip_line`], but does not expect to start at the line's content:
/// stops at its line ending and consumes the newline.
fn skip_line_no_reset(full: &str, pos: &mut usize) {
    skip_line(full, pos);
}

fn consume_newline(full: &str, pos: &mut usize) -> bool {
    let rest = &full[*pos..];
    for nl in ["\r\n", "\n", "\r"] {
        if rest.starts_with(nl) {
            *pos += nl.len();
            return true;
        }
    }
    false
}

/// Skip whitespace and `=`-delimited block comments.
fn skip_trivia(full: &str, pos: &mut usize) {
    loop {
        let before = *pos;
        let rest = &full[*pos..];
        let Some(c) = rest.chars().next() else {
            break;
        };
        if c == '=' {
            block_comment(full, pos);
        } else if c.is_whitespace() {
            while let Some(ch) = full[*pos..].chars().next() {
                if ch.is_whitespace() {
                    *pos += ch.len_utf8();
                } else {
                    break;
                }
            }
        } else {
            break;
        }
        if *pos == before {
            break;
        }
    }
}

fn block_comment(full: &str, pos: &mut usize) {
    // Opening line.
    let rest = &full[*pos..];
    let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
    *pos += end;
    consume_newline(full, pos);

    while *pos < full.len() {
        let rest = &full[*pos..];
        let line_end = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let line = &rest[..line_end];
        let trimmed = line.trim_end();
        let is_closing = !trimmed.is_empty() && trimmed.chars().all(|c| c == '=');
        *pos += line_end;
        consume_newline(full, pos);
        if is_closing {
            break;
        }
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn identifier<'a>(full: &'a str, pos: &mut usize) -> Option<&'a str> {
    let start = *pos;
    let rest = &full[start..];
    let mut end = 0;
    for c in rest.chars() {
        if is_ident_char(c) {
            end += c.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        None
    } else {
        *pos += end;
        Some(&full[start..*pos])
    }
}

fn dotted_key<'a>(full: &'a str, pos: &mut usize) -> Option<&'a str> {
    let start = *pos;
    identifier(full, pos)?;
    loop {
        let checkpoint = *pos;
        if full[*pos..].starts_with('.') {
            *pos += 1;
            if identifier(full, pos).is_none() {
                *pos = checkpoint;
                break;
            }
        } else {
            break;
        }
    }
    Some(&full[start..*pos])
}

fn section_header<'a>(full: &'a str, pos: &mut usize) -> Option<(&'a str, usize)> {
    if !full[*pos..].starts_with('#') {
        return None;
    }
    *pos += 1;
    while let Some(c) = full[*pos..].chars().next() {
        if c.is_whitespace() {
            *pos += c.len_utf8();
        } else {
            break;
        }
    }
    let name = identifier(full, pos)?;
    Some((name, *pos))
}

fn peek_section_header(full: &str, pos: usize) -> bool {
    let rest = &full[pos..];
    let Some(after_hash) = rest.strip_prefix('#') else {
        return false;
    };
    let trimmed = after_hash.trim_start();
    trimmed.chars().next().is_some_and(is_ident_char)
}

fn attribute<'a>(full: &'a str, pos: &mut usize) -> Option<TagAttribute<'a>> {
    let key_offset = *pos;
    let key = dotted_key(full, pos)?;
    let op = if full[*pos..].starts_with("+=") {
        *pos += 2;
        AttrOp::Append
    } else if full[*pos..].starts_with('=') {
        *pos += 1;
        AttrOp::Set
    } else {
        return None;
    };
    if !full[*pos..].starts_with('"') {
        return None;
    }
    *pos += 1;
    let val_offset = *pos;
    let rest = &full[*pos..];
    let end = rest.find(['"', '\n', '\r']).unwrap_or(rest.len());
    if end == rest.len() || !rest[end..].starts_with('"') {
        return None;
    }
    let val = &rest[..end];
    *pos += end + 1;
    Some(TagAttribute {
        key,
        op,
        key_offset,
        val: Cow::Borrowed(val),
        val_offset,
        val_span: val_offset..val_offset + val.len(),
    })
}

fn consume_inline_ws(full: &str, pos: &mut usize, required: bool) -> bool {
    let start = *pos;
    while let Some(c) = full[*pos..].chars().next() {
        if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
            *pos += c.len_utf8();
        } else {
            break;
        }
    }
    if required { *pos > start } else { true }
}

fn parse_node<'a>(full: &'a str, start: usize) -> Option<(ParsedNode<'a>, usize)> {
    let mut pos = start;
    consume_inline_ws(full, &mut pos, false);
    if !full[pos..].starts_with('<') {
        return None;
    }
    pos += 1;
    let tag_offset = pos - 1;
    let tag_name = identifier(full, &mut pos)?;
    let mut attributes = Vec::new();
    loop {
        let checkpoint = pos;
        if !consume_inline_ws(full, &mut pos, true) {
            pos = checkpoint;
            break;
        }
        let attr_start = pos;
        match attribute(full, &mut pos) {
            Some(attr) => attributes.push(attr),
            None => {
                pos = attr_start;
                break;
            }
        }
    }
    consume_inline_ws(full, &mut pos, false);
    if !full[pos..].starts_with("/>") {
        return None;
    }
    pos += 2;
    let id = attributes
        .iter()
        .find(|a| a.key == "id" && a.op == AttrOp::Set)
        .map(|a| a.val.clone())
        .unwrap_or(Cow::Borrowed(""));
    Some((
        ParsedNode {
            offset: tag_offset,
            tag_name,
            id,
            attributes,
        },
        pos,
    ))
}

fn span_of(range: Range<usize>) -> Span {
    Span::new(range.start as u32, range.end as u32)
}

/// Line-start byte offsets of every line in `src`.
fn line_start_offsets(src: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            src.char_indices()
                .filter_map(|(i, c)| (c == '\n').then_some(i + 1)),
        )
        .collect()
}

/// 1-based line number for a byte offset.
pub fn line_number_for_offset(src: &str, offset: usize) -> usize {
    line_start_offsets(src).partition_point(|&start| start <= offset)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JunkKindView {
    NodeLine,
    SectionHeader,
}

pub fn junk_diagnostics(junk: &[JunkSpan]) -> Vec<Diagnostic> {
    junk.iter()
        .map(|j| {
            let (code, message, label) = match JunkKindView::from(j.kind) {
                JunkKindView::NodeLine => (
                    codes::SYNTAX_NODE_LINE,
                    "malformed node line",
                    "expected a self-closing tag like <tag attr=\"v\" /> that fills a whole line (trailing `// comment` is allowed)",
                ),
                JunkKindView::SectionHeader => (
                    codes::SYNTAX_SECTION_HEADER,
                    "invalid section header",
                    "expected `# name` (one word after `#`)",
                ),
            };
            Diagnostic::error(code, span_of(j.offset..j.offset), message, label)
        })
        .collect()
}

impl From<JunkKind> for JunkKindView {
    fn from(kind: JunkKind) -> Self {
        match kind {
            JunkKind::NodeLine => JunkKindView::NodeLine,
            JunkKind::SectionHeader => JunkKindView::SectionHeader,
        }
    }
}

pub fn node_span(node: &ParsedNode<'_>) -> Range<usize> {
    let start = node.offset;
    start..start + 1 + node.tag_name.len()
}

pub fn attr_span(attr: &TagAttribute<'_>) -> Range<usize> {
    attr.val_span.clone()
}

pub fn attr_val_span(node: &ParsedNode<'_>, attr: &str) -> Range<usize> {
    node.get_attr_spanned(attr)
        .map(attr_span)
        .unwrap_or_else(|| node_span(node))
}

pub fn key_span(attr: &TagAttribute<'_>) -> Range<usize> {
    let start = attr.key_offset;
    start..start + attr.key.len()
}
