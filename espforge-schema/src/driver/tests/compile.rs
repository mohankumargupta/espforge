use super::*;

/// Two constructors of one driver take the same things: a dual-mode
/// manifest whose halves pass different constants is a bug.
#[test]
fn dual_mode_constructors_must_take_the_same_constants() {
    let dual = DRIVER.replace(
        "        runtime \"blocking\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address})\"\n            endpoint \"demo::Endpoint\"\n        }\n",
        "        runtime \"blocking\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address}, 20)\"\n            endpoint \"demo::Endpoint\"\n        }\n        runtime \"async\" {\n            type \"demo::Demo\"\n            constructor \"demo::Demo::new({bus_device}, {address}, 40)\"\n            endpoint \"demo::Endpoint\"\n        }\n",
    );
    let errors = load(&dual).unwrap_err();
    assert!(
        errors.iter().any(|error| error.message
            == "the async constructor of `demo` takes different arguments"),
        "{errors:?}"
    );
}

/// A fixed argument is still Rust: a malformed one is a load error, not a
/// `rustc` error in the generated project.
#[test]
fn a_fixed_argument_must_be_a_rust_expression() {
    let bad = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device}, {address}, 2 +)\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message == "the constructor is not a Rust expression"),
        "{errors:?}"
    );
}

#[test]
fn a_fixed_address_need_not_reach_the_constructor() {
    let fixed = DRIVER
        .replace(
            "bus \"i2c\" { address default=\"0x10\" allowed=\"0x08..=0x77\" }",
            "bus \"i2c\" { address fixed=\"0x10\" }",
        )
        .replace(
            "constructor \"demo::Demo::new({bus_device}, {address})\"",
            "constructor \"demo::Demo::new({bus_device})\"",
        );
    let schema = load(&fixed).expect("a fixed-address driver loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert!(!recipe.args.contains(&crate::CtorArg::Address));
    assert_eq!(recipe.address, AddressNeed::Fixed(0x10));
}

/// A project-chosen address must still reach the constructor.
#[test]
fn an_any_address_must_reach_the_constructor() {
    let bad = DRIVER.replace(
        "constructor \"demo::Demo::new({bus_device}, {address})\"",
        "constructor \"demo::Demo::new({bus_device})\"",
    );
    let errors = load(&bad).unwrap_err();
    assert!(
        errors.iter().any(|error| error.message
            == "`demo` declares an address but its constructor does not take it"),
        "{errors:?}"
    );
}

#[test]
fn fallible_defaults_to_true() {
    let schema = load(DRIVER).expect("the driver loads");
    let recipe = schema
        .element("demo")
        .expect("tag")
        .driver
        .as_ref()
        .unwrap();
    assert!(recipe.fallible);
}

