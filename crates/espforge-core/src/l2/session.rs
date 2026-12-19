//! One lowering run's schema: the baked catalogue plus project-local drivers.

use std::borrow::Cow;

use crate::l1::catalogue;
use crate::l1::schema::{Element, Schema, extend_composed};

/// The schema a lowering run uses.
///
/// The common case borrows the baked schema; a project that adds its own
/// driver manifests owns a composed copy. Nothing is installed in a process
/// global, so two runs cannot see each other's drivers.
pub struct Session {
    schema: Cow<'static, Schema>,
}

impl Session {
    /// The baked schema, with no project-local drivers.
    pub fn bundled() -> Self {
        Self {
            schema: Cow::Borrowed(catalogue::schema()),
        }
    }

    /// The baked schema with `extra` sources composed after it.
    pub fn compose(extra: &[(String, String)]) -> Result<Self, Vec<crate::l1::error::SchemaError>> {
        if extra.is_empty() {
            return Ok(Self::bundled());
        }
        let schema = extend_composed(catalogue::schema(), extra)?;
        Ok(Self {
            schema: Cow::Owned(schema),
        })
    }

    /// The schema this run lowers against.
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The element for `tag`, when the schema declares one.
    pub fn element(&self, tag: &str) -> Option<&Element> {
        self.schema.element(tag)
    }

    /// Whether `tag` has a lowering implementation in the schema.
    pub fn has_implementation(&self, tag: &str) -> bool {
        let Some(element) = self.schema.element(tag) else {
            return false;
        };
        if element.section == "espforge" {
            return false;
        }
        matches!(
            tag,
            "gpio" | "uart" | "adc" | "wifi" | "reserve" | "wifi_station"
        ) || element.recipe.is_some()
            && matches!(element.section.as_str(), "peripherals" | "devices")
            || element.driver.is_some()
            || element.service_recipe.is_some()
            || element.peripheral.is_some()
    }

    /// The tags that can appear in `section`, in schema order.
    pub fn known_tags(&self, section: &str) -> Vec<String> {
        self.schema
            .elements_in(section)
            .filter(|element| self.has_implementation(&element.tag))
            .map(|element| element.tag.clone())
            .collect()
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::bundled()
    }
}
