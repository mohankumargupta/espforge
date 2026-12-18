//! `espforge check`: the spec, the app logic and the overlay files, without
//! writing anything.
//!
//! It does not generate a crate, so a passing check does not promise that
//! `build` succeeds: an unsupported overlay placeholder or an edited generated
//! file still fails there. The success line says exactly that.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use espforge_core::json::Json;
use espforge_core::project::{self, CheckReport};
use espforge_core::source::resolve_source;

use crate::failure::{Failure, exit_code, failed, user};
use crate::json::{self, Format, FormatArgs};
use crate::report;

use super::answers::AnswerArgs;

/// Everything `gen` reads and validates, and nothing it writes.
#[derive(Args, Debug, Clone, Default)]
pub struct CheckArgs {
    /// Path to the ESPF project file or its directory (default: the single .espf in the current directory)
    pub file: Option<PathBuf>,
    /// Check an embedded example instead of a file (category/name, or a short name like blink)
    #[arg(long, value_name = "EXAMPLE", conflicts_with = "file")]
    pub example: Option<String>,
    /// Extra directory of driver manifests (repeatable; `drivers/` beside the
    /// spec is always read first)
    #[arg(short = 'D', long = "driver-dir", value_name = "DIR")]
    pub driver_dir: Vec<PathBuf>,
    #[command(flatten)]
    pub answers: AnswerArgs,
    #[command(flatten)]
    pub output: FormatArgs,
}

pub fn run(args: CheckArgs) -> ExitCode {
    let format = args.output.format;
    exit_code(
        "check",
        format,
        execute(&args).map(|checked| finished(&checked, format)),
    )
}

/// Print a passing check, in the format the caller asked for.
fn finished(checked: &CheckReport, format: Format) -> Option<Json> {
    match format {
        Format::Human => {
            report::notes(&checked.notes);
            println!(
                "check: '{}' is valid; `espforge build` verifies the generated project",
                checked.summary.name
            );
            None
        }
        Format::Json => Some(json::check(&checked.summary, &checked.notes)),
    }
}

pub fn execute(args: &CheckArgs) -> Result<CheckReport, Failure> {
    let source = resolve_source(
        args.file.as_deref(),
        args.example.as_deref(),
        Path::new("."),
    )
    .map_err(user)?;
    let mut overrides = args.answers.overrides();
    overrides.driver_dirs = args.driver_dir.clone();
    project::check(&source, &overrides).map_err(|e| failed(e, &source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_core::examples::find;

    #[test]
    fn an_example_is_valid() {
        let args = CheckArgs {
            example: Some("blink".into()),
            ..Default::default()
        };
        let report = execute(&args).unwrap();
        assert_eq!(report.summary.chip, "esp32c3");
        assert_eq!(report.summary.runtime, "blocking");
    }

    #[test]
    fn a_broken_spec_is_a_user_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.espf");
        let hello = find("01.Basics/helloworld").unwrap();
        std::fs::write(&file, hello.content.replace("esp32c3", "esp99")).unwrap();
        let args = CheckArgs {
            file: Some(file),
            ..Default::default()
        };
        assert!(matches!(execute(&args), Err(Failure::Diagnostics(_))));
    }

    #[test]
    fn a_bad_override_is_a_user_error() {
        let args = CheckArgs {
            example: Some("blink".into()),
            answers: AnswerArgs {
                options: vec!["nope=1".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(matches!(execute(&args), Err(Failure::User(_))));
    }

    #[test]
    fn missing_app_logic_is_a_user_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.espf");
        let hello = find("01.Basics/helloworld").unwrap();
        std::fs::write(&file, hello.content).unwrap();
        let args = CheckArgs {
            file: Some(file),
            ..Default::default()
        };
        assert!(matches!(execute(&args), Err(Failure::User(_))));
    }

    /// The machine format gets the project identity the human line prints.
    #[test]
    fn the_json_payload_names_the_project() {
        let args = CheckArgs {
            example: Some("blink".into()),
            ..Default::default()
        };
        let checked = execute(&args).unwrap();
        let value = finished(&checked, Format::Json).expect("json mode has a payload");
        assert_eq!(value.get("command").and_then(Json::as_str), Some("check"));
        assert_eq!(value.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(
            value
                .get("project")
                .and_then(|project| project.get("chip"))
                .and_then(Json::as_str),
            Some("esp32c3")
        );
        assert!(
            value
                .get("diagnostics")
                .and_then(Json::as_array)
                .is_some_and(|items| items.is_empty())
        );
    }
}
