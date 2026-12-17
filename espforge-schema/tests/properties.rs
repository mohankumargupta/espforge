//! Hostile-input properties for the schema parsers.
//!
//! A catalogue or manifest is user data. Parsing any string must produce a
//! result or diagnostics, never a panic; a successful parse must keep its
//! declared entries unique.

use std::collections::BTreeSet;

use espforge_schema::chips;
use espforge_schema::syntax::{RustExpr, TypeTemplate, uses_placeholder};
use proptest::prelude::*;

proptest! {
    #[test]
    fn arbitrary_chip_catalogue_text_never_panics(text in any::<String>()) {
        match chips::load(&text) {
            Ok(chips) => {
                let names: BTreeSet<&str> = chips.iter().map(|chip| chip.name.as_str()).collect();
                prop_assert_eq!(names.len(), chips.len(), "chip names stay unique");
                for chip in &chips {
                    prop_assert!(chip.pins.pins > 0, "every chip has pins");
                    prop_assert!(!chip.wokwi_board.is_empty());
                }
            }
            Err(errors) => {
                prop_assert!(!errors.is_empty(), "a refusal carries a reason");
                prop_assert!(errors.iter().all(|error| !error.is_empty()));
            }
        }
    }

    #[test]
    fn arbitrary_template_text_never_panics(text in any::<String>()) {
        if let Ok(template) = TypeTemplate::parse(&text) {
            prop_assert!(template.slots.iter().all(|slot| !slot.is_empty()));
        }
        let _ = RustExpr::parse_template(&text);
        let _ = uses_placeholder(&text, "slot");
    }

    #[test]
    fn an_escaped_quote_hides_a_placeholder_in_a_string(body in any::<String>()) {
        // A hole after an escaped quote inside a string is text, not a hole.
        let escaped = body.replace('\\', "\\\\").replace('"', "\\\"");
        let text = format!("\"{escaped}{{slot}}\"");
        prop_assert!(!uses_placeholder(&text, "slot"));
        prop_assert!(RustExpr::parse_template(&text).is_ok());
    }
}
