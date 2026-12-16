#![cfg_attr(
    not(test),
    deny(
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]
#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_macros))]

//! The element side of the pipeline: the core section reader, the option
//! resolver and the board IR the emitters consume.
//!
//! `core` reads `project`/`chip`/`runtime`/`console`/`options`, `options`
//! resolves the schema's option table, and [`espforge_ir::model::Board`]
//! carries the result with the pins its devices claimed.
//!
//! Every element reads its attributes through [`dynamic_attrs::coerce`].
//!
//! The board types are `espforge-ir`'s: this crate lowers into them and does
//! not re-export them, so a type has one name in the workspace.

pub mod core;
pub mod devices;
pub mod dynamic_attrs;
pub mod element;
pub mod graph;
pub mod lower;
pub mod options;
pub mod peripherals;
pub mod pool;
pub mod registry;
pub mod resource;
pub mod schema;
pub mod seal;
pub mod services;
pub mod validate;

pub use core::{CoreSettings, core_from_section};
pub use element::{
    Element, LowerCx, Lowered, OverlayLowered, PinRefusal, RESERVED_IDENTS, Reported,
};
pub use espforge_schema::{Compat, Kind, OptionDef, Requires, Schema};
pub use lower::lower;
pub use options::{
    Answer, Answers, DerivedInputs, OptionValueState, Origin, Resolved, Why, answers_from_node,
    apply_flag, derived_inputs, resolve, resolve_with,
};
pub use registry::elements;
pub use schema::Session;

mod keywords;
mod wording;

#[cfg(test)]
mod tests {
    use crate::dynamic_attrs::{self, Issue};
    use espf::context::ParsedNode;

    fn node<'a>(section: &str, src: &'a str) -> ParsedNode<'a> {
        espf::parser::parse_espf(src).sections[section][0].clone()
    }

    fn element(tag: &str) -> &'static espforge_schema::Element {
        crate::schema::schema()
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is in the schema"))
    }

    #[test]
    fn a_gpio_node_reads_through_the_schema_coercion() {
        let src = "# peripherals\n  <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n";
        let n = node("peripherals", src);
        let attrs = dynamic_attrs::coerce(element("gpio"), &n).unwrap();
        assert_eq!(attrs.text("id"), Some("gpio18"));
        assert_eq!(attrs.byte("pin"), Some(18));
        assert_eq!(attrs.text("direction"), Some("output"));
    }

    #[test]
    fn a_gpio_without_a_direction_leaves_it_absent() {
        let src = "# peripherals\n  <gpio id=\"gpio18\" pin=\"18\" />\n";
        let n = node("peripherals", src);
        let attrs = dynamic_attrs::coerce(element("gpio"), &n).unwrap();
        assert!(attrs.text("direction").is_none());
    }

    #[test]
    fn a_missing_pin_is_an_issue_not_a_panic() {
        let src = "# peripherals\n  <gpio id=\"gpio18\" />\n";
        let n = node("peripherals", src);
        assert_eq!(
            dynamic_attrs::coerce(element("gpio"), &n).unwrap_err(),
            Issue::Missing { attr: "pin" }
        );
    }

    #[test]
    fn a_bad_direction_reports_the_value_as_written() {
        let src = "# peripherals\n  <gpio id=\"gpio18\" pin=\"18\" direction=\"sideways\" />\n";
        let n = node("peripherals", src);
        assert_eq!(
            dynamic_attrs::coerce(element("gpio"), &n).unwrap_err(),
            Issue::Invalid {
                attr: "direction",
                value: "sideways"
            }
        );
    }

    /// `<led>` is a pin recipe: it reads through the same coercion path every
    /// recipe element uses, so it guards the default.
    #[test]
    fn led_reads_its_reference_and_defaults_active_low_off() {
        let src = "# devices\n  <led id=\"red_led\" gpio=\"$gpio18\" />\n";
        let n = node("devices", src);
        let element = crate::schema::schema()
            .element("led")
            .expect("led is in the schema");
        let values = crate::dynamic_attrs::coerce(element, &n).unwrap();
        assert_eq!(values.spelling("id"), "red_led");
        assert_eq!(
            values.reference("gpio").expect("a gpio reference").name,
            "gpio18"
        );
        assert!(!values.flag("active_low").expect("defaulted active_low"));
        // Defaulted at the node, not at some unrelated offset.
        assert_eq!(values.span("active_low").expect("a span").start, n.offset);
    }

    #[test]
    fn a_led_may_name_its_pin_by_number_instead_of_a_gpio() {
        let src = "# devices\n  <led id=\"red_led\" pin=\"18\" />\n";
        let n = node("devices", src);
        let element = crate::schema::schema()
            .element("led")
            .expect("led is in the schema");
        let values = crate::dynamic_attrs::coerce(element, &n).expect("pin= is enough");
        assert_eq!(values.spelling("pin"), "18");
        assert!(values.reference("gpio").is_none());

        // Neither is a lowering error the recipe reports, not a parse error.
        let src = "# devices\n  <led id=\"red_led\" />\n";
        let n = node("devices", src);
        let values =
            crate::dynamic_attrs::coerce(element, &n).expect("both pin attributes are optional");
        assert_eq!(values.spelling("pin"), "");
        assert!(values.reference("gpio").is_none());
    }
}
