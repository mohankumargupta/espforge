use proptest::prelude::*;

use super::*;

proptest! {
    /// A manifest is untrusted text: parsing any `driver` node returns
    /// diagnostics instead of panicking, whatever the template or KDL body.
    #[test]
    fn arbitrary_driver_text_never_panics(text in any::<String>()) {
        let Ok(document) = kdl::KdlDocument::parse_v2(&text) else {
            return Ok(());
        };
        let mut schema = Schema::new();
        let mut errors = Vec::new();
        for node in document.nodes() {
            parse_driver(node, &mut schema, &mut errors);
        }
        prop_assert!(schema.elements.len() <= document.nodes().len());
    }
}
