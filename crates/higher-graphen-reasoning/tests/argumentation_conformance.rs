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

#[test]
fn h3_oscillating_defeasible_theory_marked_ambiguous() {
    use higher_graphen_reasoning::argumentation::{
        evaluate_defeasible_theory, DefeasibleRule, DefeasibleTheory, Literal, ProofTag,
        RuleStrength, Superiority,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let theory = DefeasibleTheory {
        space_id: Some(id("space/def")),
        facts: vec![],
        rules: vec![
            DefeasibleRule {
                id: id("r1"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![],
                consequent: Literal::pos(id("p")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            DefeasibleRule {
                id: id("r2"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("p"))],
                consequent: Literal::neg(id("p")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        superiorities: vec![Superiority {
            superior: id("r2"),
            inferior: id("r1"),
        }],
    };
    let rep = evaluate_defeasible_theory(&theory, &ArgumentationOptions::default()).expect("ok");
    assert_eq!(rep.atom_tags.get(&id("p")), Some(&ProofTag::Ambiguous));
    assert!(rep.ambiguous_atoms.contains(&id("p")));
    assert!(!rep.obstructions.is_empty());
}

#[test]
fn h4_strict_rule_derives_from_defeasible_premise() {
    use higher_graphen_reasoning::argumentation::{
        evaluate_defeasible_theory, DefeasibleRule, DefeasibleTheory, Literal, ProofTag,
        RuleStrength,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let theory = DefeasibleTheory {
        space_id: Some(id("space/def")),
        facts: vec![],
        rules: vec![
            DefeasibleRule {
                id: id("r1"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![],
                consequent: Literal::pos(id("p")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            DefeasibleRule {
                id: id("r2"),
                strength: RuleStrength::Strict,
                antecedents: vec![Literal::pos(id("p"))],
                consequent: Literal::pos(id("q")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        superiorities: vec![],
    };
    let rep = evaluate_defeasible_theory(&theory, &ArgumentationOptions::default()).expect("ok");
    assert_eq!(
        rep.atom_tags.get(&id("p")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert_eq!(
        rep.atom_tags.get(&id("q")),
        Some(&ProofTag::DefeasiblyProvable)
    );
}

#[test]
fn h5_truncated_preferred_falls_back_to_grounded_and_avoids_false_stable_obs() {
    use higher_graphen_reasoning::argumentation::AcceptanceStatus;
    let id = |s: &str| Id::new(s).expect("id");
    let fw = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![
            Argument {
                id: id("a"),
                label: None,
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            Argument {
                id: id("b"),
                label: None,
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        attacks: vec![
            Attack {
                attacker: id("a"),
                target: id("b"),
            },
            Attack {
                attacker: id("b"),
                target: id("a"),
            },
        ],
        preferences: vec![],
    };
    let opts = ArgumentationOptions {
        max_extensions: 1,
        max_arguments_for_preferred: 10,
    };
    let rep = DefaultArgumentationSolver.analyze(&fw, &opts).expect("ok");
    assert!(rep.truncated);
    assert_eq!(
        rep.acceptance.get(&id("a")),
        Some(&AcceptanceStatus::Rejected)
    );
    assert_eq!(
        rep.acceptance.get(&id("b")),
        Some(&AcceptanceStatus::Rejected)
    );
    assert!(!rep
        .obstructions
        .iter()
        .any(|o| o.id.as_str() == "obs/arg/no-stable-extension"));

    let single = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![Argument {
            id: id("x"),
            label: None,
            review_status: ReviewStatus::Unreviewed,
            source: None,
        }],
        attacks: vec![],
        preferences: vec![],
    };
    let rep0 = DefaultArgumentationSolver
        .analyze(
            &single,
            &ArgumentationOptions {
                max_extensions: 0,
                max_arguments_for_preferred: 10,
            },
        )
        .expect("ok");
    assert!(rep0.truncated);
    assert!(!rep0
        .obstructions
        .iter()
        .any(|o| o.id.as_str() == "obs/arg/no-stable-extension"));
}
