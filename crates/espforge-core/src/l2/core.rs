//! The `# espforge` section reader.
//!
//! It reads the core attributes by hand, collecting every problem and keeping
//! the wording each core setting has always reported.
//!
//! Collects every problem instead of stopping at the first. Errors carry
//! byte-offset spans; `section_offset` is the byte offset of the `# espforge`
//! header and anchors errors about elements that are missing entirely.
//!
//! Returns the core settings (`Meta`) plus the `<options>` element if one was
//! given; the options themselves are interpreted by `Answers::from_node`.
//! Console-vs-chip rules live in `resolve`, not here.

use std::collections::BTreeMap;

pub use crate::l0::consts::FlashSize;
pub use crate::l0::consts::{ConsoleKind as Console, RuntimeKind as Runtime};
use crate::l0::consts::{LOG_RULE_INHERIT, LogLevel};
use crate::l0::diag::{Diagnostic, codes};
use crate::l0::options::Options;
use crate::l1::chips;
use crate::l1::espf::ParsedNode;
use crate::l1::espf::{attr_span, key_span, node_span};

/// OTA partition settings from `<ota />`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtaMeta {
    pub flash_size: FlashSize,
    pub rollback: bool,
}

/// Logger settings from `<logger />`.
///
/// A `None` rule inherits the main level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggerConfig {
    pub level: LogLevel,
    pub drivers: Option<LogLevel>,
    pub network: Option<LogLevel>,
    pub hal: Option<LogLevel>,
}

impl LoggerConfig {
    /// Whether every output is off.
    pub fn silenced(&self) -> bool {
        self.level == LogLevel::Off
    }
}

/// UART parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Even,
    Odd,
}

/// UART stop bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopBits {
    One,
    Two,
}

/// UART framing stored on a lowered port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Framing {
    pub parity: Parity,
    pub stop_bits: StopBits,
}

/// A device's own SPI clock and mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpiConfig {
    pub khz: u32,
    pub mode: u8,
}

/// The typed platform settings lowering, overrides and the CLI share.
///
/// The sealed [`Meta`] carries only project identity; these settings are
/// projected into `ResolvedOptions` for emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreSettings {
    pub name: String,
    pub description: Option<String>,
    pub chip: String,
    pub runtime: Runtime,
    pub console: Console,
    pub ota: Option<OtaMeta>,
    pub logger: Option<LoggerConfig>,
}

/// Default `<logger level>` when the element leaves it out.
fn logger_defaults() -> LoggerConfig {
    LoggerConfig {
        level: LogLevel::Info,
        drivers: None,
        network: None,
        hal: Some(LogLevel::Warn),
    }
}

fn console_default() -> Console {
    Console::Uart
}

fn flash_size_default() -> FlashSize {
    FlashSize::Mb4
}

fn rollback_default() -> bool {
    true
}

/// Precedence order for project settings, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Default,
    Spec,
    Derived,
    CliFlag,
}

/// One fully resolved project: typed core settings, build flags and provenance.
///
/// The typed fields are the only input to emission. Build flags are never
/// converted to option strings and parsed back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectConfig {
    pub name: String,
    pub description: Option<String>,
    pub chip: String,
    pub runtime: Runtime,
    pub console: Console,
    pub ota: Option<OtaMeta>,
    pub logger: Option<LoggerConfig>,
    /// Whether `<options defaults="true" />` was asked for.
    pub defaults: bool,
    pub unstable_hal: bool,
    pub alloc: bool,
    pub embassy: bool,
    pub wifi: bool,
    pub ota_enabled: bool,
    pub probe_rs: bool,
    pub stack_smashing_protection: bool,
    pub wokwi: bool,
    pub keep_zig_source: bool,
    /// Where each field or option came from, keyed by field or option name.
    pub provenance: BTreeMap<String, Priority>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: None,
            chip: String::new(),
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
            defaults: true,
            unstable_hal: false,
            alloc: false,
            embassy: false,
            wifi: false,
            ota_enabled: false,
            probe_rs: false,
            stack_smashing_protection: false,
            wokwi: false,
            keep_zig_source: false,
            provenance: BTreeMap::new(),
        }
    }
}

impl ProjectConfig {
    /// Build a config from typed core settings and already-resolved options.
    ///
    /// Used by internal and test callers that do not go through
    /// [`resolve_config`](crate::l2::options::resolve_config).
    pub fn from_core_and_options(core: CoreSettings, options: Options) -> Self {
        let mut provenance = BTreeMap::new();
        for field in ["name", "chip", "runtime"] {
            provenance.insert(field.to_string(), Priority::Spec);
        }
        provenance.insert(
            "console".to_string(),
            if core.console == Console::Uart {
                Priority::Default
            } else {
                Priority::Spec
            },
        );
        provenance.insert(
            "ota".to_string(),
            if core.ota.is_some() {
                Priority::Spec
            } else {
                Priority::Default
            },
        );
        provenance.insert(
            "logger".to_string(),
            if core.logger.is_some() {
                Priority::Spec
            } else {
                Priority::Default
            },
        );
        Self {
            name: core.name,
            description: core.description,
            chip: core.chip,
            runtime: core.runtime,
            console: core.console,
            ota: core.ota,
            logger: core.logger,
            defaults: options.has(Options::DEFAULTS),
            unstable_hal: options.has(Options::UNSTABLE_HAL),
            alloc: options.has(Options::ALLOC),
            embassy: options.has(Options::EMBASSY),
            wifi: options.has(Options::WIFI),
            ota_enabled: options.has(Options::OTA),
            probe_rs: options.has(Options::PROBE_RS),
            stack_smashing_protection: options.has(Options::STACK_SMASHING_PROTECTION),
            wokwi: options.has(Options::WOKWI),
            keep_zig_source: options.has(Options::KEEP_ZIG_SOURCE),
            provenance,
        }
    }

    /// The typed core settings (the `# espforge` values after overrides).
    pub fn core(&self) -> CoreSettings {
        CoreSettings {
            name: self.name.clone(),
            description: self.description.clone(),
            chip: self.chip.clone(),
            runtime: self.runtime,
            console: self.console,
            ota: self.ota,
            logger: self.logger,
        }
    }

    /// The fixed-size resolved options, projected directly from typed fields.
    pub fn options(&self) -> Options {
        let mut options = Options::default();
        options.set(Options::DEFAULTS, self.defaults);
        options.set(Options::UNSTABLE_HAL, self.unstable_hal);
        options.set(Options::ALLOC, self.alloc);
        options.set(Options::EMBASSY, self.embassy);
        options.set(Options::WIFI, self.wifi);
        options.set(Options::OTA, self.ota_enabled);
        options.set(Options::PROBE_RS, self.probe_rs);
        options.set(
            Options::STACK_SMASHING_PROTECTION,
            self.stack_smashing_protection,
        );
        options.set(Options::WOKWI, self.wokwi);
        options.set(Options::KEEP_ZIG_SOURCE, self.keep_zig_source);
        options.runtime = self.runtime as u8;
        options.console = self.console as u8;
        if let Some(ota) = &self.ota {
            options.flash_size = ota.flash_size as u8;
            options.ota_rollback = ota.rollback;
        }
        if let Some(logger) = &self.logger {
            options.set(Options::LOGGER, true);
            options.logger_level = logger.level as u8;
            options.logger_drivers = logger.drivers.map_or(LOG_RULE_INHERIT, |level| level as u8);
            options.logger_network = logger.network.map_or(LOG_RULE_INHERIT, |level| level as u8);
            options.logger_hal = logger.hal.map_or(LOG_RULE_INHERIT, |level| level as u8);
        }
        options
    }

    /// Where `field` came from.
    pub fn priority(&self, field: &str) -> Priority {
        self.provenance
            .get(field)
            .copied()
            .unwrap_or(Priority::Default)
    }
}

/// Every value a category attribute (`drivers`, `network`, `hal`) accepts: a
/// level, or `inherit` to follow `<logger level>`.
const INHERIT_CHOICES: &[&str] = &["inherit", "none", "error", "warn", "info", "debug", "trace"];

/// The attributes each `# espforge` element declares, in `espf.schema.kdl`
/// order. `<options>` is absent on purpose: its reader owns its own keys.
const KNOWN_ATTRS: &[(&str, &[&str])] = &[
    ("project", &["name", "description"]),
    ("chip", &["type"]),
    ("runtime", &["type"]),
    ("console", &["type"]),
    ("ota", &["flash_size", "rollback"]),
    ("logger", &["level", "drivers", "network", "hal"]),
];

/// One `<…>` element of `# espforge` that may appear at most once.
///
/// The third state records a refused second element and still hands back the
/// first, which is the one the board uses: a duplicate is an error, not a
/// reason to act as if the element were missing.
enum SingletonSlot<'n, 'a> {
    Absent,
    Present(&'n ParsedNode<'a>),
    /// The first element stays; every later one is refused.
    Duplicate(&'n ParsedNode<'a>),
}

impl<'n, 'a> SingletonSlot<'n, 'a> {
    /// Take `node` when the slot is empty. A second node is a duplicate.
    fn fill(&mut self, node: &'n ParsedNode<'a>) -> bool {
        match *self {
            Self::Absent => {
                *self = Self::Present(node);
                true
            }
            Self::Present(first) | Self::Duplicate(first) => {
                *self = Self::Duplicate(first);
                false
            }
        }
    }

    fn present(&self) -> Option<&'n ParsedNode<'a>> {
        match self {
            Self::Present(node) | Self::Duplicate(node) => Some(node),
            Self::Absent => None,
        }
    }
}

/// Fill one slot, or report the element it already holds as a duplicate.
fn fill_slot<'n, 'a>(
    slot: &mut SingletonSlot<'n, 'a>,
    node: &'n ParsedNode<'a>,
    errors: &mut Vec<Diagnostic>,
) {
    if !slot.fill(node) {
        errors.push(Diagnostic::error(
            codes::CORE_DUPLICATE_ELEMENT,
            node_span(node),
            format!("duplicate <{}> in # espforge", node.tag_name),
            "keep only one of each element in `# espforge`",
        ));
    }
}

/// One `<logger drivers|network|hal>` value: follow `<logger level>`, or
/// filter that category at a level of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogRule {
    Inherit,
    Filter(LogLevel),
}

impl LogRule {
    fn parse(value: &str) -> Option<Self> {
        if value == "inherit" {
            return Some(Self::Inherit);
        }
        LogLevel::parse(value).map(Self::Filter)
    }

    /// The level the emitted logger gets: `None` inherits `<logger level>`.
    fn level(self) -> Option<LogLevel> {
        match self {
            Self::Inherit => None,
            Self::Filter(level) => Some(level),
        }
    }
}

/// Read the `# espforge` section into [`Meta`] plus its `<options>` node.
pub fn core_from_section<'n, 'a>(
    section_offset: usize,
    nodes: &'n [ParsedNode<'a>],
) -> Result<(CoreSettings, Option<&'n ParsedNode<'a>>), Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut project = SingletonSlot::Absent;
    let mut chip = SingletonSlot::Absent;
    let mut runtime = SingletonSlot::Absent;
    let mut console = SingletonSlot::Absent;
    let mut ota = SingletonSlot::Absent;
    let mut logger = SingletonSlot::Absent;
    let mut options = SingletonSlot::Absent;

    for n in nodes {
        match n.tag_name {
            "project" => fill_slot(&mut project, n, &mut errors),
            "chip" => fill_slot(&mut chip, n, &mut errors),
            "runtime" => fill_slot(&mut runtime, n, &mut errors),
            "console" => fill_slot(&mut console, n, &mut errors),
            "ota" => fill_slot(&mut ota, n, &mut errors),
            "logger" => fill_slot(&mut logger, n, &mut errors),
            "options" => fill_slot(&mut options, n, &mut errors),
            other => errors.push(Diagnostic::error(
                codes::CORE_UNKNOWN_ELEMENT,
                node_span(n),
                format!("unknown element <{other}> in # espforge"),
                "expected one of <project>, <chip>, <runtime>, <console>, <ota>, <logger>, <options>",
            )),
        }

        // A key the tag does not declare is a typo, not a default. Report every
        // one at its name, exactly where the author wrote it.
        if let Some((_, known)) = KNOWN_ATTRS.iter().find(|(tag, _)| *tag == n.tag_name) {
            for attr in &n.attributes {
                if !known.contains(&attr.key) {
                    errors.push(Diagnostic::error(
                        codes::ATTR_UNKNOWN,
                        key_span(attr),
                        format!("unknown attribute on <{}>", n.tag_name),
                        format!(
                            "unknown attribute `{}`; expected one of: {}",
                            attr.key,
                            known.join(", ")
                        ),
                    ));
                }
            }
        }
    }

    let short = |label: &str| {
        Diagnostic::error(
            codes::CORE_INCOMPLETE,
            section_offset..section_offset,
            "# espforge is incomplete",
            label,
        )
    };

    let name = project.present().and_then(|p| p.get_attr("name"));
    if name.is_none() {
        errors.push(short("# espforge needs <project name=\"...\" />"));
    }

    // Chip: present, and a chip esp-metadata knows about.
    let chip = match chip.present().map(|n| (n, n.get_attr("type"))) {
        None => {
            errors.push(short("# espforge needs <chip type=\"...\" />"));
            None
        }
        Some((node, None)) => {
            errors.push(Diagnostic::error(
                codes::CORE_CHIP_WITHOUT_TYPE,
                node_span(node),
                "<chip> is missing its type",
                "expected <chip type=\"esp32c3\" />",
            ));
            None
        }
        Some((node, Some(c))) => {
            if chips::is_supported_chip(c) {
                Some(c)
            } else {
                errors.push(Diagnostic::error(
                    codes::CORE_UNKNOWN_CHIP,
                    type_span(node),
                    "unknown chip",
                    format!(
                        "\"{c}\" is not a supported chip (expected one of: {})",
                        chips::supported_chips().join(", ")
                    ),
                ));
                None
            }
        }
    };

    let runtime = match runtime.present() {
        Some(node) => match node.get_attr("type") {
            Some("blocking") => Some(Runtime::Blocking),
            Some("embassy") => Some(Runtime::Embassy),
            Some(other) => {
                errors.push(Diagnostic::error(
                    codes::CORE_UNKNOWN_RUNTIME,
                    type_span(node),
                    "unknown runtime",
                    format!("\"{other}\" is not a runtime (expected \"blocking\" or \"embassy\")"),
                ));
                None
            }
            None => {
                errors.push(Diagnostic::error(
                    codes::CORE_RUNTIME_WITHOUT_TYPE,
                    node_span(node),
                    "<runtime> is missing its type",
                    "expected <runtime type=\"blocking\" /> or <runtime type=\"embassy\" />",
                ));
                None
            }
        },
        None => {
            errors.push(short("# espforge needs <runtime type=\"...\" />"));
            None
        }
    };

    // Optional; defaults to UART.
    let console = match console.present().map(|n| (n, n.get_attr("type"))) {
        None => console_default(),
        Some((_, Some("uart"))) => Console::Uart,
        Some((_, Some("jtag-serial"))) => Console::JtagSerial,
        Some((node, Some(other))) => {
            errors.push(Diagnostic::error(
                codes::CORE_UNKNOWN_CONSOLE,
                type_span(node),
                "unknown console",
                format!("\"{other}\" is not a console (expected \"uart\" or \"jtag-serial\")"),
            ));
            console_default()
        }
        Some((node, None)) => {
            errors.push(Diagnostic::error(
                codes::CORE_CONSOLE_WITHOUT_TYPE,
                node_span(node),
                "<console> is missing its type",
                "expected <console type=\"uart\" /> or <console type=\"jtag-serial\" />",
            ));
            console_default()
        }
    };

    // Optional; `<ota />` alone means 4MB with rollback.
    let ota = match ota.present() {
        None => None,
        Some(node) => {
            let mut config = OtaMeta {
                flash_size: flash_size_default(),
                rollback: rollback_default(),
            };
            if let Some(value) = node.get_attr("flash_size") {
                match FlashSize::parse(value) {
                    Some(size) => config.flash_size = size,
                    None => {
                        let span = node
                            .get_attr_spanned("flash_size")
                            .map(attr_span)
                            .unwrap_or_else(|| node_span(node));
                        errors.push(Diagnostic::error(
                            codes::CORE_UNKNOWN_FLASH_SIZE,
                            span,
                            "unknown flash size",
                            format!(
                                "\"{value}\" is not a flash size (expected one of: {})",
                                FlashSize::CHOICES.join(", ")
                            ),
                        ));
                    }
                }
            }
            if let Some(value) = node.get_attr("rollback") {
                match value {
                    "true" => config.rollback = true,
                    "false" => config.rollback = false,
                    other => {
                        let span = node
                            .get_attr_spanned("rollback")
                            .map(attr_span)
                            .unwrap_or_else(|| node_span(node));
                        errors.push(Diagnostic::error(
                            codes::CORE_INVALID_ROLLBACK,
                            span,
                            "invalid rollback value",
                            format!(
                                "\"{other}\" is not a boolean (expected \"true\" or \"false\")"
                            ),
                        ));
                    }
                }
            }
            Some(config)
        }
    };

    // Optional; without it the generated main keeps esp-println's `ESP_LOG`
    // logger, which is what every project had before `<logger>` existed.
    let logger = logger.present().map(|node| {
        let mut config = logger_defaults();
        if let Some(value) = node.get_attr("level") {
            match LogLevel::parse(value) {
                Some(level) => config.level = level,
                None => errors.push(invalid_level(node, "level", value, &LogLevel::CHOICES)),
            }
        }
        for (attr, slot) in [
            ("drivers", &mut config.drivers),
            ("network", &mut config.network),
            ("hal", &mut config.hal),
        ] {
            let Some(value) = node.get_attr(attr) else {
                continue;
            };
            match LogRule::parse(value) {
                Some(rule) => *slot = rule.level(),
                None => errors.push(invalid_level(node, attr, value, INHERIT_CHOICES)),
            }
        }
        config
    });

    match (name, chip, runtime) {
        (Some(name), Some(chip), Some(runtime)) if errors.is_empty() => Ok((
            CoreSettings {
                name: name.to_string(),
                description: project
                    .present()
                    .and_then(|p| p.get_attr("description"))
                    .map(str::to_string),
                chip: chip.to_string(),
                runtime,
                console,
                ota,
                logger,
            },
            options.present(),
        )),
        _ => Err(errors),
    }
}

/// The span of a `<… type="…">` value, or the element's own when the node kept
/// no spanned attribute (a value is always present where this is called).
fn type_span(node: &ParsedNode<'_>) -> std::ops::Range<usize> {
    node.get_attr_spanned("type")
        .map(attr_span)
        .unwrap_or_else(|| node_span(node))
}

/// A `<logger>` value outside its choices, located at the value as written.
fn invalid_level(node: &ParsedNode<'_>, attr: &str, value: &str, choices: &[&str]) -> Diagnostic {
    let span = node
        .get_attr_spanned(attr)
        .map(attr_span)
        .unwrap_or_else(|| node_span(node));
    Diagnostic::error(
        codes::CORE_INVALID_LOG_LEVEL,
        span,
        "invalid log level",
        format!(
            "<logger {attr}=\"{value}\">: expected one of {}",
            choices.join(", ")
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(src: &str, span: crate::l0::ids::Span) -> &str {
        &src[span.start as usize..span.end as usize]
    }
    use crate::l1::espf::{JunkSpan, parse_espf};
    use std::collections::HashMap;

    #[allow(clippy::type_complexity)]
    fn parse_espf_runtime_with_diagnostics(
        src: &str,
    ) -> (
        HashMap<String, Vec<ParsedNode<'_>>>,
        Vec<JunkSpan>,
        HashMap<String, usize>,
    ) {
        let ast = parse_espf(src);
        (ast.sections, ast.junk, ast.header_offsets)
    }

    const HEAD: &str = "# espforge\n  <project name=\"hello\"/>\n  <runtime type=\"blocking\" />\n";

    fn core(rest: &str) -> Result<CoreSettings, Vec<Diagnostic>> {
        let src = format!("{HEAD}{rest}");
        let (sections, _junk, offsets) = parse_espf_runtime_with_diagnostics(&src);
        core_from_section(offsets["espforge"], &sections["espforge"]).map(|(m, _)| m)
    }

    #[test]
    fn parses_helloworld_header() {
        let m = core("  <chip type=\"esp32c3\" />\n").unwrap();
        assert_eq!(m.chip, "esp32c3");
        assert_eq!(m.runtime, Runtime::Blocking);
    }

    #[test]
    fn console_defaults_to_uart_and_can_be_jtag() {
        assert_eq!(
            core("  <chip type=\"esp32c3\" />\n").unwrap().console,
            Console::Uart
        );
        let m = core("  <chip type=\"esp32c3\" />\n  <console type=\"jtag-serial\" />\n").unwrap();
        assert_eq!(m.console, Console::JtagSerial);
    }

    #[test]
    fn unknown_console_points_at_the_value() {
        let src = format!("{HEAD}  <chip type=\"esp32c3\" />\n  <console type=\"usb\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].code, codes::CORE_UNKNOWN_CONSOLE);
        assert_eq!(text(&src, errs[0].primary), "usb");
    }

    #[test]
    fn unknown_chip_is_reported_at_the_value() {
        let src = format!("{HEAD}  <chip type=\"esp99\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].code, codes::CORE_UNKNOWN_CHIP);
        assert_eq!(errs[0].message, "unknown chip");
        assert_eq!(text(&src, errs[0].primary), "esp99");
    }

    #[test]
    fn unknown_runtime_points_at_the_value() {
        let src = "# espforge\n  <project name=\"h\" />\n  <chip type=\"esp32c3\" />\n  <runtime type=\"fome\" />\n";
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs[0].code, codes::CORE_UNKNOWN_RUNTIME);
        assert_eq!(text(src, errs[0].primary), "fome");
    }

    #[test]
    fn options_element_is_returned() {
        let src = format!("{HEAD}  <chip type=\"esp32c3\" />\n  <options defaults=\"true\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let (_, opts) = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap();
        assert_eq!(opts.unwrap().tag_name, "options");
    }

    #[test]
    fn missing_chip_is_reported_at_the_section_header() {
        let src = HEAD.to_string();
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert!(errs.iter().any(|e| e.labels[0].text.contains("<chip")));
        assert!(errs.iter().all(|e| e.code == codes::CORE_INCOMPLETE));
        assert!(
            errs.iter()
                .all(|e| src[e.primary.start as usize..].starts_with('#'))
        );
    }

    /// `<ota />` alone is 4 MB with rollback; both attributes are optional.
    #[test]
    fn ota_defaults_to_4mb_with_rollback() {
        let m = core("  <chip type=\"esp32c3\" />\n  <ota />\n").unwrap();
        let ota = m.ota.expect("<ota /> is recorded");
        assert_eq!(ota.flash_size, FlashSize::Mb4);
        assert!(ota.rollback);
    }

    #[test]
    fn ota_reads_its_two_attributes() {
        let m =
            core("  <chip type=\"esp32c3\" />\n  <ota flash_size=\"8MB\" rollback=\"false\" />\n")
                .unwrap();
        let ota = m.ota.expect("<ota /> is recorded");
        assert_eq!(ota.flash_size, FlashSize::Mb8);
        assert!(!ota.rollback);
    }

    /// A flash size the schema does not offer is reported at the value, and a
    /// duplicate `<ota>` is the same duplicate-element error as `<chip>`.
    #[test]
    fn an_unknown_flash_size_is_located_at_the_value() {
        let src = format!("{HEAD}  <chip type=\"esp32c3\" />\n  <ota flash_size=\"32MB\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::CORE_UNKNOWN_FLASH_SIZE);
        assert_eq!(text(&src, errs[0].primary), "32MB");
    }

    /// `<ota flashsize="8MB" />` is a typo for `flash_size`, not a default:
    /// the unknown key is underlined at its own name.
    #[test]
    fn a_misspelled_ota_attribute_is_refused() {
        let src = format!("{HEAD}  <chip type=\"esp32c3\" />\n  <ota flashsize=\"8MB\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::ATTR_UNKNOWN);
        assert_eq!(errs[0].message, "unknown attribute on <ota>");
        assert!(errs[0].labels[0].text.contains("`flashsize`"));
        assert_eq!(text(&src, errs[0].primary), "flashsize");
    }

    #[test]
    fn a_duplicate_ota_is_refused() {
        let src =
            format!("{HEAD}  <chip type=\"esp32c3\" />\n  <ota />\n  <ota flash_size=\"2MB\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::CORE_DUPLICATE_ELEMENT);
        assert!(errs[0].message.contains("duplicate <ota>"));
    }

    #[test]
    fn an_invalid_rollback_value_is_named() {
        let src = format!("{HEAD}  <chip type=\"esp32c3\" />\n  <ota rollback=\"yes\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::CORE_INVALID_ROLLBACK);
        assert_eq!(text(&src, errs[0].primary), "yes");
    }

    /// `<logger />` alone is the schema's default: app at info, the silicon
    /// layer at warn, drivers and network inheriting.
    #[test]
    fn logger_defaults_to_info_with_a_quiet_hal() {
        let m = core("  <chip type=\"esp32c3\" />\n  <logger />\n").unwrap();
        let logger = m.logger.expect("<logger /> is recorded");
        assert_eq!(logger.level, LogLevel::Info);
        assert_eq!(logger.drivers, None);
        assert_eq!(logger.network, None);
        assert_eq!(logger.hal, Some(LogLevel::Warn));
        assert!(!logger.silenced());
    }

    #[test]
    fn logger_reads_its_four_attributes() {
        let m = core(
            "  <chip type=\"esp32c3\" />\n  <logger level=\"warn\" drivers=\"debug\" network=\"none\" hal=\"inherit\" />\n",
        )
        .unwrap();
        let logger = m.logger.expect("<logger> is recorded");
        assert_eq!(logger.level, LogLevel::Warn);
        assert_eq!(logger.drivers, Some(LogLevel::Debug));
        assert_eq!(logger.network, Some(LogLevel::Off));
        assert_eq!(logger.hal, None, "inherit follows level");
    }

    #[test]
    fn a_logger_level_none_is_silence() {
        let m = core("  <chip type=\"esp32c3\" />\n  <logger level=\"none\" />\n").unwrap();
        assert!(m.logger.expect("<logger> is recorded").silenced());
        // A project without the element keeps esp-println's logger.
        let absent = core("  <chip type=\"esp32c3\" />\n").unwrap();
        assert!(absent.logger.is_none());
    }

    #[test]
    fn an_invalid_log_level_is_located_at_the_value() {
        for (attr, value, source) in [
            (
                "level",
                "quiet",
                format!("{HEAD}  <chip type=\"esp32c3\" />\n  <logger level=\"quiet\" />\n"),
            ),
            (
                "drivers",
                "loud",
                format!("{HEAD}  <chip type=\"esp32c3\" />\n  <logger drivers=\"loud\" />\n"),
            ),
        ] {
            let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&source);
            let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
            assert_eq!(errs.len(), 1, "{errs:?}");
            assert_eq!(errs[0].code, codes::CORE_INVALID_LOG_LEVEL);
            assert_eq!(errs[0].message, "invalid log level");
            assert_eq!(text(&source, errs[0].primary), value, "{attr}");
        }
    }

    #[test]
    fn a_duplicate_logger_is_refused() {
        let src = format!(
            "{HEAD}  <chip type=\"esp32c3\" />\n  <logger />\n  <logger level=\"warn\" />\n"
        );
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].code, codes::CORE_DUPLICATE_ELEMENT);
        assert!(errs[0].message.contains("duplicate <logger>"));
    }

    #[test]
    fn unknown_and_duplicate_elements_are_located() {
        let src =
            format!("{HEAD}  <chip type=\"esp32c3\" />\n  <gizmo />\n  <chip type=\"esp32\" />\n");
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 2);
        assert_eq!(errs[0].code, codes::CORE_UNKNOWN_ELEMENT);
        assert_eq!(text(&src, errs[0].primary), "<gizmo");
        assert_eq!(errs[1].code, codes::CORE_DUPLICATE_ELEMENT);
        assert!(errs[1].message.contains("duplicate <chip>"));
    }

    /// A refused copy does not hide the first element: the board still has
    /// its chip, and every extra copy is reported at its own tag.
    #[test]
    fn every_extra_copy_of_a_singleton_is_reported() {
        let src = format!(
            "{HEAD}  <chip type=\"esp32c3\" />\n  <chip type=\"esp32\" />\n  <chip type=\"esp32s3\" />\n"
        );
        let (sections, _, offsets) = parse_espf_runtime_with_diagnostics(&src);
        let errs = core_from_section(offsets["espforge"], &sections["espforge"]).unwrap_err();
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs.iter().all(|e| e.code == codes::CORE_DUPLICATE_ELEMENT));
        assert!(
            !errs.iter().any(|e| e.code == codes::CORE_INCOMPLETE),
            "the first chip still counts"
        );
    }

    /// The contract this reader owes `espf.schema.kdl`: `KNOWN_ATTRS` is not a
    /// second schema, it is the schema's `espforge` section, in order.
    ///
    /// A `# espforge` attribute added, removed or reordered on either side
    /// fails here instead of drifting.
    #[test]
    fn the_core_vocabulary_is_the_schema() {
        for (tag, attrs) in KNOWN_ATTRS {
            let declared: Vec<&str> = element(tag)
                .attrs
                .iter()
                .map(|attr| attr.name.as_str())
                .collect();
            assert_eq!(declared, *attrs, "<{tag}>");
        }

        let mut in_schema: Vec<&str> = crate::l1::catalogue::schema()
            .elements
            .iter()
            .filter(|element| element.section == "espforge")
            .map(|element| element.tag.as_str())
            .collect();
        in_schema.sort_unstable();

        let mut in_reader: Vec<&str> = KNOWN_ATTRS.iter().map(|(tag, _)| *tag).collect();
        // `<options>` is read by `Answers::from_node`, not here.
        in_reader.push("options");
        in_reader.sort_unstable();

        assert_eq!(in_schema, in_reader);
    }

    /// `FlashSize`, `LogLevel` and `INHERIT_CHOICES` are the schema's choice
    /// lists; the reader's own spellings cannot add or lose a value.
    #[test]
    fn the_flash_sizes_and_log_levels_are_the_schema_choices() {
        let expected: Vec<String> = FlashSize::CHOICES
            .iter()
            .map(|choice| choice.to_string())
            .collect();
        assert_eq!(choices("ota", "flash_size"), expected);

        let expected: Vec<String> = LogLevel::CHOICES
            .iter()
            .map(|choice| choice.to_string())
            .collect();
        assert_eq!(choices("logger", "level"), expected);

        for attr in ["drivers", "network", "hal"] {
            let expected: Vec<String> = INHERIT_CHOICES
                .iter()
                .map(|choice| choice.to_string())
                .collect();
            assert_eq!(choices("logger", attr), expected, "logger.{attr}");
        }
    }

    fn element(tag: &str) -> &'static crate::l1::schema::Element {
        crate::l1::catalogue::schema()
            .element(tag)
            .unwrap_or_else(|| panic!("`<{tag}>` is not in espf.schema.kdl"))
    }

    fn choices(tag: &str, attr: &str) -> Vec<String> {
        let def = element(tag)
            .attrs
            .iter()
            .find(|def| def.name == attr)
            .unwrap_or_else(|| panic!("`<{tag}>` declares no `{attr}`"));
        match &def.kind {
            crate::l1::schema::AttrKind::Choice(names) => names.clone(),
            other => panic!("`<{tag} {attr}>` is a `{}`, not a choice", other.display()),
        }
    }
}
