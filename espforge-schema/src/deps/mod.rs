//! Crate dependencies a driver manifest names, and their version windows.

mod parse;
mod requirement;

pub(crate) use parse::parse_dependency;

/// One crate a driver manifest names, as the generated `Cargo.toml` emits it.
///
/// Exactly one of `version`, `path` or `git` names the source; `git` carries
/// the pinned `rev`. `default_features` is `false` only when the manifest says
/// `default_features #false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub package: String,
    pub version: Option<String>,
    pub path: Option<String>,
    pub git: Option<String>,
    pub rev: Option<String>,
    /// The features the blocking mode asks for.
    pub features: Vec<String>,
    /// The features the async mode asks for. For a crate whose two APIs are
    /// one `Cargo` feature each, this is the async half.
    pub async_features: Vec<String>,
    /// `default_features` in the async mode, when it differs from the blocking
    /// one. `stts22h-rs` and `bmi323-driver` default to async, so their
    /// blocking mode is the one that turns defaults off.
    pub async_default_features: Option<bool>,
    pub default_features: bool,
    /// True when the crate's blocking and async features must not both be on.
    ///
    /// Cargo features are additive, so one project can only use one mode: two
    /// devices in different modes are refused as `E0911` instead of compiling
    /// the crate with both halves enabled.
    pub modes_are_exclusive: bool,
}

impl Dependency {
    /// Which of `version`, `path` or `git` names the source.
    pub fn source_kind(&self) -> &'static str {
        if self.path.is_some() {
            "path"
        } else if self.git.is_some() {
            "git"
        } else {
            "version"
        }
    }

    /// Whether `other` names the same crate from the same source.
    ///
    /// `path`, `git` and `rev` must match exactly; a missing one is "same as
    /// the other", because a bundled `deps` entry may name no version while a
    /// manifest adds one. Versions are Cargo requirements, so `0.8.1`
    /// and `0.8.2` are one caret window and describe one source.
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

    /// Fold a compatible record into this one: the stricter requirement, every
    /// feature either side asks for, and default features only while both want
    /// them. Call it only after [`Dependency::same_source`] agrees.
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

    /// Resolve the features one board's mode asks this crate for.
    ///
    /// A blocking board keeps `features`; an async one adds `async_features`,
    /// or, for an exclusive crate, replaces them: the crate's two APIs are one
    /// switch each, and Cargo would enable both.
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
    }

    #[test]
    fn a_missing_version_is_compatible_with_any_version() {
        assert!(
            dependency("embedded-graphics", None)
                .same_source(&dependency("embedded-graphics", Some("0.8.1")))
        );
    }

    #[test]
    fn a_different_revision_is_a_different_source() {
        let mut left = dependency("esp-hal", Some("1.2.2"));
        let mut right = dependency("esp-hal", Some("1.2.2"));
        left.git = Some("https://example.invalid/hal".into());
        left.rev = Some("aaa".into());
        right.git = left.git.clone();
        right.rev = Some("bbb".into());
        assert!(!left.same_source(&right));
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
}
