//! The dependency lines the generated `Cargo.toml` needs, merged by package.
//!
//! A driver manifest names its full dependency set; a bundled manifest falls
//! back to the recipe's crate list. Which half of a per-mode crate the project
//! needs is the board's decision, so it is applied here. Two drivers naming one
//! package from different sources are refused, with both manifest paths,
//! rather than letting Cargo silently pick one.

use std::collections::BTreeMap;

use espforge_schema::Dependency;

use super::EmitPlan;

/// Every dependency line, and the first driver that named each package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergedDependencies {
    /// One line per package, in the order the drivers named them.
    pub lines: Vec<Dependency>,
    /// Package to `(tag, manifest)`: what a relative `path` resolves against.
    pub origins: BTreeMap<String, (String, Option<String>)>,
}

/// Merge the plan's driver dependencies.
///
/// The order is the board's: a golden diff stays readable, and the first
/// driver to name a package is the one whose manifest a relative path comes
/// from.
pub fn merge(plan: &EmitPlan) -> Result<MergedDependencies, String> {
    let mut merged = MergedDependencies::default();
    for (tag, driver) in plan.drivers_in_order() {
        let mut dependencies = driver.dependencies.clone();
        if dependencies.is_empty() {
            for dep in &driver.deps {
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
        // Which half of a per-mode crate this project needs is the board's
        // decision, not the manifest's: the same driver resolves async on an
        // embassy project.
        for dependency in &mut dependencies {
            dependency.use_mode(driver.asynchronous);
        }
        let manifest = driver
            .manifest
            .clone()
            .unwrap_or_else(|| format!("bundled <{tag}>"));
        for dependency in dependencies {
            match merged
                .lines
                .iter_mut()
                .find(|known| known.package == dependency.package)
            {
                None => {
                    merged.origins.insert(
                        dependency.package.clone(),
                        (tag.to_string(), driver.manifest.clone()),
                    );
                    merged.lines.push(dependency);
                }
                Some(existing) => {
                    let first = merged
                        .origins
                        .get(&dependency.package)
                        .map(|(tag, _)| tag.as_str())
                        .unwrap_or("?");
                    if !existing.same_source(&dependency) {
                        return Err(conflict(first, &manifest, existing, &dependency));
                    }
                    // A compatible second sighting only widens the line: the
                    // stricter requirement, every feature, and default
                    // features while both want them.
                    existing.absorb(&dependency);
                }
            }
        }
    }
    Ok(merged)
}

/// The message two disagreeing sightings produce.
fn conflict(first: &str, manifest: &str, kept: &Dependency, wanted: &Dependency) -> String {
    let mut detail = String::new();
    if let (Some(kept), Some(wanted)) = (&kept.version, &wanted.version) {
        detail = format!("\n   '{first}' requires `{kept}`, '{manifest}' requires `{wanted}`");
    }
    format!(
        "DRIVER_DEPENDENCY_CONFLICT: `{}` is named by '{first}' and '{manifest}' with \
         different sources{detail}\n   fix: use one source, narrow a requirement, or rename \
         one crate",
        wanted.package
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::test_support::driver_plan;

    /// A crate whose blocking and async halves are one feature each.
    fn exclusive(package: &str) -> Dependency {
        Dependency {
            package: package.into(),
            version: Some("1.0.0".into()),
            path: None,
            git: None,
            rev: None,
            features: vec!["blocking".into()],
            async_features: vec!["async".into()],
            async_default_features: Some(true),
            default_features: false,
            modes_are_exclusive: true,
        }
    }

    /// A plan with one driver and the dependencies it names.
    fn plan_with(id: &str, dependencies: Vec<Dependency>, asynchronous: bool) -> EmitPlan {
        let mut plan = EmitPlan::default();
        let mut driver = driver_plan("test::Driver", "test::Driver::new");
        driver.tag = id.into();
        driver.dependencies = dependencies;
        driver.asynchronous = asynchronous;
        plan.insert_driver(id.into(), driver);
        plan
    }

    /// The async half replaces the blocking one, because features are
    /// additive and both halves in one build do not compile.
    #[test]
    fn an_async_board_takes_the_async_half_of_an_exclusive_crate() {
        let blocking = merge(&plan_with("env", vec![exclusive("probe")], false)).unwrap();
        assert_eq!(blocking.lines[0].features, ["blocking"]);
        assert!(!blocking.lines[0].default_features);

        let asynchronous = merge(&plan_with("env", vec![exclusive("probe")], true)).unwrap();
        assert_eq!(asynchronous.lines[0].features, ["async"]);
        assert!(asynchronous.lines[0].default_features);
    }

    /// A bundled driver's crate list becomes one line per package.
    #[test]
    fn a_bundled_driver_falls_back_to_its_crate_list() {
        let mut plan = EmitPlan::default();
        let mut driver = driver_plan("test::Driver", "test::Driver::new");
        driver.tag = "oled".into();
        driver.deps = vec!["embedded-graphics".into()];
        plan.insert_driver("oled".into(), driver);
        let merged = merge(&plan).unwrap();
        assert_eq!(merged.lines.len(), 1);
        assert_eq!(merged.lines[0].package, "embedded-graphics");
        assert_eq!(
            merged.origins.get("embedded-graphics"),
            Some(&("oled".to_string(), None))
        );
    }

    /// Two sources for one package stop the build and name both manifests.
    #[test]
    fn two_sources_for_one_package_are_refused() {
        let mut plan = plan_with("one", vec![exclusive("probe")], false);
        let mut other = driver_plan("test::Other", "test::Other::new");
        other.tag = "two".into();
        other.manifest = Some("/work/two.kdl".into());
        let mut second = exclusive("probe");
        second.version = Some("2.0.0".into());
        other.dependencies = vec![second];
        plan.insert_driver("two".into(), other);
        let message = merge(&plan).unwrap_err();
        assert!(message.contains("DRIVER_DEPENDENCY_CONFLICT"), "{message}");
        assert!(message.contains("/work/two.kdl"), "{message}");
    }
}
