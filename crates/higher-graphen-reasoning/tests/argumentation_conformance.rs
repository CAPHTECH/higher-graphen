//! Persistent conformance test runner for `higher_graphen_reasoning::argumentation`.

use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_reasoning::argumentation::{
    conformance, Argument, ArgumentationFramework, ArgumentationOptions, ArgumentationSolver,
    Attack, DefaultArgumentationSolver, DefaultDefeasibleEvaluator, DefeasibleComparisonInput,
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

#[test]
fn r2_h3_oscillation_ambiguity_invariant_to_unrelated_rule() {
    use higher_graphen_reasoning::argumentation::{
        evaluate_defeasible_theory, DefeasibleRule, DefeasibleTheory, Literal, RuleStrength,
    };
    use std::collections::BTreeSet;
    let id = |s: &str| Id::new(s).expect("id");
    let rule = |rid: &str, ant: Vec<Literal>, cons: Literal| DefeasibleRule {
        id: id(rid),
        strength: RuleStrength::Defeasible,
        antecedents: ant,
        consequent: cons,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    };
    let mut rules = vec![
        rule("r1", vec![], Literal::pos(id("p"))),
        rule("r2", vec![Literal::pos(id("p"))], Literal::neg(id("p"))),
        rule("r3", vec![Literal::pos(id("p"))], Literal::pos(id("q"))),
        rule("r4", vec![Literal::pos(id("p"))], Literal::neg(id("q"))),
    ];
    let rep_a = evaluate_defeasible_theory(
        &DefeasibleTheory {
            space_id: Some(id("space/def")),
            facts: vec![],
            rules: rules.clone(),
            superiorities: vec![],
        },
        &ArgumentationOptions::default(),
    )
    .expect("ok");
    rules.push(rule("r_ind", vec![], Literal::pos(id("r"))));
    let rep_b = evaluate_defeasible_theory(
        &DefeasibleTheory {
            space_id: Some(id("space/def")),
            facts: vec![],
            rules,
            superiorities: vec![],
        },
        &ArgumentationOptions::default(),
    )
    .expect("ok");
    let expected = BTreeSet::from([id("p"), id("q")]);
    assert_eq!(rep_a.ambiguous_atoms, expected);
    assert_eq!(rep_b.ambiguous_atoms, expected);
}

#[test]
fn r2_h4_undefeated_defeater_blocks_opposite_without_establishing_complement() {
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
                strength: RuleStrength::Defeater,
                antecedents: vec![],
                consequent: Literal::neg(id("p")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        superiorities: vec![],
    };
    let rep = evaluate_defeasible_theory(&theory, &ArgumentationOptions::default()).expect("ok");
    assert!(!rep.provable_positive.contains(&id("p")));
    assert!(!rep.provable_negative.contains(&id("p")));
    assert!(rep.ambiguous_atoms.contains(&id("p")));
    assert_eq!(rep.atom_tags.get(&id("p")), Some(&ProofTag::Ambiguous));
}

#[test]
fn defeasible_compare_agreement() {
    conformance::contract_defeasible_compare_agreement(&DefaultDefeasibleEvaluator);
}

#[test]
fn defeasible_compare_divergence() {
    conformance::contract_defeasible_compare_divergence(&DefaultDefeasibleEvaluator);
}

#[test]
fn defeasible_compare_validation() {
    conformance::contract_defeasible_compare_validation(&DefaultDefeasibleEvaluator);
}

#[test]
fn defeasible_comparison_input_serde_contract() {
    let minimal = r#"{
        "facts": [],
        "left_theory": { "rules": [], "superiorities": [] },
        "right_theory": { "rules": [], "superiorities": [] }
    }"#;
    let parsed: DefeasibleComparisonInput =
        serde_json::from_str(minimal).expect("optional space_id allowed");
    assert_eq!(parsed.space_id, None);
    assert!(serde_json::to_string(&parsed)
        .expect("serialize")
        .contains("left_theory"));

    let with_space = r#"{
        "space_id": "space/compare",
        "facts": [],
        "left_theory": {},
        "right_theory": {}
    }"#;
    let parsed_space: DefeasibleComparisonInput =
        serde_json::from_str(with_space).expect("space_id and defaults allowed");
    assert_eq!(
        parsed_space.space_id,
        Some(Id::new("space/compare").expect("id"))
    );

    let unknown_field = r#"{
        "facts": [],
        "left_theory": {},
        "right_theory": {},
        "unexpected": true
    }"#;
    assert!(serde_json::from_str::<DefeasibleComparisonInput>(unknown_field).is_err());
}
