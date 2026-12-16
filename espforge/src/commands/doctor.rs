//! `espforge doctor`: environment and toolchain readiness checker.
//!
//! Validates required host tools (Cargo, Rustup channels, Xtensa GCC toolchain,
//! and RISC-V compilation targets) and prints a per-chip readiness table.
//!
//! The probe returns a [`Report`] and the two renderers print it: the terminal
//! table and the `--format json` envelope describe the same facts, so a check
//! added here appears in both without a second code path.

use std::process::{Command, ExitCode};

use clap::Args;
use espforge_schema::chips::{self, ChipDef, NOT_YET_SUPPORTED};
use serde_json::Value;

use super::json::{self, Format, FormatArgs};

struct CheckResult {
    name: &'static str,
    status: Status,
    version: Option<String>,
    note: Option<&'static str>,
}

enum Status {
    Ok,
    Warning(String),
    Missing,
}

/// Snapshot of environment facts, used both for individual checks and the chip summary.
struct EnvState {
    has_cargo: bool,
    has_esp_toolchain: bool, // 'esp' rustup channel — required for Xtensa
    has_stable_toolchain: bool,
    has_gcc_toolchain: bool, // xtensa-*-elf-gcc — required for Xtensa linking
    installed_riscv_targets: Vec<String>,
}

/// The `doctor` flags.
#[derive(Args, Debug, Clone, Default)]
pub struct DoctorArgs {
    #[command(flatten)]
    pub output: FormatArgs,
}

/// Everything a doctor run learned, in the order it is rendered.
struct Report {
    checks: Vec<CheckResult>,
    chips: Vec<ChipRow>,
    all_ok: bool,
}

/// One chip's readiness row.
struct ChipRow {
    name: String,
    /// `xtensa` or `riscv`, the machine spelling.
    arch: &'static str,
    ready: bool,
    /// `Ready`, or the missing pieces.
    reason: String,
}

pub fn run(args: DoctorArgs) -> ExitCode {
    let report = inspect();
    match args.output.format {
        Format::Human => render(&report),
        Format::Json => json::print(&json::doctor(
            report.all_ok,
            report.checks.iter().map(check_json).collect(),
            report.chips.iter().map(chip_json).collect(),
        )),
    }
    if report.all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Probe once, then decide: the four toolchain checks decide `all_ok`; the chip
/// rows only report what those facts mean per part.
fn inspect() -> Report {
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

    let chips = chips::defs()
        .iter()
        .filter(|def| !NOT_YET_SUPPORTED.contains(&def.name.as_str()))
        .map(|def| {
            let (ready, reason) = chip_status(def, &env);
            ChipRow {
                name: display_name(&def.name),
                arch: if def.is_xtensa() { "xtensa" } else { "riscv" },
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

fn render(report: &Report) {
    println!();
    println!("🔬 espforge doctor — environment check");
    println!("{}", "─".repeat(50));
    println!();

    for check in &report.checks {
        let icon = match &check.status {
            Status::Ok => "✅",
            Status::Warning(_) => "⚠️ ",
            Status::Missing => "❌",
        };

        let version_str = check
            .version
            .as_deref()
            .map(|v| format!("  ({})", v))
            .unwrap_or_default();

        println!("  {} {}{}", icon, check.name, version_str);

        match &check.status {
            Status::Ok => {}
            Status::Warning(msg) => {
                println!("       {}", msg);
            }
            Status::Missing => {}
        }

        if let Some(note) = check.note {
            println!("       ℹ️  {}", note);
        }
    }

    println!();
    if report.all_ok {
        println!("✨ All checks passed — you're ready to use espforge!");
    } else {
        println!("⚡ Some issues were found. See above for details.");
        println!();
        println!("  Quick fix:");
        println!("    cargo install cargo-binstall");
        println!("    cargo binstall espup");
        println!("    espup install");
        println!("    rustup target add riscv32imc-unknown-none-elf");
        println!("    rustup target add riscv32imac-unknown-none-elf");
    }

    println!();
    println!("📋 Chip readiness summary");
    println!("{}", "─".repeat(50));
    println!();

    let name_w = 10;
    let arch_w = 9;

    println!(
        "  {:<name_w$}  {:<arch_w$}  Status",
        "Chip",
        "Arch",
        name_w = name_w,
        arch_w = arch_w,
    );
    println!("  {}", "─".repeat(46));

    for row in &report.chips {
        let icon = if row.ready { "✅" } else { "❌" };
        println!(
            "  {:<name_w$}  {:<arch_w$}  {} {}",
            row.name,
            arch_label(row.arch),
            icon,
            row.reason,
            name_w = name_w,
            arch_w = arch_w,
        );
    }

    println!();
}

fn arch_label(arch: &str) -> &'static str {
    match arch {
        "xtensa" => "Xtensa",
        _ => "RISC-V",
    }
}

/// The datasheet-style name for a chip id (`esp32c3` -> `ESP32-C3`).
fn display_name(name: &str) -> String {
    match name.strip_prefix("esp32") {
        Some("") => "ESP32".to_string(),
        Some(suffix) => format!("ESP32-{}", suffix.to_ascii_uppercase()),
        None => name.to_uppercase(),
    }
}

fn status_name(status: &Status) -> &'static str {
    match status {
        Status::Ok => "ok",
        Status::Warning(_) => "warning",
        Status::Missing => "missing",
    }
}

fn check_json(check: &CheckResult) -> Value {
    json::doctor_check(
        check.name,
        status_name(&check.status),
        check.version.as_deref(),
        check.note,
    )
}

fn chip_json(row: &ChipRow) -> Value {
    json::doctor_chip(&row.name, row.arch, row.ready, &row.reason)
}

/// Probe the environment once and return a shared state struct used by all checks.
fn probe_environment() -> EnvState {
    let has_cargo = run_version_cmd("cargo", &["--version"]).is_some();
    let has_gcc_toolchain = run_version_cmd("xtensa-esp-elf-gcc", &["--version"]).is_some()
        || run_version_cmd("xtensa-esp32-elf-gcc", &["--version"]).is_some();

    let toolchain_list = Command::new("rustup")
        .args(["toolchain", "list"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let has_esp_toolchain = toolchain_list.lines().any(|l| l.starts_with("esp"));
    let has_stable_toolchain = toolchain_list.lines().any(|l| l.starts_with("stable"));

    let installed_riscv_targets = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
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

/// Whether one chip is ready, and why not.
fn chip_status(def: &ChipDef, env: &EnvState) -> (bool, String) {
    let base_ok = env.has_cargo;

    if def.is_xtensa() {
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
        let target = def.target().unwrap_or("");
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
            missing.push(format!("{} (rustup target add {})", target, target));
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
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .find(|l| l.starts_with("esp"))
                    .map(|l| l.trim().to_string())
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
    // The targets and the chips that need them come from the one registry: a
    // new RISC-V part adds a row without editing this function.
    let mut targets: Vec<(&'static str, Vec<String>)> = Vec::new();
    for def in chips::defs()
        .iter()
        .filter(|def| !NOT_YET_SUPPORTED.contains(&def.name.as_str()))
    {
        if def.is_xtensa() {
            continue;
        }
        let Some(target) = def.target() else {
            continue;
        };
        match targets.iter_mut().find(|(known, _)| *known == target) {
            Some((_, named)) => named.push(display_name(&def.name)),
            None => targets.push((target, vec![display_name(&def.name)])),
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
            .map(|(t, _)| *t)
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
            .map(|m| {
                let target = m.split_whitespace().next().unwrap_or("");
                format!("rustup target add {}", target)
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

/// Run a command and return the first line of stdout, trimmed.
fn run_version_cmd(program: &str, args: &[&str]) -> Option<String> {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8(o.stdout)
                .ok()
                .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        })
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `doctor` prints these names; a chip id with an unknown shape must not
    /// lose its suffix.
    #[test]
    fn the_display_names_are_the_datasheet_names() {
        assert_eq!(display_name("esp32"), "ESP32");
        assert_eq!(display_name("esp32c3"), "ESP32-C3");
        assert_eq!(display_name("esp32s31"), "ESP32-S31");
    }

    #[test]
    fn probe_environment_does_not_panic() {
        let env = probe_environment();
        // Cargo must exist in test execution environment
        assert!(env.has_cargo);
    }

    #[test]
    fn every_chip_row_has_a_machine_arch() {
        let report = inspect();
        assert!(!report.chips.is_empty());
        for row in &report.chips {
            assert!(
                row.arch == "xtensa" || row.arch == "riscv",
                "{}: {}",
                row.name,
                row.arch
            );
            assert!(!arch_label(row.arch).is_empty());
        }
    }

    #[test]
    fn the_json_rows_mirror_the_report() {
        let report = inspect();
        for (check, value) in report
            .checks
            .iter()
            .zip(report.checks.iter().map(check_json))
        {
            assert_eq!(value["name"], check.name);
            assert_eq!(value["status"], status_name(&check.status));
        }
        for (row, value) in report.chips.iter().zip(report.chips.iter().map(chip_json)) {
            assert_eq!(value["name"], row.name.as_str());
            assert_eq!(value["ready"], row.ready);
        }
    }
}
