
use proptest::prelude::*;

use super::*;

proptest! {
    /// Arbitrary catalogue text is untrusted input: parsing a `peripheral`
    /// node never panics, whether or not the node is structurally valid.
    #[test]
    fn arbitrary_peripheral_text_never_panics(text in any::<String>()) {
        let Ok(document) = kdl::KdlDocument::parse_v2(&text) else {
            return Ok(());
        };
        let mut schema = Schema::new();
        let mut errors = Vec::new();
        for node in document.nodes() {
            parse_peripheral(node, &mut schema, &mut errors);
        }
        prop_assert!(schema.peripherals.len() <= document.nodes().len());
    }
}
