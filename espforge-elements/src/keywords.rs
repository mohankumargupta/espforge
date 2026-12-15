//! The Rust keyword test, without a parser dependency.
//!
//! `build.rs` already carries this list to name a generated field that would
//! collide with a keyword. Lowering needs the same answer for an element id,
//! and a whole `syn` parse for one question is not worth the dependency.

/// Whether `name` cannot be a Rust identifier because it is a keyword.
///
/// The list is the one `build.rs::is_keyword` holds, plus the Rust 2024
/// additions (`gen`). `Self` is a keyword with a capital, and `_` is not an
/// identifier at all; the `syn` parse this replaced refused both.
pub fn is_rust_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "try"
            | "union"
            | "gen"
            | "Self"
            | "_"
    )
}

#[cfg(test)]
mod tests {
    use super::is_rust_keyword;

    #[test]
    fn the_2024_additions_are_keywords() {
        assert!(is_rust_keyword("gen"));
        assert!(is_rust_keyword("async"));
        assert!(is_rust_keyword("try"));
    }

    #[test]
    fn the_capitalised_keyword_and_the_placeholder_are_refused() {
        assert!(is_rust_keyword("Self"));
        assert!(is_rust_keyword("_"));
    }

    #[test]
    fn ordinary_ids_are_not() {
        for name in ["led", "gpio18", "red_led", "Self_", "generated"] {
            assert!(!is_rust_keyword(name), "{name}");
        }
    }
}
