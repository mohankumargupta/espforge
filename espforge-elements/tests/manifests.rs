//! The bundled-manifest corpus: every bundled driver ships as exactly one file
//! named after it, and the fixed-address sensor keeps its address.
//!
//! The v1↔v2 equivalence oracle retired with the v1 parser; the corpus itself
//! and the generated-project tests pin what the manifests lower to.

use espforge_schema::{AddressNeed, DRIVER_MANIFESTS, Schema};

fn load_v2() -> Schema {
    espforge_elements::schema::compose(&[]).expect("the bundled v2 manifests load")
}

#[test]
fn every_bundled_tag_has_exactly_one_file_named_after_it() {
    let v2 = load_v2();
    let stems: Vec<&str> = DRIVER_MANIFESTS
        .iter()
        .map(|(path, _)| {
            std::path::Path::new(path)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a manifest path has a file stem")
        })
        .collect();
    let drivers: Vec<&str> = v2
        .elements
        .iter()
        .filter(|element| element.driver.is_some())
        .map(|element| element.tag.as_str())
        .collect();
    for tag in &drivers {
        assert_eq!(
            stems.iter().filter(|stem| **stem == *tag).count(),
            1,
            "`<{tag}>` has one manifest file"
        );
        let element = v2.element(tag).expect("the element loads");
        assert_eq!(
            element.source.as_deref(),
            Some(format!("bundled espforge-schema/manifests/{tag}.kdl").as_str()),
            "`<{tag}>` records the file it came from"
        );
    }
    assert_eq!(stems.len(), drivers.len(), "no bundled manifest is unused");
}

#[test]
fn a_fixed_address_is_preserved() {
    let v2 = load_v2();
    let recipe = v2.element("scd4x").unwrap().driver.as_ref().unwrap();
    assert_eq!(recipe.address, AddressNeed::Fixed(0x62));
}
