use super::*;

#[test]
fn requires_runtime_checks_the_workspace_version() {
    let passing = DRIVER.replace(
        "summary \"Demo\"",
        "summary \"Demo\"\n    requires_runtime \">=0.9\"",
    );
    load(&passing).expect("the workspace version satisfies the requirement");

    let failing = DRIVER.replace(
        "summary \"Demo\"",
        "summary \"Demo\"\n    requires_runtime \">=9.0.0\"",
    );
    let errors = load(&failing).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("does not satisfy")),
        "{errors:?}"
    );
}

#[test]
fn a_v2_driver_loads_into_the_device_model() {
    let schema = load(DRIVER).expect("the driver loads");
    let element = schema.element("demo").expect("tag");
    assert_eq!(element.section, "devices");
    let recipe = element.driver.as_ref().unwrap();
    assert_eq!(recipe.bus, "i2c");
    assert_eq!(recipe.feature, "demo");
    assert_eq!(recipe.address, AddressNeed::Any);
    assert_eq!(recipe.address_default, Some(0x10));
    assert_eq!(recipe.address_allowed, Some((0x08, 0x77)));
    assert_eq!(recipe.new, "demo::Demo::new");
    let address = element
        .attrs
        .iter()
        .find(|attr| attr.name == "address")
        .unwrap();
    assert!(!address.required);
    assert_eq!(address.default.as_deref(), Some("0x10"));
}

/// A crate that puts its blocking and async APIs behind one feature each
/// says so in the dependency, not in the manifest's prose.
#[test]
fn a_dependency_declares_which_half_each_mode_needs() {
    let text = DRIVER.replace(
        "dependency \"embedded-graphics\" { version \"0.8.1\" }",
        "dependency \"mode-crate\" {\n        version \"1.0.0\"\n        features \"blocking\"\n        \
         async_features \"async\"\n        default_features #false\n        async_default_features \
         #true\n        modes_are_exclusive #true\n    }",
    );
    let schema = load(&text).expect("the dependency loads");
    let dependency = &schema.element("demo").expect("tag").dependencies[0];
    assert_eq!(dependency.features, ["blocking"]);
    assert_eq!(dependency.async_features, ["async"]);
    assert_eq!(dependency.async_default_features, Some(true));
    assert!(!dependency.default_features);
    assert!(dependency.modes_are_exclusive);
}

/// An absent `async_default_features` keeps the blocking value; a crate
/// whose default features stay on in both modes says nothing extra.
#[test]
fn a_dependency_without_per_mode_defaults_inherits_them() {
    let text = DRIVER.replace(
        "dependency \"embedded-graphics\" { version \"0.8.1\" }",
        "dependency \"mode-crate\" { version \"1.0.0\" }",
    );
    let schema = load(&text).expect("the dependency loads");
    let dependency = &schema.element("demo").expect("tag").dependencies[0];
    assert_eq!(dependency.async_default_features, None);
    assert!(dependency.default_features);
    assert!(!dependency.modes_are_exclusive);
}

#[test]
fn a_dependency_must_name_one_source_and_a_git_needs_a_rev() {
    let bad = DRIVER.replace(
        "dependency \"embedded-graphics\" { version \"0.8.1\" }",
        "dependency \"embedded-graphics\" {\n            version \"0.8.1\"\n            path \"../x\"\n            git \"https://x\"\n        }",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error.message.contains("sources")),
        "{errors:?}"
    );
}

#[test]
fn an_interface_name_must_start_with_a_lowercase_letter() {
    let bad = DRIVER.replace(
        "    category \"sensor\"\n",
        "    category \"sensor\"\n    provides \"1net\"\n",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`1net` is not an interface name"),
        "{errors:?}"
    );
}

