//! Turning a validated spec into files on disk: read the user's directory,
//! generate, write the project, and write the app logic.
//!
//! This is where a failure is classified. The binary must know whether a
//! problem is the user's (exit 1, already explained) or ours (exit 2, please
//! report it); deciding that here, from typed errors, keeps the binary from
//! matching on error text.

use std::path::{Path, PathBuf};

use espforge_diagnostics::Diagnostic;
use espforge_emit::OverlayFile;
use espforge_emit::codegen::overlay::OverlayError;
use espforge_emit::instantiate::UnfilledHoles;
use espforge_emit::project::{
    ChipError, DriverDependencyConflict, OverlayFileError, PackagePathError,
};
use espforge_ir::model::Meta;

use crate::answers::Overrides;
use crate::drivers::{self, UsedDriver};
use crate::pipeline::{self, Checked, Invalid};
use crate::source::Source;

/// Why writing a project stopped.
#[derive(Debug)]
pub enum ProjectError {
    /// Located problems building the effective spec; the caller renders them.
    Spec(Vec<Diagnostic>),
    /// The user's spec or directory is at fault; the message is the report.
    User(String),
    /// Something broke inside espforge or the OS.
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for ProjectError {
    fn from(e: anyhow::Error) -> Self {
        ProjectError::Internal(e)
    }
}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Internal(e.into())
    }
}

impl From<Invalid> for ProjectError {
    fn from(e: Invalid) -> Self {
        match e {
            Invalid::Diagnostics(diagnostics) => ProjectError::Spec(diagnostics),
            Invalid::Message(message) => ProjectError::User(message),
        }
    }
}

/// Who a project is, in the machine format's terms.
///
/// The binary reports this instead of re-reading `# espforge` from the source:
/// the settings here are the ones validation actually used, after overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The `<project name="...">` spelling, not the crate form.
    pub name: String,
    pub chip: String,
    /// `blocking` or `embassy`.
    pub runtime: String,
}

impl Summary {
    fn of(meta: &Meta) -> Self {
        Self {
            name: meta.name.clone(),
            chip: meta.chip.clone(),
            runtime: meta.runtime.as_str().to_string(),
        }
    }
}

/// One file a generation wrote: its path relative to `out`, and its digest.
///
/// The digest lets an editor compare the project it holds against the one the
/// generation would write, without reading the output directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    /// Relative path, `/`-separated (`src/generated.rs`).
    pub path: String,
    /// Lowercase hex SHA-256 of the bytes written.
    pub sha256: String,
}

impl WrittenFile {
    fn of(path: impl Into<String>, bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};

        let digest = Sha256::digest(bytes);
        let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Self {
            path: path.into(),
            sha256,
        }
    }
}

/// What a successful write produced, for the caller's summary.
#[derive(Debug)]
pub struct Written {
    pub crate_name: String,
    pub summary: Summary,
    /// `note: ...` lines for flags that changed something.
    pub notes: Vec<String>,
    /// `tag -> manifest path` for every project driver the run used.
    ///
    /// Reported by `gen` so a loaded driver is never invisible, and empty for
    /// a project that only uses bundled drivers.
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

/// Generate `source`'s project under `out`, with no flag overrides and the
/// published runtime.
///
/// Impure: reads the project directory, writes under `out`.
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
    let manifests = drivers::collect(source, &overrides.driver_dirs).map_err(ProjectError::User)?;
    let mut checked = pipeline::validate_source(source, overrides, &manifests.sources())?;
    checked.notes.extend(manifests.warnings.iter().cloned());
    let used = drivers::used(checked.session.schema(), &manifests, &checked.board);
    // The lock lives beside the `.espf`, the same directory `check` and
    // `espforge driver *` read. `out` is disposable: a lock kept there would
    // stop binding the moment `build/` is deleted and regenerated.
    let lock_dir = source.dir.as_deref();
    if let Some(dir) = lock_dir {
        verify_lock(dir, &used)?;
    }
    let mut written = write_checked(source, &checked, out, runtime_path)?;
    written.drivers = used
        .iter()
        .map(|driver| format!("{} -> {}", driver.tag, driver.manifest.display()))
        .collect();
    // The generated project records the manifests it used, so a later run can
    // tell a changed manifest from the one that produced this crate. An
    // embedded example has no project directory and always uses no drivers.
    if let Some(dir) = lock_dir {
        if !used.is_empty() {
            // Merge, never replace: dropping an element for one run must not
            // prune the entry that makes its cached manifest readable again
            // when the element comes back.
            let existing = drivers::read_lock(dir).map_err(ProjectError::User)?;
            let lock = drivers::record_merged(existing, &used);
            drivers::write_lock(dir, &lock).map_err(ProjectError::User)?;
        }
    }
    Ok(written)
}

/// Why rendering failed: an overlay file the user wrote that cannot be used is
/// the user's input, not an internal failure.
fn overlay_error(e: anyhow::Error) -> ProjectError {
    // A value the spec wrote that no recipe could fill: located, so the caller
    // renders it like any other spec error.
    if let Some(unfilled) = e.downcast_ref::<UnfilledHoles>() {
        return ProjectError::Spec(unfilled.problems().to_vec());
    }
    if let Some(overlay) = e.downcast_ref::<OverlayError>() {
        return ProjectError::User(overlay.to_string());
    }
    if let Some(chip) = e.downcast_ref::<ChipError>() {
        return ProjectError::User(chip.to_string());
    }
    if let Some(extra) = e.downcast_ref::<OverlayFileError>() {
        return ProjectError::User(extra.to_string());
    }
    // Two manifests name one crate with different sources: the user picks one.
    if let Some(conflict) = e.downcast_ref::<DriverDependencyConflict>() {
        return ProjectError::User(conflict.to_string());
    }
    // A dependency's relative `path` cannot be read, or leaves the project.
    if let Some(path) = e.downcast_ref::<PackagePathError>() {
        return ProjectError::User(path.to_string());
    }
    ProjectError::Internal(e)
}

/// The directory a project's `drivers/` and lock live beside.
fn source_dir(source: &Source) -> &Path {
    source.dir.as_deref().unwrap_or_else(|| Path::new("."))
}

/// Refuse a lock that no longer matches the manifests on disk.
///
/// No lock is fine: the first generation writes one. A lock that exists is
/// binding, so an edited manifest is refused instead of silently changing the
/// wiring.
fn verify_lock(out: &Path, used: &[UsedDriver]) -> Result<(), ProjectError> {
    let existing = drivers::read_lock(out).map_err(ProjectError::User)?;
    if let Err(problems) = drivers::verify(existing.as_ref(), used) {
        let text = problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        return Err(ProjectError::User(text));
    }
    Ok(())
}

/// Everything generation reads and validates, without writing anything.
///
/// This is the spec pipeline plus the app logic, the overlay files and
/// [`espforge_emit::generate_from_board`], so a check fails wherever a
/// generation would: an unsupported overlay placeholder is caught here, not on
/// the next `gen`. Only the write side is skipped.
///
/// Pure apart from reading the user's directory.
pub fn check(source: &Source, overrides: &Overrides) -> Result<CheckReport, ProjectError> {
    let manifests = drivers::collect(source, &overrides.driver_dirs).map_err(ProjectError::User)?;
    let checked = pipeline::validate_source(source, overrides, &manifests.sources())?;
    let used = drivers::used(checked.session.schema(), &manifests, &checked.board);
    if !used.is_empty() {
        let existing = drivers::read_lock(source_dir(source)).map_err(ProjectError::User)?;
        if let Err(problems) = drivers::verify(existing.as_ref(), &used) {
            let text = problems
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            return Err(ProjectError::User(text));
        }
    }
    crate::source::app_logic(source).map_err(ProjectError::User)?;
    let overlay_owned = overlay_files(source, &checked).map_err(ProjectError::User)?;
    let overlay: Vec<OverlayFile> = overlay_owned
        .iter()
        .map(|(path, contents)| OverlayFile { path, contents })
        .collect();
    let runtime = crate::source::runtime_source(None).map_err(ProjectError::User)?;
    let generated = espforge_emit::generate_from_board(espforge_emit::GenerateInput {
        board: &checked.board,
        schema: checked.session.schema(),
        meta: &checked.meta,
        resolved: &checked.resolved,
        runtime_source: &runtime,
        overlay: &overlay,
        source_dir: Some(source_dir(source)),
    })
    .map_err(overlay_error)?;
    let summary = Summary::of(&checked.meta);
    let mut notes = checked.notes;
    notes.extend(manifests.warnings);
    notes.extend(
        generated
            .warnings
            .iter()
            .map(|warning| format!("warning: {warning}")),
    );
    Ok(CheckReport { summary, notes })
}

/// The overlay files pair a generation would read, owned so `check` and
/// `generate` read them exactly once.
fn overlay_files(source: &Source, checked: &Checked<'_>) -> Result<Vec<(String, Vec<u8>)>, String> {
    crate::source::overlay_files(source, checked.resolved.is_on("keep-zig-source"))
        .map_err(|e| e.to_string())
}

/// Emit and write an already validated spec.
pub fn write_checked(
    source: &Source,
    checked: &Checked,
    out: &Path,
    runtime_path: Option<PathBuf>,
) -> Result<Written, ProjectError> {
    let runtime = crate::source::runtime_source(runtime_path).map_err(ProjectError::User)?;
    let overlay_owned = overlay_files(source, checked).map_err(ProjectError::User)?;
    let overlay: Vec<OverlayFile> = overlay_owned
        .iter()
        .map(|(path, contents)| OverlayFile { path, contents })
        .collect();
    let app = crate::source::app_logic(source).map_err(ProjectError::User)?;

    let generated = espforge_emit::generate_from_board(espforge_emit::GenerateInput {
        board: &checked.board,
        schema: checked.session.schema(),
        meta: &checked.meta,
        resolved: &checked.resolved,
        runtime_source: &runtime,
        overlay: &overlay,
        source_dir: Some(source_dir(source)),
    })
    .map_err(overlay_error)?;

    espforge_emit::write_all(out, &generated)?;

    // The user's app logic is copied verbatim on every build.
    std::fs::create_dir_all(out.join("src"))?;
    std::fs::write(out.join("src").join("app.rs"), &app)?;

    // Keep the ESPF source that produced this build in the output, so the
    // generated project always carries the exact document it came from.
    std::fs::create_dir_all(out.join(".espforge"))?;
    std::fs::write(out.join(".espforge").join("source.espf.txt"), &source.text)?;

    let mut files: Vec<WrittenFile> = generated
        .artifacts
        .iter()
        .map(|artifact| WrittenFile::of(&artifact.path, artifact.content.as_bytes()))
        .collect();
    files.extend(
        generated
            .assets
            .iter()
            .map(|asset| WrittenFile::of(&asset.path, &asset.bytes)),
    );
    files.push(WrittenFile::of("src/app.rs", &app));
    files.push(WrittenFile::of(
        ".espforge/source.espf.txt",
        source.text.as_bytes(),
    ));

    let mut notes = checked.notes.clone();
    notes.extend(
        generated
            .warnings
            .iter()
            .map(|warning| format!("warning: {warning}")),
    );
    Ok(Written {
        crate_name: checked.meta.crate_name(),
        summary: Summary::of(&checked.meta),
        notes,
        drivers: Vec::new(),
        files,
    })
}

/// Write a generated project for a source, without any flag overrides.
///
/// Impure: writes `out`. Kept for callers that only have a [`Source`].
pub fn generate_source(source: &Source, out: &Path) -> Result<Written, ProjectError> {
    generate(source, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::resolve_source;

    #[test]
    fn generate_writes_every_helloworld_file() {
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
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
        assert!(
            std::fs::read_to_string(out.join("Cargo.toml"))
                .unwrap()
                .contains("name = \"hello_world\"")
        );
    }

    /// `build/` is disposable: rebuilding overwrites whatever is there.
    #[test]
    fn rebuilding_overwrites_edited_generated_files() {
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        generate(&source, &out).unwrap();
        generate(&source, &out).unwrap();
        std::fs::write(out.join("src/lib.rs"), "// mine").unwrap();
        generate(&source, &out).unwrap();
        assert!(
            !std::fs::read_to_string(out.join("src/lib.rs"))
                .unwrap()
                .contains("// mine")
        );
    }

    /// `check` runs the real generator, so it fails wherever `gen` would.
    #[test]
    fn check_fails_where_generation_would() {
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/app.rs"), "// app").unwrap();
        // A placeholder espforge cannot resolve: `gen` refuses it, so `check`
        // must too, rather than passing and letting the next build fail.
        std::fs::write(dir.path().join("diagram.json"), "{{ nope }}").unwrap();
        let src = Source {
            example: None,
            dir: Some(dir.path().to_path_buf()),
            ..source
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
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let overrides = Overrides {
            chip: Some("esp32s3".into()),
            runtime: Some(espforge_ir::model::Runtime::Embassy),
            console: Some(espforge_ir::model::Console::JtagSerial),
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
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let overrides = Overrides {
            options: vec!["nope=1".into()],
            ..Default::default()
        };
        assert!(matches!(
            generate_with(&source, &out, &overrides, None),
            Err(ProjectError::User(_))
        ));
    }

    #[test]
    fn spec_errors_are_located() {
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
        let bad = Source {
            name: source.name.clone(),
            text: source.text.replace("esp32c3", "esp99"),
            dir: None,
            example: source.example,
        };
        let err = generate(&bad, &tempfile::tempdir().unwrap().path().join("out")).unwrap_err();
        match err {
            ProjectError::Spec(diagnostics) => {
                assert_eq!(diagnostics[0].message, "unknown chip");
            }
            other => panic!("expected located spec errors, got {other:?}"),
        }
    }

    #[test]
    fn check_accepts_a_good_project_and_rejects_a_missing_app() {
        let source = resolve_source(None, Some("01.Basics/helloworld"), Path::new(".")).unwrap();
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

        // The same spec on disk, with no app logic beside it.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.espf");
        std::fs::write(&file, &source.text).unwrap();
        let source = crate::source::from_file(&file).unwrap();
        assert!(matches!(
            check(&source, &Overrides::default()),
            Err(ProjectError::User(message)) if message.contains("app logic")
        ));
    }

    /// A dependency source conflict is the user's error: two manifests name
    /// one crate, and only the user can pick which source wins.
    #[test]
    fn a_driver_dependency_conflict_is_a_user_error() {
        let error = anyhow::Error::new(DriverDependencyConflict(
            "DRIVER_DEPENDENCY_CONFLICT: `foo` is named twice".to_string(),
        ));
        match overlay_error(error) {
            ProjectError::User(message) => {
                assert!(message.contains("DRIVER_DEPENDENCY_CONFLICT"), "{message}");
            }
            other => panic!("expected a user error, got {other:?}"),
        }
    }
}
