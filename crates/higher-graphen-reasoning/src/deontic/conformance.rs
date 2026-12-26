//! Implementation-independent conformance tests for `deontic`.

use super::spec::{
    ActionLiteral, BeliefBase, BeliefItem, BeliefReviser, DeonticChecker, DeonticContext,
    DeonticModality, DeonticNorm, NormConflictKind, RevisionOperation,
};
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::BTreeSet;

fn id(s: &str) -> Id {
    Id::new(s).unwrap_or_else(|_| panic!("valid id {s}"))
}

fn norm(
    nid: &str,
    scope: &str,
    conditions: &[&str],
    modality: DeonticModality,
    target: ActionLiteral,
    entrenchment: u32,
    effective_version: u64,
) -> DeonticNorm {
    DeonticNorm {
        id: id(nid),
        scope: id(scope),
        conditions: conditions.iter().map(|c| id(c)).collect(),
        modality,
        target,
        contrary_to_duty_triggers: vec![],
        entrenchment,
        effective_version,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    }
}

fn base_ctx() -> DeonticContext {
    DeonticContext {
        space_id: Some(id("space/d")),
        active_conditions: BTreeSet::new(),
        violated_norm_ids: BTreeSet::new(),
        supersedes_lower_versions: false,
    }
}

fn simple_norm(
    nid: &str,
    scope: &str,
    modality: DeonticModality,
    action: &str,
    negated: bool,
) -> DeonticNorm {
    let target = if negated {
        ActionLiteral::neg(id(action))
    } else {
        ActionLiteral::pos(id(action))
    };
    norm(nid, scope, &[], modality, target, 1, 1)
}

/// Verifies `O(a) ∧ F(a)` and `P(a) ∧ F(a)` emit conflicts while `P(a) ∧ P(¬a)` is consistent.
pub fn contract_deontic_modal_conflicts<C: DeonticChecker>(checker: &C) {
    let ctx = base_ctx();
    let (obl, perm, forb) = (
        DeonticModality::Obligation,
        DeonticModality::Permission,
        DeonticModality::Prohibition,
    );
    let perm_both = vec![
        simple_norm("p1", "user", perm, "cancel", false),
        simple_norm("p2", "user", perm, "cancel", true),
    ];
    let rep_ok = checker.check(&perm_both, &ctx).expect("check ok");
    assert!(rep_ok.conflicts.is_empty() && rep_ok.obstructions.is_empty());

    let obl_forb = vec![
        simple_norm("o1", "service", obl, "refund", false),
        simple_norm("f1", "service", forb, "refund", false),
    ];
    let rep_of = checker.check(&obl_forb, &ctx).expect("check ok");
    assert_eq!(rep_of.conflicts.len(), 1);
    assert_eq!(
        rep_of.conflicts[0].kind,
        NormConflictKind::ObligationProhibition
    );
    assert!(rep_of
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));

    let perm_forb = vec![
        simple_norm("p1", "service", perm, "refund", false),
        simple_norm("f1", "service", forb, "refund", false),
    ];
    let rep_pf = checker.check(&perm_forb, &ctx).expect("check ok");
    assert_eq!(rep_pf.conflicts.len(), 1);
    assert_eq!(
        rep_pf.conflicts[0].kind,
        NormConflictKind::PermissionProhibition
    );
}

/// Verifies explicit version supersession resolves conflicts while disabled keeps obstructions.
pub fn contract_version_supersession<C: DeonticChecker>(checker: &C) {
    let norms = vec![
        norm(
            "old",
            "service",
            &[],
            DeonticModality::Prohibition,
            ActionLiteral::pos(id("refund")),
            1,
            1,
        ),
        norm(
            "new",
            "service",
            &[],
            DeonticModality::Obligation,
            ActionLiteral::pos(id("refund")),
            1,
            2,
        ),
    ];
    let strict_ctx = DeonticContext {
        space_id: Some(id("space/d")),
        active_conditions: BTreeSet::new(),
        violated_norm_ids: BTreeSet::new(),
        supersedes_lower_versions: false,
    };
    let rep_strict = checker.check(&norms, &strict_ctx).expect("check ok");
    assert_eq!(rep_strict.conflicts.len(), 1);
    assert!(rep_strict.superseded_norm_ids.is_empty());

    let rev_ctx = DeonticContext {
        supersedes_lower_versions: true,
        ..strict_ctx
    };
    let rep_rev = checker.check(&norms, &rev_ctx).expect("check ok");
    assert!(rep_rev.conflicts.is_empty());
    assert_eq!(rep_rev.superseded_norm_ids, BTreeSet::from([id("old")]));
}

/// Verifies AGM Expansion (Inclusion), Contraction (minimal), and Revision (Success & Vacuity).
pub fn contract_agm_revision_postulates<R: BeliefReviser>(reviser: &R) {
    let b1 = BeliefItem {
        id: id("b1"),
        proposition: id("refund_7d"),
        negated: false,
        entrenchment: 1,
        version: 1,
        source: None,
    };
    let b_other = BeliefItem {
        id: id("b_other"),
        proposition: id("free_shipping"),
        negated: false,
        entrenchment: 1,
        version: 1,
        source: None,
    };
    let base = BeliefBase {
        space_id: Some(id("space/agm")),
        items: vec![b1, b_other],
    };

    // Expand with unrelated item satisfies Inclusion.
    let exp = reviser
        .apply(
            &base,
            &RevisionOperation::Expand(BeliefItem {
                id: id("b_extra"),
                proposition: id("express"),
                negated: false,
                entrenchment: 1,
                version: 2,
                source: None,
            }),
            false,
        )
        .expect("expand ok");
    assert!(base.item_ids().is_subset(&exp.resulting_base.item_ids()));
    assert!(exp.unresolved_obstructions.is_empty());

    // Revise with newer contradicting item retracts lower-version opposite, keeps unrelated item.
    let rev = reviser
        .apply(
            &base,
            &RevisionOperation::Revise(BeliefItem {
                id: id("b2"),
                proposition: id("refund_7d"),
                negated: true,
                entrenchment: 1,
                version: 2,
                source: None,
            }),
            true,
        )
        .expect("revise ok");
    assert!(rev.resulting_base.contains_literal(&id("refund_7d"), true));
    assert!(!rev.resulting_base.contains_literal(&id("refund_7d"), false));
    assert!(rev
        .resulting_base
        .contains_literal(&id("free_shipping"), false));
    assert_eq!(rev.superseded_ids, BTreeSet::from([id("b1")]));

    // Contraction removes only targeted literal.
    let con = reviser
        .apply(
            &base,
            &RevisionOperation::Contract {
                proposition: id("refund_7d"),
                negated: false,
            },
            false,
        )
        .expect("contract ok");
    assert!(!con.resulting_base.contains_literal(&id("refund_7d"), false));
    assert!(con
        .resulting_base
        .contains_literal(&id("free_shipping"), false));
    assert_eq!(con.retracted_ids, BTreeSet::from([id("b1")]));
}
