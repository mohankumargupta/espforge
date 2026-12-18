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
    assert_eq!(stdout(&output), "espforge 0.9.7\n");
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
