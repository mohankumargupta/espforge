//! Turning a validated spec into files on disk: collect manifests, validate,
//! render and layer overlays, write the project, verify and record the driver
//! lock.

use std::path::{Path, PathBuf};

use crate::diag::Diagnostic;
pub use crate::diag::ProjectError;
use crate::compiler::core::CoreSettings;
use crate::compiler::emit::templates::crate_name;
use crate::compiler::emit::{self, Artifact};

use super::answers::Overrides;
use super::drivers::{self, UsedDriver};
use super::overlays::{self, OverlayError, OverlayFile, Rendered};
use super::prepare::{self, Checked, Invalid};
use super::source::{self, RuntimeSource, Source};
use super::write;

/// Who a project is, in the machine format's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The `<project name="...">` spelling, not the crate form.
    pub name: String,
    pub chip: String,
    /// `blocking` or `embassy`.
    pub runtime: String,
}

impl Summary {
    fn of(meta: &CoreSettings) -> Self {
        Self {
            name: meta.name.clone(),
            chip: meta.chip.clone(),
            runtime: meta.runtime.as_str().to_string(),
        }
    }
}

/// Type alias kept for code that spells the old name.
pub type OfSummary = Summary;

/// One file a generation wrote: its path relative to `out`, and its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    /// Relative path, `/`-separated.
    pub path: String,
    /// Lowercase hex SHA-256 of the bytes written.
    pub sha256: String,
}

impl WrittenFile {
    pub(crate) fn of(path: impl Into<String>, bytes: &[u8]) -> Self {
        Self {
            path: path.into(),
            sha256: drivers::sha256_hex(bytes),
        }
    }
}

/// What a successful write produced, for the caller's summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub crate_name: String,
    pub summary: Summary,
    /// `note: ...` and `warning: ...` lines.
    pub notes: Vec<String>,
    /// `tag -> manifest path` for every project driver the run used.
    pub drivers: Vec<String>,
    /// Every file the generation wrote, in write order.
    pub files: Vec<WrittenFile>,
}

/// What a successful `check` learned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub summary: Summary,
    /// `note: ...` and `warning: ...` lines the check produced.
    pub notes: Vec<String>,
}

impl From<Invalid> for ProjectError {
    fn from(error: Invalid) -> Self {
        match error {
            Invalid::Diagnostics(diagnostics) => ProjectError::Diagnostics(diagnostics),
            Invalid::Message(message) => ProjectError::User(message),
        }
    }
}

/// Render a validated source and its overlays, without writing anything.
fn render(
    source: &Source,
    checked: &Checked<'_>,
    runtime: &RuntimeSource,
) -> Result<Rendered, ProjectError> {
    let overlay_owned = source::overlay_files(
        source,
        checked
            .options
            .has(crate::options::Options::KEEP_ZIG_SOURCE),
    )
    .map_err(ProjectError::User)?;
    let overlay: Vec<OverlayFile> = overlay_owned
        .iter()
        .map(|(path, contents)| OverlayFile { path, contents })
        .collect();
    let source_dir = source.dir.as_deref().unwrap_or_else(|| Path::new("."));
    let base = emit::generate(
        &checked.board,
        runtime.as_path(),
        Some(&source_dir.to_string_lossy()),
    )
    .map_err(|error| ProjectError::Internal(error.to_string()))?;
    let mut rendered = Rendered {
        artifacts: base.artifacts,
        assets: Vec::new(),
        warnings: Vec::new(),
    };
    rendered
        .artifacts
        .sort_by(|left, right| left.path.cmp(&right.path));
    overlays::layer_overlay(&checked.board, &mut rendered, &overlay).map_err(
        |error| match error {
            OverlayError::PackagePath(message) => ProjectError::User(message),
            other => ProjectError::User(other.to_string()),
        },
    )?;
    // README comes after the base and overlay files, as the old writer did.
    rendered
        .artifacts
        .push(overlays::readme(&checked.meta.name));
    Ok(rendered)
}

fn lock_problem(problems: Vec<drivers::LockProblem>) -> ProjectError {
    ProjectError::User(
        problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Generate `source`'s project under `out`, with no flag overrides and the
/// published runtime.
pub fn generate(source: &Source, out: &Path) -> Result<Written, ProjectError> {
    generate_with(source, out, &Overrides::default(), None)
}

/// [`generate`], with command-line overrides and an optional local runtime.
pub fn generate_with(
    source: &Source,
    out: &Path,
    overrides: &Overrides,
    runtime_path: Option<PathBuf>,
) -> Result<Written, ProjectError> {
    let crate::workspace::prepare::Prepared {
        mut checked,
        manifests,
        used,
    } = prepare::prepare(source, overrides)?;
    checked.notes.extend(manifests.warnings.iter().cloned());
    let lock_dir = source.dir.as_deref().unwrap_or_else(|| Path::new("."));
    if !used.is_empty() {
        verify_lock(lock_dir, &used)?;
    }
    let mut written = write_checked(source, &checked, out, runtime_path)?;
    written.drivers = used
        .iter()
        .map(|driver| format!("{} -> {}", driver.tag, driver.manifest.display()))
        .collect();
    Ok(written)
}

/// `gen` and `check` only verify the lock; they never rewrite it.
/// Lockfile mutation belongs to `espforge driver add|update|remove`.
fn verify_lock(dir: &Path, used: &[UsedDriver]) -> Result<(), ProjectError> {
    if used.is_empty() {
        return Ok(());
    }
    let existing = drivers::read_lock(dir).map_err(ProjectError::User)?;
    let Some(lock) = existing else {
        let problems = used
            .iter()
            .map(|driver| drivers::LockProblem::MissingEntry {
                tag: driver.tag.clone(),
                path: driver.manifest.clone(),
            })
            .collect();
        return Err(lock_problem(problems));
    };
    if let Err(problems) = drivers::verify(Some(&lock), used) {
        return Err(lock_problem(problems));
    }
    Ok(())
}

/// Everything generation reads and validates, without writing anything.
pub fn check(source: &Source, overrides: &Overrides) -> Result<CheckReport, ProjectError> {
    let crate::workspace::prepare::Prepared {
        checked,
        manifests,
        used,
    } = prepare::prepare(source, overrides)?;
    if !used.is_empty() {
        let dir = source.dir.as_deref().unwrap_or_else(|| Path::new("."));
        verify_lock(dir, &used)?;
    }
    source::app_logic(source).map_err(ProjectError::User)?;
    let (runtime, runtime_note) =
        source::runtime_source_with_note(None).map_err(ProjectError::User)?;
    let generated = render(source, &checked, &runtime)?;
    let summary = Summary::of(&checked.meta);
    let mut notes = checked.notes;
    notes.extend(manifests.warnings);
    if let Some(note) = runtime_note {
        notes.push(note);
    }
    notes.extend(
        generated
            .warnings
            .iter()
            .map(|warning| format!("warning: {warning}")),
    );
    Ok(CheckReport { summary, notes })
}

/// Emit and write an already validated spec.
pub fn write_checked(
    source: &Source,
    checked: &Checked<'_>,
    out: &Path,
    runtime_path: Option<PathBuf>,
) -> Result<Written, ProjectError> {
    let (runtime, runtime_note) =
        source::runtime_source_with_note(runtime_path).map_err(ProjectError::User)?;
    let generated = render(source, checked, &runtime)?;
    let app = source::app_logic(source).map_err(ProjectError::User)?;
    let files = write::write_project(out, &generated, &app, &source.text)?;
    let mut notes = checked.notes.clone();
    if let Some(note) = runtime_note {
        notes.push(note);
    }
    notes.extend(
        generated
            .warnings
            .iter()
            .map(|warning| format!("warning: {warning}")),
    );
    Ok(Written {
        crate_name: crate_name(&checked.meta.name),
        summary: Summary::of(&checked.meta),
        notes,
        drivers: Vec::new(),
        files,
    })
}

/// Write a generated project for a source, without any flag overrides.
pub fn generate_source(source: &Source, out: &Path) -> Result<Written, ProjectError> {
    generate(source, out)
}

/// Build a `Rendered` for tests and callers that already have artifacts.
pub fn with_readme(artifacts: &mut Vec<Artifact>, name: &str) {
    artifacts.push(overlays::readme(name));
    artifacts.sort_by(|left, right| left.path.cmp(&right.path));
}

#[allow(dead_code)]
fn _keep_diagnostic(_: Diagnostic) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Source {
        source::resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap()
    }

    #[test]
    fn generate_writes_every_helloworld_file() {
        let source = hello();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let written = generate(&source, &out).unwrap();
        assert_eq!(written.crate_name, "hello_world");
        for f in [
            "Cargo.toml",
            "build.rs",
            "src/lib.rs",
            "src/bin/main.rs",
            "src/app.rs",
            "README.txt",
            ".espforge/source.espf.txt",
        ] {
            assert!(out.join(f).is_file(), "missing {f}");
        }
        assert_eq!(
            std::fs::read_to_string(out.join(".espforge/source.espf.txt")).unwrap(),
            source.text
        );
        assert!(
            std::fs::read_to_string(out.join("src/app.rs"))
                .unwrap()
                .contains("Hello World!")
        );
        assert!(written.files.iter().any(|f| f.path == "README.txt"));
    }

    #[test]
    fn rebuilding_overwrites_edited_generated_files() {
        let source = hello();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        generate(&source, &out).unwrap();
        std::fs::write(out.join("src/lib.rs"), "// mine").unwrap();
        generate(&source, &out).unwrap();
        assert!(
            !std::fs::read_to_string(out.join("src/lib.rs"))
                .unwrap()
                .contains("// mine")
        );
    }

    #[test]
    fn check_fails_where_generation_would() {
        let base = hello();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/app.rs"), "// app").unwrap();
        std::fs::write(dir.path().join("diagram.json"), "{{ nope }}").unwrap();
        let src = Source {
            example: None,
            dir: Some(dir.path().to_path_buf()),
            ..base
        };
        let checked = check(&src, &Overrides::default());
        let generated = generate(&src, &dir.path().join("out"));
        let ProjectError::User(checked) = checked.unwrap_err() else {
            panic!("a bad overlay is the user's error");
        };
        let ProjectError::User(generated) = generated.unwrap_err() else {
            panic!("a bad overlay is the user's error");
        };
        assert_eq!(checked, generated);
        assert!(checked.contains("unknown placeholder"), "{checked}");
    }

    #[test]
    fn flags_override_the_file_in_the_output() {
        let source = hello();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let overrides = Overrides {
            chip: Some("esp32s3".into()),
            runtime: Some(crate::compiler::core::Runtime::Embassy),
            console: Some(crate::compiler::core::Console::JtagSerial),
            ..Default::default()
        };
        let written = generate_with(&source, &out, &overrides, None).unwrap();
        assert_eq!(written.notes.len(), 3, "{:?}", written.notes);
        let cargo = std::fs::read_to_string(out.join("Cargo.toml")).unwrap();
        assert!(
            cargo.contains("\"esp32s3\"")
                && cargo.contains("\"jtag-serial\"")
                && cargo.contains("embassy"),
            "{cargo}"
        );
    }

    #[test]
    fn bad_flags_are_user_errors() {
        let source = hello();
        let dir = tempfile::tempdir().unwrap();
        let overrides = Overrides {
            options: vec!["nope=1".into()],
            ..Default::default()
        };
        assert!(matches!(
            generate_with(&source, &dir.path().join("out"), &overrides, None),
            Err(ProjectError::User(_))
        ));
    }

    #[test]
    fn spec_errors_are_located() {
        let source = hello();
        let bad = Source {
            name: source.name.clone(),
            text: source.text.replace("esp32c3", "esp99"),
            dir: None,
            example: source.example,
        };
        let dir = tempfile::tempdir().unwrap();
        let err = generate(&bad, &dir.path().join("out")).unwrap_err();
        match err {
            ProjectError::Diagnostics(diagnostics) => {
                assert_eq!(diagnostics[0].message, "unknown chip");
            }
            other => panic!("expected located spec errors, got {other:?}"),
        }
    }

    #[test]
    fn check_accepts_a_good_project_and_rejects_a_missing_app() {
        let source = hello();
        let report = check(&source, &Overrides::default()).unwrap();
        assert!(report.notes.is_empty(), "{:?}", report.notes);
        assert_eq!(
            report.summary,
            Summary {
                name: "hello_world".into(),
                chip: "esp32c3".into(),
                runtime: "blocking".into(),
            }
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.espf");
        std::fs::write(&file, &source.text).unwrap();
        let source = source::from_file(&file).unwrap();
        assert!(matches!(
            check(&source, &Overrides::default()),
            Err(ProjectError::User(message)) if message.contains("app logic")
        ));
    }
}
