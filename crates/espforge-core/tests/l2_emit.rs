//! Phase 4 gate tests: direct base emission from a sealed board and schema.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use espforge_core::l0::consts::LogLevel;
use espforge_core::l0::options::Options;
use espforge_core::l1::catalogue::schema;
use espforge_core::l1::espf::{ParsedNode, parse_espf};
use espforge_core::l2::core::{Console, CoreSettings, FlashSize, LoggerConfig, OtaMeta, Runtime};
use espforge_core::l2::dispatch::lower;
use espforge_core::l2::emit::{EmitError, GeneratedBase, generate};
use espforge_core::l2::options::{Answers, answers_from_node, derived_inputs, resolve};
use espforge_core::l2::session::Session;

const FIXED_PATHS: [&str; 8] = [
    ".cargo/config.toml",
    ".cargo/esp-config.toml",
    "Cargo.toml",
    "build.rs",
    "rust-toolchain.toml",
    "src/bin/main.rs",
    "src/generated.rs",
    "src/lib.rs",
];

fn base_core(runtime: Runtime) -> CoreSettings {
    CoreSettings {
        name: "emit_test".into(),
        description: Some("Emit test project".into()),
        chip: "esp32c3".into(),
        runtime,
        console: Console::Uart,
        ota: None,
        logger: None,
    }
}

fn generated_with(
    src: &str,
    session: &Session,
    runtime_path: Option<&str>,
    source_dir: Option<&str>,
    tweak: impl FnOnce(&mut Options),
) -> Result<GeneratedBase, String> {
    let parsed = parse_espf(src);
    let section = |key: &str| -> &[ParsedNode<'_>] {
        parsed.sections.get(key).map(Vec::as_slice).unwrap_or(&[])
    };
    let espforge = section("espforge");
    let peripherals = section("peripherals");
    let (core, options_node) =
        espforge_core::l2::core::core_from_section(0, espforge).map_err(|d| format!("{d:#?}"))?;
    let answers =
        answers_from_node(session.schema(), options_node, 0..0).map_err(|d| format!("{d:#?}"))?;
    let derived = derived_inputs(espforge, peripherals);
    let mut options = resolve(&core, &answers, &derived).map_err(|d| format!("{d:#?}"))?;
    tweak(&mut options);
    let lowered = lower(
        core,
        options,
        peripherals,
        section("devices"),
        section("services"),
        session,
    )
    .map_err(|d| format!("{d:#?}"))?;
    generate(&lowered.board, session.schema(), runtime_path, source_dir)
        .map_err(|error| error.to_string())
}

fn generated(src: &str, tweak: impl FnOnce(&mut Options)) -> GeneratedBase {
    generated_with(src, &Session::bundled(), None, None, tweak).unwrap_or_else(|e| panic!("{e}"))
}

fn minimal_source() -> String {
    "# espforge\n  <project name=\"emit_test\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n".to_string()
}

fn source_with_runtime(runtime: &str) -> String {
    minimal_source().replace(
        "<runtime type=\"blocking\" />",
        &format!("<runtime type=\"{runtime}\" />"),
    )
}

fn expected_paths(wokwi: bool, ota: bool) -> Vec<String> {
    let mut paths: Vec<String> = FIXED_PATHS.iter().map(|path| path.to_string()).collect();
    if wokwi {
        paths.push("diagram.json".to_string());
        paths.push("wokwi.toml".to_string());
    }
    if ota {
        paths.push("partitions.csv".to_string());
    }
    paths.sort();
    paths
}

fn artifact<'a>(base: &'a GeneratedBase, path: &str) -> &'a str {
    base.artifact(path)
        .unwrap_or_else(|| panic!("missing `{path}`"))
        .content
        .as_str()
}

#[test]
fn base_file_set_matches_every_option_cell() {
    let source = minimal_source();
    for (runtime, runtime_src, wokwi, ota, logger) in [
        (Runtime::Blocking, "blocking", false, false, None),
        (Runtime::Blocking, "blocking", true, false, None),
        (
            Runtime::Blocking,
            "blocking",
            false,
            false,
            Some(LoggerConfig {
                level: LogLevel::Info,
                drivers: Some(LogLevel::Warn),
                network: None,
                hal: None,
            }),
        ),
        (
            Runtime::Blocking,
            "blocking",
            false,
            false,
            Some(LoggerConfig {
                level: LogLevel::Off,
                drivers: None,
                network: None,
                hal: None,
            }),
        ),
        (Runtime::Embassy, "embassy", false, false, None),
        (Runtime::Embassy, "embassy", true, false, None),
        (
            Runtime::Embassy,
            "embassy",
            true,
            true,
            Some(LoggerConfig {
                level: LogLevel::Info,
                drivers: None,
                network: None,
                hal: None,
            }),
        ),
        (
            Runtime::Embassy,
            "embassy",
            false,
            true,
            Some(LoggerConfig {
                level: LogLevel::Off,
                drivers: None,
                network: None,
                hal: None,
            }),
        ),
    ] {
        let src = if runtime_src == "embassy" {
            source_with_runtime(runtime_src)
        } else {
            source.clone()
        };
        // Build through CoreSettings so OTA/logger project settings resolve.
        let mut core = base_core(runtime);
        core.ota = ota.then_some(OtaMeta {
            flash_size: FlashSize::Mb4,
            rollback: true,
        });
        core.logger = logger;
        let parsed = parse_espf(&src);
        let section = |key: &str| -> &[ParsedNode<'_>] {
            parsed.sections.get(key).map(Vec::as_slice).unwrap_or(&[])
        };
        let derived = derived_inputs(section("espforge"), section("peripherals"));
        let mut options = resolve(&core, &Answers::empty(0..0), &derived).unwrap();
        options.set(Options::WOKWI, wokwi);
        options.set(Options::OTA, ota);
        let lowered = lower(
            core,
            options,
            section("peripherals"),
            section("devices"),
            section("services"),
            &Session::bundled(),
        )
        .unwrap();
        let generated = generate(&lowered.board, schema(), None, None).unwrap();
        let expected = expected_paths(wokwi, ota);
        let actual: Vec<String> = generated.paths().into_iter().map(str::to_string).collect();
        assert_eq!(
            actual, expected,
            "files for {runtime:?} wokwi={wokwi} ota={ota}"
        );
        assert_eq!(
            generated.artifacts.first().unwrap().path,
            ".cargo/config.toml"
        );
        // Every artifact writes deterministically.
        let again = generate(&lowered.board, schema(), None, None).unwrap();
        assert_eq!(generated, again);
    }
}

#[test]
fn outputs_parse_as_json_and_toml_and_match_profile() {
    let source = source_with_runtime("embassy");
    let mut core = base_core(Runtime::Embassy);
    core.ota = Some(OtaMeta {
        flash_size: FlashSize::Mb4,
        rollback: false,
    });
    core.logger = Some(LoggerConfig {
        level: LogLevel::Debug,
        drivers: Some(LogLevel::Warn),
        network: Some(LogLevel::Error),
        hal: Some(LogLevel::Info),
    });
    let parsed = parse_espf(&source);
    let section = |key: &str| -> &[ParsedNode<'_>] {
        parsed.sections.get(key).map(Vec::as_slice).unwrap_or(&[])
    };
    let derived = derived_inputs(section("espforge"), section("peripherals"));
    let options = resolve(&core, &Answers::empty(0..0), &derived).unwrap();
    let lowered = lower(
        core,
        options,
        section("peripherals"),
        section("devices"),
        section("services"),
        &Session::bundled(),
    )
    .unwrap();
    let base = generate(&lowered.board, schema(), None, None).unwrap();
    for path in [
        ".cargo/config.toml",
        ".cargo/esp-config.toml",
        "Cargo.toml",
        "rust-toolchain.toml",
        "wokwi.toml",
    ] {
        let text = artifact(&base, path);
        let doc = text
            .parse::<toml_edit::DocumentMut>()
            .unwrap_or_else(|error| panic!("{path}: {error}\n{text}"));
        if path == "Cargo.toml" {
            assert_eq!(doc["package"]["name"].as_str(), Some("emit_test"));
            assert_eq!(doc["package"]["edition"].as_str(), Some("2024"));
            assert_eq!(doc["package"]["rust-version"].as_str(), Some("1.95"));
            assert!(
                doc["dependencies"]["espforge-runtime"]["features"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item.as_str() == Some("ota"))
            );
            assert!(doc["dependencies"].get("esp-radio").is_none());
        }
        if path == ".cargo/config.toml" {
            assert_eq!(
                doc["target"]["riscv32imc-unknown-none-elf"]["runner"].as_str(),
                Some(
                    "espflash flash --monitor --chip esp32c3 --partition-table ./partitions.csv --erase-parts otadata"
                )
            );
            assert_eq!(
                doc["build"]["target"].as_str(),
                Some("riscv32imc-unknown-none-elf")
            );
        }
        if path == ".cargo/esp-config.toml" {
            assert_eq!(
                doc["env"]["ESP_LOG"].as_str(),
                Some(
                    "debug,espforge_drivers=warn,ssd1306=warn,sky_ili9341=warn,esp_radio=error,smoltcp=error,embassy_net=error,espforge_runtime::hw::wifi=error,esp_hal=info,esp_rtos=info,esp_bootloader_esp_idf=info,esp_println=info,esp_alloc=info,esp_backtrace=info,esp_hal_ota=info,esp_storage=info"
                )
            );
        }
    }
    let diagram: serde_json::Value =
        serde_json::from_str(artifact(&base, "diagram.json")).expect("valid diagram JSON");
    assert_eq!(diagram["version"], 1);
    assert_eq!(diagram["parts"][0]["type"], "board-esp32-c3-devkitm-1");
    assert!(base.artifact("partitions.csv").is_some());
}

#[test]
fn generated_rust_has_no_unsafe_or_clone_unchecked() {
    let cases = [
        minimal_source(),
        include_str!("../../../examples/01.Basics/blink/example.espf.txt").to_string(),
        include_str!("../../../examples/04.Communication/i2c_multi/example.espf.txt").to_string(),
        include_str!("../../../examples/04.Communication/uart_example/example.espf.txt")
            .to_string(),
        include_str!("../../../examples/04.Communication/spi_example/example.espf.txt").to_string(),
        include_str!("../../../examples/05.Networking/wifi_station/example.espf.txt").to_string(),
        include_str!("../../../examples/05.Networking/ota_update/example.espf.txt").to_string(),
        include_str!("../../../examples/06.Displays/ssd1306/example.espf.txt").to_string(),
    ];
    for source in cases {
        let base = generated(&source, |_| {});
        for artifact in &base.artifacts {
            if artifact.path.ends_with(".rs") {
                assert!(!artifact.content.contains("unsafe"), "{}", artifact.path);
                assert!(
                    !artifact.content.contains("clone_unchecked"),
                    "{}",
                    artifact.path
                );
            }
        }
    }
}

#[test]
fn legacy_emitter_types_are_absent_from_espforge_core() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_files(&root, &mut files);
    assert!(!files.is_empty());
    for path in files {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        for banned in [
            "syn",
            "quote",
            "prettyplease",
            "EmitPlan",
            "EmitParts",
            "FilePlan",
        ] {
            if banned == "syn" || banned == "quote" {
                // Only report actual imports, not words such as `syntax`.
                continue;
            }
            assert!(!text.contains(banned), "{}: {banned}", path.display());
        }
        if text.lines().any(|line| {
            let line = line.trim();
            line.starts_with("use syn::")
                || line.starts_with("use quote::")
                || line.starts_with("use prettyplease::")
        }) {
            panic!("legacy crate import in {}", path.display());
        }
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn mapped_types_deferred_factories_and_dependencies_render() {
    let oled = include_str!("../../../examples/06.Displays/ssd1306/example.espf.txt");
    let base = generated(oled, |_| {});
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(
        generated_rs.contains("espforge_drivers::Ssd1306Display<espforge_drivers::Oled128x64>"),
        "{generated_rs}"
    );
    assert!(generated_rs.contains("espforge_drivers::Oled128x64,"));
    assert!(artifact(&base, "Cargo.toml").contains("embedded-graphics = \"0.8.1\""));

    let multi = include_str!("../../../examples/04.Communication/i2c_multi/example.espf.txt");
    let base = generated(multi, |_| {});
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(
        generated_rs
            .contains("pub oled: espforge_drivers::Ssd1306Display<espforge_drivers::Oled128x64>")
    );
    assert!(generated_rs.contains("pub air: espforge_runtime::Deferred<AirFactory>"));
    assert!(generated_rs.contains("impl espforge_runtime::DeferredInit for AirFactory"));
    assert!(generated_rs.contains("static __I2C0_STORAGE"));
    assert_eq!(generated_rs.matches("__I2C0_STORAGE").count(), 2);

    let async_oled = source_with_runtime("embassy")
        .replace("# peripherals\n", "# peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n")
        .replace(
            "# devices\n",
            "# devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x32\" rotation=\"180\" />\n",
        );
    let base = generated(&async_oled, |_| {});
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(generated_rs.contains("AsyncSsd1306Display<espforge_drivers::Oled128x32>"));
    assert!(generated_rs.contains("DisplayRotation::Rotate180"));
    assert!(generated_rs.contains("impl espforge_runtime::AsyncDeferredInit for OledFactory"));
    assert!(generated_rs.contains(".await"));
    assert!(
        artifact(&base, "Cargo.toml")
            .contains("espforge-drivers = { version = \"0.9.7\", features = [\"ssd1306-async\"] }")
    );

    let wifi = include_str!("../../../examples/05.Networking/wifi_station/example.espf.txt");
    let base = generated(wifi, |_| {});
    let cargo = artifact(&base, "Cargo.toml");
    assert!(cargo.contains("features = [\"embassy\", \"wifi\"]"));
    assert!(cargo.contains("esp-radio = { version = \"1.0.0-beta.1\""));
    assert!(artifact(&base, "src/generated.rs").contains("WifiStation::new"));
    assert!(artifact(&base, "src/bin/main.rs").contains("services.home.start(WIFI, &spawner)"));
}

#[test]
fn custom_driver_steps_and_relative_paths_render() {
    let manifest = r##"
driver "stepper" {
    format_version 2
    summary "Stepper"
    category "sensor"
    dependency "stepper-crate" { path "../vendor/stepper" }
    bus "i2c" { address allowed="0x40..=0x41" }
    codegen {
        runtime "blocking" {
            type "stepper_crate::Stepper<{mode}>"
            constructor "stepper_crate::Stepper::new({bus_device}, {address}, {mode})"
            endpoint "stepper_crate::Endpoint"
            then {
                call "begin({mode})"
                fallible #true
            }
            then {
                call "configure({address})"
                rebind #true
                fallible #false
            }
        }
        map "mode" {
            "fast" { type "stepper_crate::Fast" }
            "slow" { type "stepper_crate::Slow" }
        }
    }
    attr "mode" kind="choice" default="fast" { choices "fast" "slow" }
    attr "init" kind="choice" default="boot" { choices "boot" "deferred" }
    example "minimal" #"<stepper id="step" bus="$i2c0" address="0x40" />"#
}
"##;
    let session = Session::compose(&[(
        "/work/project/local/stepper.kdl".to_string(),
        manifest.to_string(),
    )])
    .unwrap();
    let source = minimal_source()
        .replace(
            "# peripherals\n",
            "# peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n",
        )
        .replace(
            "# devices\n",
            "# devices\n  <stepper id=\"step\" bus=\"$i2c0\" address=\"0x40\" mode=\"slow\" />\n",
        );
    let base = generated_with(&source, &session, None, Some("/work/project"), |_| {}).unwrap();
    // Source manifest in /work/project/local resolves ../vendor/stepper there.
    let cargo = artifact(&base, "Cargo.toml");
    assert!(
        cargo.contains("stepper-crate = { path = \"/work/project/vendor/stepper\" }"),
        "{cargo}"
    );
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(generated_rs.contains("stepper_crate::Stepper<stepper_crate::Slow>"));
    assert!(
        generated_rs
            .contains("begin(stepper_crate::Slow).map_err(|_| espforge_runtime::DeviceError")
    );
    assert!(generated_rs.contains("configure(64)"));

    let deferred_source = source.replace("mode=\"slow\"", "mode=\"fast\" init=\"deferred\"");
    let base = generated_with(
        &deferred_source,
        &session,
        None,
        Some("/work/project"),
        |_| {},
    )
    .unwrap();
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(generated_rs.contains("impl espforge_runtime::DeferredInit for StepFactory"));
    assert!(generated_rs.contains("self.endpoint, 64, stepper_crate::Fast"));
    assert!(generated_rs.contains("step_device.begin(stepper_crate::Fast)"));
}

#[test]
fn runtime_path_is_rendered_as_a_pure_data_path() {
    let base = generated_with(
        &minimal_source(),
        &Session::bundled(),
        Some("/work/espforge-runtime"),
        None,
        |_| {},
    )
    .unwrap();
    let cargo = artifact(&base, "Cargo.toml");
    assert!(
        cargo.contains(
            "espforge-runtime = { path = \"/work/espforge-runtime\", version = \"0.9.7\" }"
        )
    );
}

#[test]
fn reserve_and_logger_and_silence_render() {
    let reserve = minimal_source().replace(
        "# peripherals\n",
        "# peripherals\n  <reserve id=\"raw\" peripherals+=\"UART1\" pins+=\"20\" pins+=\"21\" />\n",
    );
    let base = generated(&reserve, |_| {});
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(generated_rs.contains("pub struct ReservedRaw"));
    assert!(generated_rs.contains("pub uart1: esp_hal::peripherals::UART1<'static>,"));
    assert!(generated_rs.contains("pub gpio20: esp_hal::peripherals::GPIO20<'static>,"));
    assert!(artifact(&base, "src/lib.rs").contains("pub raw: generated::ReservedRaw,"));
    assert!(artifact(&base, "src/bin/main.rs").contains(
        "let esp_hal::peripherals::Peripherals { GPIO20, GPIO21, UART1, .. } = peripherals;"
    ));

    let mut core = base_core(Runtime::Blocking);
    core.logger = Some(LoggerConfig {
        level: LogLevel::Off,
        drivers: None,
        network: None,
        hal: None,
    });
    let silent_source = minimal_source();
    let parsed = parse_espf(&silent_source);
    let section = |key: &str| -> &[ParsedNode<'_>] {
        parsed.sections.get(key).map(Vec::as_slice).unwrap_or(&[])
    };
    let derived = derived_inputs(section("espforge"), section("peripherals"));
    let options = resolve(&core, &Answers::empty(0..0), &derived).unwrap();
    let lowered = lower(
        core,
        options,
        section("peripherals"),
        section("devices"),
        section("services"),
        &Session::bundled(),
    )
    .unwrap();
    let base = generate(&lowered.board, schema(), None, None).unwrap();
    let cargo = artifact(&base, "Cargo.toml");
    assert!(cargo.contains(
        "log = { version = \"0.4.27\", features = [\"max_level_off\", \"release_max_level_off\"] }"
    ), "{cargo}");
    assert!(
        cargo
            .contains("esp-hal = { version = \"~1.2.2\", features = [\"esp32c3\", \"unstable\"] }")
    );
    let generated_rs = artifact(&base, "src/generated.rs");
    assert!(!generated_rs.contains("LOGGER"));
    assert!(!generated_rs.contains("LOG_FILTERS"));
    assert!(artifact(&base, "src/bin/main.rs").contains("logger disabled"));
    assert_eq!(
        artifact(&base, ".cargo/esp-config.toml"),
        "# Keep user/runtime configuration values in this file.\n[env]\nESP_LOG=\"off\"\n"
    );
}

const GOLDEN_CASES: &[(&str, &str)] = &[
    (
        "helloworld",
        include_str!("../../../examples/01.Basics/helloworld/example.espf.txt"),
    ),
    (
        "blink",
        include_str!("../../../examples/01.Basics/blink/example.espf.txt"),
    ),
    (
        "i2c_multi",
        include_str!("../../../examples/04.Communication/i2c_multi/example.espf.txt"),
    ),
    (
        "uart_example",
        include_str!("../../../examples/04.Communication/uart_example/example.espf.txt"),
    ),
    (
        "spi_example",
        include_str!("../../../examples/04.Communication/spi_example/example.espf.txt"),
    ),
    (
        "wifi_station",
        include_str!("../../../examples/05.Networking/wifi_station/example.espf.txt"),
    ),
    (
        "ota_update",
        include_str!("../../../examples/05.Networking/ota_update/example.espf.txt"),
    ),
    (
        "ssd1306",
        include_str!("../../../examples/06.Displays/ssd1306/example.espf.txt"),
    ),
];

fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

#[test]
fn goldens_match_approved_outputs() {
    let root = golden_root();
    let update = std::env::var_os("UPDATE_GOLDENS").is_some();
    for (name, source) in GOLDEN_CASES {
        let base = generated(source, |_| {});
        let dir = root.join(name);
        let map: BTreeMap<String, String> = base
            .artifacts
            .iter()
            .map(|artifact| (artifact.path.clone(), artifact.content.clone()))
            .collect();
        if update {
            if dir.exists() {
                fs::remove_dir_all(&dir).unwrap();
            }
            for (path, content) in &map {
                let target = dir.join(path);
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(&target, content).unwrap();
            }
            continue;
        }
        let mut files = Vec::new();
        collect_files(&dir, &mut files);
        let mut actual = BTreeMap::new();
        for file in files {
            let relative = file
                .strip_prefix(&dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            actual.insert(relative, fs::read_to_string(&file).unwrap());
        }
        assert_eq!(
            actual.keys().collect::<Vec<_>>(),
            map.keys().collect::<Vec<_>>(),
            "golden file set for {name}"
        );
        for (path, expected) in &map {
            assert_eq!(
                actual.get(path).unwrap(),
                expected,
                "golden mismatch: {name}/{path}"
            );
        }
    }
}

#[test]
fn emission_errors_use_e1301() {
    // A board lowered against the full schema cannot emit against a schema
    // missing its resource blocks: the failure is an internal E1301.
    let source = include_str!("../../../examples/06.Displays/ssd1306/example.espf.txt");
    let parsed = parse_espf(source);
    let section = |key: &str| -> &[ParsedNode<'_>] {
        parsed.sections.get(key).map(Vec::as_slice).unwrap_or(&[])
    };
    let core = base_core(Runtime::Blocking);
    let derived = derived_inputs(section("espforge"), section("peripherals"));
    let options = resolve(&core, &Answers::empty(0..0), &derived).unwrap();
    let lowered = lower(
        core,
        options,
        section("peripherals"),
        section("devices"),
        section("services"),
        &Session::bundled(),
    )
    .unwrap();
    let mut partial = schema().clone();
    partial
        .element_mut("i2c")
        .unwrap()
        .peripheral
        .as_mut()
        .unwrap()
        .codegen = None;
    let error: EmitError = generate(&lowered.board, &partial, None, None).unwrap_err();
    assert_eq!(error.code, "E1301");
    assert!(!error.message.is_empty());
}
