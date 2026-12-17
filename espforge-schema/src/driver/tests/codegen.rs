use super::*;

#[test]
fn a_malformed_type_fails_at_load() {
    let bad = DRIVER.replace("type \"demo::Demo\"", "type \"demo::Demo<\"");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("not a Rust type")),
        "{errors:?}"
    );
}

/// The endpoint is the type the bus helper already returns, so a generic
/// type is the normal shape and must reach the recipe verbatim.
#[test]
fn an_endpoint_may_be_a_generic_type() {
    let generic = DRIVER.replace(
        "endpoint \"demo::Endpoint\"",
        "endpoint \"CriticalSectionDevice<'static, I2c<'static, Blocking>>\"",
    );
    let schema = load(&generic).expect("a generic endpoint loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(
        recipe.endpoint.as_deref(),
        Some("CriticalSectionDevice<'static, I2c<'static, Blocking>>")
    );
}

#[test]
fn an_endpoint_that_is_not_a_type_is_refused() {
    let bad = DRIVER.replace("endpoint \"demo::Endpoint\"", "endpoint \"0x44\"");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`endpoint` is not a Rust type"),
        "{errors:?}"
    );
}

/// An endpoint is a type, not a template: `{bus}` has nothing to fill it.
#[test]
fn an_endpoint_takes_no_placeholder() {
    let bad = DRIVER.replace(
        "endpoint \"demo::Endpoint\"",
        "endpoint \"Endpoint<{bus}>\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`endpoint` takes no `{placeholder}`"),
        "{errors:?}"
    );
    assert!(
        !errors
            .iter()
            .any(|error| error.message.contains("not a Rust type")),
        "the placeholder is reported as such, not as a `syn` failure: {errors:?}"
    );
}

/// `map "address"` turns every address the driver allows into the crate's
/// own value, so a `SlaveAddr` newtype still comes from the manifest.
#[test]
fn a_mapped_address_loads() {
    let mapped = DRIVER
        .replace(
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x08..=0x77\" }",
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x10..=0x11\" }",
        )
        .replace(
            "        feature \"demo\"\n",
            "        feature \"demo\"\n        map \"address\" {\n            \"0x10\" { expr \"demo::Address::First\" }\n            \"0x11\" { expr \"demo::Address::Second\" }\n        }\n",
        );
    let schema = load(&mapped).expect("a mapped address loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(
        recipe.address_map,
        Some(vec![
            (0x10, "demo::Address::First".to_string()),
            (0x11, "demo::Address::Second".to_string()),
        ])
    );
}

/// The map must cover exactly what the bus allows, or lowering could meet
/// an address it has no value for.
#[test]
fn a_mapped_address_needs_a_complete_range() {
    let bad = DRIVER
        .replace(
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x08..=0x77\" }",
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x10..=0x11\" }",
        )
        .replace(
            "        feature \"demo\"\n",
            "        feature \"demo\"\n        map \"address\" { \"0x10\" { expr \"demo::Address::First\" } }\n",
        );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`map \"address\"` has no entry for `0x11`"),
        "{errors:?}"
    );
}

/// Without an allowed range the address set is all of `0x08..=0x77`, so a
/// map would silently cover nothing.
#[test]
fn a_mapped_address_needs_a_finite_range() {
    let bad = DRIVER
        .replace(
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x08..=0x77\" }",
            "bus \"i2c\" { address default=\"0x10\" }",
        )
        .replace(
            "        feature \"demo\"\n",
            "        feature \"demo\"\n        map \"address\" { \"0x10\" { expr \"demo::Address::First\" } }\n",
        );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`map \"address\"` in `demo` has no address range"),
        "{errors:?}"
    );
}

/// A map nothing reads is a mistake, even on a part at a fixed address.
#[test]
fn a_mapped_address_must_reach_the_constructor() {
    let bad = DRIVER
        .replace(
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x08..=0x77\" }",
            "bus \"i2c\" { address fixed=\"0x10\" }",
        )
        .replace(
            "constructor \"demo::Demo::new({bus_device}, {address})\"",
            "constructor \"demo::Demo::new({bus_device})\"",
        )
        .replace(
            "        feature \"demo\"\n",
            "        feature \"demo\"\n        map \"address\" { \"0x10\" { expr \"demo::Address::First\" } }\n",
        );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`map \"address\"` in `demo` is not used"),
        "{errors:?}"
    );
}

/// A constructor plus the calls the device needs after it: the manifest
/// names the order of calls, and nothing else.
#[test]
fn a_then_step_runs_after_the_constructor() {
    let text = DRIVER.replace(
        "            endpoint \"demo::Endpoint\"\n",
        "            endpoint \"demo::Endpoint\"\n            then { call \"set_address({address})\" }\n",
    );
    let schema = load(&text).expect("a step loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.steps.len(), 1);
    assert_eq!(recipe.steps[0].text, "set_address({address})");
    assert!(!recipe.steps[0].awaits, "a blocking step is a plain call");
    assert!(
        !recipe.steps[0].rebind,
        "a step keeps the device unless it says otherwise"
    );
    assert!(recipe.steps[0].fallible, "a step maps its error by default");
    let call = recipe.steps[0].call().expect("a parsed call");
    assert!(call.text().contains("__espforge_receiver"), "{call:?}");
    assert!(call.text().contains("__espforge_address"), "{call:?}");
    assert!(recipe.async_mode.steps.is_empty());
}

/// A step says how its result is used: `rebind #true` keeps the value a
/// typestate `init(self)` returned, and `fallible #false` names a setup
/// call that cannot fail.
#[test]
fn a_then_step_says_whether_it_rebinds_and_is_fallible() {
    let text = DRIVER.replace(
        "            endpoint \"demo::Endpoint\"\n",
        "            endpoint \"demo::Endpoint\"\n            then {\n                call \"init()\"\n                rebind #true\n                fallible #false\n            }\n",
    );
    let schema = load(&text).expect("a step loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.steps.len(), 1);
    assert!(recipe.steps[0].rebind);
    assert!(!recipe.steps[0].fallible);
}

/// A step reads only what the constructor already takes: a value it cannot
/// reach is a manifest error, not a `rustc` one.
#[test]
fn a_then_step_names_only_constructor_values() {
    let bad = DRIVER.replace(
        "            endpoint \"demo::Endpoint\"\n",
        "            endpoint \"demo::Endpoint\"\n            then { call \"init({init})\" }\n",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message
                == "`{init}` in a `then` step is not a constructor argument"),
        "{errors:?}"
    );
}

/// A step takes no receiver text: the generated code calls it on the value
/// it just built, which is what keeps a manifest from reaching elsewhere.
#[test]
fn a_then_step_takes_no_receiver() {
    let bad = DRIVER.replace(
        "            endpoint \"demo::Endpoint\"\n",
        "            endpoint \"demo::Endpoint\"\n            then { call \"self.init()\" }\n",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "a `then` step takes no receiver"),
            "{errors:?}"
    );
}

/// `awaits` is the async runtime's: a blocking step is a plain call.
#[test]
fn awaits_belongs_to_the_async_runtime() {
    let bad = DRIVER.replace(
        "            endpoint \"demo::Endpoint\"\n",
        "            endpoint \"demo::Endpoint\"\n            then {\n                call \"init()\"\n                awaits #true\n            }\n",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`awaits` belongs to the async runtime"),
        "{errors:?}"
    );
}

/// Steps are per runtime: the async half may call a synchronous `init`
/// even though its constructor is awaited.
#[test]
fn an_async_step_says_when_it_is_not_awaited() {
    let dual = DRIVER.replace(
        "        runtime \"blocking\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address})\"\n            endpoint \"demo::Endpoint\"\n        }\n",
        "        runtime \"blocking\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address})\"\n            endpoint \"demo::Endpoint\"\n        }\n        runtime \"async\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address})\"\n            endpoint \"demo::Endpoint\"\n            then {\n                call \"init()\"\n                awaits #false\n            }\n        }\n",
    );
    let schema = load(&dual).expect("a dual-mode driver loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert!(recipe.steps.is_empty());
    assert_eq!(recipe.async_mode.steps.len(), 1);
    assert!(!recipe.async_mode.steps[0].awaits);
}

