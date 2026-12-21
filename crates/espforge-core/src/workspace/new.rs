//! `espforge new`: an embedded example as an editable project.
//!
//! A scaffold starts from an example's text, so overriding the chip changes
//! one attribute value and leaves every other byte as it was. The parser
//! reports the value's byte offset, so the edit is an exact splice.

use std::io;
use std::path::{Path, PathBuf};

use crate::chips;
use crate::parse::parse_espf;
use crate::examples::{self, Example};

/// The chip a scaffold gets when the example names none.
pub const DEFAULT_CHIP: &str = "esp32c3";
/// The file a spec's `env:NAME` attributes read their values from.
pub const SUBSTITUTIONS_FILE: &str = "substitutions.env";
/// The commented-out template a scaffold gets.
pub const SUBSTITUTIONS_TEMPLATE: &str = "\
# substitutions.env -- values for `env:NAME` attributes in the spec.
# This file is git-ignored: secrets and per-site values stay out of the repo.
#
# WIFI_SSID=MyNetwork
# WIFI_PASSWORD=\"correct horse battery staple\"
";
const EXAMPLE_FILE: &str = "example.espf.txt";
const HARNESS_FILE: &str = "example.toml";
const EXAMPLE_APP: &str = "app/rust/app.rs";

/// The chip the spec's `<chip type="..."/>` names.
pub fn spec_chip(spec: &str) -> Result<&str, String> {
    Ok(chip_value(spec)?.1)
}

/// The same spec with `<chip type="..."/>` set to `chip`.
pub fn spec_with_chip(spec: &str, chip: &str) -> Result<String, String> {
    let (offset, current) = chip_value(spec)?;
    let mut out = String::with_capacity(spec.len() + chip.len());
    out.push_str(&spec[..offset]);
    out.push_str(chip);
    out.push_str(&spec[offset + current.len()..]);
    Ok(out)
}

fn chip_value(spec: &str) -> Result<(usize, &str), String> {
    let parsed = parse_espf(spec);
    let chips: Vec<_> = parsed
        .sections
        .values()
        .flatten()
        .filter(|node| node.tag_name == "chip")
        .collect();
    let node = match chips.as_slice() {
        [] => return Err("the spec declares no <chip type=\"...\" />".to_string()),
        [node] => *node,
        _ => return Err("the spec declares more than one <chip>".to_string()),
    };
    node.get_attr_spanned("type")
        .map(|attr| (attr.val_span.start, &spec[attr.val_span.clone()]))
        .ok_or_else(|| "<chip> has no type attribute".to_string())
}

/// The chip a scaffold gets when nothing was chosen.
pub fn default_chip(example: &Example) -> String {
    example
        .chips
        .first()
        .map(|chip| (*chip).to_string())
        .or_else(|| spec_chip(example.content).ok().map(str::to_string))
        .unwrap_or_else(|| DEFAULT_CHIP.to_string())
}

/// Why materialization wrote nothing.
#[derive(Debug)]
pub enum MaterializeError {
    /// The destination already holds something; nothing was written.
    Conflict(String),
    /// The example or spec text is invalid.
    Internal(String),
    /// The OS refused a directory or a write.
    Io(io::Error),
}

impl std::fmt::Display for MaterializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MaterializeError::Conflict(message) => f.write_str(message),
            MaterializeError::Internal(message) => f.write_str(message),
            MaterializeError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for MaterializeError {}

impl From<io::Error> for MaterializeError {
    fn from(error: io::Error) -> Self {
        MaterializeError::Io(error)
    }
}

/// What materialization wrote, relative to the destination.
#[derive(Debug)]
pub struct Materialized {
    /// The project spec, `<name>.espf`.
    pub spec: PathBuf,
    /// Every file written, in write order.
    pub files: Vec<PathBuf>,
}

/// The `(relative path, contents)` a scaffold writes.
pub fn project_files(example: &Example, spec: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for file in example.files {
        let rel = match file.path {
            HARNESS_FILE => continue,
            EXAMPLE_FILE => format!("{}.espf", example.name),
            EXAMPLE_APP => "src/app.rs".to_string(),
            other => other.to_string(),
        };
        let contents = if file.path == EXAMPLE_FILE {
            spec.as_bytes().to_vec()
        } else {
            file.contents.to_vec()
        };
        out.push((rel, contents));
    }
    if !out.iter().any(|(rel, _)| rel == SUBSTITUTIONS_FILE) {
        out.push((
            SUBSTITUTIONS_FILE.to_string(),
            SUBSTITUTIONS_TEMPLATE.as_bytes().to_vec(),
        ));
    }
    if !out.iter().any(|(rel, _)| rel == ".gitignore") {
        out.push((
            ".gitignore".to_string(),
            format!("/{SUBSTITUTIONS_FILE}\n").into_bytes(),
        ));
    }
    out
}

/// Write `example` as an editable project under `dest`.
pub fn materialize(example: &Example, dest: &Path) -> Result<Materialized, MaterializeError> {
    materialize_spec(example, dest, &examples::project_spec(example))
}

/// [`materialize`] with `spec` as the project's `.espf`.
pub fn materialize_spec(
    example: &Example,
    dest: &Path,
    spec: &str,
) -> Result<Materialized, MaterializeError> {
    let plan = project_files(example, spec);
    if dest.is_file() {
        return Err(MaterializeError::Conflict(format!(
            "cannot write '{}': not a directory",
            dest.display()
        )));
    }
    if std::fs::read_dir(dest).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(MaterializeError::Conflict(format!(
            "'{}' already exists and is not empty; pick a new directory name",
            dest.display()
        )));
    }
    for (rel, _) in &plan {
        let target = dest.join(rel);
        if target.exists() {
            return Err(MaterializeError::Conflict(format!(
                "refusing to overwrite '{}' (already exists)",
                target.display()
            )));
        }
    }
    std::fs::create_dir_all(dest)?;
    let mut files = Vec::with_capacity(plan.len());
    for (rel, contents) in &plan {
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, contents)?;
        files.push(target);
    }
    Ok(Materialized {
        spec: dest.join(format!("{}.espf", example.name)),
        files,
    })
}

/// A decided scaffold: example, chip and destination.
#[derive(Debug, Clone)]
pub struct Plan {
    pub example: &'static Example,
    pub chip: String,
    pub dir: PathBuf,
}

impl Plan {
    /// Resolve an example name and optional chip, checking the chip.
    pub fn new(example_input: &str, chip: Option<&str>, dir: &Path) -> Result<Self, String> {
        let (_, example) = examples::resolve_name(example_input)?;
        let chip = chip
            .map(str::to_string)
            .unwrap_or_else(|| default_chip(example));
        Self::from_example(example, &chip, dir)
    }

    /// Build a plan from an already resolved example and chip.
    pub fn from_example(example: &'static Example, chip: &str, dir: &Path) -> Result<Self, String> {
        chips::check_chip(chip)?;
        Ok(Self {
            example,
            chip: chip.to_string(),
            dir: dir.to_path_buf(),
        })
    }

    pub fn spec_name(&self) -> String {
        format!("{}.espf", self.example.name)
    }

    /// Whether the chip is outside the example's built list.
    pub fn unbuilt_chip(&self) -> bool {
        !self.example.chips.is_empty() && !self.example.chips.iter().any(|chip| *chip == self.chip)
    }
}

/// Whether a directory cannot be used for a new project, in prompt words.
pub fn directory_problem(dir: &Path) -> Option<&'static str> {
    if dir.is_file() {
        Some("that path is an existing file")
    } else if std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()) {
        Some("that directory already exists and is not empty")
    } else {
        None
    }
}

/// Write a plan's tree, with its chip rewritten into the spec.
pub fn materialize_plan(plan: &Plan) -> Result<Materialized, MaterializeError> {
    let base = examples::project_spec(plan.example);
    let spec = spec_with_chip(&base, &plan.chip).map_err(|error| {
        MaterializeError::Internal(format!(
            "cannot set the chip in '{}': {error}",
            plan.example.name
        ))
    })?;
    materialize_spec(plan.example, &plan.dir, &spec)
}

/// Write a scaffold for an example name, optional chip and destination.
pub fn scaffold(
    example_input: &str,
    chip: Option<&str>,
    dir: &Path,
) -> Result<(Plan, Materialized), String> {
    let plan = Plan::new(example_input, chip, dir)?;
    let done = materialize_plan(&plan).map_err(|error| match error {
        MaterializeError::Conflict(message) => message,
        MaterializeError::Internal(message) => message,
        MaterializeError::Io(error) => {
            format!("cannot write '{}': {error}", plan.dir.display())
        }
    })?;
    Ok((plan, done))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &str = "\
====================
BLINK EXAMPLE
====================

# espforge
  <project name=\"blink\" />
  <chip type=\"esp32c3\" />
  <runtime type=\"blocking\" />

# peripherals
  <gpio id=\"gpio18\" pin=\"18\" direction=\"output\" />
";

    #[test]
    fn rewriting_the_chip_touches_nothing_else() {
        let out = spec_with_chip(SPEC, "esp32s3").unwrap();
        assert_eq!(out, SPEC.replace("esp32c3", "esp32s3"));
        assert_eq!(spec_chip(SPEC).unwrap(), "esp32c3");
        assert_eq!(spec_with_chip(SPEC, "esp32c3").unwrap(), SPEC);
    }

    #[test]
    fn bad_chips_are_errors() {
        assert!(spec_with_chip("# espforge\n  <project name=\"p\" />\n", "esp32c3").is_err());
        assert!(spec_with_chip("# espforge\n  <chip />\n", "esp32c3").is_err());
        assert!(
            spec_with_chip(
                "# espforge\n  <chip type=\"esp32c3\" />\n  <chip type=\"esp32s3\" />\n",
                "esp32c6"
            )
            .is_err()
        );
    }

    #[test]
    fn scaffold_writes_a_project_that_generates() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("my-app");
        let (plan, done) = scaffold("blink", None, &dest).unwrap();
        assert_eq!(plan.chip, "esp32c3");
        assert_eq!(done.spec, dest.join("blink.espf"));
        assert!(dest.join("src/app.rs").is_file());
        assert!(dest.join("diagram.json").is_file());
        assert!(dest.join("substitutions.env").is_file());
        assert!(dest.join(".gitignore").is_file());
        assert!(!dest.join("example.toml").exists());
        assert!(!dest.join("app").exists());

        let source = crate::workspace::source::resolve_source(None, None, &dest).unwrap();
        let out = dir.path().join("build");
        crate::workspace::project::generate(&source, &out).unwrap();
        assert!(out.join("Cargo.toml").is_file());
    }

    #[test]
    fn explicit_chip_survives_and_unknown_chip_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("s3");
        scaffold("blink", Some("esp32s3"), &dest).unwrap();
        let spec = std::fs::read_to_string(dest.join("blink.espf")).unwrap();
        assert!(spec.contains("<chip type=\"esp32s3\" />"));
        assert!(spec.contains("BLINK EXAMPLE"));
        assert!(scaffold("blink", Some("esp99"), &dir.path().join("bad")).is_err());
        assert!(!dir.path().join("bad").exists());
    }

    #[test]
    fn non_empty_destination_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("keep.txt"), "mine").unwrap();
        let err = scaffold("blink", None, dir.path()).unwrap_err();
        assert!(err.contains("not empty"), "{err}");
        assert!(!dir.path().join("blink.espf").exists());
    }
}
