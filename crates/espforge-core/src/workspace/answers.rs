//! Command-line overrides, as values rather than as clap arguments.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::chips;
use crate::schema::{OptValue, Schema};
pub use crate::compiler::core::{Console, Runtime};
use crate::compiler::core::{CoreSettings, Priority};
use crate::compiler::options::{Answers, Origin, apply_flag};

/// What a user asked for on the command line. `None` means "whatever the file
/// says"; an empty `options` list means no `--option` was given.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub name: Option<String>,
    pub chip: Option<String>,
    pub runtime: Option<Runtime>,
    pub console: Option<Console>,
    pub defaults: Option<bool>,
    /// Raw `NAME=VALUE` strings, in the order the user wrote them.
    pub options: Vec<String>,
    /// Extra directories of driver manifests, in precedence order.
    pub driver_dirs: Vec<PathBuf>,
}

fn runtime_name(r: Runtime) -> &'static str {
    r.as_str()
}

fn console_name(c: Console) -> &'static str {
    c.as_str()
}

/// `<options name="value" />` as the user would have written it.
fn show_option(name: &str, v: &OptValue) -> String {
    match v {
        OptValue::Bool(b) => format!("<options {name}=\"{b}\" />"),
        OptValue::Str(s) => format!("<options {name}=\"{s}\" />"),
        OptValue::List(l) => {
            let items: Vec<String> = l.iter().map(|i| format!("{name}+=\"{i}\"")).collect();
            format!("<options {} />", items.join(" "))
        }
    }
}

impl Overrides {
    /// Override the core settings. Pushes a `note:` per value that changed and
    /// records `CliFlag` provenance for every overridden field.
    pub fn apply_core(
        &self,
        meta: &mut CoreSettings,
        notes: &mut Vec<String>,
        provenance: &mut BTreeMap<String, Priority>,
    ) -> Result<(), String> {
        if let Some(n) = &self.name
            && *n != meta.name
        {
            notes.push(format!(
                "note: --name {n} overrides <project name=\"{}\" />",
                meta.name
            ));
            meta.name = n.clone();
            provenance.insert("name".into(), Priority::CliFlag);
        }
        if let Some(c) = &self.chip {
            chips::check_chip(c)?;
            if *c != meta.chip {
                notes.push(format!(
                    "note: --chip {c} overrides <chip type=\"{}\" />",
                    meta.chip
                ));
                meta.chip = c.clone();
                provenance.insert("chip".into(), Priority::CliFlag);
            }
        }
        if let Some(r) = self.runtime
            && r != meta.runtime
        {
            notes.push(format!(
                "note: --runtime {} overrides <runtime type=\"{}\" />",
                runtime_name(r),
                runtime_name(meta.runtime)
            ));
            meta.runtime = r;
            provenance.insert("runtime".into(), Priority::CliFlag);
        }
        if let Some(c) = self.console
            && c != meta.console
        {
            notes.push(format!(
                "note: --console {} overrides <console type=\"{}\" />",
                console_name(c),
                console_name(meta.console)
            ));
            meta.console = c;
            provenance.insert("console".into(), Priority::CliFlag);
        }
        Ok(())
    }

    /// Apply `--defaults` and `--option NAME=VALUE`.
    pub fn apply_options(
        &self,
        schema: &Schema,
        answers: &mut Answers,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        if let Some(d) = self.defaults {
            answers.defaults = d;
        }
        for raw in &self.options {
            let (name, value) = raw
                .split_once('=')
                .ok_or_else(|| format!("--option expects NAME=VALUE, got \"{raw}\""))?;
            let previous = apply_flag(answers, schema, name, value)?;
            if let Some(prev) = previous
                && matches!(prev.origin, Origin::Espf(_))
                && prev.value != answers.values[name].value
            {
                notes.push(format!(
                    "note: --option {name}={value} overrides {}",
                    show_option(name, &prev.value)
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::options::Answers;

    fn meta() -> CoreSettings {
        CoreSettings {
            name: "hello".into(),
            description: None,
            chip: "esp32c3".into(),
            runtime: Runtime::Blocking,
            console: Console::Uart,
            ota: None,
            logger: None,
        }
    }

    #[test]
    fn chip_flag_overrides_with_a_note() {
        let overrides = Overrides {
            chip: Some("esp32s3".into()),
            ..Default::default()
        };
        let (mut m, mut notes) = (meta(), vec![]);
        overrides
            .apply_core(&mut m, &mut notes, &mut BTreeMap::new())
            .unwrap();
        assert_eq!(m.chip, "esp32s3");
        assert_eq!(
            notes,
            ["note: --chip esp32s3 overrides <chip type=\"esp32c3\" />"]
        );
    }

    #[test]
    fn a_flag_equal_to_the_file_is_silent() {
        let overrides = Overrides {
            chip: Some("esp32c3".into()),
            runtime: Some(Runtime::Blocking),
            console: Some(Console::Uart),
            name: Some("hello".into()),
            ..Default::default()
        };
        let (mut m, mut notes) = (meta(), vec![]);
        overrides
            .apply_core(&mut m, &mut notes, &mut BTreeMap::new())
            .unwrap();
        assert!(notes.is_empty());
    }

    #[test]
    fn option_flag_overrides_with_a_note() {
        let schema = crate::catalogue::schema();
        let mut answers = Answers::empty(0..0);
        apply_flag(&mut answers, schema, "alloc", "true").unwrap();
        answers.values.get_mut("alloc").unwrap().origin = Origin::Espf(0..1);
        let overrides = Overrides {
            options: vec!["alloc=false".into()],
            ..Default::default()
        };
        let mut notes = vec![];
        overrides
            .apply_options(schema, &mut answers, &mut notes)
            .unwrap();
        assert_eq!(
            notes,
            ["note: --option alloc=false overrides <options alloc=\"true\" />"]
        );
    }

    #[test]
    fn bad_option_flags_are_errors() {
        let schema = crate::catalogue::schema();
        let mut answers = Answers::empty(0..0);
        for raw in ["alloc", "nope=1", "alloc=maybe"] {
            let overrides = Overrides {
                options: vec![raw.into()],
                ..Default::default()
            };
            assert!(
                overrides
                    .apply_options(schema, &mut answers, &mut vec![])
                    .is_err(),
                "{raw}"
            );
        }
    }
}
