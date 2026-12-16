//! Hostile-input properties for the schema parsers.
//!
//! A catalogue or manifest is user data. Parsing any string must produce a
//! result or diagnostics, never a panic; a successful parse must keep its
//! declared entries unique.

use std::collections::BTreeSet;

use espforge_schema::chips;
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
}
