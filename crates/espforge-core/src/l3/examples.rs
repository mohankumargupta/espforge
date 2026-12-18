//! The embedded example catalogue exposed to the command-line layer.

pub use crate::l1::chips::{check_chip, offered_chips};
pub use crate::l1::examples::{
    Category, Example, ExampleFile, ExampleInfo, categories, find, list, resolve_name,
};
