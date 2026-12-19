//! Diagnostics, stable codes and concrete layer errors.
//!
//! A `Diagnostic` always carries a stable code, a severity, a primary span,
//! labels, optional help and optional fixes. The codes are data: the human
//! renderer does not print the code.

use std::fmt;

/// A byte range into the original source.
pub type Span = super::ids::Span;

/// The whole set of problems from one stage, in render order.
pub type Diagnostics = Vec<Diagnostic>;

/// How loudly a diagnostic is reported. Only errors fail a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl Severity {
    /// The lowercase spelling used by the machine format.
    pub const fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

/// A stable diagnostic code (`E0701`): `E` or `W` plus four digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DiagCode(&'static str);

impl DiagCode {
    /// A code with the `E`/`W` + four-digit spelling.
    pub const fn new(code: &'static str) -> Self {
        Self(code)
    }

    /// The code as it appears in machine output.
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// One underline and its explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub text: String,
}

/// One text replacement. Spans are byte offsets into the original source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub text: String,
}

/// A suggested edit, shown as one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<Edit>,
}

/// One located problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable code for this message (see [`codes`]).
    pub code: DiagCode,
    pub severity: Severity,
    /// Short summary on the `error:` line.
    pub message: String,
    /// Where the diagnostic points.
    pub primary: Span,
    /// Underline text, primary label included.
    pub labels: Vec<Label>,
    pub help: Option<String>,
    pub fixes: Vec<Fix>,
}

impl Diagnostic {
    /// An error with a primary span and one label.
    pub fn error(
        code: DiagCode,
        primary: impl Into<Span>,
        message: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        let primary = primary.into();
        Self {
            code,
            severity: Severity::Error,
            message: message.into(),
            labels: vec![Label {
                span: primary,
                text: label.into(),
            }],
            primary,
            help: None,
            fixes: Vec::new(),
        }
    }

    /// A warning with a primary span and one label.
    pub fn warning(
        code: DiagCode,
        primary: impl Into<Span>,
        message: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::error(code, primary, message, label)
        }
    }

    /// Add a context underline.
    pub fn with_label(mut self, span: impl Into<Span>, text: impl Into<String>) -> Self {
        self.labels.push(Label {
            span: span.into(),
            text: text.into(),
        });
        self
    }

    /// Add a `help:` line.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Add a machine-applicable fix.
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// The label rendered as the primary annotation, if one matches the
    /// primary span exactly.
    pub fn primary_label(&self) -> Option<&Label> {
        self.labels.iter().find(|label| label.span == self.primary)
    }
}

/// A warning is a `Diagnostic` with `Severity::Warning`.
pub type Warning = Diagnostic;

/// How a command failure maps to an exit code: user input is 1, an internal
/// or I/O failure is 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitClass {
    User,
    Internal,
}

impl ExitClass {
    /// The process exit code for this class.
    pub const fn exit_code(self) -> u8 {
        match self {
            ExitClass::User => 1,
            ExitClass::Internal => 2,
        }
    }
}

/// A failure while parsing source or manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Diagnostics(Diagnostics),
}

impl ParseError {
    /// The exit class for this failure.
    pub const fn exit_class(&self) -> ExitClass {
        ExitClass::User
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Diagnostics(items) => {
                write!(f, "parse failed with {} diagnostic(s)", items.len())
            }
        }
    }
}

impl std::error::Error for ParseError {}

/// A failure while lowering a parsed board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    Diagnostics(Diagnostics),
}

impl LowerError {
    /// The exit class for this failure.
    pub const fn exit_class(&self) -> ExitClass {
        ExitClass::User
    }
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LowerError::Diagnostics(items) => {
                write!(f, "lowering failed with {} diagnostic(s)", items.len())
            }
        }
    }
}

impl std::error::Error for LowerError {}

/// A failure while emitting generated files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmitError {
    Diagnostics(Diagnostics),
    Internal(String),
}

impl EmitError {
    /// The exit class for this failure.
    pub const fn exit_class(&self) -> ExitClass {
        ExitClass::Internal
    }
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EmitError::Diagnostics(items) => {
                write!(f, "emission failed with {} diagnostic(s)", items.len())
            }
            EmitError::Internal(message) => write!(f, "internal emission error: {message}"),
        }
    }
}

impl std::error::Error for EmitError {}

/// A failure from project check/gen/build operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectError {
    User(String),
    Diagnostics(Diagnostics),
    Internal(String),
    Io(String),
}

impl ProjectError {
    /// The exit class for this failure.
    pub const fn exit_class(&self) -> ExitClass {
        match self {
            ProjectError::User(_) | ProjectError::Diagnostics(_) => ExitClass::User,
            ProjectError::Internal(_) | ProjectError::Io(_) => ExitClass::Internal,
        }
    }
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::User(message) => f.write_str(message),
            ProjectError::Diagnostics(items) => {
                write!(f, "{} diagnostic(s)", items.len())
            }
            ProjectError::Internal(message) => write!(f, "internal error: {message}"),
            ProjectError::Io(message) => write!(f, "io error: {message}"),
        }
    }
}

impl std::error::Error for ProjectError {}

/// A failure from package trust, fetch or archive operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PkgError {
    User(String),
    Internal(String),
}

impl PkgError {
    /// The exit class for this failure.
    pub const fn exit_class(&self) -> ExitClass {
        match self {
            PkgError::User(_) => ExitClass::User,
            PkgError::Internal(_) => ExitClass::Internal,
        }
    }

    /// Whether the display text contains `needle`.
    pub fn contains(&self, needle: &str) -> bool {
        self.to_string().contains(needle)
    }
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PkgError::User(message) => f.write_str(message),
            PkgError::Internal(message) => write!(f, "internal package error: {message}"),
        }
    }
}

impl std::error::Error for PkgError {}

impl From<String> for PkgError {
    fn from(message: String) -> Self {
        PkgError::User(message)
    }
}

impl From<&str> for PkgError {
    fn from(message: &str) -> Self {
        PkgError::User(message.to_string())
    }
}

/// The stable diagnostic codes, one per message. The numbers are the legacy
/// ones and are never renumbered.
pub mod codes {
    use super::DiagCode;

    macro_rules! codes {
        ($($name:ident = $code:literal;)*) => {
            $(pub const $name: DiagCode = DiagCode::new($code);)*
            /// Every code, in declaration order.
            pub const ALL: &[DiagCode] = &[$($name),*];
        };
    }

    codes! {
        SYNTAX_NODE_LINE = "E0101";
        SYNTAX_SECTION_HEADER = "E0102";
        STRUCTURE_DUPLICATE_SECTION = "E0103";
        STRUCTURE_MISSING_SECTION = "E0104";
        STRUCTURE_UNKNOWN_SECTION = "E0105";
        CORE_UNKNOWN_ELEMENT = "E0201";
        CORE_INCOMPLETE = "E0202";
        CORE_DUPLICATE_ELEMENT = "E0203";
        CORE_CHIP_WITHOUT_TYPE = "E0204";
        CORE_UNKNOWN_CHIP = "E0205";
        CORE_RUNTIME_WITHOUT_TYPE = "E0206";
        CORE_UNKNOWN_RUNTIME = "E0207";
        CORE_CONSOLE_WITHOUT_TYPE = "E0208";
        CORE_UNKNOWN_CONSOLE = "E0209";
        CORE_UNKNOWN_FLASH_SIZE = "E0210";
        CORE_INVALID_ROLLBACK = "E0211";
        CORE_INVALID_LOG_LEVEL = "E0212";
        OPTION_UNKNOWN = "E0301";
        OPTION_INVALID_VALUE = "E0302";
        OPTION_DERIVED = "E0306";
        OPTION_REQUIRES = "E0307";
        OPTION_UNAVAILABLE = "E0308";
        OPTION_MUTUALLY_EXCLUSIVE = "E0309";
        OPTION_NO_CONSOLE = "E0310";
        VALUE_WRONG_TYPE = "E0311";
        VALUE_NOT_BOOLEAN = "E0312";
        VALUE_NOT_NUMBER = "E0313";
        VALUE_KEY_KIND = "E0314";
        VALUE_MISSING_ATTRIBUTE = "E0315";
        ATTR_UNKNOWN = "E0316";
        ID_DUPLICATE = "E0317";
        PERIPHERAL_UNSUPPORTED = "E0501";
        GPIO_INVALID_PIN = "E0502";
        GPIO_INVALID_DIRECTION = "E0503";
        I2C_INVALID_ID = "E0504";
        I2C_INVALID_PIN = "E0505";
        I2C_INVALID_FREQUENCY = "E0506";
        SPI_INVALID_ID = "E0507";
        SPI_INVALID_PIN = "E0508";
        SPI_INVALID_MODE = "E0509";
        SPI_INVALID_FREQUENCY = "E0510";
        UART_INVALID_ID = "E0511";
        UART_INVALID_PERIPHERAL = "E0512";
        UART_INVALID_PIN = "E0513";
        WIFI_NO_RADIO = "E0514";
        WIFI_INVALID_ID = "E0515";
        GPIO_NOT_ON_CHIP = "E0516";
        GPIO_RESERVED_FLASH = "E0517";
        GPIO_NOT_OUTPUT_CAPABLE = "E0518";
        PIN_CAPS_MISSING = "E0519";
        GPIO_STRAPPING = "W0520";
        UART_INVALID_BAUD = "E0521";
        PERIPHERAL_NOT_SUPPORTED = "E0522";
        PERIPHERAL_INVALID_ID = "E0523";
        PERIPHERAL_INVALID_FREQUENCY = "E0524";
        PERIPHERAL_INVALID_PARAM = "E0525";
        PERIPHERAL_UNKNOWN_CAPABILITY = "E0526";
        PERIPHERAL_SLOT_UNAVAILABLE = "E0527";
        PERIPHERAL_SLOT_CONFLICT = "E0528";
        ADC_NOT_SUPPORTED = "E0533";
        ADC_INVALID_ID = "E0534";
        ADC_INVALID_PIN = "E0535";
        ADC_INVALID_ATTENUATION = "E0536";
        RMT_NOT_SUPPORTED = "E0530";
        RMT_INVALID_ID = "E0531";
        RMT_INVALID_FREQUENCY = "E0532";
        COMPONENT_INVALID_LED = "E0601";
        COMPONENT_INVALID_BUTTON = "E0602";
        COMPONENT_UNSUPPORTED = "E0606";
        COMPONENT_UNKNOWN_GPIO = "E0608";
        COMPONENT_WRONG_DIRECTION = "E0609";
        COMPONENT_INVALID_ID = "E0614";
        COMPONENT_INVALID = "E0615";
        COMPONENT_UNKNOWN_WIFI = "E0616";
        COMPONENT_WIFI_RADIO_USED = "E0617";
        COMPONENT_INVALID_SSID = "E0618";
        COMPONENT_INVALID_PASSWORD = "E0619";
        COMPONENT_OPEN_WITH_PASSWORD = "E0620";
        COMPONENT_INVALID_WIFI = "E0622";
        COMPONENT_RESERVED_ID = "E0623";
        CONFLICT_PIN = "E0701";
        CONFLICT_PIN_USED = "E0702";
        CONFLICT_DIRECTION = "E0703";
        CONFLICT_PERIPHERAL = "E0704";
        CONFLICT_I2C_WIRING = "E0705";
        CONFLICT_SPI_WIRING = "E0706";
        CONFLICT_UART_WIRING = "E0707";
        CONFLICT_I2C_ADDRESS = "E0708";
        CONFLICT_RUNTIME_HELD = "E0709";
        SERVICE_UNKNOWN_NETWORK = "E0801";
        SERVICE_REQUIRES_EMBASSY = "E0802";
        SERVICE_BUFFER_TOO_SMALL = "E0803";
        SERVICE_INSECURE_WARNING = "W0804";
        SERVICE_INVALID = "E0805";
        SERVICE_UNSUPPORTED = "E0806";
        SERVICE_RESERVED_ID = "E0807";
        SERVICE_TLS_UNVERIFIED = "E0808";
        DEVICE_UNKNOWN_COMPONENT = "E0901";
        DEVICE_UNKNOWN_GPIO = "E0902";
        DEVICE_WRONG_DIRECTION = "E0903";
        DEVICE_INVALID_ID = "E0904";
        DEVICE_UNSUPPORTED = "E0905";
        DEVICE_REQUIRES_BLOCKING = "E0906";
        DEVICE_INVALID = "E0907";
        DEVICE_RESERVED_ID = "E0908";
        DEVICE_BUS_MODE_CONFLICT = "E0909";
        DEVICE_DRIVER_MODE_CONFLICT = "E0911";
        RMT_CHANNEL_UNAVAILABLE = "E0912";
        RMT_CHANNEL_CONFLICT = "E0913";
        DEVICE_DRIVER_DEPENDENCY_CONFLICT = "E0914";
        SUBSTITUTION_INVALID_NAME = "E1201";
        SUBSTITUTION_UNDEFINED = "E1202";
        SUBSTITUTION_FILE = "E1203";
        INTERNAL = "E1301";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_builders_set_every_field() {
        let diagnostic = Diagnostic::error(
            codes::CORE_UNKNOWN_ELEMENT,
            Span::new(4, 8),
            "bad element",
            "no such thing",
        )
        .with_label(Span::new(20, 24), "declared here")
        .with_help("use a known tag")
        .with_fix(Fix {
            title: "rename".into(),
            edits: vec![Edit {
                span: Span::new(4, 8),
                text: "gpio".into(),
            }],
        });
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.primary_label().unwrap().text, "no such thing");
        assert_eq!(diagnostic.labels.len(), 2);
        assert_eq!(diagnostic.help.as_deref(), Some("use a known tag"));
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(diagnostic.primary, Span::new(4, 8));
    }

    #[test]
    fn warning_is_a_diagnostic_with_warning_severity() {
        let warning: Warning =
            Diagnostic::warning(codes::GPIO_STRAPPING, Span::new(0, 1), "strapping", "here");
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(warning.severity.as_str(), "warning");
        assert_eq!(Severity::Error.as_str(), "error");
        assert_eq!(Severity::Note.as_str(), "note");
        assert_eq!(warning.primary_label().unwrap().text, "here");
    }

    #[test]
    fn exit_classes_map_to_one_and_two() {
        assert_eq!(ExitClass::User.exit_code(), 1);
        assert_eq!(ExitClass::Internal.exit_code(), 2);
        let items = vec![Diagnostic::error(
            codes::INTERNAL,
            Span::new(0, 1),
            "boom",
            "here",
        )];
        assert_eq!(
            ParseError::Diagnostics(items.clone()).exit_class(),
            ExitClass::User
        );
        assert_eq!(
            LowerError::Diagnostics(items.clone()).exit_class(),
            ExitClass::User
        );
        assert_eq!(
            EmitError::Diagnostics(items.clone()).exit_class(),
            ExitClass::Internal
        );
        assert_eq!(
            EmitError::Internal("x".into()).exit_class(),
            ExitClass::Internal
        );
        assert_eq!(ProjectError::User("x".into()).exit_class(), ExitClass::User);
        assert_eq!(
            ProjectError::Diagnostics(items).exit_class(),
            ExitClass::User
        );
        assert_eq!(
            ProjectError::Internal("x".into()).exit_class(),
            ExitClass::Internal
        );
        assert_eq!(
            ProjectError::Io("x".into()).exit_class(),
            ExitClass::Internal
        );
        assert_eq!(PkgError::User("x".into()).exit_class(), ExitClass::User);
        assert_eq!(
            PkgError::Internal("x".into()).exit_class(),
            ExitClass::Internal
        );
        assert!(format!("{}", PkgError::User("bad".into())).contains("bad"));
        assert!(format!("{}", ProjectError::Io("disk".into())).contains("disk"));
    }

    #[test]
    fn every_code_is_well_formed_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for code in codes::ALL {
            let text = code.as_str();
            let bytes = text.as_bytes();
            assert_eq!(bytes.len(), 5, "{text}");
            assert!(matches!(bytes[0], b'E' | b'W'), "{text}");
            assert!(bytes[1..].iter().all(u8::is_ascii_digit), "{text}");
            assert!(seen.insert(text), "{text} is declared twice");
        }
        assert_eq!(codes::CORE_UNKNOWN_ELEMENT.as_str(), "E0201");
        assert_eq!(codes::DEVICE_DRIVER_DEPENDENCY_CONFLICT.as_str(), "E0914");
        assert_eq!(codes::INTERNAL.as_str(), "E1301");
    }
}
