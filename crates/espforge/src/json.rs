//! The `--format json` surface: schema 1, one envelope per command.
//!
//! This module is the only place that knows the machine spelling of a
//! diagnostic, a project or a file digest. The JSON value type is the small
//! hand-written one in `espforge_core::json`; no `serde_json` is in production.

use std::collections::BTreeMap;

use clap::{Args, ValueEnum};
use espforge_core::Diagnostic;
use espforge_core::examples::ExampleInfo;
use espforge_core::json::Json;
use espforge_core::project::{Summary, WrittenFile};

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

fn object(entries: Vec<(&str, Json)>) -> Json {
    let mut map = BTreeMap::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Json::Object(map)
}

fn string(value: impl Into<String>) -> Json {
    Json::String(value.into())
}

fn strings(values: &[String]) -> Json {
    Json::Array(values.iter().map(|value| string(value.clone())).collect())
}

/// Write one envelope to stdout.
pub fn print(value: &Json) {
    println!("{}", value.pretty());
}

/// A successful envelope with nothing else in it.
pub fn envelope(command: &str) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string(command)),
        ("ok", Json::Bool(true)),
    ])
}

/// A failed envelope: the message a human would have seen.
pub fn failure(command: &str, error: &str) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string(command)),
        ("ok", Json::Bool(false)),
        ("error", string(error)),
    ])
}

/// `new` was backed out of: a success that wrote nothing.
pub fn cancelled(command: &str) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string(command)),
        ("ok", Json::Bool(true)),
        ("cancelled", Json::Bool(true)),
    ])
}

/// The `check` payload: the project, no diagnostics, and the notes.
pub fn check(summary: &Summary, notes: &[String]) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string("check")),
        ("ok", Json::Bool(true)),
        ("project", project(summary)),
        ("diagnostics", Json::Array(Vec::new())),
        ("warnings", strings(notes)),
    ])
}

fn generated_payload(
    command: &str,
    summary: &Summary,
    notes: &[String],
    files: &[WrittenFile],
) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string(command)),
        ("ok", Json::Bool(true)),
        ("project", project(summary)),
        ("warnings", strings(notes)),
        ("files", Json::Array(files.iter().map(file).collect())),
    ])
}

/// The `gen` payload: the project, the notes, and every file's digest.
pub fn generated(summary: &Summary, notes: &[String], files: &[WrittenFile]) -> Json {
    generated_payload("gen", summary, notes, files)
}

/// The `build` payload: what `gen` wrote, then the compiled result.
pub fn built(summary: &Summary, notes: &[String], files: &[WrittenFile]) -> Json {
    let mut map = match generated_payload("build", summary, notes, files) {
        Json::Object(map) => map,
        other => return other,
    };
    map.insert("build".to_string(), string("ok"));
    Json::Object(map)
}

/// A failing `check`/`gen` with located problems.
pub fn diagnostics_failure(command: &str, items: &[Diagnostic]) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string(command)),
        ("ok", Json::Bool(false)),
        (
            "diagnostics",
            Json::Array(items.iter().map(diagnostic).collect()),
        ),
    ])
}

/// The `examples` catalog.
pub fn examples(list: &[ExampleInfo]) -> Json {
    let items = list
        .iter()
        .map(|example| {
            object(vec![
                ("key", string(example.key.clone())),
                ("category", string(example.category.clone())),
                ("name", string(example.name.clone())),
                (
                    "title",
                    example
                        .title
                        .as_ref()
                        .map(|title| string(title.clone()))
                        .unwrap_or(Json::Null),
                ),
            ])
        })
        .collect();
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string("examples")),
        ("ok", Json::Bool(true)),
        ("examples", Json::Array(items)),
    ])
}

/// The `doctor` report.
pub fn doctor(ok: bool, checks: Vec<Json>, chips: Vec<Json>) -> Json {
    object(vec![
        ("schema", Json::Number(SCHEMA as i64)),
        ("command", string("doctor")),
        ("ok", Json::Bool(ok)),
        ("checks", Json::Array(checks)),
        ("chips", Json::Array(chips)),
    ])
}

fn project(summary: &Summary) -> Json {
    object(vec![
        ("name", string(summary.name.clone())),
        ("chip", string(summary.chip.clone())),
        ("runtime", string(summary.runtime.clone())),
    ])
}

fn file(file: &WrittenFile) -> Json {
    object(vec![
        ("path", string(file.path.clone())),
        ("sha256", string(file.sha256.clone())),
    ])
}

fn span(start: u32, end: u32) -> Json {
    object(vec![
        ("start", Json::Number(start as i64)),
        ("end", Json::Number(end as i64)),
    ])
}

/// One diagnostic, in the §3.5 shape.
///
/// `suggestions` is a list because [`Diagnostic`] carries `fixes`, plural:
/// a singular field would silently drop every fix after the first. `help` and
/// the suggestions are present-and-null rather than omitted, so a consumer can
/// read a key without a `has` check.
fn diagnostic(item: &Diagnostic) -> Json {
    let labels = item
        .labels
        .iter()
        .map(|label| {
            object(vec![
                ("span", span(label.span.start, label.span.end)),
                ("message", string(label.text.clone())),
            ])
        })
        .collect();
    let suggestions = item
        .fixes
        .iter()
        .map(|fix| {
            let edits = fix
                .edits
                .iter()
                .map(|edit| {
                    object(vec![
                        ("span", span(edit.span.start, edit.span.end)),
                        ("text", string(edit.text.clone())),
                    ])
                })
                .collect();
            object(vec![
                ("title", string(fix.title.clone())),
                ("edits", Json::Array(edits)),
            ])
        })
        .collect();
    object(vec![
        ("code", string(item.code.as_str())),
        ("severity", string(item.severity.as_str())),
        ("message", string(item.message.clone())),
        ("labels", Json::Array(labels)),
        (
            "help",
            item.help
                .as_ref()
                .map(|help| string(help.clone()))
                .unwrap_or(Json::Null),
        ),
        ("suggestions", Json::Array(suggestions)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_core::{DiagCode, Severity};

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
        .with_fix(espforge_core::Fix {
            title: "move the LED".into(),
            edits: vec![espforge_core::Edit {
                span: (4..6).into(),
                text: "GPIO7".into(),
            }],
        });
        let value = diagnostic(&item);
        assert_eq!(value.get("code").unwrap().as_str(), Some("E0701"));
        assert_eq!(
            value.get("severity").unwrap().as_str(),
            Some(Severity::Error.as_str())
        );
        let labels = value.get("labels").unwrap().as_array().unwrap();
        assert_eq!(
            labels[1]
                .get("span")
                .unwrap()
                .get("start")
                .unwrap()
                .as_i64(),
            Some(20)
        );
        assert_eq!(
            labels[1].get("message").unwrap().as_str(),
            Some("declared here")
        );
        let suggestions = value.get("suggestions").unwrap().as_array().unwrap();
        assert_eq!(
            suggestions[0].get("title").unwrap().as_str(),
            Some("move the LED")
        );
        assert_eq!(
            suggestions[0].get("edits").unwrap().as_array().unwrap()[0]
                .get("span")
                .unwrap()
                .get("start")
                .unwrap()
                .as_i64(),
            Some(4)
        );
        assert_eq!(
            value.get("help").unwrap().as_str(),
            Some("move one of them")
        );
    }

    #[test]
    fn a_diagnostic_without_a_fix_has_an_empty_list_and_null_help() {
        let value = diagnostic(&Diagnostic::error(
            DiagCode::new("E0205"),
            0..1,
            "bad",
            "here",
        ));
        assert!(
            value
                .get("suggestions")
                .unwrap()
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(value.get("help"), Some(&Json::Null));
    }

    #[test]
    fn the_envelope_carries_the_schema_version() {
        assert_eq!(
            envelope("check").get("schema").unwrap().as_i64(),
            Some(SCHEMA as i64)
        );
        assert_eq!(
            failure("check", "no").get("ok").unwrap().as_bool(),
            Some(false)
        );
        assert_eq!(
            cancelled("new").get("cancelled").unwrap().as_bool(),
            Some(true)
        );
    }
}
