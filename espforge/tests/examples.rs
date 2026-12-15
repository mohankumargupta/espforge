//! Every bundled example is a project `espforge check` accepts.
//!
//! `project::check` is the whole pipeline minus the write: spec, sections,
//! lowering, app logic, and the overlay placeholders a generation renders. A
//! `diagram.json` token that does not resolve therefore fails here, not on the
//! first build of that example. The retired-term scan keeps the examples from
//! teaching syntax the parser no longer accepts.

use std::path::Path;

/// Syntax that was removed and must not come back through the examples.
const RETIRED: [&str; 4] = [
    "# components",
    "component!",
    "async_device!",
    "espforge examples get",
];

#[test]
fn every_example_passes_check() {
    for info in espforge_examples::list() {
        let source = espforge_core::source::resolve_source(None, Some(&info.key), Path::new("."))
            .unwrap_or_else(|error| panic!("{}: {error}", info.key));
        espforge_core::project::check(&source, &espforge_core::answers::Overrides::default())
            .unwrap_or_else(|error| panic!("{}: {error:?}", info.key));
    }
}

#[test]
fn no_example_uses_a_retired_term() {
    for info in espforge_examples::list() {
        let example = espforge_examples::find(&info.key).expect("a listed example resolves");
        for file in &example.files {
            let Ok(text) = std::str::from_utf8(file.contents) else {
                continue;
            };
            for term in RETIRED {
                assert!(
                    !text.contains(term),
                    "{}: `{}` still uses `{term}`",
                    info.key,
                    file.path
                );
            }
        }
    }
}
