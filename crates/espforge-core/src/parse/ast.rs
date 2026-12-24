use core::ops::Range;

/// Byte range into the original source text.
pub type Span = Range<usize>;

/// The untyped result of Stage 1 parsing.
///
/// A successful parse always contains all four required sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProject {
    pub espforge: RawSection,
    pub peripherals: RawSection,
    pub devices: RawSection,
    pub services: RawSection,
}

impl RawProject {
    pub fn section(&self, kind: SectionKind) -> &RawSection {
        match kind {
            SectionKind::Espforge => &self.espforge,
            SectionKind::Peripherals => &self.peripherals,
            SectionKind::Devices => &self.devices,
            SectionKind::Services => &self.services,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    Espforge,
    Peripherals,
    Devices,
    Services,
}

impl SectionKind {
    pub const ALL: [SectionKind; 4] = [
        SectionKind::Espforge,
        SectionKind::Peripherals,
        SectionKind::Devices,
        SectionKind::Services,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "espforge" => Some(SectionKind::Espforge),
            "peripherals" => Some(SectionKind::Peripherals),
            "devices" => Some(SectionKind::Devices),
            "services" => Some(SectionKind::Services),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            SectionKind::Espforge => "espforge",
            SectionKind::Peripherals => "peripherals",
            SectionKind::Devices => "devices",
            SectionKind::Services => "services",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSection {
    pub kind: SectionKind,
    /// Span of the section header from `#` through the section name.
    pub header_span: Span,
    /// Span from the start of the header line to the next section or EOF.
    pub span: Span,
    pub elements: Vec<RawElement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawElement {
    pub name: String,
    pub name_span: Span,
    /// Attributes in source order, including duplicate keys.
    pub attributes: Vec<RawAttribute>,
    /// Span of the tag from `<` through `/>`.
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOperator {
    Assign,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAttribute {
    /// Raw dotted key, for example `network1.ssid`.
    pub key: String,
    pub key_span: Span,
    pub operator: AttrOperator,
    /// Raw value between the double quotes.
    pub value: String,
    /// Span of the value content, excluding the quotes.
    pub value_span: Span,
    /// Span of the full attribute from the key through the closing quote.
    pub span: Span,
}
