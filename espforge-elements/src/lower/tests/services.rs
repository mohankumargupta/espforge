//! The `services` half of the lowering suite.

use super::super::*;
use super::support::*;
use crate::model::{Direction, Service};
use espf::parser::parse_espf;
use espforge_diagnostics::Severity;

#[test]
fn the_gpio_direction_is_carried_as_a_domain_value() {
    let src = BLINK.replace("direction=\"output\"", "direction=\"sideways\"");
    let parsed = parse_espf(&src);
    let mut cx = LowerCx::new();
    let peripherals: Vec<_> = parsed.sections["peripherals"].iter().collect();
    lower_section("peripherals", &peripherals, &Session::bundled(), &mut cx);
    assert!(cx.gpio("gpio18").is_none(), "nothing is recorded on error");

    let parsed = parse_espf(BLINK);
    let mut cx = LowerCx::new();
    let peripherals: Vec<_> = parsed.sections["peripherals"].iter().collect();
    lower_section("peripherals", &peripherals, &Session::bundled(), &mut cx);
    assert_eq!(
        cx.gpio("gpio18").unwrap().direction,
        Some(Direction::Output)
    );
}

#[test]
fn a_station_lowers_under_its_radio() {
    let board = lower_src_with(WIFI_STATION, embassy_meta()).expect("the station lowers");
    let Service::WifiStation(station) = &board.services[0] else {
        panic!("the service is a wifi station");
    };
    assert_eq!(station.id.raw, "home");
    assert_eq!(station.radio.raw, "radio");
    assert_eq!(station.ssid, "Wokwi-GUEST");
    assert_eq!(
        station.password,
        crate::services::wifi_station::Password::Open
    );
}

#[test]
fn a_station_must_name_a_radio_that_exists() {
    let src = WIFI_STATION.replace("$radio", "$nope");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_UNKNOWN_WIFI);
    assert_eq!(errors[0].message, "unknown wifi radio");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> refers to `nope`, which is not a <wifi> in `# peripherals`"
    );
}

#[test]
fn one_radio_takes_exactly_one_station() {
    let src = WIFI_STATION.replace(
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
            "  <wifi_station id=\"home\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n\
             \x20 <wifi_station id=\"other\" wifi=\"$radio\" ssid=\"Wokwi-GUEST\" auth=\"open\" />\n",
        );
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_WIFI_RADIO_USED);
    assert_eq!(errors[0].message, "wifi radio already used");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> and <wifi_station id=\"other\"> both use <wifi id=\"radio\">"
    );
}

#[test]
fn a_station_without_a_wifi_attribute_names_the_missing_one() {
    let src = WIFI_STATION.replace(" wifi=\"$radio\"", "");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_WIFI);
    assert_eq!(errors[0].message, "invalid wifi_station");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> is missing `wifi`"
    );
}

#[test]
fn an_ssid_must_be_one_to_32_bytes() {
    let src = WIFI_STATION.replace("ssid=\"Wokwi-GUEST\"", "ssid=\"\"");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_SSID);
    assert_eq!(errors[0].message, "invalid ssid");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> ssid must be 1 to 32 bytes, but \"\" is 0"
    );
}

#[test]
fn a_wpa2_station_needs_a_password_of_8_to_63_characters() {
    let src = WIFI_STATION.replace(" auth=\"open\"", "");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_PASSWORD);
    assert_eq!(errors[0].message, "missing password");

    let src = WIFI_STATION.replace("auth=\"open\"", "password=\"short\"");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_INVALID_PASSWORD);
    assert_eq!(errors[0].message, "invalid password");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> password must be 8 to 63 characters, but this one is 5"
    );
}

#[test]
fn an_open_network_carries_no_password() {
    let src = WIFI_STATION.replace("auth=\"open\"", "auth=\"open\" password=\"secret12\"");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::COMPONENT_OPEN_WITH_PASSWORD);
    assert_eq!(errors[0].message, "password given for an open network");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi_station id=\"home\"> auth=\"open\" cannot carry a password"
    );
}

#[test]
fn a_wifi_radio_only_lowers_on_a_chip_that_has_one() {
    let h2 = Meta {
        chip: "esp32h2".into(),
        ..embassy_meta()
    };
    let errors = lower_src_with(WIFI_STATION, h2).unwrap_err();
    assert_eq!(errors[0].code, codes::WIFI_NO_RADIO);
    assert_eq!(errors[0].message, "no wifi radio");
    assert_eq!(
        errors[0].labels[0].text,
        "<wifi id=\"radio\">: esp32h2 has no Wi-Fi radio"
    );
}

/// The const value is baked into the types, not written into the config.
#[test]
fn http_client_connections_parameterize_the_client_types() {
    let src = with_service("<http_client id=\"client\" network=\"$home\" connections=\"2\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    let ty = client.ty.text().replace(' ', "");
    let new = client.new.text().replace(' ', "");
    let storage = client.storage.as_ref().unwrap().text().replace(' ', "");
    assert_eq!(ty, "espforge_runtime::HttpClient::<2>");
    assert_eq!(new, "espforge_runtime::HttpClient::<2>::new_in");
    assert_eq!(storage, "espforge_runtime::HttpClientStorage::<2>");
    assert!(
        !client
            .config_fields
            .iter()
            .any(|(field, _)| field == "connections"),
        "the slot count is not a config member"
    );
    assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
}

/// The default slot count keeps the bare types, so an unchanged project
/// generates exactly what it generated before.
#[test]
fn one_connection_generates_the_bare_types() {
    for spec in [
        "<http_client id=\"client\" network=\"$home\" />",
        "<http_client id=\"client\" network=\"$home\" connections=\"1\" />",
    ] {
        let src = with_service(spec);
        let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
        let Service::Protocol(client) = &board.services[1] else {
            panic!("the service is a protocol client");
        };
        assert_eq!(client.ty.text(), "espforge_runtime::HttpClient", "{spec}");
        assert_eq!(
            client.new.text(),
            "espforge_runtime::HttpClient::new_in",
            "{spec}"
        );
        assert_eq!(
            client.storage.as_ref().map(|ty| ty.text()).as_deref(),
            Some("espforge_runtime::HttpClientStorage"),
            "{spec}"
        );
    }
}

#[test]
fn a_connection_count_outside_the_window_is_refused() {
    for count in ["0", "5"] {
        let src = with_service(&format!(
            "<http_client id=\"client\" network=\"$home\" connections=\"{count}\" />"
        ));
        let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
        assert_eq!(errors[0].code, codes::SERVICE_INVALID, "{count}");
        assert!(
            errors[0].labels[0].text.contains("1..=4"),
            "{count}: {}",
            errors[0].labels[0].text
        );
    }
}

#[test]
fn an_http_client_lowers_over_the_stations_stack() {
    let src = with_service("<http_client id=\"client\" network=\"$home\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("the client lowers");
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(client.id.raw, "client");
    assert_eq!(client.network.raw, "home");
    assert_eq!(client.tag, "http_client");
    assert_eq!(client.feature, "http-client");
    assert_eq!(client.ty.text(), "espforge_runtime::HttpClient");
    assert_eq!(client.new.text(), "espforge_runtime::HttpClient::new_in");
    assert_eq!(
        client.storage.as_ref().map(|ty| ty.text()).as_deref(),
        Some("espforge_runtime::HttpClientStorage")
    );
    assert_eq!(
        client.config.as_ref().map(|ty| ty.text()).as_deref(),
        Some("espforge_runtime::HttpClientConfig")
    );
    assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
    assert_eq!(field_of(client, "tx_buffer_size"), "1024u32 as usize");
    assert_eq!(field_of(client, "timeout_ms"), "10000u32 as u64");
    assert!(client.extra_args.is_empty());
    assert!(board.warnings.is_empty(), "no warning without insecure");
}

#[test]
fn a_service_network_must_be_a_service_that_has_a_stack() {
    let src = with_service("<http_client id=\"client\" network=\"$nope\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
    assert_eq!(errors[0].message, "unknown network interface");
    assert_eq!(
        errors[0].labels[0].text,
        "<http_client id=\"client\"> refers to `nope`, which provides no network interface in `# services`"
    );
}

#[test]
fn a_service_requires_the_embassy_runtime() {
    let src = with_service("<http_client id=\"client\" network=\"$home\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
    assert_eq!(errors[0].message, "http_client requires embassy");
    assert_eq!(
        errors[0].labels[0].text,
        "<http_client id=\"client\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
    );
}

#[test]
fn a_buffer_below_the_protocol_floor_is_refused() {
    let src =
        with_service("<http_client id=\"client\" network=\"$home\" rx_buffer_size=\"256\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
    assert_eq!(errors[0].message, "buffer too small");
    assert_eq!(
        errors[0].labels[0].text,
        "<http_client id=\"client\"> rx_buffer_size=\"256\" is below the minimum of 512 bytes"
    );

    // TLS records need more room than plain HTTP headers do.
    let src =
        with_service("<https_client id=\"secure\" network=\"$home\" rx_buffer_size=\"1024\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
    assert_eq!(
        errors[0].labels[0].text,
        "<https_client id=\"secure\"> rx_buffer_size=\"1024\" is below the minimum of 4096 bytes"
    );
}

#[test]
fn an_insecure_https_client_warns_and_still_lowers() {
    let src = with_service("<https_client id=\"secure\" network=\"$home\" insecure=\"true\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("a warning is not an error");
    assert_eq!(board.warnings.len(), 1);
    assert_eq!(board.warnings[0].severity, Severity::Warning);
    assert_eq!(board.warnings[0].code, codes::SERVICE_INSECURE_WARNING);
    assert_eq!(
        board.warnings[0].message,
        "insecure TLS verification enabled"
    );
    assert_eq!(
        board.warnings[0].labels[0].text,
        "server certificates will not be validated"
    );
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(client.extra_args[0].text(), "true");
    assert_eq!(client.heap_bytes, Some(98304));
    assert_eq!(field_of(client, "rx_buffer_size"), "4096u32 as usize");
    assert_eq!(field_of(client, "timeout_ms"), "15000u32 as u64");
}

#[test]
fn a_tls_client_that_asks_for_verification_is_refused() {
    // The default is `insecure="false"`, which the runtime cannot honour:
    // it runs every handshake through `UnsecureProvider`. Fail closed.
    let src = with_service("<https_client id=\"secure\" network=\"$home\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_TLS_UNVERIFIED);
    assert_eq!(
        errors[0].message,
        "TLS certificate verification is not implemented"
    );
    assert_eq!(
        errors[0].labels[0].text,
        "<https_client id=\"secure\"> cannot verify the server certificate; set \
             insecure=\"true\" to accept an unverified connection (development only)"
    );
}

#[test]
fn an_unknown_service_tag_names_the_services() {
    let src = with_service("<ntp_client id=\"clock\" network=\"$home\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_UNSUPPORTED);
    assert_known_list(&errors[0].message, "ntp_client", "services");
}

#[test]
fn a_service_id_must_become_a_rust_identifier() {
    let src = with_service("<http_client id=\"2fast\" network=\"$home\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_INVALID);
    assert_eq!(errors[0].message, "invalid http_client");
}

#[test]
fn a_ws_client_lowers_over_the_stations_stack() {
    let src = with_service("<ws_client id=\"ws\" network=\"$home\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("the ws client lowers");
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(client.id.raw, "ws");
    assert_eq!(client.network.raw, "home");
    assert_eq!(client.feature, "ws-client");
    assert_eq!(field_of(client, "rx_buffer_size"), "2048u32 as usize");
    assert_eq!(field_of(client, "tx_buffer_size"), "1024u32 as usize");
    assert_eq!(field_of(client, "timeout_ms"), "10000u32 as u64");
    assert_eq!(board.service_features(), ["ws-client"]);
    assert_eq!(board.max_service_heap(), None);
}

#[test]
fn a_ws_client_requires_the_embassy_runtime() {
    let src = with_service("<ws_client id=\"ws\" network=\"$home\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
    assert_eq!(errors[0].message, "ws_client requires embassy");
    assert_eq!(
        errors[0].labels[0].text,
        "<ws_client id=\"ws\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
    );
}

#[test]
fn a_ws_client_network_must_be_a_service_that_has_a_stack() {
    let src = with_service("<ws_client id=\"ws\" network=\"$nope\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
    assert_eq!(
        errors[0].labels[0].text,
        "<ws_client id=\"ws\"> refers to `nope`, which provides no network interface in `# services`"
    );
}

#[test]
fn an_insecure_wss_client_warns_and_still_lowers() {
    let src = with_service("<wss_client id=\"secure_ws\" network=\"$home\" insecure=\"true\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("a warning is not an error");
    assert_eq!(board.warnings.len(), 1);
    assert_eq!(board.warnings[0].severity, Severity::Warning);
    assert_eq!(board.warnings[0].code, codes::SERVICE_INSECURE_WARNING);
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(client.extra_args[0].text(), "true");
    assert_eq!(client.heap_bytes, Some(98304));
    assert_eq!(field_of(client, "rx_buffer_size"), "4096u32 as usize");
    assert_eq!(board.max_service_heap(), Some(98304));
}

#[test]
fn an_ntp_client_lowers_over_the_stations_stack() {
    let src = with_service("<ntp id=\"clock\" network=\"$home\" />");
    let board = lower_src_with(&src, embassy_meta()).expect("the ntp client lowers");
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(client.id.raw, "clock");
    assert_eq!(client.network.raw, "home");
    assert_eq!(client.tag, "ntp");
    assert_eq!(client.feature, "ntp");
    assert_eq!(client.ty.text(), "espforge_runtime::NtpClient");
    assert_eq!(field_of(client, "server"), "\"pool.ntp.org\"");
    assert_eq!(field_of(client, "port"), "123u32 as u16");
    assert_eq!(field_of(client, "timeout_ms"), "5000u32 as u64");
    assert_eq!(board.service_features(), ["ntp"]);
}

#[test]
fn an_ntp_client_takes_a_custom_server_and_timeout() {
    let src = with_service(
        "<ntp id=\"clock\" network=\"$home\" server=\"time.google.com\" port=\"1123\" timeout_ms=\"3000\" />",
    );
    let board = lower_src_with(&src, embassy_meta()).expect("the ntp client lowers");
    let Service::Protocol(client) = &board.services[1] else {
        panic!("the service is a protocol client");
    };
    assert_eq!(field_of(client, "server"), "\"time.google.com\"");
    assert_eq!(field_of(client, "port"), "1123u32 as u16");
    assert_eq!(field_of(client, "timeout_ms"), "3000u32 as u64");
}

#[test]
fn an_ntp_client_requires_the_embassy_runtime() {
    let src = with_service("<ntp id=\"clock\" network=\"$home\" />");
    let errors = lower_src(&src).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_REQUIRES_EMBASSY);
    assert_eq!(errors[0].message, "ntp requires embassy");
    assert_eq!(
        errors[0].labels[0].text,
        "<ntp id=\"clock\"> needs the embassy runtime; change <runtime type=\"..\" /> to embassy"
    );
}

#[test]
fn an_ntp_client_network_must_be_a_service_that_has_a_stack() {
    let src = with_service("<ntp id=\"clock\" network=\"$nope\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_UNKNOWN_NETWORK);
    assert_eq!(
        errors[0].labels[0].text,
        "<ntp id=\"clock\"> refers to `nope`, which provides no network interface in `# services`"
    );
}

#[test]
fn an_ntp_port_outside_the_udp_range_is_refused() {
    let src = with_service("<ntp id=\"clock\" network=\"$home\" port=\"0\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_INVALID);
    assert_eq!(errors[0].message, "invalid ntp port");
    assert_eq!(
        errors[0].labels[0].text,
        "<ntp id=\"clock\"> port=\"0\" must be in 1..=65535"
    );

    let src = with_service("<ntp id=\"clock\" network=\"$home\" port=\"65536\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_INVALID);
    assert_eq!(errors[0].message, "invalid ntp port");
}

#[test]
fn an_ntp_server_cannot_be_empty() {
    let src = with_service("<ntp id=\"clock\" network=\"$home\" server=\"\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_INVALID);
    assert_eq!(errors[0].message, "invalid ntp server");
    assert_eq!(
        errors[0].labels[0].text,
        "<ntp id=\"clock\"> server=\"\" must not be empty"
    );
}

#[test]
fn a_websocket_buffer_below_its_floor_is_refused() {
    let src = with_service("<ws_client id=\"ws\" network=\"$home\" rx_buffer_size=\"256\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
    assert_eq!(
        errors[0].labels[0].text,
        "<ws_client id=\"ws\"> rx_buffer_size=\"256\" is below the minimum of 512 bytes"
    );

    // TLS records need more room than plain WebSocket frames do.
    let src =
        with_service("<wss_client id=\"secure_ws\" network=\"$home\" rx_buffer_size=\"1024\" />");
    let errors = lower_src_with(&src, embassy_meta()).unwrap_err();
    assert_eq!(errors[0].code, codes::SERVICE_BUFFER_TOO_SMALL);
    assert_eq!(
        errors[0].labels[0].text,
        "<wss_client id=\"secure_ws\"> rx_buffer_size=\"1024\" is below the minimum of 4096 bytes"
    );
}
