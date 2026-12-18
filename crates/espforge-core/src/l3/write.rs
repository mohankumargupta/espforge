//! Writing a generated project to disk: pruning optional outputs, writing
//! artifacts and assets, the app logic and the saved source document.

use std::path::Path;

use crate::l0::diag::ProjectError;

use super::overlays::{Asset, Rendered};
use super::project::WrittenFile;

/// Outputs a generation can stop writing: `<ota />` removed, an overlay file
/// removed, or `wokwi` turned off.
const OPTIONAL_OUTPUTS: &[&str] = &["diagram.json", "partitions.csv", "wokwi.toml"];

/// Remove a known optional output this generation did not write.
pub fn prune_stale(out_dir: &Path, rendered: &Rendered) -> Result<(), ProjectError> {
    for path in OPTIONAL_OUTPUTS {
        if rendered
            .artifacts
            .iter()
            .any(|artifact| artifact.path == *path)
            || rendered.assets.iter().any(|asset| asset.path == *path)
        {
            continue;
        }
        let stale = out_dir.join(path);
        if stale.is_file() {
            std::fs::remove_file(&stale).map_err(|e| {
                ProjectError::Io(format!("cannot remove '{}': {e}", stale.display()))
            })?;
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
    Ok(files)
}

fn write_asset(out_dir: &Path, asset: &Asset) -> Result<(), ProjectError> {
    write_path(out_dir, &asset.path, &asset.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l2::emit::Artifact;

    #[test]
    fn only_the_known_optional_outputs_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("diagram.json"), "{}").unwrap();
        std::fs::write(dir.path().join("partitions.csv"), "old").unwrap();
        std::fs::write(dir.path().join("wokwi.toml"), "old").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "mine").unwrap();
        let rendered = Rendered {
            artifacts: vec![Artifact::new("Cargo.toml", "[package]")],
            assets: Vec::new(),
            warnings: Vec::new(),
        };
        prune_stale(dir.path(), &rendered).unwrap();
        assert!(!dir.path().join("diagram.json").exists());
        assert!(!dir.path().join("partitions.csv").exists());
        assert!(!dir.path().join("wokwi.toml").exists());
        assert!(dir.path().join("Cargo.toml").is_file());
    }
}
