//! `espforge doctor`: environment and toolchain readiness checks.
//!
//! The probe returns a [`Report`]; renderers in the CLI print the same facts
//! for human and JSON output.

use std::process::Command;

use crate::l0::chip::ChipDef;
use crate::l1::chips::{self, NOT_YET_SUPPORTED};

use super::json::Json;

/// One check's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warning(String),
    Missing,
}

/// One environment check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub name: &'static str,
    pub status: Status,
    pub version: Option<String>,
    pub note: Option<&'static str>,
}

/// Snapshot of environment facts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvState {
    pub has_cargo: bool,
    pub has_esp_toolchain: bool,
    pub has_stable_toolchain: bool,
    pub has_gcc_toolchain: bool,
    pub installed_riscv_targets: Vec<String>,
}

/// One chip's readiness row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipRow {
    pub name: String,
    /// `xtensa` or `riscv`, the machine spelling.
    pub arch: &'static str,
    pub ready: bool,
    /// `Ready`, or the missing pieces.
    pub reason: String,
}

/// Everything a doctor run learned, in the order it is rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub checks: Vec<CheckResult>,
    pub chips: Vec<ChipRow>,
    pub all_ok: bool,
}

/// Probe once, then decide.
pub fn inspect() -> Report {
    let env = probe_environment();
    let checks = vec![
        check_cargo(&env),
        check_esp_toolchain(&env),
        check_gcc_toolchain(&env),
        check_riscv_targets(&env),
    ];
    let all_ok = checks
        .iter()
        .all(|check| matches!(check.status, Status::Ok));
    let chips = chips::names()
        .iter()
        .zip(chips::defs().iter())
        .filter(|(name, _)| !NOT_YET_SUPPORTED.contains(name))
        .map(|(name, def)| {
            let (ready, reason) = chip_status(name, def, &env);
            ChipRow {
                name: display_name(name),
                arch: if def.is_xtensa { "xtensa" } else { "riscv" },
                ready,
                reason,
            }
        })
        .collect();
    Report {
        checks,
        chips,
        all_ok,
    }
}

/// Probe the environment once.
pub fn probe_environment() -> EnvState {
    let has_cargo = run_version_cmd("cargo", &["--version"]).is_some();
    let has_gcc_toolchain = run_version_cmd("xtensa-esp-elf-gcc", &["--version"]).is_some()
        || run_version_cmd("xtensa-esp32-elf-gcc", &["--version"]).is_some();
    let toolchain_list = Command::new("rustup")
        .args(["toolchain", "list"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).to_string())
        .unwrap_or_default();
    let has_esp_toolchain = toolchain_list.lines().any(|line| line.starts_with("esp"));
    let has_stable_toolchain = toolchain_list
        .lines()
        .any(|line| line.starts_with("stable"));
    let installed_riscv_targets = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| line.trim().to_string())
                .collect()
        })
        .unwrap_or_default();
    EnvState {
        has_cargo,
        has_esp_toolchain,
        has_stable_toolchain,
        has_gcc_toolchain,
        installed_riscv_targets,
    }
}

fn chip_status(name: &str, def: &ChipDef, env: &EnvState) -> (bool, String) {
    let base_ok = env.has_cargo;
    if def.is_xtensa {
        let mut missing: Vec<&str> = Vec::new();
        if !base_ok {
            missing.push("cargo");
        }
        if !env.has_esp_toolchain {
            missing.push("esp toolchain (espup install)");
        }
        if !env.has_gcc_toolchain {
            missing.push("xtensa-*-elf-gcc (espup install)");
        }
        if missing.is_empty() {
            (true, "Ready".to_string())
        } else {
            (false, format!("Missing: {}", missing.join(", ")))
        }
    } else {
        let target = chips::target(name).unwrap_or("");
        let has_target = env.installed_riscv_targets.iter().any(|t| t == target);
        let has_toolchain = env.has_stable_toolchain || env.has_esp_toolchain;
        let mut missing: Vec<String> = Vec::new();
        if !base_ok {
            missing.push("cargo".to_string());
        }
        if !has_toolchain {
            missing.push("stable toolchain (rustup toolchain install stable)".to_string());
        }
        if !has_target {
            missing.push(format!("{target} (rustup target add {target})"));
        }
        if missing.is_empty() {
            (true, "Ready".to_string())
        } else {
            (false, format!("Missing: {}", missing.join(", ")))
        }
    }
}

fn check_cargo(env: &EnvState) -> CheckResult {
    if env.has_cargo {
        CheckResult {
            name: "cargo / Rust",
            status: Status::Ok,
            version: run_version_cmd("cargo", &["--version"]),
            note: None,
        }
    } else {
        CheckResult {
            name: "cargo / Rust",
            status: Status::Missing,
            version: None,
            note: Some("Install Rust from https://rustup.rs/"),
        }
    }
}

fn check_esp_toolchain(env: &EnvState) -> CheckResult {
    if env.has_esp_toolchain {
        let esp_version = Command::new("rustup")
            .args(["toolchain", "list"])
            .output()
            .ok()
            .and_then(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .find(|line| line.starts_with("esp"))
                    .map(|line| line.trim().to_string())
            });
        CheckResult {
            name: "ESP toolchain (Xtensa/RISC-V via espup)",
            status: Status::Ok,
            version: esp_version,
            note: Some("'esp' channel required for Xtensa chips (esp32, esp32s3, esp32s2)"),
        }
    } else if env.has_stable_toolchain {
        CheckResult {
            name: "ESP toolchain (Xtensa/RISC-V via espup)",
            status: Status::Warning(
                "Only 'stable' toolchain found. Xtensa chips (esp32, esp32s3) require \
                 the 'esp' channel.\n       Run: espup install"
                    .to_string(),
            ),
            version: None,
            note: Some("RISC-V chips (esp32c3, esp32c6, etc.) work with stable"),
        }
    } else {
        CheckResult {
            name: "ESP toolchain (Xtensa/RISC-V via espup)",
            status: Status::Missing,
            version: None,
            note: Some("Run: cargo binstall espup && espup install"),
        }
    }
}

fn check_gcc_toolchain(env: &EnvState) -> CheckResult {
    if env.has_gcc_toolchain {
        let version = run_version_cmd("xtensa-esp-elf-gcc", &["--version"])
            .or_else(|| run_version_cmd("xtensa-esp32-elf-gcc", &["--version"]));
        CheckResult {
            name: "GCC toolchain (xtensa-*-elf-gcc)",
            status: Status::Ok,
            version,
            note: Some("Required for linking Xtensa binaries (esp32, esp32s2, esp32s3)"),
        }
    } else {
        CheckResult {
            name: "GCC toolchain (xtensa-*-elf-gcc)",
            status: Status::Missing,
            version: None,
            note: Some(
                "Installed by espup — run: cargo binstall espup && espup install\n       \
                 Also ensure $HOME/export-esp.sh is sourced in your environment",
            ),
        }
    }
}

fn check_riscv_targets(env: &EnvState) -> CheckResult {
    let mut targets: Vec<(&'static str, Vec<String>)> = Vec::new();
    for (name, def) in chips::names().iter().zip(chips::defs().iter()) {
        if NOT_YET_SUPPORTED.contains(name) || def.is_xtensa {
            continue;
        }
        let Some(target) = chips::target(name) else {
            continue;
        };
        match targets.iter_mut().find(|(known, _)| *known == target) {
            Some((_, named)) => named.push(display_name(name)),
            None => targets.push((target, vec![display_name(name)])),
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for (target, named) in &targets {
        if !env.installed_riscv_targets.iter().any(|t| t == target) {
            missing.push(format!("{} ({})", target, named.join(", ")));
        }
    }
    if missing.is_empty() {
        let names = targets
            .iter()
            .map(|(target, _)| *target)
            .collect::<Vec<_>>()
            .join(", ");
        CheckResult {
            name: "RISC-V targets",
            status: Status::Ok,
            version: Some(names),
            note: Some("Covers every RISC-V chip in the registry"),
        }
    } else {
        let fix = missing
            .iter()
            .map(|line| {
                let target = line.split_whitespace().next().unwrap_or("");
                format!("rustup target add {target}")
            })
            .collect::<Vec<_>>()
            .join("\n       ");
        CheckResult {
            name: "RISC-V targets",
            status: Status::Warning(format!(
                "Missing targets:\n         {}\n       Fix:\n       {}",
                missing.join("\n         "),
                fix
            )),
            version: None,
            note: Some("Required for RISC-V based ESP chips"),
        }
    }
}

fn run_version_cmd(program: &str, args: &[&str]) -> Option<String> {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            String::from_utf8(output.stdout)
                .ok()
                .map(|text| text.lines().next().unwrap_or("").trim().to_string())
        })
        .filter(|text| !text.is_empty())
}

/// The datasheet-style name for a chip id (`esp32c3` -> `ESP32-C3`).
pub fn display_name(name: &str) -> String {
    match name.strip_prefix("esp32") {
        Some("") => "ESP32".to_string(),
        Some(suffix) => format!("ESP32-{}", suffix.to_ascii_uppercase()),
        None => name.to_uppercase(),
    }
}

/// `Xtensa` or `RISC-V` for the terminal table.
pub fn arch_label(arch: &str) -> &'static str {
    match arch {
        "xtensa" => "Xtensa",
        _ => "RISC-V",
    }
}

pub fn status_name(status: &Status) -> &'static str {
    match status {
        Status::Ok => "ok",
        Status::Warning(_) => "warning",
        Status::Missing => "missing",
    }
}

/// One check as JSON.
pub fn check_json(check: &CheckResult) -> Json {
    let mut map = std::collections::BTreeMap::new();
    map.insert("name".into(), Json::String(check.name.to_string()));
    map.insert(
        "status".into(),
        Json::String(status_name(&check.status).to_string()),
    );
    map.insert(
        "version".into(),
        check
            .version
            .as_ref()
            .map(|version| Json::String(version.clone()))
            .unwrap_or(Json::Null),
    );
    map.insert(
        "note".into(),
        check
            .note
            .map(|note| Json::String(note.to_string()))
            .unwrap_or(Json::Null),
    );
    Json::Object(map)
}

/// One chip row as JSON.
pub fn chip_json(row: &ChipRow) -> Json {
    let mut map = std::collections::BTreeMap::new();
    map.insert("name".into(), Json::String(row.name.clone()));
    map.insert("arch".into(), Json::String(row.arch.to_string()));
    map.insert("ready".into(), Json::Bool(row.ready));
    map.insert("reason".into(), Json::String(row.reason.clone()));
    Json::Object(map)
}

/// The terminal table, as text with a trailing newline.
pub fn render(report: &Report) -> String {
    let mut out = String::new();
    out.push_str("\n🔬 espforge doctor — environment check\n");
    out.push_str(&"─".repeat(50));
    out.push_str("\n\n");
    for check in &report.checks {
        let icon = match &check.status {
            Status::Ok => "✅",
            Status::Warning(_) => "⚠️ ",
            Status::Missing => "❌",
        };
        let version = check
            .version
            .as_deref()
            .map(|version| format!("  ({version})"))
            .unwrap_or_default();
        out.push_str(&format!("  {icon} {}{version}\n", check.name));
        if let Status::Warning(message) = &check.status {
            out.push_str(&format!("       {message}\n"));
        }
        if let Some(note) = check.note {
            out.push_str(&format!("       ℹ️  {note}\n"));
        }
    }
    out.push('\n');
    if report.all_ok {
        out.push_str("✨ All checks passed — you're ready to use espforge!\n");
    } else {
        out.push_str("⚡ Some issues were found. See above for details.\n\n");
        out.push_str("  Quick fix:\n");
        out.push_str("    cargo install cargo-binstall\n");
        out.push_str("    cargo binstall espup\n");
        out.push_str("    espup install\n");
        out.push_str("    rustup target add riscv32imc-unknown-none-elf\n");
        out.push_str("    rustup target add riscv32imac-unknown-none-elf\n");
    }
    out.push_str("\n📋 Chip readiness summary\n");
    out.push_str(&"─".repeat(50));
    out.push_str("\n\n");
    out.push_str("  Chip        Arch       Status\n");
    out.push_str("  ");
    out.push_str(&"─".repeat(46));
    out.push('\n');
    for row in &report.chips {
        let icon = if row.ready { "✅" } else { "❌" };
        out.push_str(&format!(
            "  {:<10}  {:<9}  {} {}\n",
            row.name,
            arch_label(row.arch),
            icon,
            row.reason
        ));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_are_datasheet_names() {
        assert_eq!(display_name("esp32"), "ESP32");
        assert_eq!(display_name("esp32c3"), "ESP32-C3");
        assert_eq!(display_name("esp32s31"), "ESP32-S31");
    }

    #[test]
    fn every_chip_row_has_a_machine_arch() {
        let report = inspect();
        assert!(!report.chips.is_empty());
        for row in &report.chips {
            assert!(row.arch == "xtensa" || row.arch == "riscv");
            assert!(!arch_label(row.arch).is_empty());
        }
    }

    #[test]
    fn json_rows_mirror_the_report() {
        let report = inspect();
        for (check, value) in report
            .checks
            .iter()
            .zip(report.checks.iter().map(check_json))
        {
            assert_eq!(value.get("name").unwrap().as_str(), Some(check.name));
            assert_eq!(
                value.get("status").unwrap().as_str(),
                Some(status_name(&check.status))
            );
        }
        for (row, value) in report.chips.iter().zip(report.chips.iter().map(chip_json)) {
            assert_eq!(value.get("name").unwrap().as_str(), Some(row.name.as_str()));
            assert_eq!(value.get("ready").unwrap().as_bool(), Some(row.ready));
        }
    }
}
