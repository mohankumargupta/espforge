use winnow::Parser;
use winnow::combinator::{alt, eof, opt};
use winnow::stream::{LocatingSlice, Stream};
use winnow::token::{literal, one_of, take_while};

use super::ast::{
    AttrOperator, RawAttribute, RawElement, RawProject, RawSection, SectionKind, Span,
};
use super::diagnostic::Diagnostic;

type Input<'i> = LocatingSlice<&'i str>;

/// Parse an `.espf.txt` document into an untyped [`RawProject`].
///
/// Syntax and document-structure errors are returned as diagnostics with
/// byte spans into `source`.
pub fn parse(source: &str) -> Result<RawProject, Vec<Diagnostic>> {
    let mut input = LocatingSlice::new(source);
    let mut builders: Vec<SectionBuilder> = Vec::new();

    loop {
        skip_trivia(&mut input, source)?;

        if input.eof_offset() == 0 {
            break;
        }

        let checkpoint = input.checkpoint();
        if trailing_hspace(&mut input).is_ok() {
            break;
        }
        input.reset(&checkpoint);

        let line_start = source.len() - input.eof_offset();

        let header_checkpoint = input.checkpoint();
        match section_header_line(&mut input) {
            Ok(header) => {
                if let Some(previous) = builders.last_mut() {
                    previous.span = previous.start..line_start;
                }
                builders.push(SectionBuilder {
                    name: header.name,
                    header_span: header.header_span,
                    start: line_start,
                    span: line_start..line_start,
                    elements: Vec::new(),
                });
                continue;
            }
            Err(_) => {
                input.reset(&header_checkpoint);
            }
        }

        if builders.is_empty() {
            let span = line_span_at(source, line_start);
            return Err(vec![Diagnostic::new(
                "E0102",
                "expected a section header",
                "expected `# espforge`, `# peripherals`, `# devices`, or `# services`",
                span,
            )]);
        }

        match element_line(&mut input) {
            Ok(element) => {
                if let Some(current) = builders.last_mut() {
                    current.elements.push(element);
                }
            }
            Err(_) => {
                let failure = source.len() - input.eof_offset();
                let start_line = line_span_at(source, line_start);
                let mut span = line_span_at(source, failure);
                if span.is_empty() {
                    span = start_line;
                } else if span.start > start_line.start {
                    let trimmed = source[span.clone()].trim_start();
                    if trimmed.starts_with('#') || trimmed.starts_with('<') {
                        span = start_line;
                    }
                }
                return Err(vec![Diagnostic::new(
                    "E0101",
                    "invalid line inside section",
                    "expected a self-closing element or a section header",
                    span,
                )]);
            }
        }
    }

    if let Some(last) = builders.last_mut() {
        last.span = last.start..source.len();
    }

    finish(builders)
}

struct SectionBuilder {
    name: String,
    header_span: Span,
    start: usize,
    span: Span,
    elements: Vec<RawElement>,
}

struct ParsedHeader {
    name: String,
    header_span: Span,
}

fn finish(builders: Vec<SectionBuilder>) -> Result<RawProject, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let mut found: [Option<RawSection>; 4] = [None, None, None, None];

    for builder in builders {
        let Some(kind) = SectionKind::from_name(&builder.name) else {
            diagnostics.push(Diagnostic::new(
                "E0105",
                format!("unknown section `# {}`", builder.name),
                "expected espforge, peripherals, devices, or services",
                builder.header_span,
            ));
            continue;
        };

        let section = RawSection {
            kind,
            header_span: builder.header_span,
            span: builder.span,
            elements: builder.elements,
        };
        let slot = &mut found[kind_index(kind)];
        if slot.is_some() {
            diagnostics.push(Diagnostic::new(
                "E0103",
                format!("duplicate section `# {}`", kind.as_str()),
                "the first definition wins; remove this duplicate",
                section.header_span,
            ));
        } else {
            *slot = Some(section);
        }
    }

    for kind in SectionKind::ALL {
        if found[kind_index(kind)].is_none() {
            diagnostics.push(Diagnostic::new(
                "E0104",
                format!("missing required section `# {}`", kind.as_str()),
                "add this section; it may be empty",
                0..0,
            ));
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    let [
        Some(espforge),
        Some(peripherals),
        Some(devices),
        Some(services),
    ] = found
    else {
        return Err(vec![Diagnostic::new(
            "E0104",
            "missing required section",
            "add all four required sections",
            0..0,
        )]);
    };

    Ok(RawProject {
        espforge,
        peripherals,
        devices,
        services,
    })
}

fn kind_index(kind: SectionKind) -> usize {
    match kind {
        SectionKind::Espforge => 0,
        SectionKind::Peripherals => 1,
        SectionKind::Devices => 2,
        SectionKind::Services => 3,
    }
}

fn skip_trivia(input: &mut Input<'_>, source: &str) -> Result<(), Vec<Diagnostic>> {
    loop {
        let checkpoint = input.checkpoint();
        if blank_line(input).is_ok() {
            continue;
        }
        input.reset(&checkpoint);

        let block_start = source.len() - input.eof_offset();
        match comment_block(input) {
            Ok(CommentEnd::Closed) => continue,
            Ok(CommentEnd::Unclosed) => {
                let span = line_span_at(source, block_start);
                return Err(vec![Diagnostic::new(
                    "E0106",
                    "unclosed comment block",
                    "add a closing line of `=` characters in column 1",
                    span,
                )]);
            }
            Err(_) => {
                input.reset(&checkpoint);
                break;
            }
        }
    }
    Ok(())
}

fn is_hspace(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn is_newline(c: char) -> bool {
    c == '\n' || c == '\r'
}

fn is_whitespace(c: char) -> bool {
    is_hspace(c) || is_newline(c)
}

fn is_alpha_num(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn hspace<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    take_while(0.., is_hspace).void().parse_next(input)
}

fn whitespace0<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    take_while(0.., is_whitespace).void().parse_next(input)
}

fn whitespace1<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    take_while(1.., is_whitespace).void().parse_next(input)
}

fn newline<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    alt((
        literal("\r\n").void(),
        literal("\n").void(),
        literal("\r").void(),
    ))
    .parse_next(input)
}

fn line_end<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    hspace(input)?;
    alt((newline, eof.void())).parse_next(input)
}

fn trailing_hspace<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    hspace(input)?;
    eof.void().parse_next(input)
}

fn blank_line<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    hspace(input)?;
    newline(input)
}

fn rest_of_line<'i>(input: &mut Input<'i>) -> winnow::ModalResult<&'i str> {
    take_while(0.., |c| !is_newline(c)).parse_next(input)
}

fn inline_comment<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    literal("//").void().parse_next(input)?;
    rest_of_line(input)?;
    Ok(())
}

fn closing_line<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    take_while(1.., |c| c == '=').void().parse_next(input)?;
    line_end(input)
}

enum CommentEnd {
    Closed,
    Unclosed,
}

fn comment_block<'i>(input: &mut Input<'i>) -> winnow::ModalResult<CommentEnd> {
    hspace(input)?;
    literal("=").void().parse_next(input)?;
    rest_of_line(input)?;
    line_end(input)?;

    loop {
        if input.eof_offset() == 0 {
            return Ok(CommentEnd::Unclosed);
        }

        let checkpoint = input.checkpoint();
        if closing_line(input).is_ok() {
            return Ok(CommentEnd::Closed);
        }
        input.reset(&checkpoint);

        rest_of_line(input)?;
        line_end(input)?;
    }
}

fn identifier<'i>(input: &mut Input<'i>) -> winnow::ModalResult<String> {
    (one_of(is_alpha_num), take_while(0.., is_ident_continue))
        .take()
        .map(str::to_owned)
        .parse_next(input)
}

fn dot<'i>(input: &mut Input<'i>) -> winnow::ModalResult<()> {
    literal(".").void().parse_next(input)
}

fn attr_key<'i>(input: &mut Input<'i>) -> winnow::ModalResult<String> {
    let mut key = identifier(input)?;
    loop {
        let checkpoint = input.checkpoint();
        if dot(input).is_err() {
            input.reset(&checkpoint);
            break;
        }
        key.push('.');
        let segment = identifier(input)?;
        key.push_str(&segment);
    }
    Ok(key)
}

fn string_value<'i>(input: &mut Input<'i>) -> winnow::ModalResult<&'i str> {
    take_while(0.., |c| c != '"' && !is_newline(c)).parse_next(input)
}

fn attribute_core<'i>(input: &mut Input<'i>) -> winnow::ModalResult<RawAttribute> {
    let (key, key_span) = attr_key.with_span().parse_next(input)?;
    let operator = alt((
        literal("+=").value(AttrOperator::Append),
        literal("=").value(AttrOperator::Assign),
    ))
    .parse_next(input)?;
    literal("\"").void().parse_next(input)?;
    let (value, value_span) = string_value.with_span().parse_next(input)?;
    literal("\"").void().parse_next(input)?;

    Ok(RawAttribute {
        key,
        key_span,
        operator,
        value: value.to_owned(),
        value_span,
        span: 0..0,
    })
}

fn attribute<'i>(input: &mut Input<'i>) -> winnow::ModalResult<RawAttribute> {
    let (mut attribute, span) = attribute_core.with_span().parse_next(input)?;
    attribute.span = span;
    Ok(attribute)
}

fn section_header_line<'i>(input: &mut Input<'i>) -> winnow::ModalResult<ParsedHeader> {
    hspace(input)?;
    let ((_, _, name), header_span) = (literal("#"), hspace, identifier)
        .with_span()
        .parse_next(input)?;
    line_end(input)?;

    Ok(ParsedHeader { name, header_span })
}

fn element_core<'i>(input: &mut Input<'i>) -> winnow::ModalResult<RawElement> {
    literal("<").void().parse_next(input)?;
    let (name, name_span) = identifier.with_span().parse_next(input)?;

    let mut attributes = Vec::new();
    loop {
        let checkpoint = input.checkpoint();
        if whitespace1(input).is_err() {
            input.reset(&checkpoint);
            break;
        }
        match attribute(input) {
            Ok(attribute) => attributes.push(attribute),
            Err(_) => {
                input.reset(&checkpoint);
                break;
            }
        }
    }

    whitespace0(input)?;
    literal("/>").void().parse_next(input)?;

    Ok(RawElement {
        name,
        name_span,
        attributes,
        span: 0..0,
    })
}

fn element_line<'i>(input: &mut Input<'i>) -> winnow::ModalResult<RawElement> {
    hspace(input)?;
    let (mut element, span) = element_core.with_span().parse_next(input)?;
    element.span = span;

    hspace(input)?;
    let _ = opt(inline_comment).parse_next(input)?;
    line_end(input)?;

    Ok(element)
}

fn line_span_at(source: &str, offset: usize) -> Span {
    let mut position = offset.min(source.len());
    while position > 0 && !source.is_char_boundary(position) {
        position -= 1;
    }

    let bytes = source.as_bytes();
    let mut start = position;
    while start > 0 && !is_newline_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = position;
    while end < bytes.len() && !is_newline_byte(bytes[end]) {
        end += 1;
    }
    start..end
}

fn is_newline_byte(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r'
}
