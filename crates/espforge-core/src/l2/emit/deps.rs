//! Merging the dependencies driver manifests ask for.

use std::collections::BTreeMap;

use crate::l0::board::Board;
use crate::l1::deps::Dependency;
use crate::l1::schema::Schema;

use super::templates::{
    EmitResult, board_text, bug, is_device, is_peripheral, node_exec_mode, recipe_of,
};

/// Every dependency line, and the first driver that named each package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergedDependencies {
    pub lines: Vec<Dependency>,
    pub origins: BTreeMap<String, (String, Option<String>)>,
}

/// Merge the board's driver and peripheral dependencies by package.
pub fn merge(board: &Board, schema: &Schema) -> EmitResult<MergedDependencies> {
    let mut merged = MergedDependencies::default();
    for node in &board.nodes {
        let tag = board_text(board, node.tag);
        let Some(element) = schema.element(tag) else {
            continue;
        };
        if !is_device(schema, board, node) {
            continue;
        }
        let Some(recipe) = recipe_of(element, None).or_else(|| {
            let class = node
                .bindings(board)
                .first()
                .map(|binding| board_text(board, binding.capability));
            recipe_of(element, class)
        }) else {
            continue;
        };
        let mut dependencies = if recipe.dependencies.is_empty() {
            element.dependencies.clone()
        } else {
            recipe.dependencies.clone()
        };
        if dependencies.is_empty() {
            for dep in &recipe.deps {
                if !dependencies.iter().any(|known| &known.package == dep) {
                    dependencies.push(Dependency {
                        package: dep.clone(),
                        version: None,
                        path: None,
                        git: None,
                        rev: None,
                        features: Vec::new(),
                        async_features: Vec::new(),
                        async_default_features: None,
                        default_features: true,
                        modes_are_exclusive: false,
                    });
                }
            }
        }
        let asynchronous = node_exec_mode(board, node)?;
        merge_one(
            &mut merged,
            tag,
            &element.source,
            asynchronous,
            dependencies,
        )?;
    }
    for node in &board.nodes {
        let tag = board_text(board, node.tag);
        let Some(element) = schema.element(tag) else {
            continue;
        };
        if !is_peripheral(schema, board, node) || element.dependencies.is_empty() {
            continue;
        }
        let asynchronous = node_exec_mode(board, node)?;
        merge_one(
            &mut merged,
            tag,
            &element.source,
            asynchronous,
            element.dependencies.clone(),
        )?;
    }
    Ok(merged)
}

fn merge_one(
    merged: &mut MergedDependencies,
    tag: &str,
    manifest: &Option<String>,
    asynchronous: bool,
    mut dependencies: Vec<Dependency>,
) -> EmitResult<()> {
    for dependency in &mut dependencies {
        dependency.use_mode(asynchronous);
    }
    for dependency in dependencies {
        match merged
            .lines
            .iter_mut()
            .find(|known| known.package == dependency.package)
        {
            None => {
                merged.origins.insert(
                    dependency.package.clone(),
                    (tag.to_string(), manifest.clone()),
                );
                merged.lines.push(dependency);
            }
            Some(existing) => {
                if !existing.same_source(&dependency) {
                    return Err(bug(format!(
                        "dependencies for `{}` disagree after lowering",
                        dependency.package
                    )));
                }
                existing.absorb(&dependency);
            }
        }
    }
    Ok(())
}

/// Resolve a manifest-relative dependency path, purely lexically.
pub fn resolve_crate_path(
    tag: &str,
    manifest: Option<&str>,
    source_dir: Option<&str>,
    package: &str,
    path: &str,
) -> EmitResult<String> {
    let root = source_dir
        .map(normalize_path)
        .unwrap_or_else(|| normalize_path("."));
    let base = manifest
        .and_then(parent_path)
        .map(|parent| normalize_path(&parent))
        .unwrap_or_else(|| root.clone());
    let allowed = if path_starts_with(&base, &root) {
        root
    } else {
        parent_path(&base).unwrap_or_else(|| base.clone())
    };
    let joined = join_path(&base, path);
    let canonical = normalize_path(&joined);
    let _ = package;
    if !path_starts_with(&canonical, &allowed) && !path_starts_with(&canonical, &base) {
        return Err(bug(format!(
            "driver `<{tag}>`: crate path '{path}' escapes '{allowed}'"
        )));
    }
    Ok(canonical.replace('\\', "/"))
}

fn normalize_path(text: &str) -> String {
    let slashes = text.replace('\\', "/");
    let drive = slashes.get(0..2).is_some_and(|first| first.ends_with(':'));
    let absolute = slashes.starts_with('/');
    let body = if drive {
        &slashes[2..]
    } else {
        slashes.as_str()
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in body.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute && !drive {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let mut out = String::new();
    if drive {
        out.push_str(&slashes[..2]);
        out.push('/');
    } else if absolute {
        out.push('/');
    }
    out.push_str(&parts.join("/"));
    if out.is_empty() { ".".to_string() } else { out }
}

fn parent_path(text: &str) -> Option<String> {
    let normalized = normalize_path(text);
    let slashes = normalized.replace('\\', "/");
    let trimmed = slashes.trim_end_matches('/');
    let (parent, _) = trimmed.rsplit_once('/')?;
    if parent.is_empty() {
        Some("/".to_string())
    } else {
        Some(parent.to_string())
    }
}

fn join_path(base: &str, path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.get(0..2).is_some_and(|first| first.ends_with(':')) {
        path
    } else {
        format!("{}/{}", base.trim_end_matches('/'), path)
    }
}

fn path_starts_with(path: &str, prefix: &str) -> bool {
    if path == prefix {
        return true;
    }
    if prefix == "." {
        return path != ".."
            && !path.starts_with("../")
            && !path.starts_with('/')
            && !path.get(0..2).is_some_and(|first| first.ends_with(':'));
    }
    let prefix = prefix.trim_end_matches('/');
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}
