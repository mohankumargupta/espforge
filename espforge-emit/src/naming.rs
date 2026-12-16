//! Target-language spelling for generated Rust: crate names, identifiers,
//! type names and the reserved helper names.
//!
//! `espforge-ir` carries neutral ids; every Rust spelling lives here.

/// The project name as a valid crate/package identifier.
pub fn crate_name(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        "espforge_project".to_string()
    } else if slug.starts_with(|c: char| c.is_ascii_digit()) {
        format!("p_{slug}")
    } else {
        slug
    }
}

/// A neutral id as a Rust identifier (`red-led` -> `red_led`).
pub fn rust_ident(id: &str) -> String {
    id.replace('-', "_")
}

/// An id as an UpperCamelCase Rust type name (`my-bus` -> `MyBus`).
pub fn type_name(id: &str) -> String {
    pascal_case(&rust_ident(id))
}

/// UpperCamelCase for generated Rust type names.
pub fn pascal_case(text: &str) -> String {
    text.replace('-', "_")
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase()
                }
                None => String::new(),
            }
        })
        .collect()
}

/// The generated factory type name for a device id.
pub fn factory_name(id: &str) -> String {
    format!("{}Factory", type_name(id))
}

/// The generated `Context` reserve type name.
pub fn reserve_type_name(id: &str) -> String {
    format!("Reserved{}", type_name(id))
}

/// Names the generated code reserves: structs, fields and locals.
pub const RESERVED_STRUCTS: &[&str] = &["Context", "Devices", "Services", "Generated", "Reserved"];
