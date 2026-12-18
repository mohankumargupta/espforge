#![cfg_attr(
    not(test),
    deny(
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::disallowed_methods,
        clippy::disallowed_macros
    )
)]
#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_macros))]

//! Host-side package management: fetch, add, update, verify and remove drivers
//! and peripherals. Only `espforge driver` calls this crate; `gen`, `check` and
//! `build` read the lock and cache through `espforge-core` and never link it.

pub mod fetch;

use std::path::{Path, PathBuf};

use crate::fetch::Spec;
use espforge_core::drivers::{
    LOCK_VERSION, LockCrate, LockDependency, LockEntry, SourceMeta, cache_root, read_lock,
    sha256_hex, write_lock, write_source_meta,
};
pub use espforge_core::l0::diag::PkgError;
pub use espforge_core::l0::diag::PkgError as Error;
use espforge_core::l1::catalogue;
use espforge_core::l1::schema::{Element, extend_composed};

fn user(message: impl Into<String>) -> PkgError {
    PkgError::User(message.into())
}

// ------------------------------------------------------- add/fetch/verify

/// Read a manifest and return the one element it declares.
fn manifest_element(path: &Path) -> Result<(String, Element), PkgError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| user(format!("cannot read '{}': {error}", path.display())))?;
    manifest_element_text(path, &text)
}

fn manifest_element_text(path: &Path, text: &str) -> Result<(String, Element), PkgError> {
    let schema = extend_composed(
        catalogue::schema(),
        &[(path.display().to_string(), text.to_string())],
    )
    .map_err(|errors| {
        let mut message = format!("'{}' is not a driver manifest:", path.display());
        for error in errors {
            message.push_str(&format!("\n  {}: {}", error.span.start, error.message));
        }
        user(message)
    })?;
    let core = catalogue::schema();
    let element = schema
        .elements
        .iter()
        .find(|element| core.element(&element.tag).is_none())
        .ok_or_else(|| {
            user(format!(
                "'{}' declares no `driver` beyond the core schema",
                path.display()
            ))
        })?;
    Ok((element.tag.clone(), element.clone()))
}

/// Copy `manifest` into `<project>/drivers/` (unless `local`) and record it.
pub fn add(project_dir: &Path, manifest: &Path, local: bool) -> Result<String, PkgError> {
    let (tag, element) = manifest_element(manifest)?;
    let text = std::fs::read(manifest)
        .map_err(|error| user(format!("cannot read '{}': {error}", manifest.display())))?;

    let stored = if local {
        manifest.to_path_buf()
    } else {
        let dir = project_dir.join("drivers");
        std::fs::create_dir_all(&dir)
            .map_err(|error| user(format!("cannot create '{}': {error}", dir.display())))?;
        let target = dir.join(format!("{tag}.kdl"));
        std::fs::write(&target, &text)
            .map_err(|error| user(format!("cannot write '{}': {error}", target.display())))?;
        target
    };

    let mut lock = read_lock(project_dir)?.unwrap_or_default();
    lock.version = LOCK_VERSION;
    lock.drivers.insert(
        tag.clone(),
        LockEntry {
            kind: "local".into(),
            source: stored.display().to_string(),
            manifest_sha256: sha256_hex(&text),
            dependencies: element
                .dependencies
                .iter()
                .map(|dependency| LockDependency {
                    package: dependency.package.clone(),
                    path: dependency.path.clone(),
                })
                .collect(),
            krate: element
                .implementation
                .as_ref()
                .map(LockCrate::from_dependency),
            ..LockEntry::default()
        },
    );
    write_lock(project_dir, &lock)?;
    let crate_name = element
        .implementation
        .as_ref()
        .map(|dependency| dependency.package.as_str())
        .unwrap_or("espforge-drivers");
    Ok(format!(
        "added `<{tag}>` from '{}' -> {} (sha256 {})",
        manifest.display(),
        crate_name,
        sha256_hex(&text)
    ))
}

/// `driver add` for every source kind.
#[allow(clippy::too_many_arguments)]
pub fn add_spec(
    project_dir: &Path,
    source: &str,
    rev: Option<&str>,
    registry: Option<&str>,
    allow_local: bool,
    local: bool,
    sha256: Option<&str>,
    version: Option<&str>,
    dry_run: bool,
) -> Result<String, PkgError> {
    let spec = fetch::parse_source(source, rev, registry, allow_local)?;
    match spec {
        Spec::Path(path) => {
            if dry_run {
                let (tag, element) = manifest_element(&path)?;
                return Ok(format!(
                    "validated `<{tag}>` from '{}' ({} dependencies); nothing written",
                    path.display(),
                    element.dependencies.len()
                ));
            }
            add(project_dir, &path, local)
        }
        Spec::Archive {
            url,
            sha256: pinned,
        } => fetch_archive(
            project_dir,
            &url,
            sha256.or(pinned.as_deref()),
            version,
            "https",
            &url,
            Some(&url),
            dry_run,
        ),
        Spec::Git { url, rev } => fetch_git(project_dir, &url, &rev, version, dry_run),
        Spec::Registry {
            index,
            tag,
            version,
        } => {
            let (url, sha) = fetch::registry_entry(&index, &tag, &version)?;
            fetch_archive(
                project_dir,
                &url,
                sha.as_deref(),
                Some(&version),
                "registry",
                &index,
                Some(&format!("{tag}@{version}")),
                dry_run,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fetch_archive(
    project_dir: &Path,
    url: &str,
    sha256: Option<&str>,
    version: Option<&str>,
    kind: &str,
    source: &str,
    requested: Option<&str>,
    dry_run: bool,
) -> Result<String, PkgError> {
    let bytes = fetch::download(url)?;
    if let Some(expected) = sha256 {
        let found = sha256_hex(&bytes);
        if !expected.eq_ignore_ascii_case(&found) {
            return Err(user(format!(
                "DRIVER_CHECKSUM_MISMATCH: '{url}'\n   expected sha256 {expected}\n   found    sha256 {found}"
            )));
        }
    }
    let temp = temp_dir("archive")?;
    let result = (|| {
        fetch::extract_archive(&bytes, &temp)?;
        let manifest = fetch::find_manifest(&temp)?;
        let text = std::fs::read_to_string(&manifest)
            .map_err(|error| user(format!("cannot read '{}': {error}", manifest.display())))?;
        let (tag, element) = manifest_element_text(&manifest, &text)?;
        let payload_root = manifest.parent().unwrap_or(&temp).to_path_buf();
        if dry_run {
            return Ok(format!(
                "validated `<{tag}>` from '{url}' ({} dependencies); nothing written",
                element.dependencies.len()
            ));
        }
        let version = version
            .map(str::to_string)
            .or_else(|| {
                element
                    .dependencies
                    .iter()
                    .find_map(|dependency| dependency.version.clone())
            })
            .unwrap_or_else(|| "0.0.0".to_string());
        install_cache(
            project_dir,
            &tag,
            &version,
            &text,
            &payload_root,
            kind,
            source,
            requested,
            None,
        )
    })();
    let _ = std::fs::remove_dir_all(&temp);
    result
}

fn fetch_git(
    project_dir: &Path,
    url: &str,
    rev: &str,
    version: Option<&str>,
    dry_run: bool,
) -> Result<String, PkgError> {
    let temp = temp_dir("git")?;
    let result = (|| {
        let commit = fetch::git_checkout(url, rev, &temp)?;
        let manifest = fetch::find_manifest(&temp)?;
        let text = std::fs::read_to_string(&manifest)
            .map_err(|error| user(format!("cannot read '{}': {error}", manifest.display())))?;
        let (tag, element) = manifest_element_text(&manifest, &text)?;
        let payload_root = manifest.parent().unwrap_or(&temp).to_path_buf();
        if dry_run {
            return Ok(format!(
                "validated `<{tag}>` at {commit} ({} dependencies); nothing written",
                element.dependencies.len()
            ));
        }
        let version = version
            .unwrap_or(&commit[..commit.len().min(12)])
            .to_string();
        install_cache(
            project_dir,
            &tag,
            &version,
            &text,
            &payload_root,
            "git",
            url,
            Some(rev),
            Some(&commit),
        )
    })();
    let _ = std::fs::remove_dir_all(&temp);
    result
}

fn temp_dir(label: &str) -> Result<PathBuf, PkgError> {
    let root = cache_root().ok_or_else(|| user("cannot locate the cache directory"))?;
    std::fs::create_dir_all(&root)
        .map_err(|error| user(format!("cannot create '{}': {error}", root.display())))?;
    let path = root.join(format!(
        ".tmp-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&path)
        .map_err(|error| user(format!("cannot create '{}': {error}", path.display())))?;
    Ok(path)
}

#[allow(clippy::too_many_arguments)]
fn install_cache(
    project_dir: &Path,
    tag: &str,
    version: &str,
    manifest_text: &str,
    payload_root: &Path,
    kind: &str,
    source: &str,
    requested: Option<&str>,
    commit: Option<&str>,
) -> Result<String, PkgError> {
    let root = cache_root().ok_or_else(|| user("cannot locate the cache directory"))?;
    let dir = root.join(tag).join(version);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|error| user(format!("cannot replace '{}': {error}", dir.display())))?;
    }
    std::fs::create_dir_all(&dir)
        .map_err(|error| user(format!("cannot create '{}': {error}", dir.display())))?;
    fetch::copy_tree(payload_root, &dir)?;
    let manifest_path = dir.join("driver.kdl");
    std::fs::write(&manifest_path, manifest_text).map_err(|error| {
        user(format!(
            "cannot write '{}': {error}",
            manifest_path.display()
        ))
    })?;
    let payload_sha256 = fetch::payload_hash(&dir)?;

    let meta = SourceMeta {
        kind: kind.into(),
        source: source.into(),
        requested: requested.map(str::to_string),
        commit: commit.map(str::to_string),
        payload_sha256: Some(payload_sha256.clone()),
    };
    write_source_meta(&dir, &meta)?;

    let (_, element) = manifest_element_text(&manifest_path, manifest_text)?;
    let manifest_sha256 = sha256_hex(manifest_text.as_bytes());
    let mut lock = read_lock(project_dir)?.unwrap_or_default();
    lock.version = LOCK_VERSION;
    lock.drivers.insert(
        tag.to_string(),
        LockEntry {
            kind: kind.into(),
            source: source.into(),
            requested: requested.map(str::to_string),
            commit: commit.map(str::to_string),
            manifest_sha256: manifest_sha256.clone(),
            payload_sha256: Some(payload_sha256.clone()),
            dependencies: element
                .dependencies
                .iter()
                .map(|dependency| LockDependency {
                    package: dependency.package.clone(),
                    path: dependency.path.clone(),
                })
                .collect(),
            cache_path: Some(manifest_path.clone()),
            krate: element
                .implementation
                .as_ref()
                .map(LockCrate::from_dependency),
            package_sha256: None,
        },
    );
    write_lock(project_dir, &lock)?;
    Ok(format!(
        "added `<{tag}>` {version} from {source} -> '{}' (manifest {manifest_sha256}, payload {payload_sha256})",
        dir.display()
    ))
}

pub fn update(
    project_dir: &Path,
    tag: Option<&str>,
    allow_local: bool,
) -> Result<Vec<String>, PkgError> {
    let lock = read_lock(project_dir)?
        .ok_or_else(|| user(format!("'{}' has no driver lock", project_dir.display())))?;
    let tags: Vec<String> = match tag {
        Some(tag) => {
            if !lock.drivers.contains_key(tag) {
                return Err(user(format!("no driver `<{tag}>` in the lock")));
            }
            vec![tag.to_string()]
        }
        None => lock.drivers.keys().cloned().collect(),
    };
    let mut updated = Vec::new();
    for tag in tags {
        let entry = lock
            .drivers
            .get(&tag)
            .cloned()
            .ok_or_else(|| user(format!("no driver `<{tag}>` in the lock")))?;
        match entry.kind.as_str() {
            "git" => {
                let requested = entry
                    .requested
                    .clone()
                    .ok_or_else(|| user(format!("`<{tag}>` records no git revision")))?;
                let line = add_spec(
                    project_dir,
                    &format!("git+{}#{requested}", entry.source),
                    None,
                    None,
                    allow_local,
                    false,
                    None,
                    None,
                    false,
                )?;
                updated.push(line);
            }
            "https" | "registry" => {
                let line = if entry.kind == "registry" {
                    let requested = entry
                        .requested
                        .clone()
                        .ok_or_else(|| user(format!("`<{tag}>` records no registry version")))?;
                    add_spec(
                        project_dir,
                        &requested,
                        None,
                        Some(&entry.source),
                        allow_local,
                        false,
                        None,
                        None,
                        false,
                    )?
                } else {
                    add_spec(
                        project_dir,
                        &entry.source,
                        None,
                        None,
                        allow_local,
                        false,
                        None,
                        None,
                        false,
                    )?
                };
                updated.push(line);
            }
            _ => {
                let path = PathBuf::from(&entry.source);
                let text = std::fs::read(&path).map_err(|error| {
                    user(format!(
                        "cannot re-read `<{tag}>` from '{}': {error}\n   fix: espforge driver add '{}'",
                        path.display(),
                        path.display()
                    ))
                })?;
                let (read_tag, element) = manifest_element(&path)?;
                if read_tag != tag {
                    return Err(user(format!(
                        "'{}' now declares `<{read_tag}>`, but the lock records `<{tag}>`",
                        path.display()
                    )));
                }
                let mut lock = read_lock(project_dir)?.unwrap_or_default();
                let hash = {
                    let entry = lock
                        .drivers
                        .get_mut(&tag)
                        .ok_or_else(|| user(format!("no driver `<{tag}>` in the lock")))?;
                    entry.manifest_sha256 = sha256_hex(&text);
                    entry.dependencies = element
                        .dependencies
                        .iter()
                        .map(|dependency| LockDependency {
                            package: dependency.package.clone(),
                            path: dependency.path.clone(),
                        })
                        .collect();
                    entry.krate = element
                        .implementation
                        .as_ref()
                        .map(LockCrate::from_dependency);
                    entry.manifest_sha256.clone()
                };
                write_lock(project_dir, &lock)?;
                updated.push(format!("{tag}\t{hash}"));
            }
        }
    }
    Ok(updated)
}

/// Re-hash cache contents and compare them with the lock.
pub fn verify_cache(
    project_dir: &Path,
    refresh: bool,
    allow_local: bool,
) -> Result<Vec<String>, PkgError> {
    if refresh {
        return update(project_dir, None, allow_local);
    }
    let lock = read_lock(project_dir)?
        .ok_or_else(|| user(format!("'{}' has no driver lock", project_dir.display())))?;
    let mut lines = Vec::new();
    for (tag, entry) in &lock.drivers {
        if let Some(cache_path) = &entry.cache_path {
            let text = std::fs::read(cache_path).map_err(|error| {
                user(format!(
                    "DRIVER_LOCK_STALE: cannot read cached `<{tag}>` at '{}': {error}",
                    cache_path.display()
                ))
            })?;
            let found = sha256_hex(&text);
            if found != entry.manifest_sha256 {
                return Err(user(format!(
                    "DRIVER_LOCK_STALE: cached `<{tag}>` manifest changed\n   expected sha256 {}\n   found    sha256 {found}",
                    entry.manifest_sha256
                )));
            }
            if let Some(expected) = &entry.payload_sha256 {
                let root = cache_path.parent().unwrap_or(Path::new("."));
                let found = fetch::payload_hash(root)?;
                if &found != expected {
                    return Err(user(format!(
                        "DRIVER_LOCK_STALE: cached `<{tag}>` payload changed\n   expected sha256 {expected}\n   found    sha256 {found}"
                    )));
                }
            }
            lines.push(format!("{tag}\tok (manifest {found})"));
        } else {
            let path = PathBuf::from(&entry.source);
            let text = std::fs::read(&path).map_err(|error| {
                user(format!(
                    "DRIVER_LOCK_STALE: cannot read `<{tag}>` at '{}': {error}",
                    path.display()
                ))
            })?;
            let found = sha256_hex(&text);
            if found != entry.manifest_sha256 {
                return Err(user(format!(
                    "DRIVER_LOCK_STALE: `<{tag}>` changed since it was recorded\n   expected sha256 {}\n   found    sha256 {found}",
                    entry.manifest_sha256
                )));
            }
            lines.push(format!("{tag}\tok (manifest {found})"));
        }
    }
    Ok(lines)
}

/// Forget `tag`, deleting its copy in `drivers/` and optionally its cache.
pub fn remove(project_dir: &Path, tag: &str, prune_cache: bool) -> Result<(), PkgError> {
    let mut lock = read_lock(project_dir)?
        .ok_or_else(|| user(format!("'{}' has no driver lock", project_dir.display())))?;
    let entry = lock
        .drivers
        .remove(tag)
        .ok_or_else(|| user(format!("no driver `<{tag}>` in the lock")))?;
    let copy = project_dir.join("drivers").join(format!("{tag}.kdl"));
    if copy.is_file() {
        std::fs::remove_file(&copy)
            .map_err(|error| user(format!("cannot delete '{}': {error}", copy.display())))?;
    }
    if prune_cache
        && let Some(cache_path) = entry.cache_path
        && let Some(version) = cache_path.parent()
    {
        let used = lock
            .drivers
            .values()
            .filter_map(|entry| entry.cache_path.as_ref())
            .any(|path| path.starts_with(version));
        if !used {
            let _ = std::fs::remove_dir_all(version);
        }
    }
    write_lock(project_dir, &lock).map_err(user)
}
