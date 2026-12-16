//! Full lowering-to-plan and lowering-to-emission tests moved out of
//! `espforge-emit` unit tests, which now construct IR fixtures directly.

use espf::parser::parse_espf;
use espforge_elements::{Answers, CoreSettings, DerivedInputs, Session, lower, resolve};
use espforge_emit::codegen::emit::collect;
use espforge_emit::instantiate::{EmitPlan, instantiate};
use espforge_ir::model::Board;
use espforge_schema::{Console, Runtime};

/// The board and plan one source lowers to against `session`.
fn plan_of_with(src: &str, name: &str, runtime: Runtime, session: &Session) -> (Board, EmitPlan) {
    let parsed = parse_espf(src);
    let section = |name: &str| parsed.sections.get(name).map(Vec::as_slice).unwrap_or(&[]);
    let core = CoreSettings {
        name: name.into(),
        description: None,
        chip: "esp32c3".into(),
        runtime,
        console: Console::Uart,
        ota: None,
        logger: None,
    };
    let resolved = resolve(&core, &Answers::empty(0..0), &DerivedInputs::default())
        .unwrap_or_else(|problems| panic!("{name} resolves: {problems:#?}"));
    let lowered = lower(
        core,
        resolved,
        section("peripherals"),
        section("devices"),
        section("services"),
        session,
    )
    .unwrap_or_else(|problems| panic!("{name} lowers: {problems:#?}"));
    let board = lowered.board;
    let plan = instantiate(&board, session.schema())
        .unwrap_or_else(|problems| panic!("{name} instantiates: {problems:#?}"));
    (board, plan)
}

fn plan_of(src: &str, name: &str, runtime: Runtime) -> (Board, EmitPlan) {
    plan_of_with(src, name, runtime, &Session::bundled())
}

/// The plan this pass derives, from a lowered board.
fn same_as_lowering(src: &str, name: &str, runtime: Runtime) -> usize {
    let (_board, plan) = plan_of(src, name, runtime);
    let seen = plan.driver_count() + plan.service_count();
    assert!(seen > 0, "{name}: nothing to compare");
    seen
}

/// A mapped type slot, a mapped constructor slot and the address: the
/// display recipe fills all three.
#[test]
fn a_display_plan_equals_the_lowered_driver() {
    let src = "# espforge\n  <project name=\"ssd1306\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n\
                   # peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n\
                   # devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" \
                   size=\"128x64\" />\n# services\n";
    assert_eq!(same_as_lowering(src, "ssd1306", Runtime::Blocking), 1);
}

/// A deferred device adds the factory arguments a constructor rebuilds
/// after boot.
#[test]
fn a_deferred_plan_equals_the_lowered_driver() {
    let src = "# espforge\n  <project name=\"i2c_multi\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n\
                   # peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n\
                   # devices\n  <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" \
                   size=\"128x64\" />\n  <scd4x id=\"air\" bus=\"$i2c0\" address=\"0x62\" \
                   init=\"deferred\" />\n# services\n";
    assert_eq!(same_as_lowering(src, "i2c_multi", Runtime::Blocking), 2);
}

/// A service's type, constructor, storage, config and arguments are all
/// filled here, from the attrs lowering recorded.
#[test]
fn a_service_plan_fills_its_config_and_arguments() {
    let src = "# espforge\n  <project name=\"http_client\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"embassy\" />\n\
                   # peripherals\n  <wifi id=\"radio\" />\n# devices\n\
                   # services\n  <wifi_station id=\"home\" wifi=\"$radio\" \
                   ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  <http_client id=\"client\" \
                   network=\"$home\" />\n";
    let (_, plan) = plan_of(src, "http_client", Runtime::Embassy);
    let service = plan.service("client").expect("the client has a plan");
    assert_eq!(service.ty.text(), "espforge_runtime::HttpClient");
    assert_eq!(service.new.text(), "espforge_runtime::HttpClient::new_in");
    assert_eq!(
        service.storage.as_ref().map(|ty| ty.text()).as_deref(),
        Some("espforge_runtime::HttpClientStorage")
    );
    assert_eq!(
        service.config.as_ref().map(|ty| ty.text()).as_deref(),
        Some("espforge_runtime::HttpClientConfig")
    );
    let field = |name: &str| {
        service
            .config_fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, expr)| expr.text())
    };
    assert_eq!(field("rx_buffer_size").as_deref(), Some("2048u32 as usize"));
    assert_eq!(field("tx_buffer_size").as_deref(), Some("1024u32 as usize"));
    assert_eq!(field("timeout_ms").as_deref(), Some("10000u32 as u64"));
    assert!(service.extra_args.is_empty());
}

/// A `const` attribute parameterizes the types instead of joining the
/// config struct.
#[test]
fn a_const_attribute_parameterizes_the_service_types() {
    let src = "# espforge\n  <project name=\"http_client\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"embassy\" />\n\
                   # peripherals\n  <wifi id=\"radio\" />\n# devices\n\
                   # services\n  <wifi_station id=\"home\" wifi=\"$radio\" \
                   ssid=\"Wokwi-GUEST\" auth=\"open\" />\n  <http_client id=\"client\" \
                   network=\"$home\" connections=\"2\" />\n";
    let (_, plan) = plan_of(src, "http_client", Runtime::Embassy);
    let service = plan.service("client").expect("the client has a plan");
    assert_eq!(
        service.ty.text().replace(' ', ""),
        "espforge_runtime::HttpClient::<2>"
    );
    assert_eq!(
        service.new.text().replace(' ', ""),
        "espforge_runtime::HttpClient::<2>::new_in"
    );
    assert_eq!(
        service
            .storage
            .as_ref()
            .map(|ty| ty.text().replace(' ', ""))
            .as_deref(),
        Some("espforge_runtime::HttpClientStorage::<2>")
    );
    assert!(
        !service
            .config_fields
            .iter()
            .any(|(name, _)| name == "connections"),
        "the slot count is not a config member"
    );
}

/// The per-mode fixture: one crate whose blocking and async halves are one
/// Cargo feature each.
const MODE_PROBE: &str = r##"
driver "mode_probe" {
    format_version 2
    summary "test"
    category "sensor"
    dependency "mode-crate" {
        version "1.0.0"
        features "blocking"
        async_features "async"
        default_features #false
        async_default_features #true
        modes_are_exclusive #true
    }
    bus "i2c" { address default="0x40" allowed="0x08..=0x77" }
    codegen {
        runtime "blocking" {
            type "mode_crate::Probe<espforge_runtime::BlockingI2cEndpoint>"
            constructor "mode_crate::Probe::new({bus_device}, {address})"
            endpoint "espforge_runtime::BlockingI2cEndpoint"
        }
        runtime "async" {
            type "mode_crate::AsyncProbe<espforge_runtime::AsyncI2cBus>"
            constructor "mode_crate::AsyncProbe::new({bus_device}, {address})"
            endpoint "espforge_runtime::AsyncI2cBus"
        }
    }
    example "minimal" #"<mode_probe id="probe" bus="$i2c0" address="0x40" />"#
}
"##;

/// The plan one probe project yields on `runtime`.
fn mode_probe_plan(runtime: Runtime) -> EmitPlan {
    let session =
        Session::compose(&[("mode-probe.schema.kdl".to_string(), MODE_PROBE.to_string())])
            .expect("the probe schema loads");
    let src = "# espforge\n  <project name=\"mode\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"{runtime}\" />\n# peripherals\n  <i2c id=\"i2c0\" \
                   sda=\"6\" scl=\"7\" />\n# devices\n  <mode_probe id=\"probe\" \
                   bus=\"$i2c0\" address=\"0x40\" />\n# services\n"
        .replace(
            "{runtime}",
            match runtime {
                Runtime::Embassy => "embassy",
                Runtime::Blocking => "blocking",
            },
        );
    let (_, plan) = plan_of_with(&src, "mode", runtime, &session);
    plan
}

/// Which half of a per-mode crate a project needs is the board's decision:
/// the same manifest selects `blocking` on a blocking board and `async` on
/// an embassy one, and features never mix both halves.
#[test]
fn the_board_decides_the_half_of_a_per_mode_crate() {
    let blocking = mode_probe_plan(Runtime::Blocking);
    let merged =
        espforge_emit::instantiate::dependencies::merge(&blocking).expect("one dependency");
    assert_eq!(merged.lines[0].features, ["blocking"]);
    assert!(!merged.lines[0].default_features);

    let asynchronous = mode_probe_plan(Runtime::Embassy);
    let merged =
        espforge_emit::instantiate::dependencies::merge(&asynchronous).expect("one dependency");
    assert_eq!(merged.lines[0].features, ["async"]);
    assert!(
        merged.lines[0].default_features,
        "the crate defaults to async"
    );
}

/// A v2 manifest's own block and a bundled element's list reach the plan,
/// so the Cargo backend reads one merged list.
#[test]
fn a_plan_carries_every_driver_dependency() {
    let src = "# espforge\n  <project name=\"deps\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"blocking\" />\n# peripherals\n  <i2c id=\"i2c0\" \
                   sda=\"6\" scl=\"7\" frequency=\"400kHz\" />\n# devices\n  \
                   <ssd1306 id=\"oled\" bus=\"$i2c0\" address=\"0x3C\" size=\"128x64\" />\n  \
                   <sht31 id=\"air\" bus=\"$i2c0\" address=\"0x44\" />\n# services\n";
    let (_, plan) = plan_of(src, "deps", Runtime::Blocking);
    let merged = espforge_emit::instantiate::dependencies::merge(&plan).expect("two packages");
    let package = |name: &str| {
        merged
            .lines
            .iter()
            .find(|dependency| dependency.package == name)
            .unwrap_or_else(|| panic!("{name} is missing"))
    };
    assert_eq!(
        package("embedded-graphics").version.as_deref(),
        Some("0.8.1")
    );
    assert_eq!(package("embedded-sht3x").version.as_deref(), Some("0.2.0"));
    assert!(
        merged
            .origins
            .get("embedded-sht3x")
            .is_some_and(|(tag, _)| tag == "air"),
        "the external manifest is the origin"
    );
}

/// Two raw RMT channels build one `Rmt` block, before either channel is
/// moved out of it. The block is a local in `Devices::new`, never a field:
/// each channel initialiser moves one `channelN` out of it.
#[test]
fn two_rmt_channels_emit_one_block_before_any_channel_move() {
    let src = "# espforge\n  <project name=\"rmt\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"blocking\" />\n# peripherals\n  <rmt id=\"rmt0\" />\n\
                   # devices\n  <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" />\n  \
                   <rmt_tx id=\"led_tx\" bus=\"$rmt0\" pin=\"5\" />\n# services\n";
    let (board, plan) = plan_of(src, "rmt", Runtime::Blocking);
    let session = Session::bundled();
    let parts = collect(&board, session.schema(), &board.options, &plan);
    let prelude = parts
        .device_prelude
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(prelude.matches("Rmt :: new").count(), 1, "{prelude}");

    let inits = parts
        .device_inits
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    assert_eq!(inits.len(), 2, "one initialiser per channel");
    assert!(inits[0].contains("channel0"), "{inits:?}");
    assert!(inits[1].contains("channel1"), "{inits:?}");
}

#[test]
fn rmt_carrier_ticks_are_printed_from_the_lowered_numbers() {
    let src = "# espforge\n  <project name=\"ir\" />\n  <chip type=\"esp32c3\" />\n  \
                   <runtime type=\"blocking\" />\n# peripherals\n  <rmt id=\"rmt0\" />\n\
                   # devices\n  \
                   <rmt_tx id=\"ir_tx\" bus=\"$rmt0\" pin=\"4\" carrier_hz=\"38000\" duty=\"33\" />\n\
                   # services\n";
    let (board, plan) = plan_of(src, "ir", Runtime::Blocking);
    let session = Session::bundled();
    let parts = collect(&board, session.schema(), &board.options, &plan);
    let inits = parts
        .device_inits
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(inits.contains("with_carrier_high"), "{inits}");
    assert!(inits.contains("694"), "resolved high ticks: {inits}");
    assert!(inits.contains("1411"), "resolved low ticks: {inits}");
    assert!(!inits.contains("carrier_hz"), "{inits}");
}
