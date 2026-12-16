//! `.cargo/config.toml`, `.cargo/esp-config.toml` and `rust-toolchain.toml`.
//!
//! These replace the three template files of the same names. All three are
//! rewritten every build; a project that wants different values puts its own
//! copy next to the `.espf` and the overlay layer replaces this output.
//!
//! `esp-config.toml` is static text; it is here so one module owns the whole
//! `.cargo` directory. The comments in `config.toml` explain a real choice
//! (frame pointers cost performance but give backtraces), so they are kept as
//! decor above the key they belong to rather than dropped with the template.

use crate::codegen::values;
use anyhow::{Context, Result};
use espforge_ir::ResolvedOptions;
use toml_edit::{Array, DocumentMut, Item, Table, Value, value};

use super::chip::Chip;

/// The emitted `.cargo/config.toml`.
pub fn cargo_config(opts: &ResolvedOptions, chip: &Chip) -> Result<String> {
    let mut doc = DocumentMut::new();
    doc["include"] = value(array(&["esp-config.toml"]));
    if let Some(mut key) = doc.as_table_mut().key_mut("include") {
        key.leaf_decor_mut().set_prefix(
            "# Keep compilation settings in this file and user/runtime settings in `esp-config.toml`.\n",
        );
    }

    let mut target = Table::new();
    // `[target.<triple>]` is the header; the parent stays implicit.
    target.set_implicit(true);
    let mut entry = Table::new();
    entry["runner"] = value(runner(opts, chip));
    target[chip.rust_target.as_str()] = Item::Table(entry);
    doc["target"] = Item::Table(target);

    let mut build = Table::new();
    build["rustflags"] = value(flags(opts, chip));
    if chip.riscv()
        && let Some(mut key) = build.key_mut("rustflags")
    {
        key.leaf_decor_mut().set_prefix(
            "# Required to obtain backtraces (e.g. when using the \"esp-backtrace\" crate.)\n\
             # NOTE: May negatively impact performance of produced code\n",
        );
    }
    build["target"] = value(chip.rust_target.as_str());
    doc["build"] = Item::Table(build);

    let mut unstable = Table::new();
    unstable["build-std"] = value(array(if opts.is_on("alloc") {
        &["alloc", "core"]
    } else {
        &["core"]
    }));
    doc["unstable"] = Item::Table(unstable);

    Ok(doc.to_string())
}

fn runner(opts: &ResolvedOptions, chip: &Chip) -> String {
    if opts.is_on("probe-rs") {
        format!(
            "probe-rs run --chip={} --preverify --always-print-stacktrace --no-location",
            chip.name
        )
    } else if opts.is_on("ota") {
        // A fresh USB flash must use the two-slot table and clear `otadata`:
        // otherwise the bootloader may still point at the other slot.
        format!(
            "espflash flash --monitor --chip {} --partition-table ./partitions.csv --erase-parts otadata",
            chip.name
        )
    } else {
        format!("espflash flash --monitor --chip {}", chip.name)
    }
}

fn flags(opts: &ResolvedOptions, chip: &Chip) -> Array {
    let mut flags = if chip.xtensa() {
        array(&["-C", "link-arg=-nostartfiles"])
    } else {
        array(&["-C", "force-frame-pointers"])
    };
    if opts.is_on("stack-smashing-protection") {
        flags.push("-Z");
        flags.push("stack-protector=all");
    }
    flags
}

/// Append `--partition-table partitions.csv` to the espflash runner.
///
/// A project with a `partitions.csv` is flashed with that table, so a custom
/// layout (data partitions, asymmetric OTA slots) is not silently ignored.
/// Called by the overlay layer, which is what knows whether the project has
/// one; a runner that already names a table is left alone, so the flag is
/// appended at most once.
pub fn with_partition_table(config: &str) -> Result<String> {
    let mut doc = config
        .parse::<DocumentMut>()
        .context("generated `.cargo/config.toml` is not valid TOML")?;
    let Some(targets) = doc["target"].as_table_mut() else {
        return Ok(doc.to_string());
    };
    for (_, entry) in targets.iter_mut() {
        let Some(runner) = entry.as_table_mut().and_then(|t| t.get_mut("runner")) else {
            continue;
        };
        let Some(value) = runner.as_value_mut() else {
            continue;
        };
        let patched = value
            .as_str()
            .filter(|runner| !runner.contains("--partition-table"))
            .map(|runner| format!("{runner} --partition-table partitions.csv"));
        if let Some(patched) = patched {
            *value = Value::from(patched);
        }
    }
    Ok(doc.to_string())
}

/// The emitted `rust-toolchain.toml`.
pub fn toolchain(chip: &Chip) -> Result<String> {
    let mut toolchain = Table::new();
    if chip.riscv() {
        toolchain["channel"] = value("stable");
        toolchain["components"] = value(array(&["rust-src"]));
        toolchain["targets"] = value(array(&[chip.rust_target.as_str()]));
    } else {
        // espup's `esp` channel carries the Xtensa fork of the toolchain.
        toolchain["channel"] = value("esp");
    }
    let mut doc = DocumentMut::new();
    doc["toolchain"] = Item::Table(toolchain);
    Ok(doc.to_string())
}

/// The emitted `.cargo/esp-config.toml`, replaced by a project's own
/// `esp-config.toml` when it has one.
///
/// `ESP_LOG` is esp-println's own filter. It is kept in step with `<logger>` so
/// a project that goes back to `init_logger_from_env()` — or reads the value
/// through `esp-config` — filters exactly what the generated logger would.
/// Without `<logger>` the file is the static `ESP_LOG="info"` it has always
/// been.
pub fn esp_config(opts: &ResolvedOptions) -> String {
    let level = match values::logger_config(opts) {
        Ok(Some(logger)) => super::emit::esp_log(logger),
        Ok(None) => "info".to_string(),
        Err(_) => "info".to_string(),
    };
    format!("# Keep user/runtime configuration values in this file.\n[env]\nESP_LOG=\"{level}\"\n")
}

fn array(items: &[&str]) -> Array {
    let mut array = Array::new();
    for item in items {
        array.push(*item);
    }
    array
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::test_support::{case, chip};
    use espforge_schema::{FlashSize, LogLevel, LoggerConfig, OtaMeta, Runtime};
    use toml_edit::DocumentMut;

    fn parse(text: &str) -> DocumentMut {
        text.parse().unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn config(chip_name: &str, flags: &[(&str, &str)]) -> DocumentMut {
        let case = case(chip_name, Runtime::Blocking, true, flags, &[]);
        parse(&cargo_config(&case.opts, &chip(chip_name)).unwrap())
    }

    #[test]
    fn a_riscv_project_gets_espflash_and_frame_pointers() {
        let doc = config("esp32c3", &[]);
        assert_eq!(
            doc["target"]["riscv32imc-unknown-none-elf"]["runner"].as_str(),
            Some("espflash flash --monitor --chip esp32c3")
        );
        assert_eq!(
            doc["build"]["target"].as_str(),
            Some("riscv32imc-unknown-none-elf")
        );
        let flags: Vec<&str> = doc["build"]["rustflags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(flags, vec!["-C", "force-frame-pointers"]);
        assert_eq!(doc["include"][0].as_str(), Some("esp-config.toml"));
    }

    #[test]
    fn an_xtensa_project_gets_the_no_startfiles_link_argument() {
        let doc = config("esp32s3", &[]);
        let flags: Vec<&str> = doc["build"]["rustflags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(flags, vec!["-C", "link-arg=-nostartfiles"]);
    }

    #[test]
    fn probe_rs_replaces_the_runner_and_stack_protection_appends_flags() {
        let doc = config(
            "esp32c3",
            &[("probe-rs", "true"), ("stack-smashing-protection", "true")],
        );
        assert_eq!(
            doc["target"]["riscv32imc-unknown-none-elf"]["runner"].as_str(),
            Some("probe-rs run --chip=esp32c3 --preverify --always-print-stacktrace --no-location")
        );
        let flags: Vec<&str> = doc["build"]["rustflags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            flags,
            vec!["-C", "force-frame-pointers", "-Z", "stack-protector=all"]
        );
    }

    #[test]
    fn build_std_follows_the_alloc_option() {
        let off = case("esp32c3", Runtime::Blocking, false, &[], &[]);
        let doc = parse(&cargo_config(&off.opts, &chip("esp32c3")).unwrap());
        let std: Vec<&str> = doc["unstable"]["build-std"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(std, vec!["core"]);
    }

    #[test]
    fn the_toolchain_is_stable_plus_rust_src_on_riscv_and_esp_on_xtensa() {
        let riscv = parse(&toolchain(&chip("esp32c3")).unwrap());
        assert_eq!(riscv["toolchain"]["channel"].as_str(), Some("stable"));
        assert_eq!(
            riscv["toolchain"]["components"][0].as_str(),
            Some("rust-src")
        );
        assert_eq!(
            riscv["toolchain"]["targets"][0].as_str(),
            Some("riscv32imc-unknown-none-elf")
        );

        let xtensa = parse(&toolchain(&chip("esp32s3")).unwrap());
        assert_eq!(xtensa["toolchain"]["channel"].as_str(), Some("esp"));
        assert!(xtensa["toolchain"].get("components").is_none());
    }

    /// The overlay layer calls this once; a config that already names a table
    /// (a future backend that writes the flag itself) must not gain a second.
    #[test]
    fn the_partition_table_flag_is_appended_at_most_once() {
        let case = case("esp32c3", Runtime::Blocking, true, &[], &[]);
        let generated = cargo_config(&case.opts, &chip("esp32c3")).unwrap();
        let once = with_partition_table(&generated).unwrap();
        let twice = with_partition_table(&once).unwrap();
        assert_eq!(once, twice);
        assert_eq!(once.matches("--partition-table").count(), 1, "{once}");
        let doc = parse(&once);
        assert_eq!(
            doc["target"]["riscv32imc-unknown-none-elf"]["runner"].as_str(),
            Some("espflash flash --monitor --chip esp32c3 --partition-table partitions.csv")
        );
    }

    /// `<ota />` makes the USB runner use the generated table and erase the
    /// bootloader's slot state.
    #[test]
    fn ota_flashes_the_generated_table_and_erases_otadata() {
        let mut core = crate::codegen::test_support::core("esp32c3");
        core.ota = Some(OtaMeta {
            flash_size: FlashSize::Mb4,
            rollback: true,
        });
        let opts = crate::codegen::test_support::resolve_with_flags(&core, true, &[], &[]);
        let doc = parse(&cargo_config(&opts, &chip("esp32c3")).unwrap());
        assert_eq!(
            doc["target"]["riscv32imc-unknown-none-elf"]["runner"].as_str(),
            Some(
                "espflash flash --monitor --chip esp32c3 --partition-table ./partitions.csv \
                 --erase-parts otadata"
            )
        );
        // The overlay layer must not append a second table flag.
        let patched =
            with_partition_table(&cargo_config(&opts, &chip("esp32c3")).unwrap()).unwrap();
        assert_eq!(patched.matches("--partition-table").count(), 1, "{patched}");
    }

    #[test]
    fn esp_config_is_the_static_file_without_a_logger() {
        let opts =
            crate::codegen::test_support::case("esp32c3", Runtime::Blocking, true, &[], &[]).opts;
        assert_eq!(
            esp_config(&opts),
            "# Keep user/runtime configuration values in this file.\n[env]\nESP_LOG=\"info\"\n"
        );
    }

    /// `<logger>` writes the same filters into `ESP_LOG` that the generated
    /// logger installs, in esp-println's spelling (`off`, not `none`).
    #[test]
    fn esp_log_follows_the_logger_element() {
        let mut core = crate::codegen::test_support::core("esp32c3");
        core.logger = Some(LoggerConfig {
            level: LogLevel::Warn,
            drivers: Some(LogLevel::Debug),
            network: Some(LogLevel::Off),
            hal: Some(LogLevel::Warn),
        });
        let opts = crate::codegen::test_support::resolve_with_flags(&core, true, &[], &[]);
        let text = esp_config(&opts);
        assert!(
            text.contains(
                "ESP_LOG=\"warn,espforge_drivers=debug,ssd1306=debug,sky_ili9341=debug,\
                 esp_radio=off,smoltcp=off,embassy_net=off,espforge_runtime::hw::wifi=off\""
            ),
            "{text}"
        );

        // Silence is the whole string: no rule can re-enable a level.
        core.logger = Some(LoggerConfig {
            level: LogLevel::Off,
            drivers: None,
            network: None,
            hal: None,
        });
        let opts = crate::codegen::test_support::resolve_with_flags(&core, true, &[], &[]);
        assert!(esp_config(&opts).contains("ESP_LOG=\"off\""));
    }
}
