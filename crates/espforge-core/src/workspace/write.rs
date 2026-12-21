//! Writing a generated project to disk: pruning stale generated files,
//! writing artifacts and assets, the app logic and the saved source document.

use std::collections::BTreeSet;
use std::path::{Component, Path};

use crate::diag::ProjectError;

use super::overlays::{Asset, Rendered};
use super::project::WrittenFile;

/// The list of every file the last generation wrote, one relative path per
/// line. Used to remove outputs this generation no longer produces.
const MANIFEST: &str = ".espforge/generated-files";

/// The paths this generation writes, including the two always-written files.
fn current_outputs(rendered: &Rendered) -> BTreeSet<String> {
    let mut keep = BTreeSet::new();
    for artifact in &rendered.artifacts {
        keep.insert(artifact.path.clone());
    }
    for asset in &rendered.assets {
        keep.insert(asset.path.clone());
    }
    keep.insert("src/app.rs".to_string());
    keep.insert(".espforge/source.espf.txt".to_string());
    keep
}

fn safe_relative(relative: &str) -> bool {
    let path = Path::new(relative);
    !relative.is_empty()
        && !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

/// Remove every file the previous generation recorded that this generation
/// does not write. `target/` is never touched so Cargo builds stay incremental.
pub fn prune_stale(out_dir: &Path, rendered: &Rendered) -> Result<(), ProjectError> {
    let manifest_path = out_dir.join(MANIFEST);
    let text = match std::fs::read_to_string(&manifest_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(ProjectError::Io(format!(
                "cannot read '{}': {error}",
                manifest_path.display()
            )));
        }
    };
    let keep = current_outputs(rendered);
    for relative in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if relative == "target" || relative.starts_with("target/") || keep.contains(relative) {
            continue;
        }
        if !safe_relative(relative) {
            continue;
        }
        let stale = out_dir.join(relative);
        if stale.is_file() {
            std::fs::remove_file(&stale).map_err(|e| {
                ProjectError::Io(format!("cannot remove '{}': {e}", stale.display()))
            })?;
            let mut parent = stale.parent();
            while let Some(dir) = parent {
                if dir == out_dir || !dir.starts_with(out_dir) {
                    break;
                }
                if std::fs::remove_dir(dir).is_err() {
                    break;
                }
                parent = dir.parent();
            }
        }
    }
    Ok(())
}

fn write_path(out_dir: &Path, relative: &str, bytes: &[u8]) -> Result<(), ProjectError> {
    let path = out_dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ProjectError::Io(format!("cannot create '{}': {e}", parent.display())))?;
    }
    std::fs::write(&path, bytes)
        .map_err(|e| ProjectError::Io(format!("cannot write '{}': {e}", path.display())))
}

/// Write a rendered project, its app logic and the source document.
pub fn write_project(
    out_dir: &Path,
    rendered: &Rendered,
    app: &[u8],
    source_text: &str,
) -> Result<Vec<WrittenFile>, ProjectError> {
    prune_stale(out_dir, rendered)?;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| ProjectError::Io(format!("cannot create '{}': {e}", out_dir.display())))?;
    let mut files = Vec::new();
    for artifact in &rendered.artifacts {
        write_path(out_dir, &artifact.path, artifact.content.as_bytes())?;
        files.push(WrittenFile::of(
            artifact.path.clone(),
            artifact.content.as_bytes(),
        ));
    }
    for asset in &rendered.assets {
        write_asset(out_dir, asset)?;
        files.push(WrittenFile::of(asset.path.clone(), &asset.bytes));
    }
    write_path(out_dir, "src/app.rs", app)?;
    files.push(WrittenFile::of("src/app.rs", app));
    write_path(out_dir, ".espforge/source.espf.txt", source_text.as_bytes())?;
    files.push(WrittenFile::of(
        ".espforge/source.espf.txt",
        source_text.as_bytes(),
    ));
    let mut listed: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    listed.sort();
    let manifest = format!("{}\n", listed.join("\n"));
    write_path(out_dir, MANIFEST, manifest.as_bytes())?;
    files.push(WrittenFile::of(MANIFEST, manifest.as_bytes()));
    Ok(files)
}

fn write_asset(out_dir: &Path, asset: &Asset) -> Result<(), ProjectError> {
    write_path(out_dir, &asset.path, &asset.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::emit::Artifact;

    #[test]
    fn prune_removes_files_the_last_generation_recorded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("chip")).unwrap();
        std::fs::write(dir.path().join("chip/chip.json"), "{}").unwrap();
        std::fs::write(dir.path().join("diagram.json"), "{}").unwrap();
        std::fs::write(dir.path().join("partitions.csv"), "old").unwrap();
        std::fs::write(dir.path().join("wokwi.toml"), "old").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "mine").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/edited.rs"), "keep").unwrap();
        std::fs::create_dir_all(dir.path().join(".espforge")).unwrap();
        std::fs::write(
            dir.path().join(MANIFEST),
            "Cargo.toml\nchip/chip.json\ndiagram.json\npartitions.csv\nwokwi.toml\nsrc/app.rs\n",
        )
        .unwrap();
        let rendered = Rendered {
            artifacts: vec![Artifact::new("Cargo.toml", "[package]")],
            assets: Vec::new(),
            warnings: Vec::new(),
        };
        prune_stale(dir.path(), &rendered).unwrap();
        assert!(!dir.path().join("diagram.json").exists());
        assert!(!dir.path().join("partitions.csv").exists());
        assert!(!dir.path().join("wokwi.toml").exists());
        assert!(!dir.path().join("chip/chip.json").exists());
        assert!(!dir.path().join("chip").exists(), "empty chip/ is removed");
        assert!(dir.path().join("Cargo.toml").is_file());
        assert!(
            dir.path().join("src/edited.rs").is_file(),
            "unrecorded files stay"
        );
    }

    #[test]
    fn target_is_never_pruned_and_is_not_recorded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("target/debug")).unwrap();
        std::fs::write(dir.path().join("target/debug/out"), "cache").unwrap();
        std::fs::create_dir_all(dir.path().join(".espforge")).unwrap();
        std::fs::write(dir.path().join(MANIFEST), "Cargo.toml\ntarget/debug/out\n").unwrap();
        let rendered = Rendered {
            artifacts: vec![Artifact::new("Cargo.toml", "[package]")],
            assets: Vec::new(),
            warnings: Vec::new(),
        };
        prune_stale(dir.path(), &rendered).unwrap();
        assert!(dir.path().join("target/debug/out").is_file());
        let written = write_project(
            dir.path(),
            &Rendered {
                artifacts: vec![Artifact::new("Cargo.toml", "[package]")],
                assets: Vec::new(),
                warnings: Vec::new(),
            },
            b"// app",
            "spec",
        )
        .unwrap();
        assert!(written.iter().all(|file| !file.path.starts_with("target/")));
    }

    #[test]
    fn a_second_generation_removes_an_artifact_that_is_no_longer_written() {
        let dir = tempfile::tempdir().unwrap();
        let first = Rendered {
            artifacts: vec![
                Artifact::new("Cargo.toml", "[package]"),
                Artifact::new("chip/chip.json", "{}"),
            ],
            assets: Vec::new(),
            warnings: Vec::new(),
        };
        write_project(dir.path(), &first, b"// app", "spec").unwrap();
        assert!(dir.path().join("chip/chip.json").is_file());
        let second = Rendered {
            artifacts: vec![Artifact::new("Cargo.toml", "[package]")],
            assets: Vec::new(),
            warnings: Vec::new(),
        };
        write_project(dir.path(), &second, b"// app", "spec").unwrap();
        assert!(!dir.path().join("chip/chip.json").exists());
        assert!(!dir.path().join("chip").exists());
    }
}
