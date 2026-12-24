#![expect(clippy::expect_used, reason = "integration test harness")]

use espforge_core::diagnostic::render_plain;
use espforge_core::parse::parse;

fn render_broken(source: &str) -> String {
    let diagnostics = parse(source).expect_err("source must fail");
    render_plain(source, &diagnostics)
}

#[test]
fn snapshot_e0101_single_line() {
    let source = "# espforge\n# peripherals\n# devices\n  <led gpio=\"gpio6\" >\n# services\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0101_multiline_tag() {
    let source = "# espforge\n# peripherals\n# devices\n  <gpio\n    name=\"led\"\n    gpio = gpio2\n  />\n# services\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0102_before_section() {
    let source = "  <led />\n# espforge\n# peripherals\n# devices\n# services\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0103_duplicate_section() {
    let source = "# espforge\n# espforge\n# peripherals\n# devices\n# services\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0104_missing_section() {
    let source = "# espforge\n# peripherals\n# devices\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0105_unknown_section() {
    let source = "# espforge\n# peripherals\n# devices\n# services\n# components\n";
    insta::assert_snapshot!(render_broken(source));
}

#[test]
fn snapshot_e0106_unclosed_block() {
    let source = "====\nbody\n# espforge\n# peripherals\n# devices\n# services\n";
    insta::assert_snapshot!(render_broken(source));
}
