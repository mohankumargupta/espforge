//! `cargo xtask layers`: mechanical checks for plan section 3.3.
//!
//! Scans the layer modules of `espforge-core` (`l0`..`l3`), the other product
//! crates, and every crate manifest. A violation is a line that names the file,
//! the line number and the rule.

use std::fs;
use std::path::{Path, PathBuf};

/// Root of the workspace (`xtask/` is a direct child).
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask has a parent directory")
        .to_path_buf()
}

pub fn run() -> i32 {
    let root = workspace_root();
    let violations = check_workspace(&root);
    if violations.is_empty() {
        println!("layers: ok");
        0
    } else {
        for violation in &violations {
            eprintln!("layers: violation: {violation}");
        }
        eprintln!("layers: {} violation(s)", violations.len());
        1
    }
}

/// Every production dependency name in the banned list (plan section 3.3).
const BANNED: [&str; 12] = [
    "syn",
    "quote",
    "proc-macro2",
    "prettyplease",
    "winnow",
    "kdl",
    "toml",
    "linkme",
    "anyhow",
    "include_dir",
    "serde",
    "serde_json",
];

/// External crate roots the compiler layers know about. Any of these that a
/// layer is not allowed to use is a violation.
const KNOWN_EXTERNALS: [&str; 25] = [
    "anyhow",
    "annotate_snippets",
    "clap",
    "cliclack",
    "esp_metadata_generated",
    "espforge",
    "espforge_core",
    "espforge_drivers_manifest",
    "espforge_pkg",
    "flate2",
    "include_dir",
    "kdl",
    "linkme",
    "proc_macro2",
    "prettyplease",
    "quote",
    "serde",
    "serde_json",
    "sha2",
    "syn",
    "tar",
    "toml",
    "toml_edit",
    "ureq",
    "winnow",
];

const LAYER_MODULES: [&str; 4] = ["l0", "l1", "l2", "l3"];

pub fn check_workspace(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let src = root.join("crates/espforge-core/src");
    for (index, layer) in LAYER_MODULES.iter().enumerate() {
        let dir = src.join(layer);
        let mut files = Vec::new();
        collect_rs(&dir, &mut files);
        for file in files {
            let rel = file.strip_prefix(root).unwrap_or(&file);
            let text = fs::read_to_string(&file).unwrap_or_default();
            let rel_text = rel.to_string_lossy().replace('\\', "/");
            check_layer_source(&text, &rel_text, index, &mut violations);
        }
    }

    // L4 CLI: only the L3 API, pkg, clap and cliclack.
    let cli_src = root.join("crates/espforge/src");
    let mut cli_files = Vec::new();
    collect_rs(&cli_src, &mut cli_files);
    for file in cli_files {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let text = fs::read_to_string(&file).unwrap_or_default();
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        check_crate_source(
            &text,
            &rel_text,
            &["clap", "cliclack", "espforge_core", "espforge_pkg"],
            &[],
            &mut violations,
        );
        // The CLI never reaches into the compiler layers.
        let toks = tokens(&text);
        for (i, token) in toks.iter().enumerate() {
            if let Some((root, target)) = crate_layer_reference(&toks, i)
                && root == "espforge_core"
            {
                violations.push(format!(
                    "{rel_text}:{}: CLI must use the L3 API, not `espforge_core::l{target}`",
                    token.line
                ));
            }
        }
    }

    // pkg: only core public types, ureq, flate2, tar, sha2.
    let pkg_src = root.join("crates/espforge-pkg/src");
    let mut pkg_files = Vec::new();
    collect_rs(&pkg_src, &mut pkg_files);
    for file in pkg_files {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let text = fs::read_to_string(&file).unwrap_or_default();
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        check_crate_source(
            &text,
            &rel_text,
            &["espforge_core", "ureq", "flate2", "tar", "sha2"],
            &[],
            &mut violations,
        );
    }

    // Target leaves never open the compiler crates. Their imports may name the
    // crate's own modules and the target dependencies declared in its manifest.
    for leaf in ["espforge-runtime", "espforge-drivers"] {
        let dir = root.join("crates").join(leaf).join("src");
        let mut files = Vec::new();
        collect_rs(&dir, &mut files);
        let manifest = fs::read_to_string(root.join("crates").join(leaf).join("Cargo.toml"))
            .unwrap_or_default();
        let deps = parse_manifest(&manifest);
        let mut allowed: Vec<String> = Vec::new();
        for dep in deps
            .prod
            .iter()
            .chain(deps.build.iter())
            .chain(deps.dev.iter())
        {
            let name = dep.replace('-', "_");
            if !allowed.contains(&name) {
                allowed.push(name);
            }
        }
        let mut sources = Vec::new();
        for file in files {
            let text = fs::read_to_string(&file).unwrap_or_default();
            if let Some(stem) = file.file_stem().and_then(|s| s.to_str())
                && stem != "lib"
            {
                let stem = stem.to_string();
                if !allowed.contains(&stem) {
                    allowed.push(stem);
                }
            }
            let toks = tokens(&text);
            for pair in toks.windows(2) {
                if pair[0].text == "mod"
                    && pair[1]
                        .text
                        .bytes()
                        .next()
                        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                {
                    let name = pair[1].text.clone();
                    if !allowed.contains(&name) {
                        allowed.push(name);
                    }
                }
            }
            sources.push((file, text));
        }
        let allowed_refs: Vec<&str> = allowed.iter().map(String::as_str).collect();
        for (file, text) in &sources {
            let rel = file.strip_prefix(root).unwrap_or(file);
            let rel_text = rel.to_string_lossy().replace('\\', "/");
            check_crate_source(
                text,
                &rel_text,
                &allowed_refs,
                &["espforge", "espforge_core", "espforge_pkg"],
                &mut violations,
            );
        }
    }

    // xtask is dev-only and has no dependencies.
    let xtask_src = root.join("xtask/src");
    let mut xtask_files = Vec::new();
    collect_rs(&xtask_src, &mut xtask_files);
    for file in xtask_files {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let text = fs::read_to_string(&file).unwrap_or_default();
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        check_crate_source(&text, &rel_text, &[], &KNOWN_EXTERNALS, &mut violations);
    }

    check_manifests(root, &mut violations);
    violations
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    line: usize,
}

/// Replace comments and string/char literals with spaces, keeping newlines.
fn strip_noise(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            out.extend_from_slice(b"  ");
            i += 2;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    depth += 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    depth -= 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                } else {
                    out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal: r"...", r#"..."#, br#"..."#.
        let raw_start = b == b'r' || (b == b'b' && i + 1 < bytes.len() && bytes[i + 1] == b'r');
        if raw_start {
            let boundary =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if boundary {
                let mut j = if b == b'b' { i + 2 } else { i + 1 };
                let mut hashes = 0usize;
                while j < bytes.len() && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    j += 1;
                    while i < j {
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                    }
                    while i < bytes.len() {
                        if bytes[i] == b'"' {
                            let mut k = i + 1;
                            let mut seen = 0usize;
                            while k < bytes.len() && seen < hashes && bytes[k] == b'#' {
                                seen += 1;
                                k += 1;
                            }
                            if seen == hashes {
                                out.resize(out.len() + (k - i), b' ');
                                i = k;
                                break;
                            }
                        }
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                    }
                    continue;
                }
            }
        }
        // Char or byte literal: `'x'`, `'\n'`, `b'"'`. Lifetimes (`'a`) are not
        // consumed because they have no closing quote after one step.
        if b == b'\'' {
            let mut j = i + 1;
            let mut is_char = false;
            if j < bytes.len() && bytes[j] == b'\\' {
                j += 2;
            } else {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'\'' {
                is_char = true;
                j += 1;
            }
            if is_char {
                while i < j {
                    out.push(b' ');
                    i += 1;
                }
                continue;
            }
        }
        if b == b'"' {
            out.push(b' ');
            i += 1;
            while i < bytes.len() {
                let c = bytes[i];
                if c == b'\\' && i + 1 < bytes.len() {
                    out.push(b' ');
                    out.push(if bytes[i + 1] == b'\n' { b'\n' } else { b' ' });
                    i += 2;
                    continue;
                }
                if c == b'"' {
                    out.push(b' ');
                    i += 1;
                    break;
                }
                out.push(if c == b'\n' { b'\n' } else { b' ' });
                i += 1;
            }
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn tokens(source: &str) -> Vec<Token> {
    let cleaned = strip_noise(source);
    let bytes = cleaned.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b == b':' && i + 1 < bytes.len() && bytes[i + 1] == b':' {
            out.push(Token {
                text: "::".into(),
                line,
            });
            i += 2;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(Token {
                text: cleaned[start..i].to_string(),
                line,
            });
            continue;
        }
        if matches!(b, b'{' | b'}' | b',' | b';' | b'*') {
            out.push(Token {
                text: (b as char).to_string(),
                line,
            });
        }
        i += 1;
    }
    out
}

fn layer_index(token: &str) -> Option<usize> {
    LAYER_MODULES.iter().position(|name| *name == token)
}

/// Detect `<crate>::lN` at token `i`. Returns `(crate, layer number)`.
fn crate_layer_reference(toks: &[Token], i: usize) -> Option<(&str, usize)> {
    if i + 3 >= toks.len() || toks[i + 1].text != "::" {
        return None;
    }
    let layer = layer_index(&toks[i + 2].text)?;
    if toks[i + 3].text == "::" {
        Some((toks[i].text.as_str(), layer))
    } else {
        None
    }
}

/// Layer rules for a file under `crates/espforge-core/src/lX/`.
fn check_layer_source(text: &str, file: &str, layer: usize, violations: &mut Vec<String>) {
    let toks = tokens(text);
    if file.contains("l2/emit/")
        && let Some(token) = toks.iter().find(|token| token.text == "Schema")
    {
        violations.push(format!(
            "{file}:{}: `l2/emit` must not reference `Schema`; read `ResolvedBoard` instead",
            token.line
        ));
    }

    let allowed_externals: &[&str] = match layer {
        0 => &[],
        1 => &["annotate_snippets"],
        2 => &[],
        3 => &["sha2", "toml_edit"],
        _ => &[],
    };
    // `l3` is the only layer allowed I/O; `std::path` is workspace I/O too.
    let forbidden_std: &[&str] = match layer {
        3 => &[],
        0 => &["fs", "process", "env", "net", "io", "path"],
        1 => &["fs", "process", "env", "net", "path"],
        _ => &["fs", "process", "env", "net", "io", "path"],
    };

    for i in 0..toks.len() {
        // Cross-layer `crate::lN` and `espforge_core::lN`.
        if let Some((root, target)) = crate_layer_reference(&toks, i)
            && root == "crate"
            && target > layer
        {
            violations.push(format!(
                "{file}:{}: `crate::l{target}` is above layer l{layer}",
                toks[i].line
            ));
        }
        if toks[i].text == "std"
            && i + 2 < toks.len()
            && toks[i + 1].text == "::"
            && forbidden_std.contains(&toks[i + 2].text.as_str())
        {
            violations.push(format!(
                "{file}:{}: `std::{}` is not allowed in layer l{layer}",
                toks[i].line,
                toks[i + 2].text
            ));
        }
        if i + 1 < toks.len()
            && toks[i + 1].text == "::"
            && KNOWN_EXTERNALS.contains(&toks[i].text.as_str())
        {
            let root = toks[i].text.as_str();
            if !allowed_externals.contains(&root) {
                violations.push(format!(
                    "{file}:{}: external crate `{root}` is not allowed in layer l{layer}",
                    toks[i].line
                ));
            } else if root == "annotate_snippets" && !file.contains("l1/diag_render") {
                violations.push(format!(
                    "{file}:{}: `annotate_snippets` is only allowed in l1/diag_render",
                    toks[i].line
                ));
            }
        }
        if toks[i].text == "use" {
            check_use_statement(&toks, i, layer, allowed_externals, file, violations);
        }
    }
}

fn check_use_statement(
    toks: &[Token],
    start: usize,
    layer: usize,
    allowed_externals: &[&str],
    file: &str,
    violations: &mut Vec<String>,
) {
    let mut i = start + 1;
    // Root of the use path.
    let root = match toks.get(i) {
        Some(token) if token.text != "::" && token.text != "{" => {
            if token.text == "as" {
                return;
            }
            let root = token.text.clone();
            i += 1;
            root
        }
        _ => return,
    };
    let local = ["std", "core", "alloc", "crate", "self", "super", "extern"];
    if !local.contains(&root.as_str())
        && !allowed_externals.contains(&root.as_str())
        && !KNOWN_EXTERNALS.contains(&root.as_str())
    {
        // An unknown root is either a local module or a new external crate;
        // both are refused in the pure layers until the budget names it.
        if layer < 3 {
            violations.push(format!(
                "{file}:{}: unexpected import root `{root}` in layer l{layer}",
                toks[start].line
            ));
        }
    } else if KNOWN_EXTERNALS.contains(&root.as_str())
        && !allowed_externals.contains(&root.as_str())
    {
        violations.push(format!(
            "{file}:{}: external crate `{root}` is not allowed in layer l{layer}",
            toks[start].line
        ));
    }

    // Walk to the semicolon, checking layer segments inside `use crate...`.
    if root == "crate" {
        while i < toks.len() && toks[i].text != ";" {
            let token = &toks[i];
            let next = toks.get(i + 1).map(|t| t.text.as_str()).unwrap_or("");
            let prev = toks
                .get(i.wrapping_sub(1))
                .map(|t| t.text.as_str())
                .unwrap_or("");
            let is_segment =
                matches!(next, "::" | "," | "}" | ";") || matches!(prev, "{" | "," | "::");
            if is_segment
                && let Some(target) = layer_index(&token.text)
                && target > layer
            {
                violations.push(format!(
                    "{file}:{}: use of `crate::l{target}` in layer l{layer}",
                    token.line
                ));
            }
            if token.text == "espforge_core" {
                violations.push(format!(
                    "{file}:{}: `espforge_core` path inside the core crate",
                    token.line
                ));
            }
            i += 1;
        }
    }
}

/// Rules for non-layer product crates: forbid disallowed external roots and
/// compiler internals, and scan `use` roots against the allowed list.
fn check_crate_source(
    text: &str,
    file: &str,
    allowed_externals: &[&str],
    forbidden_roots: &[&str],
    violations: &mut Vec<String>,
) {
    let toks = tokens(text);
    for i in 0..toks.len() {
        if i + 1 < toks.len()
            && toks[i + 1].text == "::"
            && KNOWN_EXTERNALS.contains(&toks[i].text.as_str())
            && !allowed_externals.contains(&toks[i].text.as_str())
        {
            violations.push(format!(
                "{file}:{}: external crate `{}` is not allowed here",
                toks[i].line, toks[i].text
            ));
        }
        for forbidden in forbidden_roots {
            if toks[i].text == *forbidden && (i + 1 < toks.len() && toks[i + 1].text == "::") {
                violations.push(format!(
                    "{file}:{}: `{forbidden}` is not allowed here",
                    toks[i].line
                ));
            }
        }
        if toks[i].text == "use"
            && let Some(root) = toks.get(i + 1)
        {
            let local = ["std", "core", "alloc", "crate", "self", "super", "extern"];
            let allowed = local.contains(&root.text.as_str())
                || allowed_externals.contains(&root.text.as_str());
            if !allowed {
                violations.push(format!(
                    "{file}:{}: import root `{}` is not allowed here",
                    toks[i].line, root.text
                ));
            }
        }
    }
}

#[derive(Default)]
struct ManifestDeps {
    prod: Vec<String>,
    build: Vec<String>,
    dev: Vec<String>,
}

fn parse_manifest(text: &str) -> ManifestDeps {
    let mut deps = ManifestDeps::default();
    let mut section = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            section = trimmed.trim_matches(|c| c == '[' || c == ']').to_string();
            continue;
        }
        let Some(eq) = trimmed.find('=') else {
            continue;
        };
        let key = trimmed[..eq].trim().trim_matches('"').to_string();
        if section == "dev-dependencies" || section.ends_with(".dev-dependencies") {
            deps.dev.push(key);
        } else if section == "build-dependencies" || section.ends_with(".build-dependencies") {
            deps.build.push(key);
        } else if section == "dependencies" || section.ends_with(".dependencies") {
            deps.prod.push(key);
        }
    }
    deps
}

fn check_manifests(root: &Path, violations: &mut Vec<String>) {
    struct Rules {
        name: &'static str,
        prod: &'static [&'static str],
        build: &'static [&'static str],
        dev: &'static [&'static str],
    }
    let rules = [
        Rules {
            name: "espforge-core",
            prod: &["annotate-snippets", "sha2", "toml_edit"],
            build: &["esp-metadata-generated", "espforge-drivers-manifest"],
            dev: &[
                "espforge-drivers-manifest",
                "proptest",
                "tempfile",
                "serde_json",
                "toml_edit",
                "sha2",
            ],
        },
        Rules {
            name: "espforge-drivers-manifest",
            prod: &[],
            build: &[],
            dev: &[],
        },
        Rules {
            name: "espforge-pkg",
            prod: &["espforge-core", "ureq", "flate2", "tar", "sha2"],
            build: &[],
            dev: &["tempfile", "proptest"],
        },
        Rules {
            name: "espforge",
            prod: &["espforge-core", "espforge-pkg", "clap", "cliclack"],
            build: &[],
            dev: &["tempfile", "serde_json"],
        },
        Rules {
            name: "espforge-runtime",
            prod: &[],
            build: &[],
            dev: &["tempfile", "proptest", "critical-section"],
        },
        Rules {
            name: "espforge-drivers",
            prod: &[],
            build: &[],
            dev: &["tempfile", "proptest"],
        },
        Rules {
            name: "xtask",
            prod: &[],
            build: &[],
            dev: &[],
        },
    ];

    let mut members = Vec::new();
    for ruleset in &rules {
        let manifest_path = if ruleset.name == "xtask" {
            root.join("xtask/Cargo.toml")
        } else {
            root.join("crates").join(ruleset.name).join("Cargo.toml")
        };
        members.push(manifest_path.clone());
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            violations.push(format!("{}: missing manifest", manifest_path.display()));
            continue;
        };
        let deps = parse_manifest(&text);
        let label = format!(
            "crates/{}/Cargo.toml",
            if ruleset.name == "xtask" {
                "xtask".into()
            } else {
                ruleset.name.to_string()
            }
        );
        let label = if ruleset.name == "xtask" {
            "xtask/Cargo.toml".to_string()
        } else {
            label
        };
        for dep in &deps.prod {
            if ruleset.name == "espforge-runtime" || ruleset.name == "espforge-drivers" {
                if BANNED.contains(&dep.as_str()) {
                    violations.push(format!("{label}: banned production dependency `{dep}`"));
                }
                if matches!(
                    dep.as_str(),
                    "espforge-core" | "espforge-pkg" | "espforge" | "espforge-drivers-manifest"
                ) {
                    violations.push(format!("{label}: target leaf must not depend on `{dep}`"));
                }
                continue;
            }
            if BANNED.contains(&dep.as_str()) {
                violations.push(format!("{label}: banned production dependency `{dep}`"));
            } else if !ruleset.prod.contains(&dep.as_str()) {
                violations.push(format!(
                    "{label}: production dependency `{dep}` is outside the budget"
                ));
            }
        }
        for dep in &deps.build {
            if BANNED.contains(&dep.as_str()) {
                violations.push(format!("{label}: banned build dependency `{dep}`"));
            } else if !ruleset.build.contains(&dep.as_str()) {
                violations.push(format!(
                    "{label}: build dependency `{dep}` is outside the budget"
                ));
            }
        }
        for dep in &deps.dev {
            if !ruleset.dev.contains(&dep.as_str()) {
                violations.push(format!(
                    "{label}: dev dependency `{dep}` is outside the budget"
                ));
            }
        }
    }
    let _ = members;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_has_no_layer_violations() {
        let violations = check_workspace(&workspace_root());
        assert!(
            violations.is_empty(),
            "layer violations:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn l0_sources_are_scanned() {
        let root = workspace_root();
        let mut files = Vec::new();
        collect_rs(&root.join("crates/espforge-core/src/l0"), &mut files);
        assert!(files.iter().any(|path| path.ends_with("chip.rs")));
        assert!(files.iter().any(|path| path.ends_with("diag.rs")));
        for file in files {
            let rel = file.strip_prefix(&root).unwrap_or(&file);
            let text = fs::read_to_string(&file).unwrap_or_default();
            let rel_text = rel.to_string_lossy().replace('\\', "/");
            let mut violations = Vec::new();
            check_layer_source(&text, &rel_text, 0, &mut violations);
            assert!(
                violations.is_empty(),
                "l0 violations:\n{}",
                violations.join("\n")
            );
        }
    }

    #[test]
    fn emit_sources_must_not_reference_schema() {
        let mut violations = Vec::new();
        check_layer_source(
            "use crate::l1::schema::Schema;\nfn emit(schema: &Schema) {}\n",
            "crates/espforge-core/src/l2/emit/example.rs",
            2,
            &mut violations,
        );
        let text = violations.join("\n");
        assert!(text.contains("Schema"), "{text}");
        let mut ok = Vec::new();
        check_layer_source(
            "use crate::l1::schema::Element;\nfn emit() {}\n",
            "crates/espforge-core/src/l2/emit/example.rs",
            2,
            &mut ok,
        );
        assert!(ok.is_empty(), "{}", ok.join("\n"));
    }

    #[test]
    fn comments_and_strings_are_ignored() {
        let text = r##"
            // std::fs::read in a comment is fine
            /* nested /* std::process::Command */ comment */
            const TEXT: &str = "std::env::var";
            const RAW: &str = r#"syn::parse"#;
            pub fn ok() {}
        "##;
        let toks = tokens(text);
        assert!(!toks.iter().any(|t| t.text == "fs"));
        assert!(!toks.iter().any(|t| t.text == "syn"));
    }

    #[test]
    fn layer_rules_report_forbidden_imports() {
        let mut violations = Vec::new();
        check_layer_source(
            "use std::fs::read;\nuse crate::l2::Thing;\nuse serde_json::Value;\n",
            "crates/espforge-core/src/l0/example.rs",
            0,
            &mut violations,
        );
        let text = violations.join("\n");
        assert!(text.contains("std::fs"), "{text}");
        assert!(text.contains("crate::l2"), "{text}");
        assert!(text.contains("serde_json"), "{text}");
    }
}
