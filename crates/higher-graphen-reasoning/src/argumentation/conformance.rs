//! Implementation-independent conformance tests for `argumentation`.

use super::spec::{
    AcceptanceStatus, Argument, ArgumentationFramework, ArgumentationOptions, ArgumentationSolver,
    Attack, DefeasibleEvaluator, DefeasibleRule, DefeasibleTheory, Literal, Preference, ProofTag,
    RuleStrength, Superiority,
};
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).unwrap_or_else(|_| panic!("valid id {s}"))
}

fn arg(s: &str) -> Argument {
    Argument {
        id: id(s),
        label: None,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    }
}

fn atk(a: &str, b: &str) -> Attack {
    Attack {
        attacker: id(a),
        target: id(b),
    }
}

/// Tuple returned by [`oracle_extensions`].
pub type OracleExtensions = (
    Vec<BTreeSet<Id>>,
    Vec<BTreeSet<Id>>,
    Vec<BTreeSet<Id>>,
    Vec<BTreeSet<Id>>,
    BTreeSet<Id>,
);

/// Brute-force oracle verifying conflict-free, admissible, complete, preferred, stable sets.
pub fn oracle_extensions(arg_ids: &[Id], defeats: &BTreeMap<Id, BTreeSet<Id>>) -> OracleExtensions {
    let n = arg_ids.len();
    let mut admissible = Vec::new();
    let mut complete = Vec::new();
    let mut stable = Vec::new();
    for mask in 0..(1usize << n) {
        let s: BTreeSet<Id> = arg_ids
            .iter()
            .enumerate()
            .filter(|(i, _)| (mask & (1usize << i)) != 0)
            .map(|(_, a)| a.clone())
            .collect();
        if !is_conflict_free(&s, defeats) {
            continue;
        }
        let defended = defended_by(&s, arg_ids, defeats);
        if s.is_subset(&defended) {
            admissible.push(s.clone());
            if s == defended {
                complete.push(s.clone());
            }
        }
        if attacks_all_outside(&s, arg_ids, defeats) {
            stable.push(s);
        }
    }
    let preferred: Vec<BTreeSet<Id>> = admissible
        .iter()
        .filter(|s| {
            !admissible
                .iter()
                .any(|t| t.len() > s.len() && s.is_subset(t))
        })
        .cloned()
        .collect();
    let grounded = complete
        .iter()
        .min_by_key(|s| s.len())
        .cloned()
        .unwrap_or_default();
    admissible.sort();
    complete.sort();
    stable.sort();
    let mut pref_sorted = preferred;
    pref_sorted.sort();
    (admissible, complete, pref_sorted, stable, grounded)
}

fn is_conflict_free(s: &BTreeSet<Id>, defeats: &BTreeMap<Id, BTreeSet<Id>>) -> bool {
    s.iter()
        .all(|a| defeats.get(a).map_or(true, |ts| ts.is_disjoint(s)))
}

fn defended_by(
    s: &BTreeSet<Id>,
    arg_ids: &[Id],
    defeats: &BTreeMap<Id, BTreeSet<Id>>,
) -> BTreeSet<Id> {
    arg_ids
        .iter()
        .filter(|x| {
            arg_ids
                .iter()
                .filter(|b| defeats.get(*b).is_some_and(|ts| ts.contains(*x)))
                .all(|b| {
                    s.iter()
                        .any(|a| defeats.get(a).is_some_and(|ts| ts.contains(b)))
                })
        })
        .cloned()
        .collect()
}

fn attacks_all_outside(
    s: &BTreeSet<Id>,
    arg_ids: &[Id],
    defeats: &BTreeMap<Id, BTreeSet<Id>>,
) -> bool {
    arg_ids.iter().filter(|x| !s.contains(*x)).all(|x| {
        s.iter()
            .any(|a| defeats.get(a).is_some_and(|ts| ts.contains(x)))
    })
}

/// Verifies empty framework handling.
pub fn contract_empty_framework<S: ArgumentationSolver>(solver: &S) {
    let fw = ArgumentationFramework::default();
    let rep = solver
        .analyze(&fw, &ArgumentationOptions::default())
        .expect("empty framework valid");
    assert!(rep.grounded_extension.is_empty());
    assert_eq!(rep.preferred_extensions, vec![BTreeSet::new()]);
    assert_eq!(rep.stable_extensions, vec![BTreeSet::new()]);
    assert!(!rep.truncated);
    assert!(rep.obstructions.is_empty());
}

/// Verifies symmetric 2-cycle (`a <-> b`) matches Dung oracle and emits an obstruction.
pub fn contract_symmetric_cycle_emits_obstruction<S: ArgumentationSolver>(solver: &S) {
    let fw = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![arg("a"), arg("b")],
        attacks: vec![atk("a", "b"), atk("b", "a")],
        preferences: vec![],
    };
    let rep = solver
        .analyze(&fw, &ArgumentationOptions::default())
        .expect("valid framework");
    assert!(rep.grounded_extension.is_empty());
    assert_eq!(rep.preferred_extensions.len(), 2);
    assert_eq!(rep.stable_extensions.len(), 2);
    assert_eq!(
        rep.acceptance.get(&id("a")),
        Some(&AcceptanceStatus::CredulouslyAccepted)
    );
    assert_eq!(
        rep.acceptance.get(&id("b")),
        Some(&AcceptanceStatus::CredulouslyAccepted)
    );
    assert!(!rep.obstructions.is_empty());
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}

/// Verifies preference filtering (`a > b` cancels attack `b -> a`).
pub fn contract_preference_breaks_symmetry<S: ArgumentationSolver>(solver: &S) {
    let fw = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![arg("a"), arg("b")],
        attacks: vec![atk("a", "b"), atk("b", "a")],
        preferences: vec![Preference {
            preferred: id("a"),
            less_preferred: id("b"),
        }],
    };
    let rep = solver
        .analyze(&fw, &ArgumentationOptions::default())
        .expect("valid framework");
    assert_eq!(rep.grounded_extension, BTreeSet::from([id("a")]));
    assert_eq!(rep.preferred_extensions, vec![BTreeSet::from([id("a")])]);
    assert_eq!(
        rep.acceptance.get(&id("a")),
        Some(&AcceptanceStatus::SkepticallyAccepted)
    );
    assert_eq!(
        rep.acceptance.get(&id("b")),
        Some(&AcceptanceStatus::Rejected)
    );
    assert!(rep.obstructions.is_empty());
}

/// Verifies odd 3-cycle has no stable extension and emits an obstruction.
pub fn contract_odd_cycle_has_no_stable_extension<S: ArgumentationSolver>(solver: &S) {
    let fw = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![arg("a"), arg("b"), arg("c")],
        attacks: vec![atk("a", "b"), atk("b", "c"), atk("c", "a")],
        preferences: vec![],
    };
    let rep = solver
        .analyze(&fw, &ArgumentationOptions::default())
        .expect("valid framework");
    assert!(rep.grounded_extension.is_empty());
    assert!(rep.stable_extensions.is_empty());
    assert_eq!(rep.preferred_extensions, vec![BTreeSet::new()]);
    assert!(!rep.obstructions.is_empty());
}

/// Verifies validation rejects unknown targets and contradictory preferences.
pub fn contract_validation_errors<S: ArgumentationSolver>(solver: &S) {
    let unknown = ArgumentationFramework {
        space_id: None,
        arguments: vec![arg("a")],
        attacks: vec![atk("a", "missing")],
        preferences: vec![],
    };
    assert!(solver
        .analyze(&unknown, &ArgumentationOptions::default())
        .is_err());

    let cyclic_pref = ArgumentationFramework {
        space_id: None,
        arguments: vec![arg("a"), arg("b")],
        attacks: vec![],
        preferences: vec![
            Preference {
                preferred: id("a"),
                less_preferred: id("b"),
            },
            Preference {
                preferred: id("b"),
                less_preferred: id("a"),
            },
        ],
    };
    assert!(solver
        .analyze(&cyclic_pref, &ArgumentationOptions::default())
        .is_err());
}

/// Verifies truncation bound emits `truncated = true` while keeping exact grounded extension.
pub fn contract_truncation_preserves_grounded<S: ArgumentationSolver>(solver: &S) {
    let fw = ArgumentationFramework {
        space_id: Some(id("space/arg")),
        arguments: vec![arg("a"), arg("b"), arg("c")],
        attacks: vec![atk("a", "b")],
        preferences: vec![],
    };
    let opts = ArgumentationOptions {
        max_extensions: 10,
        max_arguments_for_preferred: 2,
    };
    let rep = solver.analyze(&fw, &opts).expect("valid bounded");
    assert!(rep.truncated);
    assert_eq!(rep.grounded_extension, BTreeSet::from([id("a"), id("c")]));
    assert!(!rep.obstructions.is_empty());
}

/// Verifies rule -> exception -> counter-exception chain resolves cleanly without obstructions.
pub fn contract_defeasible_exception_chain<E: DefeasibleEvaluator>(eval: &E) {
    let theory = DefeasibleTheory {
        space_id: Some(id("space/def")),
        facts: vec![
            Literal::pos(id("within_7d")),
            Literal::pos(id("opened")),
            Literal::pos(id("defective")),
        ],
        rules: vec![
            DefeasibleRule {
                id: id("r_base"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("within_7d"))],
                consequent: Literal::pos(id("refund")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            DefeasibleRule {
                id: id("r_opened"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("opened"))],
                consequent: Literal::neg(id("refund")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            DefeasibleRule {
                id: id("r_defective"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("defective"))],
                consequent: Literal::pos(id("refund")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        superiorities: vec![
            Superiority {
                superior: id("r_opened"),
                inferior: id("r_base"),
            },
            Superiority {
                superior: id("r_defective"),
                inferior: id("r_opened"),
            },
        ],
    };
    let rep = eval
        .evaluate(&theory, &ArgumentationOptions::default())
        .expect("valid theory");
    assert_eq!(
        rep.atom_tags.get(&id("refund")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert!(rep.provable_positive.contains(&id("refund")));
    assert!(rep.ambiguous_atoms.is_empty());
    assert!(rep.obstructions.is_empty());
    assert!(rep.overridden_rules.contains(&id("r_opened")));
}

/// Verifies unprioritized competing defeasible rules produce `Ambiguous` + `Unreviewed` obstruction.
pub fn contract_defeasible_unprioritized_conflict<E: DefeasibleEvaluator>(eval: &E) {
    let theory = DefeasibleTheory {
        space_id: Some(id("space/def")),
        facts: vec![Literal::pos(id("vip")), Literal::pos(id("expired"))],
        rules: vec![
            DefeasibleRule {
                id: id("r_vip"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("vip"))],
                consequent: Literal::pos(id("refund")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            DefeasibleRule {
                id: id("r_expired"),
                strength: RuleStrength::Defeasible,
                antecedents: vec![Literal::pos(id("expired"))],
                consequent: Literal::neg(id("refund")),
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        superiorities: vec![],
    };
    let rep = eval
        .evaluate(&theory, &ArgumentationOptions::default())
        .expect("valid theory");
    assert_eq!(rep.atom_tags.get(&id("refund")), Some(&ProofTag::Ambiguous));
    assert!(rep.ambiguous_atoms.contains(&id("refund")));
    assert!(!rep.obstructions.is_empty());
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}
