//! The `--format json` shape is pinned by a checked-in schema, not by a
//! snapshot of one project's output.
//!
//! `fixtures/json/schema-1.json` is the contract: it names every key, its type
//! and which keys are required. This test runs the binary and validates the
//! envelope each command produces against the matching `$defs` entry, using a
//! small validator for the subset of JSON Schema the file uses (no crate
//! dependency, so the fixture stays the source of truth rather than one
//! library's idea of it).
//!
//! Adding a key to an envelope therefore fails here until the schema says so;
//! renaming or removing one is a `schema` version bump, not an edit here.

use std::process::{Command, Output};

use serde_json::Value;

fn schema() -> Value {
    serde_json::from_str(include_str!("fixtures/json/schema-1.json"))
        .expect("the checked-in schema parses")
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_espforge"))
        .args(args)
        .output()
        .expect("the espforge binary runs")
}

fn envelope(command: &str, output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "`{command} --format json` wrote non-JSON stdout: {error}\nstdout: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

/// Validate against `#/$defs/<name>` of the checked-in schema.
fn validate_against(name: &str, value: &Value) {
    let root = schema();
    let definition = root["$defs"]
        .get(name)
        .unwrap_or_else(|| panic!("the schema has no `{name}` definition"));
    validate(definition, value, &root, name);
}

fn validate(schema: &Value, value: &Value, root: &Value, path: &str) {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        validate(resolve(root, reference), value, root, path);
        return;
    }

    if let Some(expected) = schema.get("const") {
        assert_eq!(value, expected, "{path}: expected {expected}, got {value}");
    }

    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        assert!(
            allowed.contains(value),
            "{path}: {value} is not one of {allowed:?}"
        );
    }

    if let Some(types) = schema.get("type") {
        assert!(type_matches(types, value), "{path}: {value} is not {types}");
    }

    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required {
                let key = key.as_str().expect("a required key is a string");
                assert!(object.contains_key(key), "{path}: missing `{key}`");
            }
        }
        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            for (key, subschema) in properties {
                if let Some(field) = object.get(key) {
                    validate(subschema, field, root, &format!("{path}.{key}"));
                }
            }
        }
        if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
            let properties = schema.get("properties").and_then(Value::as_object);
            for key in object.keys() {
                let known = properties.is_some_and(|properties| properties.contains_key(key));
                assert!(known, "{path}: unexpected key `{key}`");
            }
        }
    }

    if let Some(items) = schema.get("items") {
        let array = value.as_array().expect("`items` applies to an array");
        for (index, item) in array.iter().enumerate() {
            validate(items, item, root, &format!("{path}[{index}]"));
        }
    }

    if let Some(minimum) = schema.get("minItems").and_then(Value::as_u64) {
        let length = value
            .as_array()
            .expect("`minItems` applies to an array")
            .len() as u64;
        assert!(
            length >= minimum,
            "{path}: {length} items, at least {minimum} needed"
        );
    }

    if let Some(pattern) = schema.get("pattern").and_then(Value::as_str) {
        let text = value.as_str().expect("`pattern` applies to a string");
        assert!(
            matches_pattern(text, pattern),
            "{path}: `{text}` does not match `{pattern}`"
        );
    }
}

fn type_matches(types: &Value, value: &Value) -> bool {
    match types {
        Value::String(name) => matches_type(name, value),
        Value::Array(names) => names
            .iter()
            .any(|name| name.as_str().is_some_and(|name| matches_type(name, value))),
        _ => panic!("a `type` is a string or an array of strings"),
    }
}

fn matches_type(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        other => panic!("the validator does not know `{other}`"),
    }
}

fn matches_pattern(text: &str, pattern: &str) -> bool {
    match pattern {
        "^[0-9a-f]{64}$" => {
            text.len() == 64
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        other => panic!("the validator does not know the pattern `{other}`"),
    }
}

fn resolve<'a>(root: &'a Value, reference: &str) -> &'a Value {
    let name = reference
        .strip_prefix("#/$defs/")
        .unwrap_or_else(|| panic!("the validator only resolves local `$defs`: {reference}"));
    root["$defs"]
        .get(name)
        .unwrap_or_else(|| panic!("no `$defs.{name}`"))
}

#[test]
fn the_schema_names_every_envelope() {
    let root = schema();
    for name in [
        "check",
        "check_failed",
        "gen",
        "build",
        "examples",
        "doctor",
        "failure",
        "cancelled",
    ] {
        assert!(
            root["$defs"].get(name).is_some(),
            "the schema lost `{name}`"
        );
    }
}

#[test]
fn a_passing_check_matches_the_schema() {
    let output = run(&["check", "--example", "blink", "--format", "json"]);
    assert!(output.status.success());
    validate_against("check", &envelope("check", &output));
}

#[test]
fn a_failing_check_matches_the_schema() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("bad.espf");
    std::fs::write(
        &file,
        "# espforge\n  <project name=\"bad\" />\n  <chip type=\"esp99\" />\n  <runtime type=\"blocking\" />\n  <console type=\"uart\" />\n# peripherals\n# devices\n# services\n",
    )
    .expect("write the spec");
    let output = run(&[
        "check",
        file.to_str().expect("utf-8 path"),
        "--format",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    validate_against("check_failed", &envelope("check", &output));
}

#[test]
fn a_usage_failure_matches_the_schema() {
    let output = run(&["check", "--example", "no/such", "--format", "json"]);
    assert_eq!(output.status.code(), Some(1));
    validate_against("failure", &envelope("check", &output));
}

#[test]
fn gen_matches_the_schema() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = dir.path().join("out");
    let output = run(&[
        "gen",
        "--example",
        "blink",
        "--out",
        out.to_str().expect("utf-8 path"),
        "--format",
        "json",
    ]);
    assert!(output.status.success());
    validate_against("gen", &envelope("gen", &output));
}

#[test]
fn examples_matches_the_schema() {
    let output = run(&["examples", "--format", "json"]);
    assert!(output.status.success());
    validate_against("examples", &envelope("examples", &output));
}

#[test]
fn doctor_matches_the_schema() {
    let output = run(&["doctor", "--format", "json"]);
    validate_against("doctor", &envelope("doctor", &output));
}
