//! Template scanning and substitution plus hand-written Rust shape checks.
//!
//! No `syn` crate is allowed in L1.

use std::ops::Range;

use super::error::{SchemaError, err};

/// The prefix a placeholder identifier carries in a substituted template:
/// `Ssd1306Display<{size}>` becomes `Ssd1306Display<__espforge_size>`.
pub(crate) const SENTINEL: &str = "__espforge_";

/// How the template scanner reads braces and placeholder names.
#[derive(Clone, Copy)]
pub struct HoleStyle {
    /// Read `{{` and `}}` as literal braces (`peripheral` codegen templates).
    pub allow_escaped_braces: bool,
    /// Allow `:` in a placeholder name (`{pin:sda}`).
    pub allow_colon: bool,
}

impl HoleStyle {
    /// Driver constructor/type templates: `{name}` holes only.
    pub const DRIVER: Self = Self {
        allow_escaped_braces: false,
        allow_colon: false,
    };

    /// Peripheral codegen templates: `{{`/`}}` literal braces and
    /// `{pin:sda}`-style names.
    pub const PERIPHERAL: Self = Self {
        allow_escaped_braces: true,
        allow_colon: true,
    };
}

/// One piece of a template, as the scanner reads it.
pub enum Piece {
    /// Text with no hole in it; escaped braces are already collapsed.
    Literal(String),
    /// One closed `{name}` hole; the name is trimmed.
    Hole(String),
    /// A `{` with no closing `}`, and the untrimmed text after it.
    Unclosed(String),
    /// A `}` that opens no hole.
    Unmatched,
}

/// Split a template into literals, holes and brace errors.
///
/// A brace inside a string literal is text, not a hole, and `\"` keeps the
/// string open.
pub fn pieces(text: &str, style: HoleStyle) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut literal = String::new();
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;

    fn flush(out: &mut Vec<Piece>, literal: &mut String) {
        if !literal.is_empty() {
            out.push(Piece::Literal(std::mem::take(literal)));
        }
    }

    while let Some(character) = chars.next() {
        if in_string {
            literal.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match character {
            '"' => {
                in_string = true;
                literal.push(character);
            }
            '{' if style.allow_escaped_braces && chars.peek() == Some(&'{') => {
                chars.next();
                literal.push('{');
            }
            '{' => {
                flush(&mut out, &mut literal);
                let mut name = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    name.push(next);
                }
                if closed {
                    out.push(Piece::Hole(name.trim().to_string()));
                } else {
                    out.push(Piece::Unclosed(name));
                }
            }
            '}' if style.allow_escaped_braces && chars.peek() == Some(&'}') => {
                chars.next();
                literal.push('}');
            }
            '}' => {
                flush(&mut out, &mut literal);
                out.push(Piece::Unmatched);
            }
            _ => literal.push(character),
        }
    }
    flush(&mut out, &mut literal);
    out
}

/// Replace every `{name}` hole with a sentinel identifier, collecting the hole
/// names in order.
pub fn substitute_with(
    text: &str,
    style: HoleStyle,
) -> Result<(String, Vec<String>), (String, String)> {
    let mut out = String::with_capacity(text.len());
    let mut slots = Vec::new();
    for piece in pieces(text, style) {
        match piece {
            Piece::Literal(text) => out.push_str(&text),
            Piece::Hole(name) => {
                let valid = !name.is_empty()
                    && name.chars().all(|c| {
                        c.is_ascii_alphanumeric() || c == '_' || (style.allow_colon && c == ':')
                    });
                if !valid {
                    return Err((
                        format!("`{{{name}}}` is not a placeholder"),
                        "placeholder names are identifiers".into(),
                    ));
                }
                out.push_str(SENTINEL);
                out.push_str(&name.replace(':', "_"));
                slots.push(name);
            }
            Piece::Unclosed(_) => {
                return Err((
                    "unclosed `{` in a codegen template".into(),
                    "write `{name}`".into(),
                ));
            }
            Piece::Unmatched => {
                return Err((
                    "unmatched `}` in a codegen template".into(),
                    "write `{name}`".into(),
                ));
            }
        }
    }
    Ok((out, slots))
}

/// `substitute_with` for driver style.
pub fn substitute(text: &str) -> Result<(String, Vec<String>), (String, String)> {
    substitute_with(text, HoleStyle::DRIVER)
}

/// The first `{name}` a template contains, if any.
pub fn first_hole(text: &str, style: HoleStyle) -> Option<String> {
    pieces(text, style)
        .into_iter()
        .find_map(|piece| match piece {
            Piece::Hole(name) => Some(name),
            _ => None,
        })
}

/// Every hole a template names, in order.
pub fn hole_names(text: &str, style: HoleStyle) -> Vec<String> {
    let mut holes = Vec::new();
    for piece in pieces(text, style) {
        match piece {
            Piece::Hole(name) | Piece::Unclosed(name) => holes.push(name),
            Piece::Literal(_) | Piece::Unmatched => {}
        }
    }
    holes
}

/// Whether `text` writes the hole `{name}`, outside a string literal.
pub fn uses_placeholder(text: &str, name: &str) -> bool {
    pieces(text, HoleStyle::DRIVER)
        .into_iter()
        .any(|piece| matches!(piece, Piece::Hole(hole) if hole == name))
}

/// `{<name>_pin}` spelling for a pin called `name`.
pub(crate) fn pin_alias(name: &str) -> String {
    format!("{name}_pin")
}

/// Check every hole against the allowed list.
pub(crate) fn validate_placeholders<T: AsRef<str>>(
    text: &str,
    allowed: &[T],
    span: Range<usize>,
    block: &str,
    errors: &mut Vec<SchemaError>,
) {
    for piece in pieces(text, HoleStyle::DRIVER) {
        match piece {
            Piece::Literal(_) => {}
            Piece::Hole(name) => {
                if !allowed
                    .iter()
                    .any(|allowed| allowed.as_ref() == name.as_str())
                {
                    let known: Vec<&str> = allowed.iter().map(AsRef::as_ref).collect();
                    errors.push(err(
                        span.clone(),
                        format!("`{{{name}}}` is not available in `{block}`"),
                        format!("known placeholders: {}", known.join(", ")),
                    ));
                }
            }
            Piece::Unclosed(_) => {
                errors.push(err(
                    span.clone(),
                    "unclosed `{` in a codegen template",
                    "write `{name}`",
                ));
                return;
            }
            Piece::Unmatched => {
                errors.push(err(
                    span.clone(),
                    "unmatched `}` in a codegen template",
                    "write `{name}`",
                ));
                return;
            }
        }
    }
}

// ------------------------------------------------------------ Rust shape checks

const TYPE_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "pub", "ref", "return",
    "static", "struct", "trait", "true", "type", "use", "where", "while",
];

/// Check that substituted text looks like a Rust type.
pub(crate) fn validate_type_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = substitute(text) else {
        return;
    };
    let trimmed = substituted.trim();
    if trimmed.is_empty() {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            "write a Rust type",
        ));
        return;
    }
    let mut angle = 0i32;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0usize;
    let mut previous_colon = false;
    let mut start = true;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '<' => {
                angle += 1;
                i += 1;
            }
            '>' => {
                angle -= 1;
                if angle < 0 {
                    break;
                }
                i += 1;
            }
            '(' => {
                paren += 1;
                i += 1;
            }
            ')' => {
                paren -= 1;
                i += 1;
            }
            '[' => {
                bracket += 1;
                i += 1;
            }
            ']' => {
                bracket -= 1;
                i += 1;
            }
            '{' => {
                brace += 1;
                i += 1;
            }
            '}' => {
                brace -= 1;
                i += 1;
            }
            ':' => {
                if i + 1 < chars.len() && chars[i + 1] == ':' {
                    if previous_colon || start {
                        break;
                    }
                    previous_colon = true;
                    start = false;
                    i += 2;
                    continue;
                }
                break;
            }
            '\'' => {
                // A lifetime such as `'static` or `'_` is part of a type.
                i += 1;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
            }
            c if c.is_whitespace() || matches!(c, '&' | '*' | ',' | '!') => {
                i += 1;
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                let begin = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[begin..i].iter().collect();
                if word == "fn" {
                    break;
                }
                if word.starts_with(|c: char| c.is_ascii_digit()) && angle == 0 {
                    break;
                }
                if TYPE_KEYWORDS.contains(&word.as_str()) {
                    break;
                }
                previous_colon = false;
                start = false;
            }
            _ => break,
        }
        if angle < 0 || paren < 0 || bracket < 0 || brace < 0 {
            break;
        }
    }
    let failed = angle != 0
        || paren != 0
        || bracket != 0
        || brace != 0
        || previous_colon
        || i != chars.len()
        || (start && !trimmed.is_empty());
    if failed {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            "write a Rust type such as `espforge_runtime::NtpClient`",
        ));
    }
}

/// Check that substituted text looks like a Rust expression.
pub(crate) fn validate_expr_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = substitute(text) else {
        return;
    };
    let trimmed = substituted.trim();
    if trimmed.is_empty() {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust expression"),
            "write a Rust expression",
        ));
        return;
    }
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
        if paren < 0 || bracket < 0 || brace < 0 {
            break;
        }
    }
    let bad_end = matches!(
        trimmed.chars().last(),
        Some('+' | '-' | '*' | '/' | '%' | '=' | '|' | '.' | ',' | ':')
    );
    let bad_keyword = trimmed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| matches!(w, "fn" | "struct" | "impl"));
    if paren != 0 || bracket != 0 || brace != 0 || bad_end || bad_keyword {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust expression"),
            "write a Rust expression",
        ));
    }
}

/// Check a block template (peripheral `constructor`/`storage`/etc.).
pub(crate) fn validate_block_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = substitute_with(text, HoleStyle::PERIPHERAL) else {
        return;
    };
    let trimmed = substituted.trim();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
    }
    let bad_end = matches!(
        trimmed.chars().last(),
        Some('=' | '+' | '-' | '&' | '|' | '.')
    );
    let bad_statement = trimmed.contains("= ;") || trimmed.contains("=;");
    if trimmed.is_empty() || paren != 0 || bracket != 0 || brace != 0 || bad_end || bad_statement {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust statement"),
            "write a Rust statement",
        ));
    }
}

/// Check an endpoint/raw expression template (peripheral style).
pub(crate) fn validate_peripheral_expr_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = substitute_with(text, HoleStyle::PERIPHERAL) else {
        return;
    };
    let trimmed = substituted.trim();
    if trimmed.is_empty() {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust expression"),
            "write a Rust expression",
        ));
        return;
    }
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
        if paren < 0 || bracket < 0 || brace < 0 {
            break;
        }
    }
    let bad_end = matches!(
        trimmed.chars().last(),
        Some('+' | '-' | '*' | '/' | '%' | '=' | '|' | '.' | ',' | ':')
    );
    if paren != 0 || bracket != 0 || brace != 0 || bad_end {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust expression"),
            "write a Rust expression",
        ));
    }
}

/// Check a peripheral type template (raw_type).
pub(crate) fn validate_peripheral_type_template(
    text: &str,
    block: &str,
    span: Range<usize>,
    errors: &mut Vec<SchemaError>,
) {
    let Ok((substituted, _)) = substitute_with(text, HoleStyle::PERIPHERAL) else {
        return;
    };
    let trimmed = substituted.trim();
    if trimmed.is_empty() {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            "write a Rust type",
        ));
        return;
    }
    let mut angle = 0i32;
    let mut paren = 0i32;
    let mut bad = false;
    for ch in trimmed.chars() {
        match ch {
            '<' => angle += 1,
            '>' => {
                angle -= 1;
                if angle < 0 {
                    bad = true;
                    break;
                }
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            _ => {}
        }
    }
    if bad || angle != 0 || paren != 0 {
        errors.push(err(
            span,
            format!("`{block}` is not a Rust type"),
            "write a Rust type",
        ));
    }
}

/// The sentinels a substituted expression still carries, in order and unique.
pub(crate) fn sentinels(tokens: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = tokens;
    while let Some(at) = rest.find(SENTINEL) {
        rest = &rest[at + SENTINEL.len()..];
        let end = rest
            .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if !name.is_empty() && !out.iter().any(|known| known == name) {
            out.push(name.to_string());
        }
        rest = &rest[end..];
    }
    out
}

/// A fixed argument's text with its holes spelled `{name}` again.
pub(crate) fn template_text(argument: &str, mut holes: Vec<String>) -> String {
    let mut text = argument.to_string();
    holes.sort_by_key(|hole| std::cmp::Reverse(hole.len()));
    for hole in holes {
        text = text.replace(&format!("{SENTINEL}{hole}"), &format!("{{{hole}}}"));
    }
    text
}

/// Structural helper: the placeholder a bare single-ident text carries.
pub(crate) fn placeholder_of(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    trimmed.strip_prefix(SENTINEL).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_substitutes_driver_style() {
        let text = "Type::new({bus_device}, {address})";
        let (out, slots) = substitute(text).unwrap();
        assert_eq!(out, "Type::new(__espforge_bus_device, __espforge_address)");
        assert_eq!(slots, ["bus_device", "address"]);
        assert_eq!(
            hole_names(text, HoleStyle::DRIVER),
            ["bus_device", "address"]
        );
        assert!(uses_placeholder(text, "address"));
        assert!(!uses_placeholder(text, "other"));
    }

    #[test]
    fn a_brace_in_a_string_is_not_a_hole() {
        let text = "\"a\\\"{slot}\"";
        let (out, slots) = substitute(text).unwrap();
        assert_eq!(out, text);
        assert!(slots.is_empty());
        assert_eq!(hole_names(text, HoleStyle::DRIVER).len(), 0);
        assert_eq!(first_hole(text, HoleStyle::DRIVER), None);
        assert_eq!(
            first_hole("a {slot}", HoleStyle::DRIVER).as_deref(),
            Some("slot")
        );
    }

    #[test]
    fn peripheral_style_reads_escaped_braces_and_colon_names() {
        let text = "a {{literal}} {pin:sda} b";
        let (out, slots) = substitute_with(text, HoleStyle::PERIPHERAL).unwrap();
        assert_eq!(out, "a {literal} __espforge_pin_sda b");
        assert_eq!(slots, ["pin:sda"]);
        assert_eq!(hole_names(text, HoleStyle::PERIPHERAL), ["pin:sda"]);
    }

    #[test]
    fn hostile_templates_never_panic() {
        for text in ["", "{", "}", "{{", "}}", "\"unterminated {x}", "{{ {x} }}"] {
            for style in [HoleStyle::DRIVER, HoleStyle::PERIPHERAL] {
                let _ = pieces(text, style);
                let _ = hole_names(text, style);
                let _ = first_hole(text, style);
                let _ = substitute_with(text, style);
            }
        }
        let mut errors = Vec::new();
        validate_type_template("demo::Demo<", "type", 0..1, &mut errors);
        validate_expr_template("2 +", "expr", 0..1, &mut errors);
        validate_block_template("let x = ;", "constructor", 0..1, &mut errors);
        assert_eq!(errors.len(), 3);
    }

    #[test]
    fn type_and_expr_checks_accept_common_templates() {
        let mut errors = Vec::new();
        validate_type_template("demo::Demo<{size}>", "type", 0..1, &mut errors);
        validate_type_template(
            "espforge_runtime::CriticalSectionDevice<'static, {bus}>",
            "type",
            0..1,
            &mut errors,
        );
        validate_type_template("0x44", "type", 0..1, &mut errors);
        validate_type_template("espforge_runtime::fn", "type", 0..1, &mut errors);
        assert_eq!(errors.len(), 2);
        errors.clear();
        validate_expr_template("demo::Config::default()", "expr", 0..1, &mut errors);
        validate_expr_template("Address::from({address})", "expr", 0..1, &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        validate_expr_template("demo::Config::default() +", "expr", 0..1, &mut errors);
        assert_eq!(errors.len(), 1);
    }
}
