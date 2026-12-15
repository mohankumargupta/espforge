//! `<wifi_station>`: associate with an access point over a `<wifi>` radio.
//!
//! Not recipe-shaped (strings and a choice, no pin), so it is a hand-written
//! element. It lives in `# services` and emits as a provider: `Services::new`
//! builds it into a local, and *starts* it from a `main()` startup statement
//! after `esp_rtos::start` — the radio needs the scheduler running and a heap.
//!
//! Two rules the schema cannot express are checked here: the SSID's byte length
//! and the password's character length (there is no length `range` kind, and
//! adding one for two attributes is not worth a schema feature).

use crate::element::{Element, LowerCx, Reported, Section, is_rust_ident};
use crate::generated::wifi_station::{Attrs, Auth};
use crate::registry::ELEMENTS;
use crate::services::span_of;
use crate::wording::attribute_problem;
use espf::context::ParsedNode;
use espf::diag::node_span;
use espforge_diagnostics::codes;
use espforge_ir::model::{Ident, Service};
use linkme::distributed_slice;

/// The `<wifi_station>` element.
pub struct WifiStationElement;

#[distributed_slice(ELEMENTS)]
static WIFI_STATION: &dyn Element = &WifiStationElement;

impl Element for WifiStationElement {
    fn tag(&self) -> &str {
        "wifi_station"
    }

    fn lower<'s>(
        &self,
        node: &ParsedNode<'_>,
        definition: &'s espforge_schema::Element,
        cx: &mut LowerCx<'s>,
    ) -> Result<(), Reported> {
        let attrs = Attrs::from_node(node).map_err(|issue| {
            attribute_problem(
                cx,
                node,
                "wifi_station",
                definition,
                |_| codes::COMPONENT_INVALID_WIFI,
                issue,
            )
        })?;
        let id = cx.checked_ident(node, Section::Services)?;
        let radio = Ident::new(attrs.wifi.name, span_of(node, "wifi"));

        if !is_rust_ident(&id.rust_name()) {
            return Err(cx.report(
                codes::COMPONENT_INVALID_ID,
                node_span(node),
                "invalid wifi_station",
                format!(
                    "<wifi_station id=\"{}\">: the id must become a Rust identifier \
                     (letters, digits, `_`; not starting with a digit)",
                    id.raw
                ),
            ));
        }

        if !cx.has_radio(radio.as_str()) {
            return Err(cx.report(
                codes::COMPONENT_UNKNOWN_WIFI,
                node_span(node),
                "unknown wifi radio",
                format!(
                    "<wifi_station id=\"{}\"> refers to `{}`, which is not a <wifi> in `# peripherals`",
                    id.raw, radio.raw
                ),
            ));
        }
        if let Some(other) = cx.radio_station(radio.as_str()).map(str::to_string) {
            return Err(cx.report(
                codes::COMPONENT_WIFI_RADIO_USED,
                node_span(node),
                "wifi radio already used",
                format!(
                    "<wifi_station id=\"{other}\"> and <wifi_station id=\"{}\"> both use <wifi id=\"{}\">",
                    id.raw, radio.raw
                ),
            ));
        }

        // `ssid`: 1 to 32 bytes, as in the legacy validations.
        let ssid = attrs.ssid.value;
        let ssid_bytes = ssid.len();
        if ssid_bytes == 0 || ssid_bytes > 32 {
            return Err(cx.report(
                codes::COMPONENT_INVALID_SSID,
                span_of(node, "ssid"),
                "invalid ssid",
                format!(
                    "<wifi_station id=\"{}\"> ssid must be 1 to 32 bytes, but \"{ssid}\" is {ssid_bytes}",
                    id.raw
                ),
            ));
        }

        let password = match attrs.auth.value {
            // An open network carries no password at all.
            Auth::Open => match attrs.password.as_ref().map(|p| p.value) {
                Some(written) if !written.is_empty() => {
                    return Err(cx.report(
                        codes::COMPONENT_OPEN_WITH_PASSWORD,
                        span_of(node, "password"),
                        "password given for an open network",
                        format!(
                            "<wifi_station id=\"{}\"> auth=\"open\" cannot carry a password",
                            id.raw
                        ),
                    ));
                }
                _ => Password::Open,
            },
            Auth::Wpa2 => match attrs.password.as_ref().map(|p| p.value) {
                None => {
                    return Err(cx.report(
                        codes::COMPONENT_INVALID_PASSWORD,
                        node_span(node),
                        "missing password",
                        format!(
                            "<wifi_station id=\"{}\"> needs a password unless auth=\"open\"",
                            id.raw
                        ),
                    ));
                }
                Some(raw) => {
                    // `env:NAME` has already been resolved by the pipeline, so
                    // this is the value the device will send.
                    let chars = raw.chars().count();
                    if !(8..=63).contains(&chars) {
                        return Err(cx.report(
                            codes::COMPONENT_INVALID_PASSWORD,
                            span_of(node, "password"),
                            "invalid password",
                            format!(
                                "<wifi_station id=\"{}\"> password must be 8 to 63 characters, \
                                 but this one is {chars}",
                                id.raw
                            ),
                        ));
                    }
                    Password::Literal(raw.to_string())
                }
            },
        };

        cx.set_radio_station(radio.as_str(), id.raw.clone());
        // The element declares the interface it provides; the tag is not what
        // makes it a provider.
        let interface = cx
            .schema()
            .element("wifi_station")
            .and_then(|element| element.provides.clone());
        let Some(interface) = interface else {
            return Err(cx.internal(
                node_span(node),
                "`<wifi_station>` declares no interface".to_string(),
            ));
        };
        cx.add_provider(&interface, id.raw.clone());
        cx.push_service(Service::WifiStation(WifiStationService {
            id,
            radio,
            ssid: ssid.to_string(),
            password,
        }));
        Ok(())
    }
}

/// The password and the lowered service record are data: they live in
/// `espforge-ir`.
pub use espforge_ir::services::wifi_station::{Password, WifiStationService};
