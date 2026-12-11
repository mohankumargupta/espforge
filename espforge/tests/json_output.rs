//! `--format json` on every command that has it: one envelope on stdout, the
//! same exit code as the human run, and no human line mixed into the stream.
//!
//! These are transcripts, not unit tests: they run the real binary, because
//! the contract is about what a script sees, not about what a function
//! returns. The shape of each envelope is pinned separately by
//! `json_schema.rs`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_espforge"))
        .args(args)
        .output()
        .expect("the espforge binary runs")
}

/// Parse stdout, naming the command when it is not JSON.
fn envelope(command: &str, output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "`{command} --format json` wrote non-JSON stdout: {error}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn check_reports_a_valid_project() {
    let output = run(&["check", "--example", "blink", "--format", "json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let value = envelope("check", &output);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "check");
    assert_eq!(value["ok"], true);
    assert_eq!(value["project"]["name"], "blink");
    assert_eq!(value["project"]["chip"], "esp32c3");
    assert_eq!(value["project"]["runtime"], "blocking");
    assert_eq!(value["diagnostics"], serde_json::json!([]));
    assert!(!stdout(&output).contains('❌'));
}

#[test]
fn check_reports_located_diagnostics_and_exit_1() {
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
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let value = envelope("check", &output);
    assert_eq!(value["ok"], false);
    let diagnostics = value["diagnostics"]
        .as_array()
        .expect("diagnostics is an array");
    assert!(!diagnostics.is_empty());
    let first = &diagnostics[0];
    assert_eq!(first["severity"], "error");
    assert_eq!(first["message"], "unknown chip");
    assert!(
        first["code"]
            .as_str()
            .is_some_and(|code| code.starts_with('E')),
        "{first}"
    );
    assert!(
        first["labels"][0]["span"]["end"].as_u64().is_some(),
        "spans are byte offsets: {first}"
    );
    // The JSON run is silent on stderr: the report is the envelope, not a snippet.
    assert!(!stderr(&output).contains('❌'), "{}", stderr(&output));
}

#[test]
fn gen_lists_every_file_with_its_digest() {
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
    assert!(output.status.success(), "{}", stderr(&output));

    let value = envelope("gen", &output);
    assert_eq!(value["command"], "gen");
    assert_eq!(value["project"]["chip"], "esp32c3");
    let files = value["files"].as_array().expect("files is an array");
    assert!(!files.is_empty());

    let mut listed: Vec<String> = files
        .iter()
        .map(|file| {
            let path = file["path"].as_str().expect("a path").to_string();
            let bytes = std::fs::read(out.join(&path))
                .unwrap_or_else(|error| panic!("{path} is missing: {error}"));
            assert_eq!(
                sha256(&bytes),
                file["sha256"].as_str().expect("a digest"),
                "{path}"
            );
            path
        })
        .collect();
    listed.sort();

    let mut on_disk = Vec::new();
    walk(&out, &out, &mut on_disk);
    on_disk.sort();
    assert_eq!(
        listed, on_disk,
        "every written file is listed, and only those"
    );
}

#[test]
fn build_reports_a_bad_source_as_json_without_compiling() {
    let output = run(&["build", "--example", "no/such", "--format", "json"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let value = envelope("build", &output);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "build");
    assert_eq!(value["ok"], false);
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "{value}"
    );
}

#[test]
fn examples_lists_the_same_catalog() {
    let output = run(&["examples", "--format", "json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let value = envelope("examples", &output);
    let listed = value["examples"].as_array().expect("examples is an array");
    assert_eq!(listed.len(), espforge_examples::list().len());
    for (listed, known) in listed.iter().zip(espforge_examples::list()) {
        assert_eq!(listed["key"], known.key);
        assert_eq!(listed["category"], known.category);
        assert_eq!(listed["name"], known.name);
    }
}

#[test]
fn doctor_reports_checks_whose_ok_matches_the_exit_code() {
    let output = run(&["doctor", "--format", "json"]);
    let value = envelope("doctor", &output);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "doctor");
    let checks = value["checks"].as_array().expect("checks is an array");
    assert_eq!(checks.len(), 4);
    let chips = value["chips"].as_array().expect("chips is an array");
    assert!(!chips.is_empty());
    for chip in chips {
        assert!(matches!(chip["arch"].as_str(), Some("xtensa" | "riscv")));
    }
    assert_eq!(value["ok"], output.status.success(), "{}", stderr(&output));
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("a readable directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            let relative: PathBuf = path
                .strip_prefix(root)
                .expect("a path under the output")
                .to_path_buf();
            out.push(
                relative
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            );
        }
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
