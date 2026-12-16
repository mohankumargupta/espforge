//! The front half shared by every command: parse -> structure -> `# espforge`
//! core -> options -> flag overrides -> resolve.
//!
//! One function, so the commands cannot disagree. Nothing here prints: the
//! binary decides how a failure looks.

use std::path::Path;

use espf::diag::junk_diagnostics;
use espf::parser::{Parsed, parse_espf};
use espforge_diagnostics::{Diagnostic, Diagnostics};
use espforge_elements::{Answers, CoreSettings};
use espforge_elements::{
    Session, answers_from_node, core_from_section, derived_inputs, lower, resolve,
};
use espforge_ir::model::Board;
use espforge_ir::options::ResolvedOptions;

use crate::answers::Overrides;
use crate::source::Source;
use crate::substitutions;

// ---------------------------------------------------------------- validation

/// Why a pipeline stage stopped.
#[derive(Debug)]
pub enum Invalid {
    /// Located diagnostics (rendered as snippets).
    Diagnostics(Diagnostics),
    /// A command-line answer that has no source location.
    Message(String),
}

impl From<Vec<Diagnostic>> for Invalid {
    fn from(diagnostics: Vec<Diagnostic>) -> Self {
        Invalid::Diagnostics(diagnostics)
    }
}

impl From<String> for Invalid {
    fn from(m: String) -> Self {
        Invalid::Message(m)
    }
}

impl Invalid {
    /// The diagnostics this failure carries.
    pub fn diagnostics(&self) -> Diagnostics {
        match self {
            Invalid::Diagnostics(diagnostics) => diagnostics.clone(),
            Invalid::Message(_) => Vec::new(),
        }
    }

    /// The one-line `❌` text for a failure that has no snippet.
    pub fn message(&self) -> Option<&str> {
        match self {
            Invalid::Message(m) => Some(m),
            Invalid::Diagnostics(_) => None,
        }
    }
}

/// A fully validated spec: final settings (file + flag overrides), resolved
/// options and the parse result.
pub struct Checked<'a> {
    pub parsed: Parsed<'a>,
    /// The schema this board was checked against: the bundled files plus the
    /// project's own drivers. Owned, so the caller can keep reading it without
    /// recomposing it.
    pub session: Session,
    /// Core settings after flag overrides.
    pub meta: CoreSettings,
    /// Option answers after flag overrides.
    pub answers: Answers,
    pub resolved: ResolvedOptions,
    /// The lowered hardware: pins claimed and devices built.
    pub board: Board,
    /// `note: ...` lines for flags that changed something.
    pub notes: Vec<String>,
}

/// Parse, check syntax/structure, read `# espforge`, apply overrides and
/// resolve the options.
pub fn validate<'a>(src: &'a str, overrides: &Overrides) -> Result<Checked<'a>, Invalid> {
    validate_with(src, overrides, &[])
}

/// [`validate`], with the project's driver manifests composed in first.
///
/// The composed schema belongs to this run: it is a [`Session`] that the
/// validated result carries, so two projects generated in one process cannot
/// see each other's drivers. A manifest that does not load is a message, not a
/// located diagnostic: its spans are in another file.
pub fn validate_with<'a>(
    src: &'a str,
    overrides: &Overrides,
    manifests: &[(String, String)],
) -> Result<Checked<'a>, Invalid> {
    validate_with_dir(src, overrides, manifests, None)
}

/// [`validate_with`] for a project on disk.
///
/// `env:NAME` resolves against `substitutions.env` in the spec's directory; an
/// embedded example has no directory and reads only the process environment.
pub fn validate_source<'a>(
    source: &'a Source,
    overrides: &Overrides,
    manifests: &[(String, String)],
) -> Result<Checked<'a>, Invalid> {
    validate_with_dir(&source.text, overrides, manifests, source.dir.as_deref())
}

/// The front half, with the directory substitutions are read from.
fn validate_with_dir<'a>(
    src: &'a str,
    overrides: &Overrides,
    manifests: &[(String, String)],
    dir: Option<&Path>,
) -> Result<Checked<'a>, Invalid> {
    let session = match Session::compose(manifests) {
        Ok(session) => session,
        Err(errors) => {
            let mut message = String::from("the project's driver manifests do not load:");
            for error in errors {
                message.push_str(&format!("\n  {}: {}", error.span.start, error.message));
            }
            return Err(Invalid::Message(message));
        }
    };
    validate_parsed(src, overrides, session, dir)
}

/// The process environment, which wins over `substitutions.env`.
fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// The spec pipeline itself, against this run's schema.
fn validate_parsed<'a>(
    src: &'a str,
    overrides: &Overrides,
    session: Session,
    dir: Option<&Path>,
) -> Result<Checked<'a>, Invalid> {
    let mut parsed = parse_espf(src);

    // 1. Syntax (junk lines) and structure (duplicate / missing sections).
    let mut errors = junk_diagnostics(&parsed.junk);
    errors.extend(parsed.structure_errors.iter().cloned());
    if !errors.is_empty() {
        errors.sort_by_key(|e| e.primary.start);
        return Err(Invalid::Diagnostics(errors));
    }

    // 1b. `env:NAME` substitution, before any value is read: the resolved text
    // is then checked exactly as if the author had typed it.
    let substitution_errors = substitutions::resolve(&mut parsed, dir, &process_env);
    if !substitution_errors.is_empty() {
        return Err(Invalid::Diagnostics(substitution_errors));
    }

    // 2. `# espforge` core and `<options>` (the required sections exist now).
    let header = parsed.header_offsets["espforge"];
    let espforge_nodes = &parsed.sections["espforge"];
    let (mut meta, opt_node) = core_from_section(header, espforge_nodes)?;
    let mut answers = answers_from_node(session.schema(), opt_node, header..header)?;
    let derived = derived_inputs(espforge_nodes, &parsed.sections["peripherals"]);

    // 3. Overrides win over the file; collect a note when they change
    // something.
    let mut notes = Vec::new();
    overrides.apply_core(&mut meta, &mut notes)?;
    overrides.apply_options(session.schema(), &mut answers, &mut notes)?;

    // 4. Resolve against the (possibly overridden) answers.
    let resolved = resolve(&meta, &answers, &derived)?;

    // 5. Lower the hardware onto the board, collecting every problem.
    let lowered = lower(
        meta.clone(),
        resolved.clone(),
        &parsed.sections["peripherals"],
        &parsed.sections["devices"],
        &parsed.sections["services"],
        &session,
    )?;

    // 6. Lowering warnings ride on the notes the CLI already prints, so a
    // warning never needs its own channel.
    for warning in &lowered.warnings {
        notes.push(format!(
            "⚠️  {}: {} [{}]",
            warning.severity.as_str(),
            warning.message,
            warning.code.as_str()
        ));
    }

    Ok(Checked {
        parsed,
        session,
        meta,
        answers,
        resolved,
        board: lowered.board,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> &'static str {
        &espforge_examples::find("01.Basics/helloworld")
            .unwrap()
            .content
    }

    /// The blink example's source, before it is embedded in B7: it has no
    /// `<console>` and no `<options>` element, so it must resolve the same
    /// defaults helloworld spells out.
    const BLINK: &str = "# espforge\n\
        \x20 <project name=\"blink\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />\n\
        # devices\n\
        \x20 <led id=\"red_led\" gpio=\"$gpio18\" />\n\
        # services\n";

    #[test]
    fn the_helloworld_header_validates() {
        let c = validate(hello(), &Overrides::default()).expect("hello validates");
        assert!(c.notes.is_empty(), "{:?}", c.notes);
        assert_eq!(c.meta.chip, "esp32c3");
        assert!(c.resolved.is_on("unstable-hal"));
        assert!(c.resolved.is_on("alloc"));
        assert!(c.resolved.is_on("wokwi"));
        assert!(!c.resolved.is_on("embassy"));
    }

    #[test]
    fn blink_validates_to_a_board_with_one_pin_device() {
        let c = validate(BLINK, &Overrides::default()).expect("blink validates");
        let led = c
            .board
            .nodes
            .iter()
            .find(|node| node.tag == "led")
            .expect("the board has a led");
        assert_eq!(led.id.as_str(), "red_led");
        assert_eq!(
            led.pin("pin").and_then(|pin| pin.pin()),
            Some(espforge_ir::model::Pin(18))
        );
        // Same defaults as helloworld, which spells them out.
        assert_eq!(c.meta.console, espforge_schema::Console::Uart);
        assert!(c.resolved.is_on("unstable-hal"));
        assert!(c.resolved.is_on("alloc"));
        assert!(c.resolved.is_on("wokwi"));
        assert!(!c.resolved.is_on("embassy"));
    }

    #[test]
    fn flags_override_and_leave_a_note() {
        let overrides = Overrides {
            chip: Some("esp32s3".into()),
            ..Default::default()
        };
        let c = validate(hello(), &overrides).expect("validates");
        assert_eq!(c.meta.chip, "esp32s3");
        assert_eq!(c.notes.len(), 1, "{:?}", c.notes);
    }

    #[test]
    fn bad_flags_are_messages_not_spans() {
        let overrides = Overrides {
            chip: Some("esp99".into()),
            ..Default::default()
        };
        assert!(matches!(
            validate(hello(), &overrides).err(),
            Some(Invalid::Message(_))
        ));
    }

    #[test]
    fn missing_sections_are_reported_before_anything_else() {
        let source = "# espforge\n  <project name=\"h\" />\n";
        let err = validate(source, &Overrides::default()).err().unwrap();
        let Invalid::Diagnostics(diagnostics) = err else {
            panic!("expected located diagnostics")
        };
        assert!(
            diagnostics
                .iter()
                .any(|e| e.message.contains("missing section `# services`")),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn core_and_option_errors_are_located() {
        let source = hello().replace("esp32c3", "esp99");
        let err = validate(&source, &Overrides::default()).err().unwrap();
        let Invalid::Diagnostics(diagnostics) = err else {
            panic!("expected located diagnostics")
        };
        assert_eq!(diagnostics[0].message, "unknown chip");
    }

    #[test]
    fn a_junk_line_is_located() {
        let source = hello().replace(
            "<runtime type=\"blocking\" />",
            "<runtime type=\"blocking\"",
        );
        let err = validate(&source, &Overrides::default()).err().unwrap();
        let Invalid::Diagnostics(diagnostics) = err else {
            panic!("expected located diagnostics")
        };
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message == "malformed node line"),
            "{diagnostics:?}"
        );
    }

    /// A pin and an id read from `substitutions.env` beside the spec: the
    /// resolved text is checked as if it had been typed.
    const ENV_SPEC: &str = "# espforge\n\
        \x20 <project name=\"env-blink\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"gpio18\" pin=\"env:LED_PIN\" direction=\"output\" />\n\
        # devices\n\
        \x20 <led id=\"env:LED_ID\" gpio=\"$gpio18\" />\n\
        # services\n";

    #[test]
    fn an_env_attribute_reads_the_file_beside_the_spec() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("substitutions.env"),
            "LED_PIN=18\nLED_ID=red_led\n",
        )
        .unwrap();
        let c = validate_with_dir(ENV_SPEC, &Overrides::default(), &[], Some(dir.path()))
            .expect("the file resolves every marker");
        assert_eq!(c.meta.name, "env-blink");
        let led = c
            .board
            .nodes
            .iter()
            .find(|node| node.tag == "led")
            .expect("the board has a led");
        assert_eq!(led.id.as_str(), "red_led");
        assert_eq!(
            led.pin("pin").and_then(|pin| pin.pin()),
            Some(espforge_ir::model::Pin(18))
        );
    }

    #[test]
    fn an_undefined_name_is_reported_at_the_attribute() {
        let err = validate_with_dir(ENV_SPEC, &Overrides::default(), &[], None)
            .err()
            .expect("the markers are undefined");
        let Invalid::Diagnostics(diagnostics) = err else {
            panic!("expected located diagnostics")
        };
        assert_eq!(
            diagnostics[0].code,
            espforge_diagnostics::codes::SUBSTITUTION_UNDEFINED
        );
        assert_eq!(&ENV_SPEC[diagnostics[0].primary.clone()], "env:LED_PIN");
    }

    /// A malformed `substitutions.env` is not a project's problem until it uses
    /// one of its values.
    #[test]
    fn the_file_is_only_read_when_a_value_needs_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("substitutions.env"), "not a pair\n").unwrap();
        validate_with_dir(hello(), &Overrides::default(), &[], Some(dir.path()))
            .expect("helloworld substitutes nothing");
    }

    /// The password reaches the element as the plain text the device sends,
    /// not as a build-time `env!`.
    #[test]
    fn a_wifi_password_is_resolved_before_lowering() {
        let src = espforge_examples::find("05.Networking/wifi_station")
            .expect("the example exists")
            .content
            .replace(
                "ssid=\"Wokwi-GUEST\" auth=\"open\"",
                "ssid=\"env:WIFI_SSID\" password=\"env:WIFI_PASSWORD\" auth=\"wpa2\"",
            );
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("substitutions.env"),
            "WIFI_SSID=Lab\nWIFI_PASSWORD=secret12345\n",
        )
        .unwrap();
        let c = validate_with_dir(&src, &Overrides::default(), &[], Some(dir.path()))
            .expect("the station resolves its credentials");
        let station = c
            .board
            .nodes
            .iter()
            .find(|node| node.tag == "wifi_station")
            .expect("the board has a wifi station");
        assert_eq!(station.text("ssid"), Some("Lab"));
        assert_eq!(station.text("password"), Some("secret12345"));
    }

    fn dependency_manifest(tag: &str, version: &str) -> (String, String) {
        let text = format!(
            r##"driver "{tag}" {{
    format_version 2
    summary "Fixture {tag}"
    category "sensor"
    dependency "shared-crate" {{ version "{version}" }}
    bus "i2c" {{ address default="0x10" allowed="0x08..=0x77" }}
    codegen {{
        runtime "blocking" {{
            type "shared_crate::Fixture"
            constructor "shared_crate::Fixture::new({{bus_device}}, {{address}})"
        }}
    }}
    example "minimal" #"<{tag} id="{tag}" bus="$i2c0" address="0x10" />"#
}}
"##
        );
        (format!("drivers/{tag}.kdl"), text)
    }

    /// A dependency source conflict is a located spec error from validation,
    /// at the `.espf` element that names the second source.
    #[test]
    fn a_driver_dependency_conflict_is_a_located_diagnostic() {
        let manifests = [
            dependency_manifest("dep_a", "1.0.0"),
            dependency_manifest("dep_b", "2.0.0"),
        ];
        let src = "# espforge\n  <project name=\"deps\" />\n  \
                   <chip type=\"esp32c3\" />\n  <runtime type=\"blocking\" />\n\
                   # peripherals\n  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" />\n\
                   # devices\n  <dep_a id=\"a\" bus=\"$i2c0\" address=\"0x10\" />\n  \
                   <dep_b id=\"b\" bus=\"$i2c0\" address=\"0x11\" />\n# services\n";
        let err = match validate_with(src, &Overrides::default(), &manifests) {
            Err(err) => err,
            Ok(_) => panic!("the dependency conflict must fail validation"),
        };
        let Invalid::Diagnostics(diagnostics) = err else {
            panic!("expected located diagnostics")
        };
        let conflict = diagnostics
            .iter()
            .find(|error| {
                error.code == espforge_diagnostics::codes::DEVICE_DRIVER_DEPENDENCY_CONFLICT
            })
            .unwrap_or_else(|| panic!("a dependency conflict: {diagnostics:#?}"));
        assert_eq!(&src[conflict.primary.clone()], "b");
        assert!(
            conflict.message.contains("dependency conflict"),
            "{conflict:#?}"
        );
    }
}
