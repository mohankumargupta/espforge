//! Resolving manifest-relative dependency paths.

use super::templates::{EmitResult, bug};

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
