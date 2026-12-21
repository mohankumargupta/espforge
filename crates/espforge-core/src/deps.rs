//! Crate dependencies a driver manifest names, and their version windows.

use super::error::{SchemaError, err};
use super::kdl_read::{
    KdlNode, child_string, children, entry_range, node_range, positional_strings,
};

/// One crate a driver manifest names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub package: String,
    pub version: Option<String>,
    pub path: Option<String>,
    pub git: Option<String>,
    pub rev: Option<String>,
    pub features: Vec<String>,
    pub async_features: Vec<String>,
    pub async_default_features: Option<bool>,
    pub default_features: bool,
    pub modes_are_exclusive: bool,
}

impl Dependency {
    pub fn source_kind(&self) -> &'static str {
        if self.path.is_some() {
            "path"
        } else if self.git.is_some() {
            "git"
        } else {
            "version"
        }
    }

    pub fn same_source(&self, other: &Self) -> bool {
        fn agree<T: PartialEq>(left: &Option<T>, right: &Option<T>) -> bool {
            match (left, right) {
                (Some(left), Some(right)) => left == right,
                _ => true,
            }
        }
        agree(&self.path, &other.path)
            && agree(&self.git, &other.git)
            && agree(&self.rev, &other.rev)
            && match (&self.version, &other.version) {
                (Some(left), Some(right)) => requirement::overlap(left, right),
                _ => true,
            }
    }

    pub fn absorb(&mut self, other: &Self) {
        if let Some(version) = &other.version {
            self.version = Some(match &self.version {
                Some(existing) => requirement::stricter(existing, version).to_string(),
                None => version.clone(),
            });
        }
        for feature in &other.features {
            if !self.features.contains(feature) {
                self.features.push(feature.clone());
            }
        }
        for feature in &other.async_features {
            if !self.async_features.contains(feature) {
                self.async_features.push(feature.clone());
            }
        }
        self.modes_are_exclusive |= other.modes_are_exclusive;
        self.async_default_features =
            match (self.async_default_features, other.async_default_features) {
                (Some(left), Some(right)) => Some(left && right),
                (Some(left), None) => Some(left),
                (None, right) => right,
            };
        self.default_features &= other.default_features;
    }

    pub fn use_mode(&mut self, asynchronous: bool) {
        if !asynchronous {
            return;
        }
        if self.modes_are_exclusive {
            self.features = self.async_features.clone();
        } else {
            for feature in &self.async_features {
                if !self.features.contains(feature) {
                    self.features.push(feature.clone());
                }
            }
        }
        if let Some(default_features) = self.async_default_features {
            self.default_features = default_features;
        }
    }
}

fn child_flag_option(node: &KdlNode, key: &str) -> Option<bool> {
    let child = children(node).iter().find(|child| child.name == key)?;
    let entry = child.positional().next()?;
    match entry.value.as_bool() {
        Some(value) => Some(value),
        None => entry.value.as_string().map(|text| text != "false"),
    }
}

fn child_flag(node: &KdlNode, key: &str, default: bool, errors: &mut Vec<SchemaError>) -> bool {
    let Some(child) = children(node).iter().find(|child| child.name == key) else {
        return default;
    };
    let Some(entry) = child.positional().next() else {
        return true;
    };
    match entry.value.as_bool() {
        Some(value) => value,
        None => {
            errors.push(err(
                entry_range(entry),
                format!("`{key}` takes #true or #false"),
                "KDL v2 booleans are #true / #false",
            ));
            default
        }
    }
}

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
    let default_features = child_flag(node, "default_features", true, errors);
    let async_default_features = child_flag_option(node, "async_default_features");
    let modes_are_exclusive = child_flag(node, "modes_are_exclusive", false, errors);
    let mut features = Vec::new();
    let mut async_features = Vec::new();

    for child in children(node) {
        match child.name.as_str() {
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

/// Version requirements without the `semver` crate: enough of Cargo's grammar
/// for manifest dependency windows.
pub mod requirement {
    use std::cmp::Ordering;

    /// A release triple.
    type Point = (u64, u64, u64);
    type Bound = (Point, bool);

    #[derive(Clone, Copy)]
    struct Window {
        low: Bound,
        high: Option<Bound>,
    }

    impl Window {
        const EVERYTHING: Window = Window {
            low: ((0, 0, 0), true),
            high: None,
        };

        fn at_least(self, point: Point, inclusive: bool) -> Window {
            Window {
                low: higher(self.low, (point, inclusive)),
                high: self.high,
            }
        }

        fn below(self, point: Point, inclusive: bool) -> Window {
            Window {
                low: self.low,
                high: Some(match self.high {
                    None => (point, inclusive),
                    Some(high) => lower(high, (point, inclusive)),
                }),
            }
        }

        fn and(self, other: Window) -> Window {
            Window {
                low: higher(self.low, other.low),
                high: match (self.high, other.high) {
                    (None, high) => high,
                    (high, None) => high,
                    (Some(left), Some(right)) => Some(lower(left, right)),
                },
            }
        }

        fn is_empty(self) -> bool {
            match self.high {
                None => false,
                Some((high, high_inclusive)) => match self.low.0.cmp(&high) {
                    Ordering::Less => false,
                    Ordering::Greater => true,
                    Ordering::Equal => !(self.low.1 && high_inclusive),
                },
            }
        }
    }

    fn higher(left: Bound, right: Bound) -> Bound {
        match left.0.cmp(&right.0) {
            Ordering::Greater => left,
            Ordering::Less => right,
            Ordering::Equal => (left.0, left.1 && right.1),
        }
    }

    fn lower(left: Bound, right: Bound) -> Bound {
        match left.0.cmp(&right.0) {
            Ordering::Less => left,
            Ordering::Greater => right,
            Ordering::Equal => (left.0, left.1 && right.1),
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Op {
        Exact,
        Greater,
        GreaterEq,
        Less,
        LessEq,
        Tilde,
        Caret,
        Wildcard,
    }

    struct Comparator {
        op: Op,
        major: u64,
        minor: Option<u64>,
        patch: Option<u64>,
    }

    fn parse_point(text: &str) -> Option<(u64, Option<u64>, Option<u64>)> {
        let mut parts = text.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = match parts.next() {
            Some("*") | Some("x") | Some("X") | None => None,
            Some(text) => Some(text.parse().ok()?),
        };
        let patch = match parts.next() {
            Some("*") | Some("x") | Some("X") | None => None,
            Some(text) => Some(text.parse().ok()?),
        };
        if parts.next().is_some() {
            return None;
        }
        Some((major, minor, patch))
    }

    fn parse_requirement(text: &str) -> Option<Vec<Comparator>> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut comparators = Vec::new();
        for clause in text.split(',') {
            let clause = clause.trim();
            if clause.is_empty() {
                return None;
            }
            let (op, rest) = if let Some(rest) = clause.strip_prefix(">=") {
                (Op::GreaterEq, rest)
            } else if let Some(rest) = clause.strip_prefix("<=") {
                (Op::LessEq, rest)
            } else if let Some(rest) = clause.strip_prefix('>') {
                (Op::Greater, rest)
            } else if let Some(rest) = clause.strip_prefix('<') {
                (Op::Less, rest)
            } else if let Some(rest) = clause.strip_prefix('=') {
                (Op::Exact, rest)
            } else if let Some(rest) = clause.strip_prefix('^') {
                (Op::Caret, rest)
            } else if let Some(rest) = clause.strip_prefix('~') {
                (Op::Tilde, rest)
            } else if clause == "*" {
                (Op::Wildcard, "*")
            } else {
                (Op::Caret, clause)
            };
            let rest = rest.trim();
            if rest.is_empty() {
                return None;
            }
            if rest == "*" {
                comparators.push(Comparator {
                    op: Op::Wildcard,
                    major: 0,
                    minor: None,
                    patch: None,
                });
                continue;
            }
            if rest.contains('*') || rest.contains('x') || rest.contains('X') {
                if !matches!(op, Op::Caret | Op::Wildcard) {
                    return None;
                }
                let (major, minor, _patch) = parse_point(rest)?;
                if minor.is_none() && rest.contains('.') {
                    // `1.*` has a wildcard minor.
                }
                // `1.*` means >=1.0.0, <2.0.0; `1.2.*` means >=1.2.0, <1.3.0.
                let has_wildcard_minor = rest
                    .split('.')
                    .nth(1)
                    .is_some_and(|p| p == "*" || p == "x" || p == "X");
                let cmp = if has_wildcard_minor {
                    Comparator {
                        op: Op::Wildcard,
                        major,
                        minor: None,
                        patch: None,
                    }
                } else {
                    let minor = parse_point(rest)?.1.unwrap_or(0);
                    Comparator {
                        op: Op::Wildcard,
                        major,
                        minor: Some(minor),
                        patch: None,
                    }
                };
                comparators.push(cmp);
                continue;
            }
            let (major, minor, patch) = parse_point(rest)?;
            comparators.push(Comparator {
                op,
                major,
                minor,
                patch,
            });
        }
        Some(comparators)
    }

    fn comparator_window(comparator: &Comparator) -> Window {
        let point = (
            comparator.major,
            comparator.minor.unwrap_or(0),
            comparator.patch.unwrap_or(0),
        );
        match comparator.op {
            Op::Exact => Window::EVERYTHING.at_least(point, true).below(point, true),
            Op::Greater => Window::EVERYTHING.at_least(point, false),
            Op::GreaterEq => Window::EVERYTHING.at_least(point, true),
            Op::Less => Window::EVERYTHING.below(point, false),
            Op::LessEq => Window::EVERYTHING.below(point, true),
            Op::Tilde => Window::EVERYTHING
                .at_least(point, true)
                .below(next_minor(comparator), false),
            Op::Caret => Window::EVERYTHING
                .at_least(point, true)
                .below(next_breaking(comparator), false),
            Op::Wildcard => Window::EVERYTHING
                .at_least(point, true)
                .below(next_minor(comparator), false),
        }
    }

    fn next_minor(comparator: &Comparator) -> Point {
        match comparator.minor {
            Some(minor) => (comparator.major, minor + 1, 0),
            None => (comparator.major + 1, 0, 0),
        }
    }

    fn next_breaking(comparator: &Comparator) -> Point {
        let major = comparator.major;
        let minor = comparator.minor.unwrap_or(0);
        let patch = comparator.patch.unwrap_or(0);
        if major > 0 {
            (major + 1, 0, 0)
        } else if minor > 0 {
            (0, minor + 1, 0)
        } else {
            (0, 0, patch + 1)
        }
    }

    fn window_of(comparators: &[Comparator]) -> Window {
        comparators
            .iter()
            .fold(Window::EVERYTHING, |window, comparator| {
                window.and(comparator_window(comparator))
            })
    }

    fn parse_version(version: &str) -> Option<Point> {
        let release = version.split(['-', '+']).next()?;
        let mut parts = release.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some((major, minor, patch))
    }

    fn allows(window: Window, point: Point) -> bool {
        if point < window.low.0 || (point == window.low.0 && !window.low.1) {
            return false;
        }
        match window.high {
            None => true,
            Some((high, inclusive)) => point < high || (point == high && inclusive),
        }
    }

    /// Whether `version` satisfies `requirement`. `None` when the requirement
    /// or version is not parseable.
    pub fn matches(version: &str, requirement: &str) -> Option<bool> {
        let comparators = parse_requirement(requirement)?;
        let point = parse_version(version)?;
        Some(allows(window_of(&comparators), point))
    }

    /// Whether one version can satisfy both requirements. Non-ranges compare
    /// as text.
    pub fn overlap(left: &str, right: &str) -> bool {
        match (parse_requirement(left), parse_requirement(right)) {
            (Some(left), Some(right)) => !window_of(&left).and(window_of(&right)).is_empty(),
            _ => left == right,
        }
    }

    /// Which of two overlapping requirements to keep.
    pub fn stricter<'a>(left: &'a str, right: &'a str) -> &'a str {
        match (parse_requirement(left), parse_requirement(right)) {
            (Some(left_requirement), Some(right_requirement)) => {
                let left_window = window_of(&left_requirement);
                let right_window = window_of(&right_requirement);
                if is_tighter(&right_window, &left_window) {
                    right
                } else {
                    left
                }
            }
            _ => left,
        }
    }

    fn is_tighter(candidate: &Window, other: &Window) -> bool {
        match candidate.low.0.cmp(&other.low.0) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => {
                if candidate.low.1 != other.low.1 {
                    return !candidate.low.1;
                }
                match (candidate.high, other.high) {
                    (Some((candidate, candidate_inclusive)), Some((other, other_inclusive))) => {
                        match candidate.cmp(&other) {
                            Ordering::Less => true,
                            Ordering::Greater => false,
                            Ordering::Equal => !candidate_inclusive && other_inclusive,
                        }
                    }
                    (Some(_), None) => true,
                    _ => false,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dependency(package: &str, version: Option<&str>) -> Dependency {
        Dependency {
            package: package.into(),
            version: version.map(str::to_string),
            path: None,
            git: None,
            rev: None,
            features: Vec::new(),
            async_features: Vec::new(),
            async_default_features: None,
            default_features: true,
            modes_are_exclusive: false,
        }
    }

    #[test]
    fn near_versions_of_one_crate_are_one_source() {
        assert!(
            dependency("embedded-graphics", Some("0.8.1"))
                .same_source(&dependency("embedded-graphics", Some("0.8.2")))
        );
        assert!(
            !dependency("embedded-graphics", Some("0.8.1"))
                .same_source(&dependency("embedded-graphics", Some("0.9.0")))
        );
        assert!(
            dependency("embedded-graphics", None)
                .same_source(&dependency("embedded-graphics", Some("0.8.1")))
        );
    }

    #[test]
    fn absorbing_keeps_the_stricter_requirement_and_both_feature_sets() {
        let mut left = dependency("embedded-graphics", Some("0.8.1"));
        left.features = vec!["font".into()];
        let mut right = dependency("embedded-graphics", Some("0.8.2"));
        right.features = vec!["font".into(), "fixed".into()];
        right.default_features = false;
        left.absorb(&right);
        assert_eq!(left.version.as_deref(), Some("0.8.2"));
        assert_eq!(left.features, ["font", "fixed"]);
        assert!(!left.default_features);
    }

    #[test]
    fn ranges_overlap_and_pick_the_stricter_spelling() {
        use super::requirement::{matches, overlap, stricter};
        assert!(overlap("0.8.1", "0.8.2"));
        assert!(overlap("0.8", "0.8.5"));
        assert!(overlap("1.2.3", "1.9.0"));
        assert!(!overlap("0.8.1", "0.9.0"));
        assert!(!overlap("1.0.0", "2.0.0"));
        assert!(!overlap("0.0.3", "0.0.4"));
        assert!(overlap(">=0.8, <0.9", "0.8.3"));
        assert!(!overlap(">=0.9", "0.8"));
        assert!(overlap("~0.8.1", "0.8.5"));
        assert!(!overlap("~0.8.1", "0.9.0"));
        assert!(overlap("0.8.*", "0.8.2"));
        assert!(!overlap("0.8.*", "0.9.0"));
        assert!(overlap("*", "0.8.1"));
        assert!(overlap("=0.8.1", "0.8.1"));
        assert!(!overlap("=0.8.1", "0.8.2"));
        assert!(overlap("latest", "latest"));
        assert!(!overlap("latest", "0.8"));
        assert_eq!(stricter("0.8.1", "0.8.2"), "0.8.2");
        assert_eq!(stricter("0.8.2", "0.8.1"), "0.8.2");
        assert_eq!(stricter("0.8", "0.8.4"), "0.8.4");
        assert_eq!(stricter("0.8.1", "^0.8.1"), "0.8.1");
        assert_eq!(stricter(">=0.8", ">=0.8, <0.9"), ">=0.8, <0.9");
        assert_eq!(matches("0.9.7", ">=0.9.5, <0.10"), Some(true));
        assert_eq!(matches("0.8.0", ">=0.9.5, <0.10"), Some(false));
        assert_eq!(matches("0.9.7", "not-a-range"), None);
    }
}
