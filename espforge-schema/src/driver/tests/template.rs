use super::super::template::first_placeholder;
use super::*;

#[test]
fn an_infallible_constructor_is_not_mapped() {
    let infallible = DRIVER.replace("        feature \"demo\"\n", "        fallible #false\n");
    let schema = load(&infallible).expect("an infallible constructor loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert!(!recipe.fallible);
    assert_eq!(recipe.feature, "");
}

/// Only a crate the manifest names can return the device directly: the
/// bundled API returns `DeviceErrorKind`.
#[test]
fn an_infallible_bundled_driver_is_refused() {
    let bad = DRIVER.replace(
        "        feature \"demo\"\n",
        "        feature \"demo\"\n        fallible #false\n",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error.message
            == "`fallible #false` needs a crate that returns the device directly"),
        "{errors:?}"
    );
}

/// A part at one `fixed` address may hard-code it in the crate: the
/// manifest leaves `{address}` out and emission passes none.
/// A constructor argument the manifest already knows is a fixed
/// expression: it is not a slot, and it keeps the place it was written in.
#[test]
fn a_fixed_argument_keeps_its_place() {
    let fixed = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, {address}, demo::Config::default(), 20)\"",
    );
    let schema = load(&fixed).expect("fixed arguments load");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.args[0], crate::CtorArg::Bus);
    assert_eq!(recipe.args[1], crate::CtorArg::Address);
    assert_eq!(recipe.args.len(), 4);
    let text = |arg: &crate::CtorArg| match arg {
        crate::CtorArg::Fixed { text, .. } => text.clone(),
        other => panic!("a fixed argument, not {other:?}"),
    };
    assert!(text(&recipe.args[2]).contains("Config"));
    assert_eq!(text(&recipe.args[3]), "20");
}

/// A driver that takes a wrapper around the bus is still manifest-only: the
/// bus and the address may sit inside the first argument.
#[test]
fn a_wrapper_argument_takes_the_bus_and_the_address() {
    let wrapped = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new(expander::Expander::new({bus_device}, {address}), 20)\"",
    );
    let schema = load(&wrapped).expect("a wrapped constructor loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.new, "demo::Demo::new");
    assert_eq!(recipe.args.len(), 2);
    let text = |arg: &crate::CtorArg| match arg {
        crate::CtorArg::Fixed { text, .. } => text.clone(),
        other => panic!("a fixed argument, not {other:?}"),
    };
    let expander = text(&recipe.args[0]);
    assert!(expander.contains("{bus_device}"), "{expander}");
    assert!(expander.contains("{address}"), "{expander}");
    assert_eq!(text(&recipe.args[1]), "20");
}

/// Every other slot is a whole argument: a probe line is claimed on its own
/// and a mapped value is resolved by the position it sits in.
#[test]
fn a_slot_must_be_an_argument_of_its_own() {
    let bad = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, demo::wrap({init}))\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "`{init}` must be an argument of its own"),
        "{errors:?}"
    );
}

/// An address wrapper is an argument of its own: a crate that takes
/// `I2cAddr` needs no glue crate either.
#[test]
fn an_address_wrapper_sits_after_the_bus() {
    let wrapped = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, demo::Address::from({address}), 20)\"",
    );
    let schema = load(&wrapped).expect("an address wrapper loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.new, "demo::Demo::new");
    assert_eq!(recipe.args[0], crate::CtorArg::Bus);
    assert_eq!(recipe.args.len(), 3);
    let text = |arg: &crate::CtorArg| match arg {
        crate::CtorArg::Fixed { text, .. } => text.clone(),
        other => panic!("a fixed argument, not {other:?}"),
    };
    let wrapper = text(&recipe.args[1]);
    assert!(wrapper.contains("Address"), "{wrapper}");
    assert!(wrapper.contains("{address}"), "{wrapper}");
    assert_eq!(text(&recipe.args[2]), "20");
}

/// A wrapper may follow another argument: the crate decides where its
/// address type goes, not the manifest.
#[test]
fn an_address_wrapper_may_follow_another_argument() {
    let wrapped = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, 20, demo::Address::from({address}))\"",
    );
    let schema = load(&wrapped).expect("an out-of-order wrapper loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(recipe.args[0], crate::CtorArg::Bus);
    assert_eq!(recipe.args.len(), 3);
    let text = |arg: &crate::CtorArg| match arg {
        crate::CtorArg::Fixed { text, .. } => text.clone(),
        other => panic!("a fixed argument, not {other:?}"),
    };
    assert_eq!(text(&recipe.args[1]), "20");
    assert!(text(&recipe.args[2]).contains("Address"));
}

/// A crate that takes the bus after another argument (`Sen6x::new(&mut
/// timer, i2c)`) loads with the endpoint where the manifest put it.
#[test]
fn a_bus_may_come_after_another_argument() {
    let reordered = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new(demo::Config::default(), {bus_device}, {address})\"",
    );
    let schema = load(&reordered).expect("a reordered constructor loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert!(
        matches!(&recipe.args[0], crate::CtorArg::Fixed { text, .. } if text.contains("Config"))
    );
    assert_eq!(recipe.args[1], crate::CtorArg::Bus);
    assert_eq!(recipe.args[2], crate::CtorArg::Address);
}

/// The bus still has to reach the constructor, and only once.
#[test]
fn a_bus_device_must_take_the_bus_once() {
    let missing = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({address})\"",
    );
    let errors = load(&missing).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("does not take the bus")),
        "{errors:?}"
    );

    let twice = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, {bus_device}, {address})\"",
    );
    let errors = load(&twice).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "the constructor takes the bus twice"),
        "{errors:?}"
    );
}

#[test]
fn an_unknown_placeholder_fails_at_load() {
    let bad = DRIVER.replace("{address}", "{nope}");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error.message.contains("{nope}")),
        "{errors:?}"
    );
}

#[test]
fn a_placeholder_in_a_string_literal_is_refused() {
    let bad = DRIVER.replace("type \"demo::Demo\"", "type \"demo::Demo<{size}>\"");
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("not available")),
        "{errors:?}"
    );
}

#[test]
fn an_escaped_quote_keeps_a_hole_in_a_string() {
    let text = r#""a\"{slot}""#;
    assert_eq!(first_placeholder(text), None);
    assert_eq!(
        crate::syntax::substitute(text).unwrap().1,
        Vec::<String>::new()
    );
}

