//! CLI transcript checks: the user-facing text, exit codes and stream split.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_espforge"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("ESPFORGE_NO_PROMPT", "1")
        .output()
        .expect("the espforge binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn version_is_the_workspace_version() {
    let output = run(&["--version"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), "espforge 0.9.10\n");
    assert!(stderr(&output).is_empty());
}

#[test]
fn no_command_prints_help_and_exits_zero() {
    let output = run(&[]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.starts_with("ESPF runtime pipeline tool\n"), "{text}");
    assert!(text.contains("Usage: espforge [COMMAND]"), "{text}");
    for command in [
        "examples", "new", "check", "gen", "build", "driver", "doctor",
    ] {
        assert!(text.contains(&format!("  {command}")), "{text}");
    }
    assert!(stderr(&output).is_empty());
}

#[test]
fn help_and_version_are_consistent() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    let text = stdout(&help);
    assert!(text.contains("-h, --help"), "{text}");
    assert!(text.contains("-V, --version"), "{text}");
}

#[test]
fn examples_list_prints_short_names_only() {
    let output = run(&["examples", "--list"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert_eq!(text.lines().next(), Some("blink"));
    assert!(!text.contains('/'), "{text}");
}

#[test]
fn human_check_and_gen_report_their_lines() {
    let check = run(&["check", "--example", "blink"]);
    assert!(check.status.success(), "{}", stderr(&check));
    assert_eq!(
        stdout(&check),
        "check: 'blink' is valid; `espforge build` verifies the generated project\n"
    );

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let generated = run(&[
        "gen",
        "--example",
        "01.Basics/helloworld",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(generated.status.success(), "{}", stderr(&generated));
    assert_eq!(
        stdout(&generated),
        format!(
            "gen: wrote 'hello_world' to {}\n  next: espforge build\n",
            out.display()
        )
    );
}

#[test]
fn driver_list_reports_an_empty_lock() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_espforge"))
        .args(["driver", "list"])
        .current_dir(dir.path())
        .output()
        .expect("the espforge binary runs");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "no drivers recorded in ./.espforge/drivers.lock\n"
    );
}

#[test]
fn usage_errors_exit_two_with_clap_text() {
    let conflict = run(&["check", "file.espf", "--example", "blink"]);
    assert_eq!(conflict.status.code(), Some(2));
    let text = stderr(&conflict);
    assert!(text.contains("cannot be used with"), "{text}");
    assert!(text.contains("Usage:"), "{text}");
    assert!(stdout(&conflict).is_empty());

    let partial = run(&["new", "--example", "blink"]);
    assert_eq!(partial.status.code(), Some(2));
    let text = stderr(&partial);
    assert!(text.contains("required arguments"), "{text}");
    assert!(text.contains("--dir <DIR>"), "{text}");
}

#[test]
fn missing_example_is_a_user_error_in_json() {
    let output = run(&["check", "--example", "no/such", "--format", "json"]);
    assert_eq!(output.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON envelope");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "check");
    assert_eq!(value["ok"], false);
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("no example named 'no/such'")),
        "{value}"
    );
    assert!(stderr(&output).is_empty());
}

/// Run `check --format json` in a scratch directory.
fn check_json(dir: &std::path::Path, args: &[&str]) -> (Output, serde_json::Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_espforge"));
    command.arg("check").args(args).arg("--format").arg("json");
    command.current_dir(dir);
    command.env_remove("ESPFORGE_TEST_UNDEFINED");
    let output = command.output().expect("the espforge binary runs");
    let value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "check wrote non-JSON stdout: {error}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output, value)
}

fn write_app(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/app.rs"),
        "use crate::Context;\n\npub fn setup(_ctx: &mut Context) {}\npub fn forever(_ctx: &mut Context) {}\n",
    )
    .unwrap();
}

fn check_rejects(spec: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.espf"), spec).unwrap();
    write_app(dir.path());
    let (output, value) = check_json(dir.path(), &["project.espf"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert_eq!(value["ok"], false, "{value}");
    let rendered = serde_json::to_string(&value).unwrap();
    assert!(rendered.contains(expected), "{rendered}");
}

#[test]
fn negative_specs_are_located_errors_in_json() {
    let header = "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n";
    let specs = [
        (
            "# espforge\n  <project name=\"bad\" />\n  <chip type=\"esp99\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n",
            "unknown chip",
        ),
        (
            "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n",
            "missing section `# services`",
        ),
        (
            "# espforge\n  <project name=\"x\"\n# peripherals\n# devices\n# services\n",
            "malformed node line",
        ),
        (
            &format!("{header}# peripherals\n# devices\n  <nope id=\"x\" />\n# services\n"),
            "`<nope>` is not a known element",
        ),
        (
            &format!(
                "{header}# peripherals\n# devices\n  <led id=\"a\" pin=\"18\" />\n  <led id=\"b\" pin=\"18\" />\n# services\n"
            ),
            "pin already used",
        ),
        (
            &format!("{header}# peripherals\n# devices\n  <led id=\"a\" />\n# services\n"),
            "is missing `gpio`",
        ),
        (
            "# espforge\n  <project name=\"env:ESPFORGE_TEST_UNDEFINED\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n",
            "ESPFORGE_TEST_UNDEFINED",
        ),
        (
            &format!(
                "{header}# peripherals\n# devices\n  <led id=\"a\" pin=\"18\" />\n  <led id=\"a\" pin=\"19\" />\n# services\n"
            ),
            "duplicate device id",
        ),
        (
            &format!(
                "{header}# peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n# devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x80\" />\n# services\n"
            ),
            "outside the driver's allowed range",
        ),
        (
            "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"nope\" />\n# peripherals\n# devices\n# services\n",
            "unknown runtime",
        ),
        ("hello world\n", "invalid section header"),
    ];
    for (spec, expected) in specs {
        check_rejects(spec, expected);
    }
}

#[test]
fn negative_projects_and_usage_are_errors_in_json() {
    let header = "# espforge\n  <project name=\"x\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n";
    let valid =
        format!("{header}# peripherals\n# devices\n  <led id=\"a\" pin=\"18\" />\n# services\n");

    // Missing app logic.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.espf"), &valid).unwrap();
    let (output, value) = check_json(dir.path(), &["project.espf"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("src/app.rs")),
        "{value}"
    );

    // Missing spec file.
    let dir = tempfile::tempdir().unwrap();
    let (output, value) = check_json(dir.path(), &["nope.espf"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("cannot read")),
        "{value}"
    );

    // Unknown option.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.espf"), &valid).unwrap();
    write_app(dir.path());
    let (output, value) = check_json(dir.path(), &["project.espf", "--option", "nope=1"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("unknown option `nope`")),
        "{value}"
    );

    // Broken extra driver manifest.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.espf"), &valid).unwrap();
    write_app(dir.path());
    std::fs::create_dir_all(dir.path().join("extra-drivers")).unwrap();
    std::fs::write(dir.path().join("extra-drivers/bad.kdl"), "garbage {{{\n").unwrap();
    let (output, value) = check_json(dir.path(), &["project.espf", "-D", "extra-drivers"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("driver manifests do not load")),
        "{value}"
    );

    // v1 driver manifest.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.espf"), &valid).unwrap();
    write_app(dir.path());
    std::fs::create_dir_all(dir.path().join("extra-drivers")).unwrap();
    std::fs::write(
        dir.path().join("extra-drivers/old.kdl"),
        "format_version 1\ndriver \"old\" {\n  bus \"i2c\" {\n    address 0x10\n  }\n}\n",
    )
    .unwrap();
    let (output, value) = check_json(dir.path(), &["project.espf", "-D", "extra-drivers"]);
    assert_eq!(output.status.code(), Some(1), "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("driver manifests do not load")),
        "{value}"
    );
}
