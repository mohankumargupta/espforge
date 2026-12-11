//! The properties the golden diff was really guarding, asserted directly.
//!
//! `espforge/tests/golden_projects.rs` compares 61 generated trees byte for
//! byte. That catches everything and explains nothing. This suite states the
//! structure those bytes are supposed to have, so Phase F can retire the
//! goldens on evidence rather than on confidence.
//!
//! The checks themselves live in `support/invariants.rs`, because
//! `golden_coverage.rs` asks the same checks which cells they assert. This file
//! is the runner: one test per invariant, so a failure names the property that
//! broke rather than "the suite".
//!
//! Invariants 1 and 2 were shrink-only counts in Phase 0 and Phase B took them
//! to zero; they are exact now. The rest are exact and were true before this
//! suite existed.

#[path = "support/goldens.rs"]
mod goldens;
#[path = "support/invariants.rs"]
mod invariants;

use std::collections::BTreeSet;

use invariants::{Class, INVARIANTS, SUITE_INVARIANTS};

fn assert_invariant(number: usize) {
    let invariant = INVARIANTS
        .iter()
        .find(|invariant| invariant.number == number)
        .expect("the invariant table is numbered 1..=14");
    let failures = invariants::failures(invariant);
    assert!(
        failures.is_empty(),
        "invariant {} ({}) is violated:\n{}",
        invariant.number,
        invariant.title,
        failures.join("\n")
    );
}

macro_rules! invariant_tests {
    ($($number:literal => $name:ident,)*) => {
        $(
            #[test]
            fn $name() {
                assert_invariant($number);
            }
        )*
    };
}

invariant_tests! {
    1 => invariant_01_emitted_code_carries_no_unsafe_tokens,
    2 => invariant_02_emitted_code_does_not_clone_raw_peripherals,
    3 => invariant_03_every_bound_resource_has_exactly_one_storage,
    4 => invariant_04_the_station_is_built_before_the_client,
    5 => invariant_05_every_deferred_factory_reads_every_field,
    6 => invariant_06_deferred_devices_are_wrapped_by_the_runtime,
    7 => invariant_07_every_manifest_names_runtime_features_that_exist,
    8 => invariant_08_every_constructed_part_is_a_declared_field,
    9 => invariant_09_every_diagram_pin_is_claimed,
    10 => invariant_10_partitions_exist_exactly_for_ota,
    11 => invariant_11_runtime_features_are_exactly_what_is_used,
    12 => invariant_12_device_macro_matches_the_runtime_wrapper,
    13 => invariant_13_esp_hal_paths_stay_in_main,
    14 => invariant_14_every_emitted_call_is_a_complete_expression,
}

// 15. Diagnostics → exit code mapping is total. It is not a per-node
// property, so it runs once against the catalogue instead of per golden:
// `E…` is a user error (exit 1), `W…` a warning (exit 0), and exactly one
// `E13xx` is the internal failure (exit 2). The corpus test pins the wording;
// this pins the classification.
#[test]
fn invariant_15_every_diagnostic_code_has_one_exit_class() {
    let failures = invariants::diagnostic_exit_classes();
    assert!(
        failures.is_empty(),
        "the diagnostic catalogue has no total exit classification:\n{}",
        failures.join("\n")
    );
}

/// The plan's "15/15" is a claim about the suite, so it is asserted: the table
/// is numbered 1..=14, invariant 15 is the one suite-level check, and all four
/// artefact classes have an owner.
#[test]
fn the_suite_states_all_fifteen_invariants() {
    let numbers: Vec<usize> = INVARIANTS
        .iter()
        .map(|invariant| invariant.number)
        .collect();
    assert_eq!(
        numbers,
        (1..=INVARIANTS.len()).collect::<Vec<_>>(),
        "the invariant table must be numbered consecutively"
    );
    assert_eq!(
        INVARIANTS.len() + SUITE_INVARIANTS,
        15,
        "§5.2 lists fifteen invariants; the table plus the suite-level one must total fifteen"
    );
    let classes: BTreeSet<Class> = INVARIANTS.iter().map(|invariant| invariant.class).collect();
    for class in [Class::Rust, Class::Cargo, Class::Wokwi, Class::Partitions] {
        assert!(
            classes.contains(&class),
            "no invariant owns the {class:?} artefact class"
        );
    }
}
