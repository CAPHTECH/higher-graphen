//! Implementation-independent conformance tests for `deontic`.

use super::spec::{
    ActionLiteral, BeliefBase, BeliefItem, BeliefReviser, DeonticChecker, DeonticContext,
    DeonticModality, DeonticNorm, DeonticReport, NormConflictKind, NormSupersession,
    RevisionOperation, SupersessionReason,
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
        supersedes_lower_entrenchment: true,
    }
}

fn assert_superseded_invariant(report: &DeonticReport) {
    let reason_keys: BTreeSet<Id> = report.superseded_reasons.keys().cloned().collect();
    assert_eq!(
        reason_keys, report.superseded_norm_ids,
        "superseded_reasons keys must equal superseded_norm_ids"
    );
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
        supersedes_lower_entrenchment: true,
    };
    let rep_strict = checker.check(&norms, &strict_ctx).expect("check ok");
    assert_eq!(rep_strict.conflicts.len(), 1);
    assert!(rep_strict.superseded_norm_ids.is_empty());
    assert_superseded_invariant(&rep_strict);

    let rev_ctx = DeonticContext {
        supersedes_lower_versions: true,
        ..strict_ctx
    };
    let rep_rev = checker.check(&norms, &rev_ctx).expect("check ok");
    assert!(rep_rev.conflicts.is_empty());
    assert_eq!(rep_rev.superseded_norm_ids, BTreeSet::from([id("old")]));
    assert_superseded_invariant(&rep_rev);
    // Oracle: equal entrenchment + supersedes_lower_versions=true => NewerVersion.
    assert_eq!(
        rep_rev.superseded_reasons.get(&id("old")),
        Some(&NormSupersession {
            winner_norm_id: id("new"),
            reason: SupersessionReason::NewerVersion,
        })
    );
}

fn assert_matrix_outcome<C: DeonticChecker>(
    checker: &C,
    norms: &[DeonticNorm],
    ctx: &DeonticContext,
    expected: Option<(&str, &str, SupersessionReason)>,
    case_label: &str,
) {
    let report = checker.check(norms, ctx).expect("check ok");
    assert_superseded_invariant(&report);
    match expected {
        Some((loser, winner, reason)) => {
            assert!(
                report.conflicts.is_empty(),
                "{case_label}: expected no conflicts"
            );
            assert_eq!(
                report.superseded_norm_ids,
                BTreeSet::from([id(loser)]),
                "{case_label}: expected {loser} superseded"
            );
            assert_eq!(
                report.superseded_reasons.get(&id(loser)),
                Some(&NormSupersession {
                    winner_norm_id: id(winner),
                    reason,
                }),
                "{case_label}: unexpected supersession reason"
            );
        }
        None => {
            assert_eq!(
                report.conflicts.len(),
                1,
                "{case_label}: expected conflict to stay active"
            );
            assert!(
                report.superseded_norm_ids.is_empty(),
                "{case_label}: expected no supersession"
            );
            assert!(
                report
                    .obstructions
                    .iter()
                    .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed),
                "{case_label}: obstructions must be Unreviewed"
            );
        }
    }
}

/// Verifies Issue #42 configurable entrenchment supersession and the 4-way policy matrix.
///
/// Oracle: `DeonticChecker` contract requires:
/// - `supersedes_lower_entrenchment == true` resolves `winner.entrenchment > loser.entrenchment`
///   with `SupersessionReason::HigherEntrenchment`.
/// - `supersedes_lower_versions == true` resolves equal-entrenchment strictly newer norms with
///   `SupersessionReason::NewerVersion`.
/// - `supersedes_lower_entrenchment == false` never supersedes cross-entrenchment conflicts,
///   even when `supersedes_lower_versions == true`.
/// - `superseded_reasons.keys()` always equals `superseded_norm_ids`.
pub fn contract_entrenchment_supersession_configurable<C: DeonticChecker>(checker: &C) {
    // Issue #42 minimal repro: n_canon P(a) [v1, e2] vs n_derived F(a) [v1, e1].
    let repro = vec![
        norm(
            "n_canon",
            "policy",
            &[],
            DeonticModality::Permission,
            ActionLiteral::pos(id("publish")),
            2,
            1,
        ),
        norm(
            "n_derived",
            "policy",
            &[],
            DeonticModality::Prohibition,
            ActionLiteral::pos(id("publish")),
            1,
            1,
        ),
    ];
    let ctx_true_false = DeonticContext {
        supersedes_lower_entrenchment: true,
        supersedes_lower_versions: false,
        ..base_ctx()
    };
    assert_matrix_outcome(
        checker,
        &repro,
        &ctx_true_false,
        Some(("n_derived", "n_canon", SupersessionReason::HigherEntrenchment)),
        "issue42 repro (e=true, v=false)",
    );

    let ctx_false_false = DeonticContext {
        supersedes_lower_entrenchment: false,
        supersedes_lower_versions: false,
        ..base_ctx()
    };
    let rep_ff = checker.check(&repro, &ctx_false_false).expect("check ok");
    assert_superseded_invariant(&rep_ff);
    assert_eq!(rep_ff.active_norm_ids, BTreeSet::from([id("n_canon"), id("n_derived")]));
    assert_eq!(rep_ff.conflicts.len(), 1);
    assert_eq!(rep_ff.conflicts[0].kind, NormConflictKind::PermissionProhibition);
    assert!(rep_ff.superseded_norm_ids.is_empty());
    assert!(rep_ff.obstructions.iter().all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));

    // 4-way policy matrix across (same entrenchment, cross lower-auth newer, cross higher-auth newer).
    let same_e = vec![
        norm("n_old", "svc", &[], DeonticModality::Prohibition, ActionLiteral::pos(id("act")), 1, 1),
        norm("n_new", "svc", &[], DeonticModality::Obligation, ActionLiteral::pos(id("act")), 1, 2),
    ];
    let cross_low_newer = vec![
        norm("n_low_v2", "svc", &[], DeonticModality::Prohibition, ActionLiteral::pos(id("act")), 1, 2),
        norm("n_high_v1", "svc", &[], DeonticModality::Permission, ActionLiteral::pos(id("act")), 2, 1),
    ];
    let cross_high_newer = vec![
        norm("n_low_v1", "svc", &[], DeonticModality::Prohibition, ActionLiteral::pos(id("act")), 1, 1),
        norm("n_high_v2", "svc", &[], DeonticModality::Permission, ActionLiteral::pos(id("act")), 2, 2),
    ];

    let ctx_ft = DeonticContext {
        supersedes_lower_entrenchment: false,
        supersedes_lower_versions: true,
        ..base_ctx()
    };
    let ctx_tt = DeonticContext {
        supersedes_lower_entrenchment: true,
        supersedes_lower_versions: true,
        ..base_ctx()
    };

    // (false, true): same entrenchment -> NewerVersion; cross-entrenchment -> conflict!
    assert_matrix_outcome(checker, &same_e, &ctx_ft, Some(("n_old", "n_new", SupersessionReason::NewerVersion)), "same_e (false,true)");
    assert_matrix_outcome(checker, &cross_low_newer, &ctx_ft, None, "cross_low_newer (false,true)");
    assert_matrix_outcome(checker, &cross_high_newer, &ctx_ft, None, "cross_high_newer (false,true)");

    // (false, false): no supersession anywhere.
    assert_matrix_outcome(checker, &same_e, &ctx_false_false, None, "same_e (false,false)");
    assert_matrix_outcome(checker, &cross_low_newer, &ctx_false_false, None, "cross_low_newer (false,false)");
    assert_matrix_outcome(checker, &cross_high_newer, &ctx_false_false, None, "cross_high_newer (false,false)");

    // (true, false): only HigherEntrenchment supersedes.
    assert_matrix_outcome(checker, &same_e, &ctx_true_false, None, "same_e (true,false)");
    assert_matrix_outcome(checker, &cross_low_newer, &ctx_true_false, Some(("n_low_v2", "n_high_v1", SupersessionReason::HigherEntrenchment)), "cross_low_newer (true,false)");
    assert_matrix_outcome(checker, &cross_high_newer, &ctx_true_false, Some(("n_low_v1", "n_high_v2", SupersessionReason::HigherEntrenchment)), "cross_high_newer (true,false)");

    // (true, true): both rules apply; higher entrenchment beats newer version.
    assert_matrix_outcome(checker, &same_e, &ctx_tt, Some(("n_old", "n_new", SupersessionReason::NewerVersion)), "same_e (true,true)");
    assert_matrix_outcome(checker, &cross_low_newer, &ctx_tt, Some(("n_low_v2", "n_high_v1", SupersessionReason::HigherEntrenchment)), "cross_low_newer (true,true)");
    assert_matrix_outcome(checker, &cross_high_newer, &ctx_tt, Some(("n_low_v1", "n_high_v2", SupersessionReason::HigherEntrenchment)), "cross_high_newer (true,true)");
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
