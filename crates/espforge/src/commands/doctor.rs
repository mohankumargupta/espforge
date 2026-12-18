//! `espforge doctor`: environment and toolchain readiness checker.
//!
//! The probe returns a [`Report`] in L3 and the two renderers print it: the
//! terminal table and the `--format json` envelope describe the same facts, so
//! a check added there appears in both without a second code path.

use std::process::ExitCode;

use clap::Args;
use espforge_core::doctor_engine::{self, Report};

use crate::json::{self, Format, FormatArgs};

/// The `doctor` flags.
#[derive(Args, Debug, Clone, Default)]
pub struct DoctorArgs {
    #[command(flatten)]
    pub output: FormatArgs,
}

pub fn run(args: DoctorArgs) -> ExitCode {
    let report = doctor_engine::inspect();
    match args.output.format {
        Format::Human => print!("{}", doctor_engine::render(&report)),
        Format::Json => json::print(&report_json(&report)),
    }
    if report.all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn report_json(report: &Report) -> espforge_core::json::Json {
    json::doctor(
        report.all_ok,
        report
            .checks
            .iter()
            .map(doctor_engine::check_json)
            .collect(),
        report.chips.iter().map(doctor_engine::chip_json).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_core::json::Json;

    #[test]
    fn the_json_rows_mirror_the_report() {
        let report = doctor_engine::inspect();
        let value = report_json(&report);
        let checks = value
            .get("checks")
            .and_then(Json::as_array)
            .expect("checks array");
        assert_eq!(checks.len(), report.checks.len());
        for (check, value) in report.checks.iter().zip(checks) {
            assert_eq!(value.get("name").and_then(Json::as_str), Some(check.name));
            assert_eq!(
                value.get("status").and_then(Json::as_str),
                Some(doctor_engine::status_name(&check.status))
            );
        }
        let chips = value
            .get("chips")
            .and_then(Json::as_array)
            .expect("chips array");
        assert_eq!(chips.len(), report.chips.len());
        for (row, value) in report.chips.iter().zip(chips) {
            assert_eq!(
                value.get("name").and_then(Json::as_str),
                Some(row.name.as_str())
            );
            assert_eq!(value.get("ready").and_then(Json::as_bool), Some(row.ready));
        }
    }

    #[test]
    fn every_check_has_only_schema_keys() {
        let report = doctor_engine::inspect();
        let value = report_json(&report);
        let checks = value
            .get("checks")
            .and_then(Json::as_array)
            .expect("checks array");
        for check in checks {
            let keys: Vec<&str> = check
                .as_object()
                .expect("check object")
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(keys, ["name", "note", "status", "version"]);
        }
    }
}
