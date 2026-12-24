//! Core compiler stages for espforge.
//!
//! The stages live as modules in one crate: [`parse`], [`resolve`], and
//! [`emit`].

pub mod diagnostic;
pub mod emit;
pub mod parse;
pub mod resolve;
mod source;
