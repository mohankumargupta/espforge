//! The embedded example catalogue exposed to the command-line layer.

pub use crate::chips::{check_chip, offered_chips};
pub use crate::examples::{
    Category, Example, ExampleFile, ExampleInfo, categories, find, list, resolve_name,
};
