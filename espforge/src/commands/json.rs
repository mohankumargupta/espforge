//! The `--format json` surface: schema 1, one envelope per command.
//!
//! This module is the only place that knows the machine spelling of a
//! diagnostic, a project or a file digest. The human renderer stays in
//! [`super::report`]; a command decides which one it wants before it runs, so
//! no command can print half a human line into a JSON stream.
//!
//! The schema is versioned (`schema: 1`) and pinned by
//! `espforge/tests/json_schema.rs`, which validates real output against the
//! checked-in `tests/fixtures/json/schema-1.json`.

use std::ops::Range;

use clap::{Args, ValueEnum};
use espforge_core::project::{Summary, WrittenFile};
use espforge_diagnostics::Diagnostic;
use espforge_examples::ExampleInfo;
use serde_json::{Value, json};

/// The output a command writes to stdout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// The terminal report (the default).
    #[default]
    Human,
    /// One JSON envelope, schema-versioned, on stdout.
    Json,
}

/// The shared `--format` flag.
///
/// Per command rather than global: `espforge --help` stays the workflow, and a
/// command that cannot produce JSON never grows a flag that does nothing.
#[derive(Args, Debug, Clone, Default)]
pub struct FormatArgs {
    /// Machine-readable output on stdout (schema 1)
    #[arg(long, value_enum, default_value_t = Format::Human)]
    pub format: Format,
}

/// The envelope version.
///
/// Bump only for a breaking shape change: adding an optional key is not one,
/// renaming or removing a key is.
pub const SCHEMA: u32 = 1;

/// Write one envelope to stdout.
///
/// The only writer of JSON in the binary, so the exit-code policy in
/// [`super::failure`] and the commands share one spelling.
pub fn print(value: &Value) {
    match serde_json::to_string_pretty(value) {
        Ok(text) => println!("{text}"),
        Err(error) => eprintln!("❌ cannot render JSON: {error}"),
    }
}

/// A successful envelope with nothing else in it.
pub fn envelope(command: &str) -> Value {
    json!({ "schema": SCHEMA, "command": command, "ok": true })
}

/// A failed envelope: the message a human would have seen.
pub fn failure(command: &str, error: &str) -> Value {
    json!({ "schema": SCHEMA, "command": command, "ok": false, "error": error })
}

/// `new` was backed out of: a success that wrote nothing.
pub fn cancelled(command: &str) -> Value {
    json!({ "schema": SCHEMA, "command": command, "ok": true, "cancelled": true })
}

/// The `check` payload: the project, no diagnostics, and the notes.
pub fn check(summary: &Summary, notes: &[String]) -> Value {
    json!({
        "schema": SCHEMA,
        "command": "check",
        "ok": true,
        "project": project(summary),
        "diagnostics": [],
        "warnings": notes,
    })
}

/// The `gen` payload: the project, the notes, and every file's digest.
pub fn generated(summary: &Summary, notes: &[String], files: &[WrittenFile]) -> Value {
    json!({
        "schema": SCHEMA,
        "command": "gen",
        "ok": true,
        "project": project(summary),
        "warnings": notes,
        "files": files.iter().map(file).collect::<Vec<_>>(),
    })
}

/// The `build` payload: what `gen` wrote, then the compiled result.
pub fn built(summary: &Summary, notes: &[String], files: &[WrittenFile]) -> Value {
    let mut value = generated(summary, notes, files);
    if let Some(object) = value.as_object_mut() {
        object.insert("command".into(), Value::String("build".into()));
        object.insert("build".into(), Value::String("ok".into()));
    }
    value
}

/// A failing `check`/`gen` with located problems.
pub fn diagnostics_failure(command: &str, items: &[Diagnostic]) -> Value {
    json!({
        "schema": SCHEMA,
        "command": command,
        "ok": false,
        "diagnostics": items.iter().map(diagnostic).collect::<Vec<_>>(),
    })
}

/// The `examples` catalog.
pub fn examples(list: &[ExampleInfo]) -> Value {
    json!({
        "schema": SCHEMA,
        "command": "examples",
        "ok": true,
        "examples": list.iter().map(|example| json!({
            "key": example.key,
            "category": example.category,
            "name": example.name,
            "title": example.title,
        })).collect::<Vec<_>>(),
    })
}

/// The `doctor` report.
pub fn doctor(ok: bool, checks: Vec<Value>, chips: Vec<Value>) -> Value {
    json!({
        "schema": SCHEMA,
        "command": "doctor",
        "ok": ok,
        "checks": checks,
        "chips": chips,
    })
}

/// One environment check inside a `doctor` report.
pub fn doctor_check(name: &str, status: &str, version: Option<&str>, note: Option<&str>) -> Value {
    json!({ "name": name, "status": status, "version": version, "note": note })
}

/// One chip row inside a `doctor` report.
pub fn doctor_chip(name: &str, arch: &str, ready: bool, reason: &str) -> Value {
    json!({ "name": name, "arch": arch, "ready": ready, "reason": reason })
}

fn project(summary: &Summary) -> Value {
    json!({
        "name": summary.name,
        "chip": summary.chip,
        "runtime": summary.runtime,
    })
}

fn file(file: &WrittenFile) -> Value {
    json!({ "path": file.path, "sha256": file.sha256 })
}

/// One diagnostic, in the §3.5 shape.
///
/// `suggestions` is a list because [`Diagnostic`] carries `fixes`, plural:
/// a singular field would silently drop every fix after the first. `help` and
/// the suggestions are present-and-null rather than omitted, so a consumer can
/// read a key without a `has` check.
fn diagnostic(item: &Diagnostic) -> Value {
    json!({
        "code": item.code.as_str(),
        "severity": item.severity.as_str(),
        "message": item.message,
        "labels": item.labels.iter().map(|label| json!({
            "span": span(&label.span),
            "message": label.text,
        })).collect::<Vec<_>>(),
        "help": item.help,
        "suggestions": item.fixes.iter().map(|fix| json!({
            "title": fix.title,
            "edits": fix.edits.iter().map(|edit| json!({
                "span": span(&edit.span),
                "text": edit.text,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Byte offsets into the source text, the same units the diagnostics use.
fn span(range: &Range<usize>) -> Value {
    json!({ "start": range.start, "end": range.end })
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_diagnostics::{DiagCode, Severity};

    #[test]
    fn a_diagnostic_keeps_its_spans_and_every_suggestion() {
        let item = Diagnostic::error(
            DiagCode::new("E0701"),
            4..6,
            "pin conflict",
            "both use GPIO6",
        )
        .with_label(20..24, "declared here")
        .with_help("move one of them")
        .with_fix(espforge_diagnostics::Fix {
            title: "move the LED".into(),
            edits: vec![espforge_diagnostics::Edit {
                span: 4..6,
                text: "GPIO7".into(),
            }],
        });
        let value = diagnostic(&item);
        assert_eq!(value["code"], "E0701");
        assert_eq!(value["severity"], Severity::Error.as_str());
        assert_eq!(value["labels"][1]["span"]["start"], 20);
        assert_eq!(value["labels"][1]["message"], "declared here");
        assert_eq!(value["suggestions"][0]["title"], "move the LED");
        assert_eq!(value["suggestions"][0]["edits"][0]["span"]["start"], 4);
        assert_eq!(value["help"], "move one of them");
    }

    #[test]
    fn a_diagnostic_without_a_fix_has_an_empty_list_and_null_help() {
        let value = diagnostic(&Diagnostic::error(
            DiagCode::new("E0205"),
            0..1,
            "bad",
            "here",
        ));
        assert_eq!(value["suggestions"], json!([]));
        assert_eq!(value["help"], Value::Null);
    }

    #[test]
    fn the_envelope_carries_the_schema_version() {
        assert_eq!(envelope("check")["schema"], SCHEMA);
        assert_eq!(failure("check", "no")["ok"], false);
        assert_eq!(cancelled("new")["cancelled"], true);
    }
}
