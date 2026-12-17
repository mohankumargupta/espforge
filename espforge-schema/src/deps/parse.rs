//! Parsing `dependency` blocks from driver manifests.

use crate::*;

pub(crate) fn parse_dependency(
    node: &KdlNode,
    tag: &str,
    amendment: bool,
    errors: &mut Vec<SchemaError>,
) -> Option<Dependency> {
    let span = node_range(node);
    let mut names = positional_strings(node, errors);
    if names.is_empty() {
        errors.push(err(
            span,
            "`dependency` has no package",
            "write `dependency \"crate-name\" { version \"1\" }`",
        ));
        return None;
    }
    let (package, _) = names.remove(0);
    if package.is_empty()
        || !package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        errors.push(err(
            span,
            format!("`{package}` is not a crate name"),
            "crate names use letters, digits, `-` and `_`",
        ));
        return None;
    }

    let version = child_string(node, "version", errors).map(|(value, _)| value);
    let path = child_string(node, "path", errors).map(|(value, _)| value);
    let git = child_string(node, "git", errors).map(|(value, _)| value);
    let rev = child_string(node, "rev", errors).map(|(value, _)| value);
    let default_features = child_flag(node, "default_features", true);
    let async_default_features = child_flag_option(node, "async_default_features");
    let modes_are_exclusive = child_flag(node, "modes_are_exclusive", false);
    let mut features = Vec::new();
    let mut async_features = Vec::new();

    for child in children(node) {
        match child.name().value() {
            "version"
            | "path"
            | "git"
            | "rev"
            | "default_features"
            | "async_default_features"
            | "modes_are_exclusive" => {}
            "features" => features.extend(
                positional_strings(child, errors)
                    .into_iter()
                    .map(|(feature, _)| feature),
            ),
            "async_features" => async_features.extend(
                positional_strings(child, errors)
                    .into_iter()
                    .map(|(feature, _)| feature),
            ),
            other => errors.push(err(
                node_range(child),
                format!("unknown node `{other}` in `dependency` `{package}`"),
                "expected version, path, git, rev, features, async_features, default_features, \
                 async_default_features or modes_are_exclusive",
            )),
        }
    }

    let chosen = [version.is_some(), path.is_some(), git.is_some()]
        .into_iter()
        .filter(|chosen| *chosen)
        .count();
    // A `transport` block may amend a crate the driver already declares, so
    // it is allowed to name features alone.
    if chosen != 1 && !(amendment && chosen == 0) {
        errors.push(err(
            span.clone(),
            format!("`dependency` `{package}` in `{tag}` names {chosen} sources"),
            "write exactly one of `version`, `path` or `git`",
        ));
        return None;
    }
    if git.is_some() && rev.is_none() {
        errors.push(err(
            span.clone(),
            format!("`dependency` `{package}` names a `git` without a `rev`"),
            "pin the revision, e.g. `rev \"<commit>\"`",
        ));
    }
    if rev.is_some() && git.is_none() {
        errors.push(err(
            span.clone(),
            format!("`dependency` `{package}` names a `rev` without a `git`"),
            "add `git \"<url>\"` or drop `rev`",
        ));
    }

    Some(Dependency {
        package,
        version,
        path,
        git,
        rev,
        features,
        async_features,
        async_default_features,
        default_features,
        modes_are_exclusive,
    })
}

/// The positional boolean of a child node (`fallible #false`), or `default`
/// when the node is absent.
fn child_flag(node: &KdlNode, key: &str, default: bool) -> bool {
    child_flag_option(node, key).unwrap_or(default)
}

/// [`child_flag`] for a flag whose absence is meaningful: `None` keeps the
/// blocking mode's value instead of forcing one.
fn child_flag_option(node: &KdlNode, key: &str) -> Option<bool> {
    for child in children(node) {
        if child.name().value() == key {
            return child
                .entries()
                .iter()
                .find(|entry| entry.name().is_none())
                .map(|entry| entry.value().as_bool() != Some(false));
        }
    }
    None
}
