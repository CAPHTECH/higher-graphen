//! Persistent conformance test runner for `higher_graphen_reasoning::argumentation`.

use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_reasoning::argumentation::{
    conformance, Argument, ArgumentationFramework, ArgumentationOptions, ArgumentationSolver,
    Attack, DefaultArgumentationSolver, DefaultDefeasibleEvaluator,
};
use proptest::prelude::*;

#[test]
fn empty_framework() {
    conformance::contract_empty_framework(&DefaultArgumentationSolver);
}

#[test]
fn symmetric_cycle_emits_obstruction() {
    conformance::contract_symmetric_cycle_emits_obstruction(&DefaultArgumentationSolver);
}

#[test]
fn preference_breaks_symmetry() {
    conformance::contract_preference_breaks_symmetry(&DefaultArgumentationSolver);
}

#[test]
fn odd_cycle_has_no_stable_extension() {
    conformance::contract_odd_cycle_has_no_stable_extension(&DefaultArgumentationSolver);
}

#[test]
fn validation_errors() {
    conformance::contract_validation_errors(&DefaultArgumentationSolver);
}

#[test]
fn truncation_preserves_grounded() {
    conformance::contract_truncation_preserves_grounded(&DefaultArgumentationSolver);
}

#[test]
fn defeasible_exception_chain() {
    conformance::contract_defeasible_exception_chain(&DefaultDefeasibleEvaluator);
}

#[test]
fn defeasible_unprioritized_conflict() {
    conformance::contract_defeasible_unprioritized_conflict(&DefaultDefeasibleEvaluator);
}

proptest! {
    #[test]
    fn random_small_af_matches_brute_force_oracle(
        n in 1usize..=6,
        edges in prop::collection::vec((0usize..6, 0usize..6), 0..14),
    ) {
        let ids: Vec<Id> = (0..n).map(|i| Id::new(format!("a{i}")).expect("id")).collect();
        let arguments: Vec<Argument> = ids.iter().map(|id| Argument {
            id: id.clone(),
            label: None,
            review_status: ReviewStatus::Unreviewed,
            source: None,
        }).collect();
        let attacks: Vec<Attack> = edges.into_iter()
            .filter(|(u, v)| *u < n && *v < n)
            .map(|(u, v)| Attack { attacker: ids[u].clone(), target: ids[v].clone() })
            .collect();
        let fw = ArgumentationFramework {
            space_id: Some(Id::new("space/prop").expect("id")),
            arguments,
            attacks,
            preferences: vec![],
        };
        let rep = DefaultArgumentationSolver
            .analyze(&fw, &ArgumentationOptions::default())
            .expect("valid framework");
        let (adm, cmp, pref, stb, grd) = conformance::oracle_extensions(&ids, &rep.defeats);
        prop_assert_eq!(rep.grounded_extension, grd);
        prop_assert_eq!(rep.admissible_extensions, adm);
        prop_assert_eq!(rep.complete_extensions, cmp);
        prop_assert_eq!(rep.preferred_extensions, pref);
        prop_assert_eq!(rep.stable_extensions, stb);
    }
}
