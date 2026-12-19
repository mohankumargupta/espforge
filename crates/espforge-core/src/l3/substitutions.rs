//! Reading `substitutions.env` lazily and resolving `env:NAME` attributes.
//!
//! The file is read only when the spec contains a marker. A malformed file is
//! reported at the first marker with `E1203`; after the table loads, the pure
//! L1 pass resolves every marker in one pass.

use std::ops::Range;
use std::path::Path;

use crate::l0::diag::{Diagnostic, Span, codes};
use crate::l1::espf::{Ast, FILE_NAME, Table, subst};

/// The process environment, which wins over `substitutions.env`.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// Resolve every `env:NAME` marker in `ast` in place.
pub fn resolve(
    ast: &mut Ast<'_>,
    dir: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<Diagnostic> {
    resolve_with_notes(ast, dir, env).0
}

/// [`resolve`], plus one `note:` per name a process environment variable
/// shadows in `substitutions.env`.
///
/// The note never includes the value, so a secret does not leak into output.
pub fn resolve_with_notes(
    ast: &mut Ast<'_>,
    dir: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> (Vec<Diagnostic>, Vec<String>) {
    let Some(first) = first_marker(ast) else {
        return (Vec::new(), Vec::new());
    };
    let table = match dir {
        None => Table::default(),
        Some(dir) => match load(dir, &first) {
            Ok(table) => table,
            Err(diagnostic) => return (vec![*diagnostic], Vec::new()),
        },
    };
    let mut notes = Vec::new();
    for name in marker_names(ast) {
        if table.get(&name).is_some() && env(&name).is_some() {
            notes.push(format!(
                "note: process environment overrides {name} from {}",
                FILE_NAME
            ));
        }
    }
    (subst::resolve(ast, &table, env), notes)
}

/// Every valid `env:NAME` marker name, in first-seen order, without repeats.
fn marker_names(ast: &Ast<'_>) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for node in ast.sections.values().flatten() {
        for attr in &node.attributes {
            let Some(name) = attr.val.strip_prefix("env:") else {
                continue;
            };
            if name.starts_with([' ', '\t']) || !subst::is_name(name) {
                continue;
            }
            if !found.iter().any(|(_, known)| known == name) {
                found.push((attr.val_span.start, name.to_string()));
            }
        }
    }
    found.sort_by_key(|(start, _)| *start);
    found.into_iter().map(|(_, name)| name).collect()
}

fn load(dir: &Path, first: &Range<usize>) -> Result<Table, Box<Diagnostic>> {
    let path = dir.join(FILE_NAME);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Table::default()),
        Err(error) => {
            return Err(Box::new(file_error(
                first,
                format!("cannot read `{FILE_NAME}`: {error}"),
            )));
        }
    };
    Table::parse(&text).map_err(|(line, problem)| {
        Box::new(file_error(first, format!("{FILE_NAME}:{line}: {problem}")))
    })
}

fn file_error(span: &Range<usize>, detail: String) -> Diagnostic {
    Diagnostic::error(
        codes::SUBSTITUTION_FILE,
        Span::new(span.start as u32, span.end as u32),
        format!("`{FILE_NAME}` is invalid"),
        detail,
    )
}

fn first_marker(ast: &Ast<'_>) -> Option<Range<usize>> {
    ast.sections
        .values()
        .flatten()
        .flat_map(|node| node.attributes.iter())
        .filter(|attr| {
            attr.val
                .strip_prefix("env:")
                .is_some_and(|name| !name.starts_with([' ', '\t']))
        })
        .map(|attr| attr.val_span.clone())
        .min_by_key(|span| span.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l1::espf::parse_espf;

    const SPEC: &str = "# espforge\n\
        \x20 <project name=\"env:NAME\" />\n\
        \x20 <chip type=\"esp32c3\" />\n\
        \x20 <runtime type=\"blocking\" />\n\
        # peripherals\n\
        \x20 <gpio id=\"g\" pin=\"env:LED_PIN\" direction=\"output\" />\n\
        # devices\n\
        \x20 <led id=\"env:LED_ID\" gpio=\"$g\" />\n\
        # services\n";

    fn lookup(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn a_missing_name_is_an_error_at_the_value() {
        let mut spec = parse_espf(SPEC);
        let errors = resolve(&mut spec, None, &lookup(&[("LED_PIN", "18")]));
        let undefined: Vec<_> = errors
            .iter()
            .filter(|error| error.code == codes::SUBSTITUTION_UNDEFINED)
            .collect();
        assert_eq!(undefined.len(), 2, "{errors:?}");
        assert_eq!(undefined[0].message, "`env:NAME` is not defined");
        assert_eq!(&SPEC[undefined[0].primary.range()], "env:NAME");
    }

    #[test]
    fn a_bad_file_line_is_reported_at_the_first_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "LED_PIN=18\nnonsense\n").unwrap();
        let mut spec = parse_espf(SPEC);
        let errors = resolve(&mut spec, Some(dir.path()), &lookup(&[]));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].code, codes::SUBSTITUTION_FILE);
        assert_eq!(errors[0].message, "`substitutions.env` is invalid");
        assert!(
            errors[0].labels[0].text.starts_with("substitutions.env:2:"),
            "{:?}",
            errors[0].labels[0].text
        );
        assert_eq!(&SPEC[errors[0].primary.range()], "env:NAME");
    }

    #[test]
    fn a_project_without_markers_never_reads_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "nonsense\n").unwrap();
        let src = SPEC
            .replace("env:NAME", "p")
            .replace("env:LED_PIN", "18")
            .replace("env:LED_ID", "l");
        let mut spec = parse_espf(&src);
        let errors = resolve(&mut spec, Some(dir.path()), &lookup(&[]));
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn the_environment_wins_over_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "LED_PIN=11\nLED_ID=from-file\nNAME=file\n",
        )
        .unwrap();
        let mut spec = parse_espf(SPEC);
        let errors = resolve(&mut spec, Some(dir.path()), &lookup(&[("LED_PIN", "18")]));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(spec.sections["peripherals"][0].get_attr("pin"), Some("18"));
        assert_eq!(spec.sections["devices"][0].id, "from-file");
    }

    #[test]
    fn a_process_env_override_is_noted_without_the_value() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "LED_PIN=11\nLED_ID=from-file\nNAME=file\n",
        )
        .unwrap();
        let mut spec = parse_espf(SPEC);
        let (errors, notes) = resolve_with_notes(
            &mut spec,
            Some(dir.path()),
            &lookup(&[("LED_PIN", "18"), ("NAME", "secret")]),
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            notes,
            [
                "note: process environment overrides NAME from substitutions.env".to_string(),
                "note: process environment overrides LED_PIN from substitutions.env".to_string(),
            ]
        );
        for note in &notes {
            assert!(!note.contains("18") && !note.contains("secret"), "{note}");
        }
    }

    #[test]
    fn substitution_is_one_pass() {
        let src = SPEC.replace("env:LED_PIN", "env:A");
        let mut spec = parse_espf(&src);
        let errors = resolve(
            &mut spec,
            None,
            &lookup(&[("A", "env:B"), ("NAME", "p"), ("LED_ID", "l")]),
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            spec.sections["peripherals"][0].get_attr("pin"),
            Some("env:B")
        );
    }
}
