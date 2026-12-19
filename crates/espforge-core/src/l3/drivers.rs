//! Driver sources, the lock file and hashing.
//!
//! `gen` and `build` read manifests and never fetch; only `espforge driver`
//! writes a fetched source. The lock file lives beside the `.espf` under
//! `.espforge/drivers.lock`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::l1::deps::Dependency;
use crate::l1::schema::{Element, Schema};
use crate::l2::board::ResolvedBoard;

use super::json::Json;
use super::source::Source;

/// Where a manifest came from, in precedence order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// `<spec dir>/drivers/<tag>.kdl`.
    Project,
    /// A `--driver-dir` directory.
    Directory,
    /// A fetched cache entry recorded by the lock.
    Cache,
    /// A file the workspace bundles.
    Bundled,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Project => "project",
            Tier::Directory => "--driver-dir",
            Tier::Cache => "cache",
            Tier::Bundled => "bundled",
        }
    }
}

/// One manifest file read for this run.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub path: PathBuf,
    pub tier: Tier,
    pub text: String,
}

/// Every manifest a project contributes, in precedence order.
#[derive(Debug, Clone, Default)]
pub struct Manifests {
    pub files: Vec<Manifest>,
    /// Warnings to print with this run, one line each.
    pub warnings: Vec<String>,
}

impl Manifests {
    /// The `(label, text)` pairs the schema composer takes.
    pub fn sources(&self) -> Vec<(String, String)> {
        self.files
            .iter()
            .map(|file| (file.path.display().to_string(), file.text.clone()))
            .collect()
    }
}

/// The cache root for fetched packages: `$XDG_CACHE_HOME/espforge/drivers`,
/// or `~/.cache/espforge/drivers`.
pub fn cache_root() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("espforge").join("drivers"))
}

/// Resolve every manifest tier for `source`.
pub fn collect(source: &Source, extra_dirs: &[PathBuf]) -> Result<Manifests, String> {
    let mut manifests = Manifests::default();
    if let Some(dir) = &source.dir {
        read_dir(&dir.join("drivers"), Tier::Project, &mut manifests)?;
    }
    for dir in extra_dirs {
        read_dir(dir, Tier::Directory, &mut manifests)?;
    }
    if let Some(cache) = cache_root() {
        let lock = match &source.dir {
            Some(dir) => read_lock(dir)?,
            None => None,
        };
        if let Some(lock) = &lock {
            read_locked_cache(&cache, lock, &mut manifests)?;
        }
    }
    Ok(manifests)
}

fn read_dir(dir: &Path, tier: Tier, manifests: &mut Manifests) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    if !dir.is_dir() {
        return Err(format!("'{}' is not a directory", dir.display()));
    }
    let mut entries = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read '{}': {e}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "kdl") {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
            manifests.files.push(Manifest { path, tier, text });
        }
    }
    Ok(())
}

fn read_locked_cache(
    cache: &Path,
    lock: &DriversLock,
    manifests: &mut Manifests,
) -> Result<(), String> {
    let root = cache.canonicalize().unwrap_or_else(|_| cache.to_path_buf());
    for entry in lock.drivers.values() {
        let Some(recorded) = &entry.cache_path else {
            continue;
        };
        let path = recorded.canonicalize().map_err(|error| {
            format!(
                "cannot read the cached driver '{}' recorded by the lock: {error}",
                recorded.display()
            )
        })?;
        if !path.starts_with(&root) {
            return Err(format!(
                "the driver lock records '{}' outside the driver cache '{}'",
                path.display(),
                root.display()
            ));
        }
        if !path.is_file() {
            return Err(format!("'{}' is not a driver manifest", path.display()));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
        manifests.files.push(Manifest {
            path,
            tier: Tier::Cache,
            text,
        });
    }
    Ok(())
}

// ------------------------------------------------------------------ lockfile

/// The lock format. Version 1 is read and upgraded in memory.
pub const LOCK_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriversLock {
    pub version: u32,
    pub drivers: BTreeMap<String, LockEntry>,
}

impl DriversLock {
    pub fn new() -> Self {
        Self {
            version: LOCK_VERSION,
            drivers: BTreeMap::new(),
        }
    }
}

impl Default for DriversLock {
    fn default() -> Self {
        Self::new()
    }
}

/// One driver's recorded source, hashes and resolved dependencies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockEntry {
    pub kind: String,
    pub source: String,
    pub requested: Option<String>,
    pub commit: Option<String>,
    pub manifest_sha256: String,
    pub payload_sha256: Option<String>,
    pub dependencies: Vec<LockDependency>,
    pub cache_path: Option<PathBuf>,
    pub krate: Option<LockCrate>,
    pub package_sha256: Option<String>,
}

/// One dependency in a lock entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockDependency {
    pub package: String,
    pub path: Option<String>,
}

/// The crate half of a lock entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockCrate {
    pub package: String,
    pub version: Option<String>,
    pub path: Option<String>,
}

impl LockCrate {
    pub fn from_dependency(dependency: &Dependency) -> Self {
        Self {
            package: dependency.package.clone(),
            version: dependency.version.clone(),
            path: dependency.path.clone(),
        }
    }
}

/// The metadata written beside a cache entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMeta {
    pub kind: String,
    pub source: String,
    pub requested: Option<String>,
    pub commit: Option<String>,
    pub payload_sha256: Option<String>,
}

/// A manifest a project actually used, with its current hash.
#[derive(Debug, Clone)]
pub struct UsedDriver {
    pub tag: String,
    pub manifest: PathBuf,
    pub entry: LockEntry,
}

/// The lock path under a project directory.
pub fn lock_path(dir: &Path) -> PathBuf {
    dir.join(".espforge").join("drivers.lock")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// The SHA-256 of a package's files, over sorted relative paths and contents.
///
/// `driver.kdl` and `source.json` are metadata and are not part of the payload.
pub fn payload_hash(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect_payload_files(root, root, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for (relative, path) in files {
        if relative == "driver.kdl" || relative == "source.json" {
            continue;
        }
        hasher.update(relative.as_bytes());
        hasher.update([0]);
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("cannot read '{}': {error}", path.display()))?;
        hasher.update(&bytes);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn collect_payload_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let mut entries = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read '{}': {error}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        if path.is_dir() {
            collect_payload_files(root, &path, out)?;
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((relative, path));
        }
    }
    Ok(())
}

fn lock_to_json(lock: &DriversLock) -> Json {
    let mut drivers = BTreeMap::new();
    for (tag, entry) in &lock.drivers {
        drivers.insert(tag.clone(), entry_to_json(entry));
    }
    let mut map = BTreeMap::new();
    map.insert("version".into(), Json::Number(lock.version as i64));
    map.insert("drivers".into(), Json::Object(drivers));
    Json::Object(map)
}

fn entry_to_json(entry: &LockEntry) -> Json {
    let mut map = BTreeMap::new();
    if !entry.kind.is_empty() {
        map.insert("kind".into(), Json::String(entry.kind.clone()));
    }
    map.insert("source".into(), Json::String(entry.source.clone()));
    if let Some(value) = &entry.requested {
        map.insert("requested".into(), Json::String(value.clone()));
    }
    if let Some(value) = &entry.commit {
        map.insert("commit".into(), Json::String(value.clone()));
    }
    map.insert(
        "manifest_sha256".into(),
        Json::String(entry.manifest_sha256.clone()),
    );
    if let Some(value) = &entry.payload_sha256 {
        map.insert("payload_sha256".into(), Json::String(value.clone()));
    }
    if !entry.dependencies.is_empty() {
        let items = entry
            .dependencies
            .iter()
            .map(|dependency| {
                let mut item = BTreeMap::new();
                item.insert("package".into(), Json::String(dependency.package.clone()));
                if let Some(path) = &dependency.path {
                    item.insert("path".into(), Json::String(path.clone()));
                }
                Json::Object(item)
            })
            .collect();
        map.insert("dependencies".into(), Json::Array(items));
    }
    if let Some(path) = &entry.cache_path {
        map.insert(
            "cache_path".into(),
            Json::String(path.to_string_lossy().into_owned()),
        );
    }
    if let Some(krate) = &entry.krate {
        let mut item = BTreeMap::new();
        item.insert("package".into(), Json::String(krate.package.clone()));
        if let Some(version) = &krate.version {
            item.insert("version".into(), Json::String(version.clone()));
        }
        if let Some(path) = &krate.path {
            item.insert("path".into(), Json::String(path.clone()));
        }
        map.insert("crate".into(), Json::Object(item));
    }
    if let Some(value) = &entry.package_sha256 {
        map.insert("package_sha256".into(), Json::String(value.clone()));
    }
    Json::Object(map)
}

fn lock_from_json(value: &Json) -> Result<DriversLock, String> {
    let root = value.as_object().ok_or("lock root is not an object")?;
    let version = root
        .get("version")
        .and_then(Json::as_i64)
        .ok_or("lock has no numeric version")?;
    let drivers_value = root
        .get("drivers")
        .and_then(Json::as_object)
        .ok_or("lock has no drivers object")?;
    let mut drivers = BTreeMap::new();
    for (tag, item) in drivers_value {
        drivers.insert(tag.clone(), entry_from_json(item)?);
    }
    Ok(DriversLock {
        version: version as u32,
        drivers,
    })
}

fn entry_from_json(value: &Json) -> Result<LockEntry, String> {
    let map = value.as_object().ok_or("lock entry is not an object")?;
    let text = |key: &str| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(item) => item
                .as_str()
                .map(|s| Some(s.to_string()))
                .ok_or_else(|| format!("`{key}` is not a string")),
        }
    };
    let source = text("source")?.ok_or("lock entry has no source")?;
    let manifest_sha256 = text("manifest_sha256")?.ok_or("lock entry has no manifest_sha256")?;
    let mut dependencies = Vec::new();
    if let Some(Json::Array(items)) = map.get("dependencies") {
        for item in items {
            let item_map = item.as_object().ok_or("dependency is not an object")?;
            let package = item_map
                .get("package")
                .and_then(Json::as_str)
                .ok_or("dependency has no package")?
                .to_string();
            let path = match item_map.get("path") {
                None | Some(Json::Null) => None,
                Some(value) => Some(
                    value
                        .as_str()
                        .ok_or("dependency path is not a string")?
                        .to_string(),
                ),
            };
            dependencies.push(LockDependency { package, path });
        }
    }
    let krate = match map.get("crate") {
        None | Some(Json::Null) => None,
        Some(item) => {
            let item_map = item.as_object().ok_or("crate is not an object")?;
            let package = item_map
                .get("package")
                .and_then(Json::as_str)
                .ok_or("crate has no package")?
                .to_string();
            let version = match item_map.get("version") {
                None | Some(Json::Null) => None,
                Some(value) => Some(
                    value
                        .as_str()
                        .ok_or("crate version is not a string")?
                        .to_string(),
                ),
            };
            let path = match item_map.get("path") {
                None | Some(Json::Null) => None,
                Some(value) => Some(
                    value
                        .as_str()
                        .ok_or("crate path is not a string")?
                        .to_string(),
                ),
            };
            Some(LockCrate {
                package,
                version,
                path,
            })
        }
    };
    Ok(LockEntry {
        kind: text("kind")?.unwrap_or_default(),
        source,
        requested: text("requested")?,
        commit: text("commit")?,
        manifest_sha256,
        payload_sha256: text("payload_sha256")?,
        dependencies,
        cache_path: text("cache_path")?.map(PathBuf::from),
        krate,
        package_sha256: text("package_sha256")?,
    })
}

/// Read the lock under `dir`; `None` when there is none.
pub fn read_lock(dir: &Path) -> Result<Option<DriversLock>, String> {
    let path = lock_path(dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read '{}': {error}", path.display())),
    };
    let value = Json::parse(&text)
        .map_err(|error| format!("'{}' is not a valid driver lock: {error}", path.display()))?;
    let mut lock = lock_from_json(&value)
        .map_err(|error| format!("'{}' is not a valid driver lock: {error}", path.display()))?;
    for entry in lock.drivers.values_mut() {
        if entry.kind.is_empty() {
            entry.kind = "local".into();
        }
    }
    Ok(Some(lock))
}

/// Write `lock` under `dir`, creating `.espforge/` when needed.
pub fn write_lock(dir: &Path, lock: &DriversLock) -> Result<(), String> {
    let path = lock_path(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create '{}': {e}", parent.display()))?;
    }
    let mut text = lock_to_json(lock).pretty();
    text.push('\n');
    std::fs::write(&path, text).map_err(|e| format!("cannot write '{}': {e}", path.display()))
}

/// The manifests the composed schema says the project used.
pub fn used(schema: &Schema, manifests: &Manifests, board: &ResolvedBoard) -> Vec<UsedDriver> {
    let by_label: BTreeMap<String, &Manifest> = manifests
        .files
        .iter()
        .map(|file| (file.path.display().to_string(), file))
        .collect();
    let tags: BTreeSet<&str> = board
        .nodes
        .iter()
        .filter_map(|node| {
            let tag = board.strings.get(node.tag)?;
            let element = schema.element(tag)?;
            let active = element.driver.is_some() || element.peripheral.is_some();
            active.then_some(tag)
        })
        .collect();
    schema
        .elements
        .iter()
        .filter(|element| tags.contains(element.tag.as_str()))
        .filter_map(|element| {
            let label = element.source.as_deref()?;
            let file = by_label.get(label)?;
            Some(UsedDriver {
                tag: element.tag.clone(),
                manifest: file.path.clone(),
                entry: lock_entry(element, file),
            })
        })
        .collect()
}

fn lock_entry(element: &Element, file: &Manifest) -> LockEntry {
    let dependencies = element
        .dependencies
        .iter()
        .map(|dependency| LockDependency {
            package: dependency.package.clone(),
            path: dependency.path.clone(),
        })
        .collect();
    if file.tier == Tier::Cache {
        let computed_payload = file.path.parent().and_then(|root| payload_hash(root).ok());
        if let Ok(meta) = read_source_meta(&file.path) {
            return LockEntry {
                kind: meta.kind,
                source: meta.source,
                requested: meta.requested,
                commit: meta.commit,
                manifest_sha256: sha256_hex(file.text.as_bytes()),
                payload_sha256: computed_payload.or(meta.payload_sha256),
                dependencies,
                cache_path: Some(file.path.clone()),
                krate: element
                    .implementation
                    .as_ref()
                    .map(LockCrate::from_dependency),
                package_sha256: None,
            };
        }
        return LockEntry {
            kind: "cache".into(),
            source: file.path.display().to_string(),
            manifest_sha256: sha256_hex(file.text.as_bytes()),
            payload_sha256: computed_payload,
            dependencies,
            cache_path: Some(file.path.clone()),
            ..LockEntry::default()
        };
    }
    LockEntry {
        kind: "local".into(),
        source: file.path.display().to_string(),
        manifest_sha256: sha256_hex(file.text.as_bytes()),
        dependencies,
        krate: element
            .implementation
            .as_ref()
            .map(LockCrate::from_dependency),
        ..LockEntry::default()
    }
}

/// The lock a successful generation writes: exactly what this run used.
pub fn record(used: &[UsedDriver]) -> DriversLock {
    let mut lock = DriversLock::new();
    for driver in used {
        lock.drivers
            .insert(driver.tag.clone(), driver.entry.clone());
    }
    lock
}

/// Merge this run's used drivers into an existing lock, keeping other entries.
pub fn record_merged(existing: Option<DriversLock>, used: &[UsedDriver]) -> DriversLock {
    let mut lock = existing.unwrap_or_default();
    lock.version = LOCK_VERSION;
    for driver in used {
        lock.drivers
            .insert(driver.tag.clone(), driver.entry.clone());
    }
    lock
}

/// Why a lock does not match the files on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockProblem {
    MissingEntry {
        tag: String,
        path: PathBuf,
    },
    Stale {
        tag: String,
        path: PathBuf,
        expected: String,
        found: String,
    },
    PayloadStale {
        tag: String,
        path: PathBuf,
        expected: String,
        found: String,
    },
}

impl std::fmt::Display for LockProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockProblem::MissingEntry { tag, path } => write!(
                f,
                "DRIVER_LOCK_MISSING: `<{tag}>` in '{}' has no `.espforge/drivers.lock` entry\n   \
                 fix: espforge driver add --local '{}'",
                path.display(),
                path.display()
            ),
            LockProblem::Stale {
                tag,
                path,
                expected,
                found,
            } => write!(
                f,
                "DRIVER_LOCK_STALE: `<{tag}>` in '{}' changed since it was recorded\n   \
                 expected sha256 {expected}\n   found    sha256 {found}\n   \
                 fix: espforge driver update {tag}",
                path.display()
            ),
            LockProblem::PayloadStale {
                tag,
                path,
                expected,
                found,
            } => write!(
                f,
                "DRIVER_LOCK_STALE: cached payload for `<{tag}>` in '{}' changed since it was recorded\n   \
                 expected sha256 {expected}\n   found    sha256 {found}\n   \
                 fix: espforge driver update {tag}",
                path.display()
            ),
        }
    }
}

/// Compare the recorded hashes with the files this run read.
pub fn verify(lock: Option<&DriversLock>, used: &[UsedDriver]) -> Result<(), Vec<LockProblem>> {
    let Some(lock) = lock else {
        return Ok(());
    };
    let mut problems = Vec::new();
    for driver in used {
        match lock.drivers.get(&driver.tag) {
            None => problems.push(LockProblem::MissingEntry {
                tag: driver.tag.clone(),
                path: driver.manifest.clone(),
            }),
            Some(entry) => {
                if entry.manifest_sha256 != driver.entry.manifest_sha256 {
                    problems.push(LockProblem::Stale {
                        tag: driver.tag.clone(),
                        path: driver.manifest.clone(),
                        expected: entry.manifest_sha256.clone(),
                        found: driver.entry.manifest_sha256.clone(),
                    });
                }
                if let (Some(expected), Some(found)) =
                    (&entry.payload_sha256, &driver.entry.payload_sha256)
                    && expected != found
                {
                    problems.push(LockProblem::PayloadStale {
                        tag: driver.tag.clone(),
                        path: driver.manifest.clone(),
                        expected: expected.clone(),
                        found: found.clone(),
                    });
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

fn source_meta_to_json(meta: &SourceMeta) -> Json {
    let mut map = BTreeMap::new();
    map.insert("kind".into(), Json::String(meta.kind.clone()));
    map.insert("source".into(), Json::String(meta.source.clone()));
    map.insert(
        "requested".into(),
        meta.requested
            .as_ref()
            .map(|s| Json::String(s.clone()))
            .unwrap_or(Json::Null),
    );
    map.insert(
        "commit".into(),
        meta.commit
            .as_ref()
            .map(|s| Json::String(s.clone()))
            .unwrap_or(Json::Null),
    );
    map.insert(
        "payload_sha256".into(),
        meta.payload_sha256
            .as_ref()
            .map(|s| Json::String(s.clone()))
            .unwrap_or(Json::Null),
    );
    Json::Object(map)
}

/// Write the `source.json` metadata beside a cached manifest.
pub fn write_source_meta(dir: &Path, meta: &SourceMeta) -> Result<(), String> {
    let path = dir.join("source.json");
    let mut text = source_meta_to_json(meta).pretty();
    text.push('\n');
    std::fs::write(&path, text).map_err(|e| format!("cannot write cache metadata: {e}"))
}

fn read_source_meta(manifest: &Path) -> Result<SourceMeta, String> {
    let path = manifest
        .parent()
        .map(|parent| parent.join("source.json"))
        .ok_or_else(|| format!("'{}' has no cache directory", manifest.display()))?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read '{}': {error}", path.display()))?;
    let value = Json::parse(&text)
        .map_err(|error| format!("'{}' is not valid source metadata: {error}", path.display()))?;
    let map = value.as_object().ok_or_else(|| {
        format!(
            "'{}' is not valid source metadata: not an object",
            path.display()
        )
    })?;
    let string = |key: &str| -> Result<String, String> {
        map.get(key)
            .and_then(Json::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                format!(
                    "'{}' is not valid source metadata: missing `{key}`",
                    path.display()
                )
            })
    };
    let optional =
        |key: &str| -> Option<String> { map.get(key).and_then(Json::as_str).map(str::to_string) };
    Ok(SourceMeta {
        kind: string("kind")?,
        source: string("source")?,
        requested: optional("requested"),
        commit: optional("commit"),
        payload_sha256: optional("payload_sha256"),
    })
}

/// One `tag -> kind, crate, source, short hash` line per recorded driver.
pub fn list(project_dir: &Path) -> Result<Vec<String>, String> {
    let lock = read_lock(project_dir)?.unwrap_or_default();
    Ok(lock
        .drivers
        .iter()
        .map(|(tag, entry)| {
            let crate_name = entry
                .krate
                .as_ref()
                .map(|krate| krate.package.as_str())
                .unwrap_or("espforge-drivers");
            let short = &entry.manifest_sha256[..entry.manifest_sha256.len().min(12)];
            format!(
                "{tag}\t{}\t{crate_name}\t{}\t{short}",
                if entry.kind.is_empty() {
                    "local"
                } else {
                    &entry.kind
                },
                entry.source
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_stable_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_missing_lock_verifies_and_records() {
        let entry = LockEntry {
            source: "drivers/demo.kdl".into(),
            manifest_sha256: sha256_hex(b"element"),
            ..LockEntry::default()
        };
        let used = [UsedDriver {
            tag: "demo".into(),
            manifest: PathBuf::from("drivers/demo.kdl"),
            entry: entry.clone(),
        }];
        assert!(verify(None, &used).is_ok());
        let lock = record(&used);
        assert_eq!(lock.drivers.get("demo"), Some(&entry));
        assert!(verify(Some(&lock), &used).is_ok());
    }

    #[test]
    fn a_generation_keeps_entries_it_did_not_use() {
        let cached = LockEntry {
            source: "cache/cached/driver.kdl".into(),
            manifest_sha256: sha256_hex(b"cached"),
            ..LockEntry::default()
        };
        let existing = DriversLock {
            version: LOCK_VERSION,
            drivers: [("cached".to_string(), cached.clone())]
                .into_iter()
                .collect(),
        };
        let entry = LockEntry {
            source: "drivers/demo.kdl".into(),
            manifest_sha256: sha256_hex(b"demo"),
            ..LockEntry::default()
        };
        let used = [UsedDriver {
            tag: "demo".into(),
            manifest: PathBuf::from("drivers/demo.kdl"),
            entry: entry.clone(),
        }];
        let lock = record_merged(Some(existing), &used);
        assert_eq!(lock.drivers.get("cached"), Some(&cached));
        assert_eq!(lock.drivers.get("demo"), Some(&entry));
    }

    #[test]
    fn a_changed_manifest_is_stale() {
        let entry = LockEntry {
            source: "drivers/demo.kdl".into(),
            manifest_sha256: sha256_hex(b"old"),
            ..LockEntry::default()
        };
        let used = [UsedDriver {
            tag: "demo".into(),
            manifest: PathBuf::from("drivers/demo.kdl"),
            entry: LockEntry {
                manifest_sha256: sha256_hex(b"new"),
                ..entry.clone()
            },
        }];
        let lock = DriversLock {
            version: LOCK_VERSION,
            drivers: [("demo".to_string(), entry)].into_iter().collect(),
        };
        let problems = verify(Some(&lock), &used).expect_err("stale");
        assert!(matches!(problems[0], LockProblem::Stale { .. }));
        assert!(problems[0].to_string().contains("DRIVER_LOCK_STALE"));
    }

    #[test]
    fn a_changed_cached_payload_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let crate_dir = dir.path().join("crate");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::write(crate_dir.join("lib.rs"), "old").unwrap();
        let payload = payload_hash(dir.path()).unwrap();
        let entry = LockEntry {
            kind: "https".into(),
            source: "https://example.com/fx.tar.gz".into(),
            manifest_sha256: sha256_hex(b"element"),
            payload_sha256: Some(payload),
            ..LockEntry::default()
        };
        let lock = DriversLock {
            version: LOCK_VERSION,
            drivers: [("demo".to_string(), entry.clone())].into_iter().collect(),
        };
        let mut used = UsedDriver {
            tag: "demo".into(),
            manifest: dir.path().join("driver.kdl"),
            entry,
        };
        used.entry.payload_sha256 = Some(payload_hash(dir.path()).unwrap());
        assert!(verify(Some(&lock), std::slice::from_ref(&used)).is_ok());
        std::fs::write(crate_dir.join("lib.rs"), "tampered").unwrap();
        used.entry.payload_sha256 = Some(payload_hash(dir.path()).unwrap());
        let problems = verify(Some(&lock), &[used]).expect_err("payload stale");
        assert!(matches!(problems[0], LockProblem::PayloadStale { .. }));
        assert!(problems[0].to_string().contains("DRIVER_LOCK_STALE"));
    }

    #[test]
    fn a_v1_lock_reads_and_upgrades_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".espforge")).unwrap();
        std::fs::write(
            dir.path().join(".espforge/drivers.lock"),
            r#"{"version":1,"drivers":{"demo":{"source":"drivers/demo.kdl","manifest_sha256":"abc"}}}"#,
        )
        .unwrap();
        let lock = read_lock(dir.path()).unwrap().unwrap();
        assert_eq!(lock.drivers["demo"].kind, "local");
    }

    #[test]
    fn a_lock_round_trips_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut lock = DriversLock::new();
        lock.drivers.insert(
            "demo".into(),
            LockEntry {
                kind: "local".into(),
                source: "drivers/demo.kdl".into(),
                manifest_sha256: sha256_hex(b"demo"),
                dependencies: vec![LockDependency {
                    package: "crate".into(),
                    path: None,
                }],
                krate: Some(LockCrate {
                    package: "crate".into(),
                    version: Some("1.0.0".into()),
                    path: None,
                }),
                ..LockEntry::default()
            },
        );
        write_lock(dir.path(), &lock).unwrap();
        let again = read_lock(dir.path()).unwrap().unwrap();
        assert_eq!(again, lock);
    }

    #[test]
    fn only_the_locked_cache_version_is_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        for (version, text) in [
            ("0.1.0", "driver \"demo\" { format_version 2 }\n// one"),
            ("0.2.0", "driver \"demo\" { format_version 2 }\n// two"),
        ] {
            let version_dir = cache.join("demo").join(version);
            std::fs::create_dir_all(&version_dir).unwrap();
            std::fs::write(version_dir.join("driver.kdl"), text).unwrap();
        }
        let pinned = cache.join("demo/0.2.0/driver.kdl");
        let mut lock = DriversLock::new();
        lock.drivers.insert(
            "demo".into(),
            LockEntry {
                cache_path: Some(pinned),
                ..LockEntry::default()
            },
        );
        let mut manifests = Manifests::default();
        read_locked_cache(&cache, &lock, &mut manifests).unwrap();
        assert_eq!(manifests.files.len(), 1);
        assert!(manifests.files[0].path.ends_with("0.2.0/driver.kdl"));
        assert!(manifests.files[0].text.contains("// two"));

        let outside = dir.path().join("outside.kdl");
        std::fs::write(&outside, "driver \"demo\" { format_version 2 }\n").unwrap();
        let mut lock = DriversLock::new();
        lock.drivers.insert(
            "demo".into(),
            LockEntry {
                cache_path: Some(outside),
                ..LockEntry::default()
            },
        );
        let mut manifests = Manifests::default();
        assert!(read_locked_cache(&cache, &lock, &mut manifests).is_err());
    }
}
