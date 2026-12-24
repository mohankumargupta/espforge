#![expect(clippy::str_to_string, clippy::string_slice, reason = "test fixtures")]

use espforge_core::parse::parse;

fn valid_with(body: &str) -> String {
    format!("# espforge\n# peripherals\n# devices\n{body}# services\n")
}

#[test]
fn accepts_documented_grammar() {
    let accepted = [
        "# espforge\n# peripherals\n# devices\n# services".to_string(),
        "#espforge\n#   peripherals\n# devices\n#services\n".to_string(),
        "  # espforge\n\t# peripherals\n# devices\n  # services\n".to_string(),
        "==== TITLE ====\nbody\n\nmore\n====\n# espforge\n# peripherals\n# devices\n# services\n"
            .to_string(),
        "====\nbody\n=\n# espforge\n# peripherals\n# devices\n# services\n".to_string(),
        valid_with("  <led/>\n"),
        valid_with("  <led id=\"café\" note=\"'single'\" path=\"a//b#c>d=e\" /> // trailing\n"),
        valid_with("  <gpio\n      id=\"gpio2\" direction=\"output\" />\n"),
        valid_with("  <0 x=\"1\" />\n"),
        valid_with("  <led gpio=\"gpio2\" />\n").replace('\n', "\r\n"),
    ];

    for source in accepted {
        assert!(parse(&source).is_ok(), "must accept: {source:?}");
    }
}

#[test]
fn rejects_with_expected_diagnostic_code() {
    let cases: &[(&str, &str)] = &[
        (
            "  <led />\n# espforge\n# peripherals\n# devices\n# services\n",
            "E0102",
        ),
        (
            "# espforge\n# espforge\n# peripherals\n# devices\n# services\n",
            "E0103",
        ),
        ("# espforge\n# peripherals\n# devices\n", "E0104"),
        (
            "# espforge\n# peripherals\n# devices\n# services\n# components\n",
            "E0105",
        ),
        (
            "====\nbody\n# espforge\n# peripherals\n# devices\n# services\n",
            "E0106",
        ),
        (
            "===\nnote\n  ===\n# espforge\n# peripherals\n# devices\n# services\n",
            "E0106",
        ),
    ];

    for (source, want) in cases {
        let diagnostics = parse(source).expect_err("must reject");
        assert_eq!(diagnostics[0].code.as_str(), *want, "source: {source:?}");
    }
}

#[test]
fn rejects_malformed_lines_with_e0101() {
    let cases = [
        valid_with("  // standalone comment\n"),
        valid_with("  <led gpio = \"gpio2\" />\n"),
        valid_with("  <led note=\"a\\\"b\" />\n"),
        valid_with("  <led namé=\"x\" />\n"),
        "# espforge\n# peripherals\n# devices\n# services // comment\n".to_string(),
        valid_with("  <led gpio=\"gpio2\"\n"),
    ];

    for source in cases {
        let diagnostics = parse(&source).expect_err("must reject");
        assert_eq!(diagnostics[0].code.as_str(), "E0101", "source: {source:?}");
    }
}

#[test]
fn unclosed_comment_block_points_at_opening_line() {
    let source = "====\nbody\n# espforge\n# peripherals\n# devices\n# services\n";
    let diagnostics = parse(source).expect_err("must reject");
    assert_eq!(diagnostics[0].code.as_str(), "E0106");
    assert_eq!(&source[diagnostics[0].span.clone()], "====");

    let indented = "===\nnote\n  ===\n# espforge\n# peripherals\n# devices\n# services\n";
    let diagnostics = parse(indented).expect_err("must reject");
    assert_eq!(diagnostics[0].code.as_str(), "E0106");
    assert_eq!(&indented[diagnostics[0].span.clone()], "===");
}

#[test]
fn multiline_tag_error_points_at_failing_line() {
    let source = valid_with("  <gpio\n    name=\"led\"\n    gpio = gpio2\n  />\n");
    let diagnostics = parse(&source).expect_err("must reject");
    assert_eq!(diagnostics[0].code.as_str(), "E0101");
    assert_eq!(&source[diagnostics[0].span.clone()], "    gpio = gpio2");
}

#[test]
fn missing_close_points_at_tag_start() {
    let source = valid_with("  <led gpio=\"gpio2\"\n");
    let diagnostics = parse(&source).expect_err("must reject");
    assert_eq!(diagnostics[0].code.as_str(), "E0101");
    assert_eq!(&source[diagnostics[0].span.clone()], "  <led gpio=\"gpio2\"");
}
