//! Embedded examples: the catalog, lookup and project spec projection.

use crate::catalogue::CATEGORIES_STATIC;

pub use crate::chips::{check_chip, offered_chips};

/// A file inside an example, with its path relative to the example directory.
#[derive(Debug, Clone, Copy)]
pub struct ExampleFile {
    pub path: &'static str,
    pub contents: &'static [u8],
}

/// A top-level example category, e.g. `01.Basics`.
#[derive(Debug, Clone, Copy)]
pub struct Category {
    pub name: &'static str,
    pub examples: &'static [Example],
}

/// A single example (a directory containing `example.espf.txt`).
#[derive(Debug, Clone, Copy)]
pub struct Example {
    pub name: &'static str,
    pub title: Option<&'static str>,
    pub chips: &'static [&'static str],
    pub runtimes: &'static [&'static str],
    pub content: &'static str,
    pub files: &'static [ExampleFile],
}

/// One row of [`list`]: an example with the category it lives in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExampleInfo {
    pub key: String,
    pub category: String,
    pub name: String,
    pub title: Option<String>,
}

fn catalog() -> &'static [Category] {
    CATEGORIES_STATIC
}

/// All categories that contain at least one example, sorted by name.
pub fn categories() -> &'static [Category] {
    catalog()
}

/// Find an example by `category/name`.
pub fn find(example_path: &str) -> Option<&'static Example> {
    let (category_name, example_name) = example_path.split_once('/')?;
    let category = categories().iter().find(|c| c.name == category_name)?;
    category.examples.iter().find(|e| e.name == example_name)
}

/// The whole catalog, category by category and each category by name.
pub fn list() -> Vec<ExampleInfo> {
    categories()
        .iter()
        .flat_map(|category| {
            category.examples.iter().map(move |example| ExampleInfo {
                key: format!("{}/{}", category.name, example.name),
                category: category.name.to_string(),
                name: example.name.to_string(),
                title: example.title.map(str::to_string),
            })
        })
        .collect()
}

/// Resolve user input to the category and example it names.
pub fn resolve_name(input: &str) -> Result<(&'static str, &'static Example), String> {
    resolve_in(categories(), input)
}

fn resolve_in<'a>(catalog: &'a [Category], input: &str) -> Result<(&'a str, &'a Example), String> {
    if let Some((category_name, example_name)) = input.split_once('/') {
        return match catalog.iter().find(|c| c.name == category_name) {
            Some(category) => category
                .examples
                .iter()
                .find(|example| example.name == example_name)
                .map(|example| (category.name, example))
                .ok_or_else(|| not_found(catalog, input)),
            None => Err(not_found(catalog, input)),
        };
    }

    let matches: Vec<(&str, &Example)> = catalog
        .iter()
        .flat_map(|category| {
            category
                .examples
                .iter()
                .map(move |example| (category.name, example))
        })
        .filter(|(_, example)| example.name == input)
        .collect();

    match matches.len() {
        1 => Ok(matches[0]),
        0 => Err(not_found(catalog, input)),
        _ => {
            let keys: Vec<String> = matches
                .iter()
                .map(|(category, example)| format!("{category}/{}", example.name))
                .collect();
            let list = keys
                .iter()
                .map(|key| format!("  - {key}"))
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!(
                "'{input}' matches more than one example:\n{list}\n   Use the full name, e.g. `--example {}`.",
                keys[0]
            ))
        }
    }
}

fn not_found(catalog: &[Category], input: &str) -> String {
    let hint = suggestion(catalog, input)
        .map(|key| format!(" Did you mean `{key}`?"))
        .unwrap_or_default();
    format!("no example named '{input}'.{hint}\n   Run `espforge examples` to see all examples.")
}

fn suggestion(catalog: &[Category], input: &str) -> Option<String> {
    let limit = 2.max(input.len() / 3);
    catalog
        .iter()
        .flat_map(|category| {
            category
                .examples
                .iter()
                .map(move |example| (category, example))
        })
        .map(|(category, example)| {
            (
                edit_distance(input, example.name),
                format!("{}/{}", category.name, example.name),
            )
        })
        .filter(|(distance, _)| *distance <= limit)
        .min()
        .map(|(_, key)| key)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The spec a scaffolded project starts from.
pub fn project_spec(example: &Example) -> String {
    super::examples_scan::project_spec_from(example.content)
}
