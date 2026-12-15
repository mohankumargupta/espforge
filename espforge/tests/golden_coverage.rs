//! The coverage proof `rewrite-solidcraft-principles.md` §5.3 requires before
//! the goldens can be retired: every checked-in cell is reachable from the
//! archetype compile matrix *and* asserted by at least one invariant, and every
//! artefact class (Rust, Cargo, Wokwi diagram, partitions) is asserted
//! somewhere.
//!
//! Coverage is computed from the two real sources — the `tests/golden/` trees
//! and `support/archetypes.rs` — not from a hand-kept list that could drift
//! from either. A new golden with no case fails here; a case list that loses
//! the only `esp32c6` entry fails here too.
//!
//! Chip coverage is a class, not a cookie-cutter: a golden cell is covered when
//! its example+runtime pair is compiled by a case and some case compiles its
//! chip. That is what keeps the Xtensa cells honest without spending a second
//! Xtensa toolchain on every one of them: the shapes are identical, and the
//! chip tables are exercised once each.

#[path = "support/archetypes.rs"]
mod archetypes;
#[path = "support/goldens.rs"]
mod goldens;
#[path = "support/invariants.rs"]
mod invariants;

use std::collections::BTreeSet;

use archetypes::{CASES, Case};
use invariants::Class;

/// The cases that generate an example as declared. Inline cases write their
/// own spec, so they cannot cover a golden cell.
fn declared_cases() -> Vec<&'static Case> {
    CASES.iter().filter(|case| case.inline.is_none()).collect()
}

/// `category.example`: the slug without its `<chip>.<runtime>` suffix. Kept
/// here rather than on `Golden` because only coverage needs it.
fn example_of(golden: &goldens::Golden) -> String {
    let parts: Vec<&str> = golden.slug.split('.').collect();
    parts[..parts.len() - 2].join(".")
}

/// The invariant numbers that assert something on `cell`. Coverage fails a
/// cell with none.
fn applicable(cell: &goldens::Golden) -> Vec<usize> {
    invariants::INVARIANTS
        .iter()
        .filter(|invariant| (invariant.check)(cell).applicable)
        .map(|invariant| invariant.number)
        .collect()
}

/// `(category.example, runtime)` for every declared case.
fn covered_pairs() -> BTreeSet<(String, &'static str)> {
    declared_cases()
        .into_iter()
        .map(|case| (case.example.replace('/', "."), case.runtime_name()))
        .collect()
}

fn covered_chips() -> BTreeSet<&'static str> {
    CASES.iter().map(|case| case.chip).collect()
}

#[test]
fn every_golden_cell_is_compiled_by_an_archetype_case() {
    let cells = goldens::goldens();
    assert!(!cells.is_empty(), "no golden cells are declared");
    let pairs = covered_pairs();
    let chips = covered_chips();

    let mut failures = Vec::new();
    let mut covered = 0usize;
    for cell in &cells {
        let mut missing = false;
        let example = example_of(cell);
        if !pairs.contains(&(example.clone(), cell.runtime())) {
            missing = true;
            failures.push(format!(
                "  {}: no archetype case compiles the `{example}` example on the {} runtime",
                cell.slug,
                cell.runtime()
            ));
        }
        if !chips.contains(cell.chip()) {
            missing = true;
            failures.push(format!(
                "  {}: no archetype case compiles for chip `{}`",
                cell.slug,
                cell.chip()
            ));
        }
        if !missing {
            covered += 1;
        }
    }

    assert!(
        failures.is_empty(),
        "{covered}/{} golden cells are covered by the archetype matrix:\n{}\n\
         add the missing cases to tests/support/archetypes.rs",
        cells.len(),
        failures.join("\n")
    );
    eprintln!(
        "archetype coverage: {}/{} golden cells, {} declared cases, chips {:?}",
        cells.len(),
        cells.len(),
        declared_cases().len(),
        chips
    );
}

/// The coverage counts are only worth anything when the checks they count
/// pass, so this suite runs them too. Invariant 15 is the catalogue-wide one
/// and runs once. (The same table is asserted by `emit_invariants`; the
/// duplication is deliberate: the coverage proof must not be able to pass on
/// top of a violated invariant.)
#[test]
fn every_invariant_holds_on_every_golden_cell() {
    for invariant in invariants::INVARIANTS {
        let failures = invariants::failures(invariant);
        assert!(
            failures.is_empty(),
            "invariant {} ({}) fails:\n{}",
            invariant.number,
            invariant.title,
            failures.join("\n")
        );
    }
    let failures = invariants::diagnostic_exit_classes();
    assert!(
        failures.is_empty(),
        "invariant 15 fails:\n{}",
        failures.join("\n")
    );
    assert_eq!(
        invariants::INVARIANTS.len() + invariants::SUITE_INVARIANTS,
        15,
        "the suite must state all fifteen invariants"
    );
}

#[test]
fn every_golden_cell_is_asserted_by_at_least_one_invariant() {
    let cells = goldens::goldens();
    let mut failures = Vec::new();
    let mut asserted = 0usize;
    for cell in &cells {
        let numbers = applicable(cell);
        if numbers.is_empty() {
            failures.push(format!(
                "  {}: every invariant skipped this cell, so nothing would catch its loss",
                cell.slug
            ));
        } else {
            asserted += 1;
        }
    }
    assert!(
        failures.is_empty(),
        "{asserted}/{} golden cells are asserted by an invariant:\n{}",
        cells.len(),
        failures.join("\n")
    );
}

/// §6's exit condition: all four artefact classes asserted at least once.
/// Counting applicable verdicts, not table entries, is what makes this a proof
/// rather than a claim.
#[test]
fn every_artefact_class_is_asserted_somewhere() {
    let cells = goldens::goldens();
    let mut failures = Vec::new();
    for class in [Class::Rust, Class::Cargo, Class::Wokwi, Class::Partitions] {
        let asserted = cells
            .iter()
            .filter(|cell| {
                invariants::INVARIANTS
                    .iter()
                    .any(|invariant| invariant.class == class && (invariant.check)(cell).applicable)
            })
            .count();
        if asserted == 0 {
            failures.push(format!("  no golden's {class:?} artefact is asserted"));
        } else {
            eprintln!("{class:?} artefacts asserted on {asserted} cells");
        }
    }
    assert!(
        failures.is_empty(),
        "the invariant suite leaves an artefact class unguarded:\n{}",
        failures.join("\n")
    );
}

/// §5.3(4): the four device shapes (boot/deferred × blocking/embassy) are all
/// represented in the goldens and all covered by the compile matrix. `equiv`
/// compares artefacts; the shape guarantee is that each one is byte-compared
/// *and* compiled, which is what this asserts.
#[test]
fn the_four_device_shapes_are_all_covered() {
    let cells = goldens::goldens();
    let pairs = covered_pairs();
    let mut failures = Vec::new();
    for runtime in ["blocking", "embassy"] {
        for shape in ["boot", "deferred"] {
            let mut found = Vec::new();
            for cell in &cells {
                if cell.runtime() != runtime {
                    continue;
                }
                let generated = cell.read("src/generated.rs").unwrap_or_default();
                let deferred = generated.contains("DeferredInit");
                if deferred == (shape == "deferred") {
                    found.push(cell);
                }
            }
            let Some(example) = found.first() else {
                failures.push(format!(
                    "  no `{shape}` device on the {runtime} runtime has a golden cell"
                ));
                continue;
            };
            if !pairs.contains(&(example_of(example), example.runtime())) {
                failures.push(format!(
                    "  the {shape}/{runtime} shape (`{}`) is not compiled by a case",
                    example.slug
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a device shape is not covered:\n{}",
        failures.join("\n")
    );
}
