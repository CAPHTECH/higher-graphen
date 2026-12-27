//! Implementation-independent conformance tests for `argumentation`.

use super::spec::{
    AcceptanceStatus, Argument, ArgumentationFramework, ArgumentationOptions, ArgumentationSolver,
    Attack, DefeasibleComparator, DefeasibleComparisonInput, DefeasibleEvaluator, DefeasibleRule,
    DefeasibleTheory, DefeasibleTheoryBranch, DivergentAtom, Literal, Preference, ProofTag,
    RuleStrength, Superiority,
};
use higher_graphen_core::{Id, ReviewStatus, Severity};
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

fn def_rule(
    rid: &str,
    strength: RuleStrength,
    antecedents: Vec<Literal>,
    consequent: Literal,
) -> DefeasibleRule {
    DefeasibleRule {
        id: id(rid),
        strength,
        antecedents,
        consequent,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    }
}

fn pos_rule(rid: &str, ant: &str, cons: &str) -> DefeasibleRule {
    def_rule(
        rid,
        RuleStrength::Defeasible,
        vec![Literal::pos(id(ant))],
        Literal::pos(id(cons)),
    )
}

fn neg_rule(rid: &str, ant: &str, cons: &str) -> DefeasibleRule {
    def_rule(
        rid,
        RuleStrength::Defeasible,
        vec![Literal::pos(id(ant))],
        Literal::neg(id(cons)),
    )
}

fn sup(superior: &str, inferior: &str) -> Superiority {
    Superiority {
        superior: id(superior),
        inferior: id(inferior),
    }
}

fn exception_chain_branch() -> DefeasibleTheoryBranch {
    DefeasibleTheoryBranch {
        rules: vec![
            pos_rule("r_base", "within_7d", "refund"),
            neg_rule("r_opened", "opened", "refund"),
            pos_rule("r_defective", "defective", "refund"),
        ],
        superiorities: vec![sup("r_opened", "r_base"), sup("r_defective", "r_opened")],
    }
}

fn ambiguous_pair_branch(
    pos_id: &str,
    pos_ant: &str,
    neg_id: &str,
    neg_ant: &str,
) -> DefeasibleTheoryBranch {
    DefeasibleTheoryBranch {
        rules: vec![
            pos_rule(pos_id, pos_ant, "refund"),
            neg_rule(neg_id, neg_ant, "refund"),
        ],
        superiorities: vec![],
    }
}

/// Verifies agreeing branches (identical exception chain and matching `Ambiguous` tags)
/// report zero divergences and zero obstructions.
///
/// Oracle: `DefeasibleComparator` postcondition specifies that `divergent_atoms` contains
/// only atoms with `left_tag != right_tag` (so `Ambiguous == Ambiguous` and `None == None`
/// are not divergent) and `obstructions` is empty when `divergent_atoms` is empty.
pub fn contract_defeasible_compare_agreement<C: DefeasibleComparator>(cmp: &C) {
    let branch = exception_chain_branch();
    let identical = DefeasibleComparisonInput {
        space_id: Some(id("space/def")),
        facts: vec![
            Literal::pos(id("within_7d")),
            Literal::pos(id("opened")),
            Literal::pos(id("defective")),
        ],
        left_theory: branch.clone(),
        right_theory: branch,
    };
    let rep = cmp
        .compare(&identical, &ArgumentationOptions::default())
        .expect("valid identical comparison");
    assert_eq!(rep.left_atom_tags, rep.right_atom_tags);
    assert_eq!(
        rep.left_atom_tags.get(&id("refund")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert!(rep.divergent_atoms.is_empty());
    assert!(rep.obstructions.is_empty());

    let both_ambiguous = DefeasibleComparisonInput {
        space_id: Some(id("space/def")),
        facts: vec![
            Literal::pos(id("vip")),
            Literal::pos(id("expired")),
            Literal::pos(id("member")),
            Literal::pos(id("blocked")),
        ],
        left_theory: ambiguous_pair_branch("l_vip", "vip", "l_expired", "expired"),
        right_theory: ambiguous_pair_branch("r_member", "member", "r_blocked", "blocked"),
    };
    let amb_rep = cmp
        .compare(&both_ambiguous, &ArgumentationOptions::default())
        .expect("valid agreeing ambiguous comparison");
    assert_eq!(
        amb_rep.left_atom_tags.get(&id("refund")),
        Some(&ProofTag::Ambiguous)
    );
    assert_eq!(
        amb_rep.right_atom_tags.get(&id("refund")),
        Some(&ProofTag::Ambiguous)
    );
    assert!(amb_rep.divergent_atoms.is_empty());
    assert!(amb_rep.obstructions.is_empty());
}

fn divergent_comparison_fixture() -> DefeasibleComparisonInput {
    DefeasibleComparisonInput {
        space_id: Some(id("space/def")),
        facts: vec![
            Literal::pos(id("within_7d")),
            Literal::pos(id("opened")),
            Literal::pos(id("vip")),
            Literal::pos(id("expired")),
            Literal::pos(id("bonus")),
        ],
        // Deliberately insert rules in reverse atom order (`zeta`, `refund`, `alpha`).
        left_theory: DefeasibleTheoryBranch {
            rules: vec![
                pos_rule("l_zeta", "bonus", "zeta"),
                pos_rule("l_base", "within_7d", "refund"),
                neg_rule("l_opened", "opened", "refund"),
                pos_rule("l_alpha", "bonus", "alpha"),
            ],
            superiorities: vec![sup("l_opened", "l_base")],
        },
        right_theory: DefeasibleTheoryBranch {
            rules: vec![
                pos_rule("r_zeta_pos", "vip", "zeta"),
                neg_rule("r_zeta_neg", "expired", "zeta"),
                pos_rule("r_base", "within_7d", "refund"),
            ],
            superiorities: vec![],
        },
    }
}

/// Verifies divergent atoms are sorted deterministically and mapped to exact obstruction
/// IDs, `ReviewStatus::Unreviewed`, and severity rules (`High` for opposite polarity,
/// `Medium` for decided vs `Ambiguous`/`None`).
///
/// Oracle: `DefeasibleComparator` postconditions on `divergent_atoms` ordering,
/// `obs/defeasible/compare/{idx}` numbering, polarity severity, and unreviewed provenance.
pub fn contract_defeasible_compare_divergence<C: DefeasibleComparator>(cmp: &C) {
    let rep = cmp
        .compare(
            &divergent_comparison_fixture(),
            &ArgumentationOptions::default(),
        )
        .expect("valid divergent comparison");
    let expected = vec![
        DivergentAtom {
            atom: id("alpha"),
            left_tag: Some(ProofTag::DefeasiblyProvable),
            right_tag: None,
        },
        DivergentAtom {
            atom: id("refund"),
            left_tag: Some(ProofTag::DefeasiblyRefuted),
            right_tag: Some(ProofTag::DefeasiblyProvable),
        },
        DivergentAtom {
            atom: id("zeta"),
            left_tag: Some(ProofTag::DefeasiblyProvable),
            right_tag: Some(ProofTag::Ambiguous),
        },
    ];
    assert_eq!(rep.divergent_atoms, expected);
    assert_eq!(
        rep.left_atom_tags.get(&id("alpha")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert_eq!(rep.right_atom_tags.get(&id("alpha")), None);
    assert_eq!(
        rep.left_atom_tags.get(&id("refund")),
        Some(&ProofTag::DefeasiblyRefuted)
    );
    assert_eq!(
        rep.right_atom_tags.get(&id("refund")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert_eq!(rep.obstructions.len(), 3);
    assert_eq!(rep.obstructions[0].id, id("obs/defeasible/compare/0"));
    assert_eq!(rep.obstructions[0].severity, Severity::Medium);
    assert_eq!(rep.obstructions[1].id, id("obs/defeasible/compare/1"));
    assert_eq!(rep.obstructions[1].severity, Severity::High);
    assert_eq!(rep.obstructions[2].id, id("obs/defeasible/compare/2"));
    assert_eq!(rep.obstructions[2].severity, Severity::Medium);
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}

/// Verifies invalid branches (duplicate rule IDs, unknown superiority references, and
/// cyclic superiorities) are rejected whether they occur in `left_theory` or `right_theory`.
///
/// Oracle: `DefeasibleComparator` precondition inherits `DefeasibleEvaluator` validation
/// rules for both branches independently.
pub fn contract_defeasible_compare_validation<C: DefeasibleComparator>(cmp: &C) {
    let valid = DefeasibleTheoryBranch {
        rules: vec![def_rule(
            "r_ok",
            RuleStrength::Defeasible,
            vec![],
            Literal::pos(id("ok")),
        )],
        superiorities: vec![],
    };
    let invalid_cases = [
        DefeasibleTheoryBranch {
            rules: vec![
                def_rule(
                    "r_dup",
                    RuleStrength::Defeasible,
                    vec![],
                    Literal::pos(id("a")),
                ),
                def_rule(
                    "r_dup",
                    RuleStrength::Defeasible,
                    vec![],
                    Literal::pos(id("b")),
                ),
            ],
            superiorities: vec![],
        },
        DefeasibleTheoryBranch {
            rules: vec![def_rule(
                "r_ok",
                RuleStrength::Defeasible,
                vec![],
                Literal::pos(id("a")),
            )],
            superiorities: vec![sup("r_missing", "r_ok")],
        },
        DefeasibleTheoryBranch {
            rules: vec![
                def_rule(
                    "r1",
                    RuleStrength::Defeasible,
                    vec![],
                    Literal::pos(id("a")),
                ),
                def_rule(
                    "r2",
                    RuleStrength::Defeasible,
                    vec![],
                    Literal::neg(id("a")),
                ),
            ],
            superiorities: vec![sup("r1", "r2"), sup("r2", "r1")],
        },
    ];
    let opts = ArgumentationOptions::default();
    for bad in invalid_cases {
        let bad_left = DefeasibleComparisonInput {
            space_id: Some(id("space/def")),
            facts: vec![],
            left_theory: bad.clone(),
            right_theory: valid.clone(),
        };
        assert!(cmp.compare(&bad_left, &opts).is_err());

        let bad_right = DefeasibleComparisonInput {
            space_id: Some(id("space/def")),
            facts: vec![],
            left_theory: valid.clone(),
            right_theory: bad,
        };
        assert!(cmp.compare(&bad_right, &opts).is_err());
    }
}
