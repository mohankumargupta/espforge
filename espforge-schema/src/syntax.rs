//! Typed Rust fragments for the board IR.
//!
//! A manifest's `type`, `expr` and `endpoint` are Rust syntax. The schema
//! validates them at load (the schema model keeps the text so it stays
//! `Send + Sync`: `syn` nodes are neither, and the schema is a process-wide
//! `static`); lowering parses each one exactly once into these wrappers, fills
//! a template's `{slot}` holes with parsed values, and stores the concrete
//! nodes on the board. Emission quotes those nodes and never parses a manifest
//! string again.
//!
//! The wrappers exist because `syn` nodes are not `PartialEq` and the board
//! derives equality. They compare by token text, which is enough for a `Board`
//! equality check and does not need `syn`'s `extra-traits` feature.

use std::collections::BTreeMap;

use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::visit_mut::{self, VisitMut};
use syn::{Expr, ExprCall, Path, Type};

/// The prefix a placeholder identifier carries in a parsed template:
/// `Ssd1306Display<{size}>` becomes `Ssd1306Display<__espforge_size>`.
const SENTINEL: &str = "__espforge_";

macro_rules! token_equality {
    ($($wrapper:ident),+ $(,)?) => {
        $(
            impl PartialEq for $wrapper {
                fn eq(&self, other: &Self) -> bool {
                    self.text() == other.text()
                }
            }

            impl Eq for $wrapper {}

            // `syn` nodes implement `Debug` only with `extra-traits`; the token
            // text is the readable form anyway.
            impl std::fmt::Debug for $wrapper {
                fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str(&self.text())
                }
            }
        )+
    };
}

/// A Rust type expression that has already been parsed.
#[derive(Clone)]
pub struct RustType(Box<Type>);

/// A Rust expression that has already been parsed.
#[derive(Clone)]
pub struct RustExpr(Box<Expr>);

/// A Rust path that has already been parsed.
#[derive(Clone)]
pub struct RustPath(Box<Path>);

token_equality!(RustType, RustExpr, RustPath);

impl RustType {
    /// Parse `text` as a Rust type.
    pub fn parse(text: &str) -> syn::Result<Self> {
        syn::parse_str(text).map(|node| Self(Box::new(node)))
    }

    /// The parsed node.
    pub fn as_syn(&self) -> &Type {
        self.0.as_ref()
    }

    pub(crate) fn from_syn(node: Type) -> Self {
        Self(Box::new(node))
    }

    /// The token text, with `::` kept tight so a diagnostic reads naturally.
    pub fn text(&self) -> String {
        compact(&self.0.to_token_stream())
    }
}

impl RustExpr {
    /// Parse `text` as a Rust expression.
    pub fn parse(text: &str) -> syn::Result<Self> {
        syn::parse_str(text).map(|node| Self(Box::new(node)))
    }

    /// Parse a template whose holes are written `{name}`.
    ///
    /// Each hole becomes a sentinel path, so `splice` fills the ones lowering
    /// knows (the address) and emission fills the bus once it exists.
    pub fn parse_template(text: &str) -> Result<Self, String> {
        let (substituted, _) = substitute(text).map_err(|(message, _)| message)?;
        Self::parse(&substituted).map_err(|error| error.to_string())
    }

    /// The parsed node.
    pub fn as_syn(&self) -> &Expr {
        self.0.as_ref()
    }

    pub(crate) fn from_syn(node: Expr) -> Self {
        Self(Box::new(node))
    }

    /// The token text, with `::` kept tight so a diagnostic reads naturally.
    pub fn text(&self) -> String {
        compact(&self.0.to_token_stream())
    }

    /// `Some(<inner>)`, built as an AST rather than spliced as text.
    pub fn some(inner: &RustExpr) -> Self {
        Self(Box::new(Expr::Call(ExprCall {
            attrs: Vec::new(),
            func: Box::new(syn::parse_quote!(Some)),
            paren_token: Default::default(),
            args: std::iter::once(inner.as_syn().clone()).collect(),
        })))
    }

    /// `None`, the value an absent optional pin carries.
    pub fn none() -> Self {
        Self(Box::new(syn::parse_quote!(None)))
    }

    /// An integer literal with no suffix (`60`).
    pub fn number(value: u64) -> Self {
        Self(Box::new(Expr::Lit(syn::ExprLit {
            attrs: Vec::new(),
            lit: syn::Lit::Int(syn::LitInt::new(&value.to_string(), Span::call_site())),
        })))
    }

    /// A string literal, with the escaping a literal needs.
    pub fn string(value: &str) -> Self {
        Self(Box::new(Expr::Lit(syn::ExprLit {
            attrs: Vec::new(),
            lit: syn::Lit::Str(syn::LitStr::new(value, Span::call_site())),
        })))
    }

    /// Whether a `{slot}` the schema left for emission is still in the node.
    ///
    /// A constructor may wrap the bus (`I2CExpander::new({bus_device}, 0x27)`),
    /// and the endpoint does not exist until `Devices::new` builds it, so that
    /// one argument keeps its hole until emission fills it.
    pub fn has_placeholder(&self) -> bool {
        self.text().contains(SENTINEL)
    }

    /// The expression with every `__espforge_name` path replaced by its value.
    ///
    /// Replacing a path node, not text: a hole stands for one expression, and
    /// the AST keeps its precedence whatever the value is.
    pub fn splice(&self, values: &BTreeMap<String, RustExpr>) -> RustExpr {
        if !self.has_placeholder() {
            return self.clone();
        }
        struct Filler<'a> {
            values: &'a BTreeMap<String, RustExpr>,
        }

        impl VisitMut for Filler<'_> {
            fn visit_expr_mut(&mut self, node: &mut Expr) {
                if let Expr::Path(path) = node
                    && path.qself.is_none()
                    && let Some(slot) = sentinel_slot(&path.path)
                    && let Some(replacement) = self.values.get(&slot)
                {
                    *node = replacement.as_syn().clone();
                    return;
                }
                visit_mut::visit_expr_mut(self, node);
            }
        }

        let mut filled = self.as_syn().clone();
        Filler { values }.visit_expr_mut(&mut filled);
        RustExpr::from_syn(filled)
    }
}

impl RustPath {
    /// Parse `text` as a Rust path.
    pub fn parse(text: &str) -> syn::Result<Self> {
        syn::parse_str(text).map(|node| Self(Box::new(node)))
    }

    /// The parsed node.
    pub fn as_syn(&self) -> &Path {
        self.0.as_ref()
    }

    /// The token text, with `::` kept tight: `espforge_drivers::Ssd1306`.
    pub fn text(&self) -> String {
        compact(&self.0.to_token_stream())
    }
}

impl ToTokens for RustType {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.0.as_ref().to_tokens(tokens);
    }
}

impl ToTokens for RustExpr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.0.as_ref().to_tokens(tokens);
    }
}

impl ToTokens for RustPath {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.0.as_ref().to_tokens(tokens);
    }
}

/// Token text with `::` kept tight.
fn compact(tokens: &TokenStream) -> String {
    tokens.to_string().replace(" :: ", "::")
}

/// `Ssd1306Display<{size}>` -> a `syn::Type` whose generic argument is the
/// sentinel path `__espforge_size`, plus the slots it used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeTemplate {
    /// The parsed template.
    pub syntax: RustType,
    /// The placeholder names it used, in order.
    pub slots: Vec<String>,
}

impl TypeTemplate {
    /// Parse a template whose only holes are `{slot}` names.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (substituted, slots) = substitute(text).map_err(|(message, _)| message)?;
        let syntax = RustType::parse(&substituted).map_err(|error| error.to_string())?;
        Ok(Self { syntax, slots })
    }

    /// The concrete type, with every placeholder replaced by its value.
    ///
    /// The schema already checked the placeholder list, so a missing value is
    /// an internal error rather than a diagnostic.
    pub fn fill(&self, types: &BTreeMap<String, RustType>) -> RustType {
        struct Filler<'a> {
            types: &'a BTreeMap<String, RustType>,
        }

        impl VisitMut for Filler<'_> {
            fn visit_type_mut(&mut self, node: &mut Type) {
                if let Type::Path(path) = node
                    && path.qself.is_none()
                    && let Some(slot) = sentinel_slot(&path.path)
                    && let Some(replacement) = self.types.get(&slot)
                {
                    *node = replacement.as_syn().clone();
                    return;
                }
                visit_mut::visit_type_mut(self, node);
            }
        }

        let mut filled = self.syntax.as_syn().clone();
        Filler { types }.visit_type_mut(&mut filled);
        RustType::from_syn(filled)
    }

    /// Whether the template reads `slot`.
    pub fn uses(&self, slot: &str) -> bool {
        self.slots.iter().any(|known| known == slot)
    }
}

/// One mapped attribute value: a parsed type, a parsed expression, or both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedValue {
    /// Present when the value is used in a type slot.
    pub ty: Option<RustType>,
    /// Present when the value is used in a constructor slot.
    pub expr: Option<RustExpr>,
}

impl MappedValue {
    /// Parse one map entry for the roles its recipe uses.
    ///
    /// A value used in a type template must parse as a type; a value used as a
    /// constructor argument must parse as an expression.
    pub fn parse(text: &str, needs_type: bool, needs_expr: bool) -> Result<Self, String> {
        let ty = if needs_type {
            Some(
                RustType::parse(text)
                    .map_err(|error| format!("`{text}` is not a Rust type: {error}"))?,
            )
        } else {
            None
        };
        let expr = if needs_expr {
            Some(
                RustExpr::parse(text)
                    .map_err(|error| format!("`{text}` is not a Rust expression: {error}"))?,
            )
        } else {
            None
        };
        Ok(Self { ty, expr })
    }
}

/// A service config field's expression template.
///
/// The attribute's own name stands for its value: `timeout_ms as u64` becomes
/// `15000u32 as u64`. The template is a parsed expression, so substitution
/// replaces one path node rather than scanning text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceExprTemplate {
    /// The parsed template, with the attribute name as its only slot.
    pub syntax: RustExpr,
    /// The attribute name the template reads.
    pub slot: String,
}

impl ServiceExprTemplate {
    /// Parse `text` as a template whose only slot is `slot`.
    pub fn parse(text: &str, slot: &str) -> syn::Result<Self> {
        Ok(Self {
            syntax: RustExpr::parse(text)?,
            slot: slot.to_string(),
        })
    }

    /// The expression with the attribute's value in place of its name.
    pub fn fill(&self, value: &RustExpr) -> RustExpr {
        struct Filler<'a> {
            slot: &'a str,
            value: &'a Expr,
        }

        impl VisitMut for Filler<'_> {
            fn visit_expr_mut(&mut self, node: &mut Expr) {
                if let Expr::Path(path) = node
                    && path.qself.is_none()
                    && path.path.segments.len() == 1
                    && path.path.segments[0].ident == self.slot
                {
                    *node = self.value.clone();
                    return;
                }
                visit_mut::visit_expr_mut(self, node);
            }
        }

        let mut filled = self.syntax.as_syn().clone();
        Filler {
            slot: &self.slot,
            value: value.as_syn(),
        }
        .visit_expr_mut(&mut filled);
        RustExpr::from_syn(filled)
    }
}

/// `path` with a const generic argument, as a service type template.
pub fn generic(path: &str, argument: Option<&str>) -> String {
    match argument {
        Some(value) => format!("{path}::<{value}>"),
        None => path.to_string(),
    }
}

/// A constructor path with the const argument before its last segment.
pub fn generic_path(path: &str, argument: Option<&str>) -> String {
    let Some(value) = argument else {
        return path.to_string();
    };
    match path.rsplit_once("::") {
        Some((head, last)) => format!("{head}::<{value}>::{last}"),
        None => format!("{path}::<{value}>"),
    }
}

/// The Rust expression an attribute's value is written as.
pub fn literal(value: &str, kind: &crate::AttrKind) -> Result<RustExpr, String> {
    match kind {
        crate::AttrKind::Str => Ok(RustExpr::string(value)),
        crate::AttrKind::U32 => {
            RustExpr::parse(&format!("{value}u32")).map_err(|error| error.to_string())
        }
        _ => RustExpr::parse(value).map_err(|error| error.to_string()),
    }
}

/// The placeholder a `then` step calls the device through.
///
/// Emission splices it for the local the constructor's value was built into;
/// nothing else in the generated code may call a step.
pub const STEP_RECEIVER: &str = "receiver";

/// The same placeholder as the identifier a parsed step carries.
const STEP_RECEIVER_IDENT: &str = "__espforge_receiver";

/// A `then` step as a parsed method call on the device.
///
/// The receiver stays a placeholder: the device does not exist when the
/// manifest is read, and only emission knows the local it became.
pub(crate) fn step_call(text: &str) -> Result<RustExpr, (String, String)> {
    let (substituted, _) = substitute(text)?;
    RustExpr::parse(&format!("{STEP_RECEIVER_IDENT}.{substituted}")).map_err(|error| {
        (
            format!("`{text}` is not a Rust expression"),
            error.to_string(),
        )
    })
}

/// Whether a parsed step's receiver is the device placeholder.
pub(crate) fn is_step_receiver(receiver: &Expr) -> bool {
    matches!(receiver, Expr::Path(path) if path.qself.is_none() && path.path.is_ident(STEP_RECEIVER_IDENT))
}

/// Whether `text` writes the hole `{name}`, outside a string literal.
///
/// A `{` inside a string is text, not a hole: the emitted Rust may legitimately
/// carry braces there.
pub fn uses_placeholder(text: &str, name: &str) -> bool {
    pieces(text, HoleStyle::DRIVER)
        .into_iter()
        .any(|piece| matches!(piece, Piece::Hole(hole) if hole == name))
}

/// The slot name a single-ident sentinel path carries.
fn sentinel_slot(path: &Path) -> Option<String> {
    if path.segments.len() != 1 {
        return None;
    }
    let ident = path.segments.first()?.ident.to_string();
    ident.strip_prefix(SENTINEL).map(str::to_string)
}

/// How the template scanner reads braces and placeholder names.
#[derive(Clone, Copy)]
pub(crate) struct HoleStyle {
    /// Read `{{` and `}}` as literal braces (`peripheral` codegen templates).
    pub allow_escaped_braces: bool,
    /// Allow `:` in a placeholder name (`{pin:sda}`).
    pub allow_colon: bool,
}

impl HoleStyle {
    /// Driver constructor/type templates: `{name}` holes only.
    pub(crate) const DRIVER: Self = Self {
        allow_escaped_braces: false,
        allow_colon: false,
    };

    /// Peripheral codegen templates: `{{`/`}}` literal braces and
    /// `{pin:sda}`-style names.
    pub(crate) const PERIPHERAL: Self = Self {
        allow_escaped_braces: true,
        allow_colon: true,
    };
}

/// One piece of a template, as the scanner reads it.
pub(crate) enum Piece {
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
/// string open. This is the crate's only `{placeholder}` scanner.
pub(crate) fn pieces(text: &str, style: HoleStyle) -> Vec<Piece> {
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
///
/// `{{`/`}}` and colon names are enabled by `style`. A `{` inside a string
/// literal is text, not a hole: the emitted Rust may legitimately carry braces
/// there.
pub(crate) fn substitute_with(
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

/// The first `{name}` a template contains, if any.
pub(crate) fn first_hole(text: &str, style: HoleStyle) -> Option<String> {
    pieces(text, style).into_iter().find_map(|piece| match piece {
        Piece::Hole(name) => Some(name),
        _ => None,
    })
}

/// Every hole a template names, with `{{`/`}}` read as literal braces.
pub(crate) fn hole_names(text: &str, style: HoleStyle) -> Vec<String> {
    let mut holes = Vec::new();
    for piece in pieces(text, style) {
        match piece {
            Piece::Hole(name) | Piece::Unclosed(name) => holes.push(name),
            Piece::Literal(_) | Piece::Unmatched => {}
        }
    }
    holes
}

/// Replace every `{name}` hole with a sentinel identifier, collecting the hole
/// names in order.
///
/// A `{` inside a string literal is text, not a hole: the emitted Rust may
/// legitimately carry braces there.
pub(crate) fn substitute(text: &str) -> Result<(String, Vec<String>), (String, String)> {
    substitute_with(text, HoleStyle::DRIVER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// A template is untrusted text: it comes from a driver manifest. An
        /// unbalanced brace, a `}` on its own or a `"` in the wrong place is an
        /// error with a message, never a panic — and whatever did parse can be
        /// filled.
        #[test]
        fn a_template_is_never_a_panic(text in any::<String>()) {
            match substitute(&text) {
                Ok((substituted, slots)) => {
                    prop_assert!(substituted.len() >= slots.len());
                    if let Ok(template) = TypeTemplate::parse(&text) {
                        prop_assert_eq!(&template.slots, &slots);
                        let _ = template.fill(&BTreeMap::new());
                    }
                }
                Err((message, help)) => {
                    prop_assert!(!message.is_empty());
                    prop_assert!(!help.is_empty());
                }
            }
            for style in [HoleStyle::DRIVER, HoleStyle::PERIPHERAL] {
                match substitute_with(&text, style) {
                    Ok((substituted, slots)) => {
                        prop_assert!(substituted.len() >= slots.len());
                    }
                    Err((message, help)) => {
                        prop_assert!(!message.is_empty());
                        prop_assert!(!help.is_empty());
                    }
                }
                let _ = first_hole(&text, style);
                let _ = hole_names(&text, style);
                let _ = pieces(&text, style);
                let _ = uses_placeholder(&text, "slot");
            }
            let _ = ServiceExprTemplate::parse(&text, "value");
        }
    }

    #[test]
    fn an_escaped_quote_hides_a_brace_in_a_string() {
        let text = "\"a\\\"{slot}\"";
        let (out, slots) = substitute(text).unwrap();
        assert_eq!(out, text);
        assert!(slots.is_empty());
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
}
