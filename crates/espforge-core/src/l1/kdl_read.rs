//! The hand-written KDL v2 reader used at build time and at runtime.
//!
//! It supports the constructs espforge's catalogue and manifests use: nodes,
//! positional arguments and named properties, children blocks, normal and raw
//! (including multiline) strings, integers, `#true`/`#false`/`#null`, line and
//! block comments, and `;` as a node separator. It has no dependency on the
//! `kdl` crate.

use std::ops::Range;

use super::error::{SchemaError, err};

/// One value written in a KDL file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KdlValue {
    String(String),
    Integer(i128),
    Bool(bool),
    Null,
}

impl KdlValue {
    pub fn as_string(&self) -> Option<&str> {
        match self {
            KdlValue::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_integer(&self) -> Option<i128> {
        match self {
            KdlValue::Integer(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            KdlValue::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

/// One positional argument or named property of a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdlEntry {
    pub name: Option<String>,
    pub value: KdlValue,
    pub span: Range<usize>,
}

/// One KDL node, with optional children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdlNode {
    pub name: String,
    pub entries: Vec<KdlEntry>,
    pub children: Option<Vec<KdlNode>>,
    pub span: Range<usize>,
}

impl KdlNode {
    /// Positional entries only.
    pub fn positional(&self) -> impl Iterator<Item = &KdlEntry> {
        self.entries.iter().filter(|entry| entry.name.is_none())
    }

    /// The first positional string argument.
    pub fn first_string(&self) -> Option<&str> {
        self.positional().find_map(|entry| entry.value.as_string())
    }

    /// The first positional integer argument.
    pub fn first_integer(&self) -> Option<i128> {
        self.positional().find_map(|entry| entry.value.as_integer())
    }

    /// The named property `key`'s entries.
    pub fn props(&self, key: &str) -> impl Iterator<Item = &KdlEntry> {
        self.entries
            .iter()
            .filter(move |entry| entry.name.as_deref() == Some(key))
    }

    /// The first named property `key`.
    pub fn prop(&self, key: &str) -> Option<&KdlEntry> {
        self.props(key).next()
    }

    /// Child nodes, or an empty slice.
    pub fn children(&self) -> &[KdlNode] {
        self.children.as_deref().unwrap_or(&[])
    }

    /// The first child with `name`.
    pub fn child(&self, name: &str) -> Option<&KdlNode> {
        self.children().iter().find(|child| child.name == name)
    }
}

/// A parsed KDL document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdlDocument {
    pub nodes: Vec<KdlNode>,
}

/// One KDL syntax error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdlError {
    pub message: String,
    pub span: Range<usize>,
}

struct Reader<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    errors: Vec<KdlError>,
}

impl KdlDocument {
    /// Parse a KDL v2 document.
    pub fn parse_v2(src: &str) -> Result<Self, Vec<KdlError>> {
        let mut reader = Reader {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            errors: Vec::new(),
        };
        let nodes = reader.parse_nodes(false);
        if reader.errors.is_empty() {
            Ok(Self { nodes })
        } else {
            Err(reader.errors)
        }
    }
}

impl<'a> Reader<'a> {
    fn error(&mut self, message: impl Into<String>, start: usize, end: usize) {
        self.errors.push(KdlError {
            message: message.into(),
            span: start..end,
        });
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.src[self.pos..].starts_with(text)
    }

    fn skip_hspace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
            self.pos += 1;
        }
    }

    fn skip_line_comment(&mut self) {
        if self.starts_with("//") {
            while let Some(byte) = self.peek() {
                if byte == b'\n' {
                    break;
                }
                self.pos += 1;
            }
        }
    }

    fn skip_block_comment(&mut self) -> bool {
        if !self.starts_with("/*") {
            return false;
        }
        let start = self.pos;
        self.pos += 2;
        let mut depth = 1usize;
        while self.pos < self.bytes.len() && depth > 0 {
            if self.starts_with("/*") {
                depth += 1;
                self.pos += 2;
            } else if self.starts_with("*/") {
                depth -= 1;
                self.pos += 2;
            } else {
                self.pos += 1;
            }
        }
        if depth > 0 {
            self.error("unterminated block comment", start, self.pos);
        }
        true
    }

    /// Skip whitespace, comments and `;`, across lines. Used between nodes.
    fn skip_trivia(&mut self) {
        loop {
            let before = self.pos;
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n' | b';')) {
                self.pos += 1;
            }
            self.skip_line_comment();
            if !self.skip_block_comment() && self.pos == before {
                break;
            }
        }
    }

    /// Skip whitespace and comments on one line. Returns true if a newline was
    /// reached (and consumed).
    fn skip_space_in_node(&mut self) -> bool {
        loop {
            let before = self.pos;
            self.skip_hspace();
            if self.peek() == Some(b'\n') {
                self.pos += 1;
                return true;
            }
            self.skip_line_comment();
            if self.peek() == Some(b'\n') {
                self.pos += 1;
                return true;
            }
            if self.skip_block_comment() {
                continue;
            }
            if self.pos == before {
                return false;
            }
        }
    }

    fn parse_nodes(&mut self, in_children: bool) -> Vec<KdlNode> {
        let mut nodes = Vec::new();
        loop {
            self.skip_trivia();
            match self.peek() {
                None => {
                    if in_children {
                        self.error("unclosed `{`", self.pos.saturating_sub(1), self.pos);
                    }
                    break;
                }
                Some(b'}') => {
                    if in_children {
                        self.pos += 1;
                    } else {
                        let start = self.pos;
                        self.pos += 1;
                        self.error("unexpected `}`", start, self.pos);
                    }
                    break;
                }
                _ => {
                    if let Some(node) = self.parse_node() {
                        nodes.push(node);
                    } else {
                        // Error recovery: skip one line.
                        while let Some(byte) = self.peek() {
                            self.pos += 1;
                            if byte == b'\n' {
                                break;
                            }
                        }
                    }
                }
            }
        }
        nodes
    }

    fn parse_node(&mut self) -> Option<KdlNode> {
        let start = self.pos;
        let name = match self.parse_identifier()? {
            Some(name) => name,
            None => {
                let end = self.pos;
                self.error("expected a node name", start, end);
                return None;
            }
        };
        let mut entries = Vec::new();
        let mut children = None;
        loop {
            let newline = self.skip_space_in_node();
            if newline {
                break;
            }
            match self.peek() {
                None | Some(b'}') | Some(b';') => {
                    if self.peek() == Some(b';') {
                        self.pos += 1;
                    }
                    break;
                }
                Some(b'{') => {
                    self.pos += 1;
                    let parsed = self.parse_nodes(true);
                    children = Some(parsed);
                    // After the closing brace a node ends.
                    self.skip_space_in_node();
                    if self.peek() == Some(b';') {
                        self.pos += 1;
                    }
                    break;
                }
                _ => {
                    let entry_start = self.pos;
                    // Try a property: bare identifier followed by `=`.
                    let is_property = self.looks_like_property();
                    if is_property {
                        let name = self.parse_identifier()?;
                        self.skip_hspace();
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            self.skip_hspace();
                        }
                        let start_value = self.pos;
                        let value = match self.parse_value() {
                            Some(value) => value,
                            None => {
                                let end = self.pos.max(start_value + 1);
                                self.error("expected a value after `=`", start_value, end);
                                return None;
                            }
                        };
                        entries.push(KdlEntry {
                            name,
                            value,
                            span: entry_start..self.pos,
                        });
                    } else {
                        let Some(value) = self.parse_value() else {
                            let end = self.pos.max(entry_start + 1);
                            self.error("expected a value", entry_start, end);
                            return None;
                        };
                        entries.push(KdlEntry {
                            name: None,
                            value,
                            span: entry_start..self.pos,
                        });
                    }
                }
            }
        }
        Some(KdlNode {
            name,
            entries,
            children,
            span: start..self.pos,
        })
    }

    /// Whether the next token is a bare identifier followed by `=`.
    fn looks_like_property(&self) -> bool {
        let mut i = self.pos;
        let bytes = self.bytes;
        if i >= bytes.len() || !is_ident_start(bytes[i]) {
            return false;
        }
        while i < bytes.len() && is_ident_continue(bytes[i]) {
            i += 1;
        }
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        bytes.get(i) == Some(&b'=')
    }

    /// Parse an identifier or quoted string used as a node/property name.
    fn parse_identifier(&mut self) -> Option<Option<String>> {
        match self.peek() {
            Some(b'"' | b'#') if self.starts_with_string_start() => {
                let value = self.parse_string()?;
                Some(Some(value))
            }
            Some(byte) if is_ident_start(byte) => {
                let start = self.pos;
                self.pos += 1;
                while self
                    .peek()
                    .is_some_and(|b| is_ident_continue(b) || matches!(b, b'.' | b'/'))
                {
                    self.pos += 1;
                }
                Some(Some(self.src[start..self.pos].to_string()))
            }
            _ => Some(None),
        }
    }

    fn starts_with_string_start(&self) -> bool {
        if self.peek() == Some(b'"') {
            return true;
        }
        let mut i = 0usize;
        while self.peek_at(i) == Some(b'#') {
            i += 1;
        }
        i > 0 && self.peek_at(i) == Some(b'"')
    }

    fn parse_value(&mut self) -> Option<KdlValue> {
        match self.peek() {
            Some(b'"' | b'#') if self.starts_with_string_start() => {
                self.parse_string().map(KdlValue::String)
            }
            Some(b'#') => {
                let start = self.pos;
                self.pos += 1;
                let word_start = self.pos;
                while self.peek().is_some_and(is_ident_continue) {
                    self.pos += 1;
                }
                let word = &self.src[word_start..self.pos];
                match word {
                    "true" => Some(KdlValue::Bool(true)),
                    "false" => Some(KdlValue::Bool(false)),
                    "null" => Some(KdlValue::Null),
                    other => {
                        let end = self.pos;
                        self.error(format!("unknown keyword `#{other}`"), start, end);
                        Some(KdlValue::Null)
                    }
                }
            }
            Some(byte) if byte.is_ascii_digit() || matches!(byte, b'+' | b'-') => {
                self.parse_integer_or_float()
            }
            Some(byte) if is_ident_start(byte) => {
                let start = self.pos;
                while self.peek().is_some_and(is_ident_continue) {
                    self.pos += 1;
                }
                Some(KdlValue::String(self.src[start..self.pos].to_string()))
            }
            _ => None,
        }
    }

    fn parse_integer_or_float(&mut self) -> Option<KdlValue> {
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let digits_start = self.pos;
        let radix = if self.starts_with("0x") || self.starts_with("0X") {
            self.pos += 2;
            16
        } else if self.starts_with("0b") || self.starts_with("0B") {
            self.pos += 2;
            2
        } else if self.starts_with("0o") || self.starts_with("0O") {
            self.pos += 2;
            8
        } else {
            10
        };
        let mut text = String::new();
        if matches!(self.peek(), Some(b'+' | b'-')) {
            text.push(self.src.as_bytes()[start] as char);
        }
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            let byte = self.bytes[self.pos];
            if byte != b'_' {
                text.push(byte as char);
            }
            self.pos += 1;
        }
        if self.pos == digits_start {
            let end = self.pos;
            self.error("expected a number", start, end);
            return None;
        }
        // KDL v2 floats are not used in the catalogue; accept them as a
        // decimal string so a stray float does not crash the parser.
        if radix == 10 && text.contains('.') {
            return Some(KdlValue::String(text));
        }
        match i128::from_str_radix(&text, radix) {
            Ok(value) => Some(KdlValue::Integer(value)),
            Err(_) => {
                let end = self.pos;
                self.error("invalid integer", start, end);
                None
            }
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        let start = self.pos;
        let hashes = {
            let mut count = 0usize;
            while self.peek_at(count) == Some(b'#') {
                count += 1;
            }
            count
        };
        self.pos += hashes;
        if self.peek() != Some(b'"') {
            self.error("expected a string", start, self.pos);
            return None;
        }
        self.pos += 1;
        let multiline = self.starts_with("\"\"");
        if hashes > 0 || multiline {
            // Raw string.
            if multiline {
                // We already consumed one quote; consume the other two.
                self.pos += 2;
                let content_start = self.pos;
                loop {
                    if self.pos >= self.bytes.len() {
                        self.error("unterminated raw string", start, self.pos);
                        return None;
                    }
                    if self.starts_with("\"\"\"") {
                        let content = &self.src[content_start..self.pos];
                        self.pos += 3;
                        let mut matched = true;
                        for _ in 0..hashes {
                            if self.peek() == Some(b'#') {
                                self.pos += 1;
                            } else {
                                matched = false;
                                break;
                            }
                        }
                        if matched {
                            return Some(dedent_multiline(content));
                        }
                        continue;
                    }
                    self.pos += 1;
                }
            }
            let content_start = self.pos;
            loop {
                let Some(byte) = self.peek() else {
                    self.error("unterminated raw string", start, self.pos);
                    return None;
                };
                if (byte == b'\n' || byte == b'\r') && hashes == 0 {
                    // A normal KDL v2 `#".."#` string may not span lines.
                    self.error("unterminated string", start, self.pos);
                    return None;
                }
                if byte == b'"' {
                    let mut matched = true;
                    for offset in 0..hashes {
                        if self.peek_at(1 + offset) != Some(b'#') {
                            matched = false;
                            break;
                        }
                    }
                    if matched {
                        let content = &self.src[content_start..self.pos];
                        self.pos += 1 + hashes;
                        return Some(content.to_string());
                    }
                }
                self.pos += 1;
            }
        }
        // Normal string with escapes.
        let content_start = self.pos;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                self.error("unterminated string", start, self.pos);
                return None;
            };
            if byte == b'"' {
                let _ = content_start;
                self.pos += 1;
                return Some(out);
            }
            if byte == b'\n' || byte == b'\r' {
                self.error("unterminated string", start, self.pos);
                return None;
            }
            if byte == b'\\' {
                self.pos += 1;
                let Some(escaped) = self.peek() else {
                    self.error("unterminated escape", start, self.pos);
                    return None;
                };
                self.pos += 1;
                match escaped {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'\\' => out.push('\\'),
                    b'"' => out.push('"'),
                    b's' => out.push(' '),
                    b'u' => {
                        if self.peek() != Some(b'{') {
                            self.error("invalid unicode escape", self.pos - 2, self.pos);
                            return None;
                        }
                        self.pos += 1;
                        let hex_start = self.pos;
                        while self.peek().is_some_and(|b| b != b'}') {
                            self.pos += 1;
                        }
                        let hex = &self.src[hex_start..self.pos];
                        if self.peek() == Some(b'}') {
                            self.pos += 1;
                        }
                        match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                            Some(character) => out.push(character),
                            None => {
                                self.error("invalid unicode escape", hex_start, self.pos);
                                return None;
                            }
                        }
                    }
                    _ => {
                        self.error("unknown escape", self.pos - 2, self.pos);
                        return None;
                    }
                }
            } else {
                let ch = self.src[self.pos..].chars().next()?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
    }
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// Strip the common indentation and the opening/closing newline of a KDL
/// multiline string.
fn dedent_multiline(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    let stripped: Vec<String> = lines
        .iter()
        .map(|line| {
            if line.len() >= indent {
                line[indent..].trim_end_matches('\r').to_string()
            } else {
                line.trim_start_matches([' ', '\t'])
                    .trim_end_matches('\r')
                    .to_string()
            }
        })
        .collect();
    let mut out = stripped.join("\n");
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

// ------------------------------------------------------------ reader helpers

pub(crate) fn node_range(node: &KdlNode) -> Range<usize> {
    node.span.clone()
}

pub(crate) fn entry_range(entry: &KdlEntry) -> Range<usize> {
    entry.span.clone()
}

/// Positional (unnamed) string arguments of a node, with their spans.
pub(crate) fn positional_strings(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    for entry in node.entries.iter().filter(|entry| entry.name.is_none()) {
        match entry.value.as_string() {
            Some(text) => out.push((text.to_string(), entry_range(entry))),
            None => errors.push(err(
                entry_range(entry),
                format!("`{}` takes strings", node.name),
                "write this argument as a quoted string",
            )),
        }
    }
    out
}

/// Values of a named property like `section=` or `kind=`, with spans.
pub(crate) fn props(
    node: &KdlNode,
    key: &str,
    errors: &mut Vec<SchemaError>,
) -> Vec<(String, Range<usize>)> {
    node.props(key)
        .map(|entry| match entry.value.as_string() {
            Some(text) => (text.to_string(), entry_range(entry)),
            None => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{key}` must be a string"),
                    "quote it",
                ));
                (String::new(), entry_range(entry))
            }
        })
        .collect()
}

/// The first value of a named property.
pub(crate) fn prop(
    node: &KdlNode,
    key: &str,
    errors: &mut Vec<SchemaError>,
) -> Option<(String, Range<usize>)> {
    props(node, key, errors).into_iter().next()
}

pub(crate) fn children(node: &KdlNode) -> &[KdlNode] {
    node.children()
}

/// `[a-z][a-z0-9_]*`: an interface name an element can provide.
pub(crate) fn is_interface_name(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `text` is `ident(::ident)*`.
pub(crate) fn is_rust_path(text: &str) -> bool {
    !text.is_empty()
        && text.split("::").all(|segment| {
            !segment.is_empty()
                && !segment.starts_with(|c: char| c.is_ascii_digit())
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A `0x..` or decimal byte.
pub fn hex_byte(text: &str) -> Option<u8> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u8::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The first positional string of the child node `name`, with its span.
pub(crate) fn child_string(
    node: &KdlNode,
    name: &str,
    errors: &mut Vec<SchemaError>,
) -> Option<(String, Range<usize>)> {
    let child = children(node).iter().find(|child| child.name == name)?;
    match positional_strings(child, errors).into_iter().next() {
        Some(value) => Some(value),
        None => {
            errors.push(err(
                node_range(child),
                format!("`{name}` takes a string"),
                "quote it",
            ));
            None
        }
    }
}

/// Parse `requires_runtime "<requirement>"` and check it against this workspace
/// version at load.
pub(crate) fn parse_requires_runtime(
    node: &KdlNode,
    errors: &mut Vec<SchemaError>,
) -> Option<String> {
    let value = positional_strings(node, errors).into_iter().next();
    let Some((requirement, span)) = value else {
        errors.push(err(
            node_range(node),
            "`requires_runtime` takes a version requirement",
            "quote it, e.g. `requires_runtime \">=0.9.5\"`",
        ));
        return None;
    };
    let current = env!("CARGO_PKG_VERSION");
    match super::deps::requirement::matches(current, &requirement) {
        Some(true) => Some(requirement),
        Some(false) => {
            errors.push(err(
                span,
                format!(
                    "this espforge is {current}, which does not satisfy `requires_runtime \"{requirement}\"`"
                ),
                "use an espforge version that satisfies the requirement, or widen it",
            ));
            None
        }
        None => {
            errors.push(err(
                span,
                format!("`{requirement}` is not a SemVer requirement"),
                "write a Cargo version range such as `>=0.9.5, <0.10`",
            ));
            None
        }
    }
}

/// A numeric property like `min=4096`, with its span.
pub(crate) fn prop_u32(node: &KdlNode, key: &str, errors: &mut Vec<SchemaError>) -> Option<u32> {
    let entry = node.prop(key)?;
    match entry.value.as_integer() {
        Some(value) if (0..=u32::MAX as i128).contains(&value) => Some(value as u32),
        Some(value) => {
            errors.push(err(
                entry_range(entry),
                format!("`{key}` must be an unsigned 32-bit number"),
                format!("`{value}` is out of range"),
            ));
            None
        }
        None => match entry
            .value
            .as_string()
            .and_then(|text| text.parse::<u32>().ok())
        {
            Some(value) => Some(value),
            None => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{key}` must be an unsigned 32-bit number"),
                    "write it as an integer, as in `min=4096`",
                ));
                None
            }
        },
    }
}

/// The first positional argument of `node` as an unsigned 32-bit number.
pub(crate) fn positional_u32(node: &KdlNode, errors: &mut Vec<SchemaError>) -> Option<u32> {
    let Some(entry) = node.positional().next() else {
        errors.push(err(
            node_range(node),
            format!("`{}` takes a number", node.name),
            "write it as an unsigned integer, as in `heap_bytes 98304`",
        ));
        return None;
    };
    match entry.value.as_integer() {
        Some(value) if (0..=u32::MAX as i128).contains(&value) => Some(value as u32),
        Some(value) => {
            errors.push(err(
                entry_range(entry),
                format!("`{}` must be an unsigned 32-bit number", node.name),
                format!("`{value}` is out of range"),
            ));
            None
        }
        None => match entry
            .value
            .as_string()
            .and_then(|text| text.parse::<u32>().ok())
        {
            Some(value) => Some(value),
            None => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{}` takes a number", node.name),
                    "write it as an unsigned integer, as in `heap_bytes 98304`",
                ));
                None
            }
        },
    }
}

/// A bare or `#true`/`#false` child flag, defaulting to `default` when absent.
pub(crate) fn child_flag(
    node: &KdlNode,
    name: &str,
    default: bool,
    errors: &mut Vec<SchemaError>,
) -> bool {
    let Some(child) = node.child(name) else {
        return default;
    };
    let Some(entry) = child.positional().next() else {
        return true;
    };
    match entry.value.as_bool() {
        Some(value) => value,
        None => match entry.value.as_string() {
            Some("true") => true,
            Some("false") => false,
            _ => {
                errors.push(err(
                    entry_range(entry),
                    format!("`{name}` takes #true or #false"),
                    "KDL v2 booleans are #true / #false",
                ));
                default
            }
        },
    }
}

/// Parse a `range="0..=3"` property into its inclusive bounds.
pub(crate) fn parse_range<T: std::str::FromStr>(text: &str) -> Option<(T, T)> {
    let (low, high) = text.split_once("..=")?;
    Some((low.trim().parse().ok()?, high.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nodes_properties_children_and_raw_strings() {
        let src = r##"
        // comment
        format_version 2
        driver "demo" {
            summary "A \"demo\""
            dependency "crate" { version "1.0.0" }
            example "minimal" #"<demo id="d" />"#
            description #"""
                line one
                line two
                """#
            required #true
            nested {
                codegen {
                    type "T<{size}>"
                    then { call "init({delay})" awaits #false }
                }
            }
        }
        "##;
        let document = KdlDocument::parse_v2(src).expect("parses");
        assert_eq!(document.nodes.len(), 2);
        assert_eq!(document.nodes[0].first_integer(), Some(2));
        let driver = &document.nodes[1];
        assert_eq!(driver.first_string(), Some("demo"));
        assert_eq!(
            driver.child("summary").unwrap().first_string(),
            Some("A \"demo\"")
        );
        let dep = driver.child("dependency").unwrap();
        assert_eq!(dep.first_string(), Some("crate"));
        assert_eq!(dep.child("version").unwrap().first_string(), Some("1.0.0"));
        let example = driver.child("example").unwrap();
        assert_eq!(example.positional().count(), 2);
        assert_eq!(
            example.positional().nth(1).unwrap().value.as_string(),
            Some("<demo id=\"d\" />")
        );
        let desc = driver.child("description").unwrap().first_string().unwrap();
        assert!(desc.contains("line one"));
        assert!(desc.contains("line two"));
        assert!(!desc.contains("    line"));
        assert_eq!(
            driver
                .child("required")
                .unwrap()
                .positional()
                .next()
                .unwrap()
                .value
                .as_bool(),
            Some(true)
        );
    }

    #[test]
    fn rejects_broken_input_without_panicking() {
        for bad in ["driver \"x\" {", "a =", "a \"unterminated", "#wat", "x /*"] {
            assert!(KdlDocument::parse_v2(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn hostile_strings_never_panic() {
        for text in [
            "",
            "}",
            "\u{1F600}",
            "a \\u{zz}",
            "a 0xzz",
            "a #\"unterminated",
        ] {
            let _ = KdlDocument::parse_v2(text);
        }
    }
}
