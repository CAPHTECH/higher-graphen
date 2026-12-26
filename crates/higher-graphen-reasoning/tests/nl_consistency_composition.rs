//! Phase C cross-module composition test combining all five NL consistency primitives
//! (Issues #18-#22): ontology, argumentation, constraint, sat, and deontic.

use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_reasoning::argumentation::{
    evaluate_defeasible_theory, ArgumentationOptions, DefeasibleRule, DefeasibleTheory, Literal,
    ProofTag, RuleStrength, Superiority,
};
use higher_graphen_reasoning::constraint::{
    check_allen_network, solve_difference_constraints, AllenBase, AllenEdge, AllenNetwork,
    AllenRelationSet, DifferenceConstraint, DifferenceSystem,
};
use higher_graphen_reasoning::deontic::{
    check_deontic_norms, revise_belief_base, ActionLiteral, BeliefBase, BeliefItem, DeonticContext,
    DeonticModality, DeonticNorm, NormConflictKind, RevisionOperation,
};
use higher_graphen_reasoning::ontology::{
    classify_el_ontology, ABoxAssertion, ElOntology, OntologyOptions, TBoxAxiom, TBoxAxiomKind,
};
use higher_graphen_reasoning::sat::{
    enumerate_mcs, extract_mus, CnfClause, CnfFormula, SatLiteral, SatOptions,
};
use std::collections::BTreeSet;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn check_ontology_stage() {
    let ont = ElOntology {
        space_id: Some(id("space/refund_spec")),
        tbox: vec![
            TBoxAxiom {
                id: id("t_prem_paid"),
                kind: TBoxAxiomKind::SubClassOf {
                    sub: id("PremiumMember"),
                    sup: id("PaidMember"),
                },
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            TBoxAxiom {
                id: id("t_disj"),
                kind: TBoxAxiomKind::Disjoint {
                    left: id("FreeMember"),
                    right: id("PaidMember"),
                },
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        abox: vec![
            ABoxAssertion::ConceptAssertion {
                id: id("a_alice_prem"),
                individual: id("alice"),
                concept: id("PremiumMember"),
                source: None,
            },
            ABoxAssertion::ConceptAssertion {
                id: id("a_alice_free"),
                individual: id("alice"),
                concept: id("FreeMember"),
                source: None,
            },
        ],
    };
    let rep = classify_el_ontology(&ont, &OntologyOptions::default()).expect("ontology ok");
    assert_eq!(rep.abox_inconsistencies.len(), 1);
    assert_eq!(
        rep.abox_inconsistencies[0]
            .justification
            .as_ref()
            .expect("minimal justification")
            .axiom_ids,
        BTreeSet::from([
            id("t_prem_paid"),
            id("t_disj"),
            id("a_alice_prem"),
            id("a_alice_free")
        ])
    );
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}

fn check_argumentation_stage() {
    let theory = DefeasibleTheory {
        space_id: Some(id("space/refund_spec")),
        facts: vec![
            Literal::pos(id("within_7d")),
            Literal::pos(id("opened")),
            Literal::pos(id("defective")),
        ],
        rules: vec![
            DefeasibleRule {
                id: id("r_default"),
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
                inferior: id("r_default"),
            },
            Superiority {
                superior: id("r_defective"),
                inferior: id("r_opened"),
            },
        ],
    };
    let rep =
        evaluate_defeasible_theory(&theory, &ArgumentationOptions::default()).expect("arg ok");
    assert_eq!(
        rep.atom_tags.get(&id("refund")),
        Some(&ProofTag::DefeasiblyProvable)
    );
    assert!(rep.obstructions.is_empty());
}

fn check_constraint_stage() {
    let sys = DifferenceSystem {
        space_id: Some(id("space/refund_spec")),
        constraints: vec![
            DifferenceConstraint {
                id: id("c_sla_7d"),
                lhs: id("refund_done"),
                rhs: id("request"),
                upper_bound: 7,
                source: None,
            },
            DifferenceConstraint {
                id: id("c_min_approve_10d"),
                lhs: id("request"),
                rhs: id("refund_done"),
                upper_bound: -10,
                source: None,
            },
        ],
    };
    let diff = solve_difference_constraints(&sys).expect("diff ok");
    assert!(!diff.satisfiable);
    assert!(diff.negative_cycle.is_some());

    let net = AllenNetwork {
        space_id: Some(id("space/refund_spec")),
        intervals: vec![id("purchase"), id("review"), id("payout")],
        edges: vec![
            AllenEdge {
                id: id("e1"),
                from: id("purchase"),
                to: id("review"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
            AllenEdge {
                id: id("e2"),
                from: id("review"),
                to: id("payout"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
        ],
    };
    let allen = check_allen_network(&net).expect("allen ok");
    assert!(allen.path_consistent);
}

fn check_sat_stage() {
    let formula = CnfFormula {
        space_id: Some(id("space/refund_spec")),
        clauses: vec![
            CnfClause {
                id: id("c_req_refund"),
                literals: vec![SatLiteral::pos(id("refund"))],
                hard: true,
                source: None,
            },
            CnfClause {
                id: id("c_ban_refund"),
                literals: vec![SatLiteral::neg(id("refund"))],
                hard: false,
                source: None,
            },
            CnfClause {
                id: id("c_notify"),
                literals: vec![SatLiteral::pos(id("email"))],
                hard: false,
                source: None,
            },
        ],
    };
    let mus = extract_mus(&formula, &SatOptions::default())
        .expect("mus ok")
        .expect("must conflict");
    assert_eq!(
        mus.clause_ids,
        BTreeSet::from([id("c_req_refund"), id("c_ban_refund")])
    );
    let mcs = enumerate_mcs(&formula, &SatOptions::default()).expect("mcs ok");
    assert_eq!(mcs.candidates.len(), 1);
    assert_eq!(
        mcs.candidates[0].relax_clause_ids,
        BTreeSet::from([id("c_ban_refund")])
    );
    assert_eq!(mcs.candidates[0].review_status, ReviewStatus::Unreviewed);
}

fn check_deontic_stage() {
    let norms = vec![
        DeonticNorm {
            id: id("n_v1_forb"),
            scope: id("billing"),
            conditions: BTreeSet::new(),
            modality: DeonticModality::Prohibition,
            target: ActionLiteral::pos(id("refund")),
            contrary_to_duty_triggers: vec![],
            entrenchment: 1,
            effective_version: 1,
            review_status: ReviewStatus::Unreviewed,
            source: None,
        },
        DeonticNorm {
            id: id("n_v2_obl"),
            scope: id("billing"),
            conditions: BTreeSet::new(),
            modality: DeonticModality::Obligation,
            target: ActionLiteral::pos(id("refund")),
            contrary_to_duty_triggers: vec![],
            entrenchment: 1,
            effective_version: 2,
            review_status: ReviewStatus::Unreviewed,
            source: None,
        },
    ];
    let strict = DeonticContext {
        space_id: Some(id("space/refund_spec")),
        supersedes_lower_versions: false,
        ..DeonticContext::default()
    };
    let r_strict = check_deontic_norms(&norms, &strict).expect("deontic ok");
    assert_eq!(r_strict.conflicts.len(), 1);
    assert_eq!(
        r_strict.conflicts[0].kind,
        NormConflictKind::ObligationProhibition
    );

    let rev_ctx = DeonticContext {
        supersedes_lower_versions: true,
        ..strict
    };
    let r_rev = check_deontic_norms(&norms, &rev_ctx).expect("deontic ok");
    assert!(r_rev.conflicts.is_empty());
    assert_eq!(r_rev.superseded_norm_ids, BTreeSet::from([id("n_v1_forb")]));

    let base = BeliefBase {
        space_id: Some(id("space/refund_spec")),
        items: vec![BeliefItem {
            id: id("b1"),
            proposition: id("refund_allowed"),
            negated: false,
            entrenchment: 1,
            version: 1,
            source: None,
        }],
    };
    let revised = revise_belief_base(
        &base,
        &RevisionOperation::Revise(BeliefItem {
            id: id("b2"),
            proposition: id("refund_allowed"),
            negated: true,
            entrenchment: 1,
            version: 2,
            source: None,
        }),
        true,
    )
    .expect("revision ok");
    assert!(revised
        .resulting_base
        .contains_literal(&id("refund_allowed"), true));
    assert!(revised.unresolved_obstructions.is_empty());
}

#[test]
fn refund_sla_multi_document_consistency_pipeline() {
    check_ontology_stage();
    check_argumentation_stage();
    check_constraint_stage();
    check_sat_stage();
    check_deontic_stage();
}
