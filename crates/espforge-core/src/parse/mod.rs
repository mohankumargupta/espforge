//! Stage 1 of the espforge compiler frontend.
//!
//! This module parses `.espf.txt` source text into an untyped [`RawProject`].
//! It is purely syntactic: attribute order, duplicate keys, and raw string
//! values are preserved for later stages.

mod ast;
mod diagnostic;
mod parser;

pub use ast::{AttrOperator, RawAttribute, RawElement, RawProject, RawSection, SectionKind, Span};
pub use diagnostic::{Diagnostic, render_plain, render_plain_with_path};
pub use parser::parse;
