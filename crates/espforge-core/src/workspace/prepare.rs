//! The front half shared by every command: parse -> structure -> substitutions
//! -> `# espforge` core -> options -> flag overrides -> resolve -> lower.
//!
//! One function, so the commands cannot disagree. Nothing here prints: the
//! binary decides how a failure looks.

use std::path::Path;

use crate::diag::{Diagnostic, Diagnostics};
use crate::options::Options;
use crate::parse::{Ast, junk_diagnostics, parse_espf};
use crate::compiler::board::ResolvedBoard;
use crate::compiler::core::{CoreSettings, ProjectConfig, core_from_section};
use crate::compiler::dispatch::lower_with_config;
use crate::compiler::options::{Answers, answers_from_node, derived_inputs, resolve_config};
use crate::compiler::session::Session;

use super::answers::Overrides;
use super::drivers::{self, Manifests, UsedDriver};
use super::source::Source;
use super::substitutions;

/// Why a pipeline stage stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    fn from(message: String) -> Self {
        Invalid::Message(message)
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

    /// The one-line text for a failure that has no snippet.
    pub fn message(&self) -> Option<&str> {
        match self {
            Invalid::Message(message) => Some(message),
            Invalid::Diagnostics(_) => None,
        }
    }
}

/// A fully validated spec: final settings (file + flag overrides), resolved
/// options and the lowered hardware.
pub struct Checked<'a> {
    pub source: &'a Source,
    pub parsed: Ast<'a>,
    /// The schema this board was checked against: the bundled files plus the
    /// project's own drivers.
    pub session: Session,
    /// Core settings after flag overrides.
    pub meta: CoreSettings,
    /// One typed project config: core settings plus resolved build flags and
    /// provenance.
    pub config: ProjectConfig,
    /// Option answers after flag overrides.
    pub answers: Answers,
    /// Resolved fixed options, projected directly from `config`.
    pub options: Options,
    /// The lowered hardware: the single assembly point (`ResolvedBoard`).
    pub board: ResolvedBoard,
    /// `note: ...` lines for flags that changed something.
    pub notes: Vec<String>,
}

/// Everything `check`, `gen` and `build` read before rendering or writing.
pub struct Prepared<'a> {
    pub checked: Checked<'a>,
    pub manifests: Manifests,
    pub used: Vec<UsedDriver>,
}

/// Collect manifests, validate the spec, and calculate the used drivers.
///
/// One entry point shared by `check`, `gen` and `build`, so the order and
/// notes cannot drift between commands.
pub fn prepare<'a>(
    source: &'a Source,
    overrides: &Overrides,
) -> Result<Prepared<'a>, crate::diag::ProjectError> {
    let manifests = drivers::collect(source, &overrides.driver_dirs)
        .map_err(crate::diag::ProjectError::User)?;
    let checked = validate_source(source, overrides, &manifests.sources())?;
    let used = drivers::used(checked.session.schema(), &manifests, &checked.board);
    Ok(Prepared {
        checked,
        manifests,
        used,
    })
}

/// Parse a source string, check syntax and structure, apply overrides and
/// resolve the options.
pub fn validate<'a>(src: &'a str, overrides: &Overrides) -> Result<Checked<'a>, Invalid> {
    validate_with(src, overrides, &[])
}

/// [`validate`], with project driver manifests composed in first.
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
    validate_with_dir(&source.text, overrides, manifests, source.dir.as_deref()).map(
        |mut checked| {
            // The checked result remembers where it came from. `parsed`
            // borrows the source text; the source reference is not needed for
            // lowering, so keep the borrow of the text only.
            checked.source = source;
            checked
        },
    )
}

/// The front half, with the directory substitutions are read from.
pub fn validate_with_dir<'a>(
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
    super::substitutions::process_env(name)
}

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
        errors.sort_by_key(|error| error.primary.start);
        return Err(Invalid::Diagnostics(errors));
    }

    // 1b. `env:NAME` substitution, before any value is read.
    let (substitution_errors, substitution_notes) =
        substitutions::resolve_with_notes(&mut parsed, dir, &process_env);
    if !substitution_errors.is_empty() {
        return Err(Invalid::Diagnostics(substitution_errors));
    }

    // 2. `# espforge` core and `<options>`.
    let header = parsed.header_offsets["espforge"];
    let espforge_nodes = &parsed.sections["espforge"];
    let (mut meta, opt_node) = core_from_section(header, espforge_nodes)?;
    let mut answers = answers_from_node(session.schema(), opt_node, header..header)?;
    let derived = derived_inputs(espforge_nodes, &parsed.sections["peripherals"]);

    // 3. Overrides win over the file; collect a note when they change something.
    let mut notes = substitution_notes;
    let mut core_provenance = std::collections::BTreeMap::new();
    overrides.apply_core(&mut meta, &mut notes, &mut core_provenance)?;
    overrides.apply_options(session.schema(), &mut answers, &mut notes)?;

    // 4. Resolve against the (possibly overridden) answers into one typed config.
    let config = resolve_config(
        session.schema(),
        &meta,
        &answers,
        &derived,
        &core_provenance,
    )?;
    // 5. Lower the hardware onto the board, collecting every problem.
    let lowered = lower_with_config(
        config.clone(),
        &parsed.sections["peripherals"],
        &parsed.sections["devices"],
        &parsed.sections["services"],
        &session,
    )?;

    // 6. Lowering warnings ride on the notes the CLI already prints.
    for warning in &lowered.warnings {
        notes.push(format!(
            "⚠️  {}: {} [{}]",
            warning.severity.as_str(),
            warning.message,
            warning.code.as_str()
        ));
    }

    Ok(Checked {
        source: empty_source(),
        parsed,
        session,
        meta,
        config,
        answers,
        options: lowered.board.options,
        board: lowered.board,
        notes,
    })
}

/// A placeholder only used by the string-only entry points, which replace it
/// before returning.
fn empty_source() -> &'static Source {
    static EMPTY: std::sync::OnceLock<Source> = std::sync::OnceLock::new();
    EMPTY.get_or_init(|| Source {
        name: String::new(),
        text: String::new(),
        dir: None,
        example: None,
    })
}
