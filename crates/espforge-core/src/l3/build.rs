//! `espforge build`: `gen`, then `cargo build` in the generated project.

use std::path::Path;
use std::process::Command;

use crate::l0::diag::ProjectError;

/// Build options after generation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildOptions {
    pub release: bool,
}

fn command(out: &Path, release: bool, target: Option<&str>) -> Command {
    let mut command = Command::new("cargo");
    command.arg("build").current_dir(out);
    if release {
        command.arg("--release");
    }
    if let Some(target) = target {
        command.arg("--target").arg(target);
    }
    command
}

/// Run `cargo build` in `out`.
pub fn cargo_build(out: &Path, release: bool) -> Result<(), ProjectError> {
    cargo_build_for(out, release, None)
}

/// Run `cargo build` for an explicit target triple.
pub fn cargo_build_for(
    out: &Path,
    release: bool,
    target: Option<&str>,
) -> Result<(), ProjectError> {
    let status = command(out, release, target).status().map_err(|error| {
        ProjectError::Internal(format!(
            "could not run `cargo` ({error}). Is Rust installed and on your PATH?"
        ))
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(ProjectError::User(
            "cargo build failed (see the errors above)".to_string(),
        ))
    }
}

/// Run `cargo build` with the given options.
pub fn build(out: &Path, options: BuildOptions) -> Result<(), ProjectError> {
    cargo_build(out, options.release)
}

/// Run `cargo build` with options and an optional target triple.
pub fn build_for(
    out: &Path,
    options: BuildOptions,
    target: Option<&str>,
) -> Result<(), ProjectError> {
    cargo_build_for(out, options.release, target)
}
