use super::*;
use higher_graphen_core::{Confidence, Id, ReviewStatus};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn wm(key: &str, digest: &str) -> Watermark {
    Watermark::new(key, digest).expect("valid watermark")
}

fn rec(
    eid: &str,
    subject: &str,
    kind: &str,
    verdict: EvidenceVerdict,
    scope: VerificationScope,
    recorded_at: i64,
) -> LedgerEvidenceRecord {
    LedgerEvidenceRecord::unreviewed(
        eid,
        id("space:main"),
        kind,
        id(subject),
        verdict,
        scope,
        Confidence::new(0.9).expect("valid conf"),
        "source.xry",
        recorded_at,
    )
    .expect("valid record")
}

#[test]
fn tier_ordering_and_unreviewed_default_hold() {
    assert!(AssuranceTier::UnboundedProof > AssuranceTier::BoundedCheck);
    assert!(AssuranceTier::BoundedCheck > AssuranceTier::Executed);
    assert!(AssuranceTier::Executed > AssuranceTier::StaticTested);
    assert!(AssuranceTier::StaticTested > AssuranceTier::Unverified);

    let r = rec(
        "ev:1",
        "fn:a",
        "xiryu",
        EvidenceVerdict::Verified,
        VerificationScope::UnboundedProof,
        1,
    );
    assert_eq!(r.review_status, ReviewStatus::Unreviewed);
}

#[test]
fn hashless_records_fail_closed_for_proofs_and_dynamic() {
    let subjects = vec![
        AssuranceSubject {
            cell_id: id("fn:proof"),
            label: "proof".to_owned(),
            static_tested: false,
            scope_ids: vec![],
        },
        AssuranceSubject {
            cell_id: id("fn:cov"),
            label: "cov".to_owned(),
            static_tested: false,
            scope_ids: vec![],
        },
        AssuranceSubject {
            cell_id: id("fn:trace"),
            label: "trace".to_owned(),
            static_tested: false,
            scope_ids: vec![],
        },
    ];
    let records = vec![
        rec(
            "ev:p",
            "fn:proof",
            "xiryu",
            EvidenceVerdict::Verified,
            VerificationScope::UnboundedProof,
            10,
        ),
        rec(
            "ev:c",
            "fn:cov",
            "coverage",
            EvidenceVerdict::Observed,
            VerificationScope::CoverageSnapshot,
            10,
        )
        .with_observation_count(5),
        rec(
            "ev:t",
            "fn:trace",
            "trace",
            EvidenceVerdict::Observed,
            VerificationScope::ExecutionTrace,
            10,
        )
        .with_observation_count(2),
    ];
    let report = evaluate_assurance(
        &subjects,
        &records,
        &BTreeMap::new(),
        &AssuranceEvalConfig::default(),
    );
    assert_eq!(report.counts.unverified, 3);
    assert_eq!(report.counts.stale_proofs, 1);
}

fn cov_rec(eid: &str, subject: &str, kind: &str, ts: i64, hits: u64) -> LedgerEvidenceRecord {
    rec(
        eid,
        subject,
        kind,
        EvidenceVerdict::Observed,
        VerificationScope::CoverageSnapshot,
        ts,
    )
    .with_observation_count(hits)
    .with_watermarks(vec![wm("src/lib.rs", "sha1")])
}

fn bare_subject(cell_id: &str) -> AssuranceSubject {
    AssuranceSubject {
        cell_id: id(cell_id),
        label: cell_id.to_owned(),
        static_tested: false,
        scope_ids: vec![],
    }
}

#[test]
fn coverage_snapshot_tie_break_prefers_latest_then_kind_then_zero() {
    let digests = BTreeMap::from([("src/lib.rs".to_owned(), "sha1".to_owned())]);
    let subjects = vec![
        bare_subject("fn:newer_zero"),
        bare_subject("fn:tie_zero"),
        bare_subject("fn:pref_kind"),
    ];
    let records = vec![
        cov_rec("ev:1", "fn:newer_zero", "lcov", 10, 5),
        cov_rec("ev:2", "fn:newer_zero", "coverage", 20, 0),
        cov_rec("ev:3", "fn:tie_zero", "coverage", 10, 5),
        cov_rec("ev:4", "fn:tie_zero", "coverage", 10, 0),
        cov_rec("ev:5", "fn:pref_kind", "lcov", 10, 0),
        cov_rec("ev:6", "fn:pref_kind", "coverage", 10, 3),
    ];
    let report = evaluate_assurance(
        &subjects,
        &records,
        &digests,
        &AssuranceEvalConfig::default(),
    );
    assert_eq!(report.entries[0].tier, AssuranceTier::Unverified);
    assert_eq!(report.entries[1].tier, AssuranceTier::Unverified);
    assert_eq!(report.entries[2].tier, AssuranceTier::Executed);
}

#[test]
fn fresh_violations_propagate_across_scopes_while_stale_violations_do_not() {
    let digests = BTreeMap::from([
        ("spec.xry".to_owned(), "s1".to_owned()),
        ("src/a.rs".to_owned(), "c1".to_owned()),
    ]);
    let subjects = vec![
        AssuranceSubject {
            cell_id: id("fn:victim"),
            label: "victim".to_owned(),
            static_tested: true,
            scope_ids: vec![id("spec:shared")],
        },
        AssuranceSubject {
            cell_id: id("fn:isolated"),
            label: "isolated".to_owned(),
            static_tested: false,
            scope_ids: vec![id("spec:other")],
        },
    ];
    let records = vec![
        rec(
            "ev:v1",
            "fn:victim",
            "xiryu",
            EvidenceVerdict::Verified,
            VerificationScope::UnboundedProof,
            1,
        )
        .with_watermarks(vec![wm("spec.xry", "s1"), wm("src/a.rs", "c1")]),
        rec(
            "ev:vio",
            "file:src/a.rs",
            "xiryu",
            EvidenceVerdict::Violated,
            VerificationScope::Unspecified,
            2,
        )
        .with_watermarks(vec![wm("spec.xry", "s1")])
        .with_propagation_scopes(vec![id("spec:shared")]),
        rec(
            "ev:v2",
            "fn:isolated",
            "xiryu",
            EvidenceVerdict::Verified,
            VerificationScope::BoundedCheck,
            1,
        )
        .with_watermarks(vec![wm("spec.xry", "s1")]),
        rec(
            "ev:stale_vio",
            "file:src/other.rs",
            "xiryu",
            EvidenceVerdict::Violated,
            VerificationScope::Unspecified,
            2,
        )
        .with_watermarks(vec![wm("spec.xry", "OLD")])
        .with_propagation_scopes(vec![id("spec:other")]),
    ];
    let report = evaluate_assurance(
        &subjects,
        &records,
        &digests,
        &AssuranceEvalConfig::default(),
    );
    assert!(report.entries[0].violated_proof);
    assert_eq!(report.entries[0].tier, AssuranceTier::StaticTested);
    assert!(!report.entries[1].violated_proof);
    assert_eq!(report.entries[1].tier, AssuranceTier::BoundedCheck);
}

fn arb_verdict() -> impl Strategy<Value = EvidenceVerdict> {
    prop_oneof![
        Just(EvidenceVerdict::Verified),
        Just(EvidenceVerdict::Violated),
        Just(EvidenceVerdict::Observed),
        Just(EvidenceVerdict::Unknown),
    ]
}

fn arb_scope() -> impl Strategy<Value = VerificationScope> {
    prop_oneof![
        Just(VerificationScope::UnboundedProof),
        Just(VerificationScope::BoundedCheck),
        Just(VerificationScope::CoverageSnapshot),
        Just(VerificationScope::ExecutionTrace),
        Just(VerificationScope::StaticReach),
        Just(VerificationScope::Unspecified),
    ]
}

fn arb_record(idx: usize) -> impl Strategy<Value = LedgerEvidenceRecord> {
    let subjects = ["fn:a", "fn:b", "fn:c"];
    let kinds = ["xiryu", "coverage", "lcov", "trace"];
    (
        0usize..3,
        0usize..4,
        arb_verdict(),
        arb_scope(),
        0i64..5,
        0u64..4,
        prop::bool::ANY,
        prop::bool::ANY,
        prop::bool::ANY,
    )
        .prop_map(
            move |(s_idx, k_idx, verdict, scope, ts, count, has_wm, good_wm, share_scope)| {
                let mut r = rec(
                    &format!("ev:{idx}"),
                    subjects[s_idx],
                    kinds[k_idx],
                    verdict,
                    scope,
                    ts,
                )
                .with_observation_count(count);
                if has_wm {
                    let digest = if good_wm { "d1" } else { "stale" };
                    r = r.with_watermarks(vec![wm("k1", digest)]);
                }
                if share_scope {
                    r = r.with_propagation_scopes(vec![id("scope:shared")]);
                }
                r
            },
        )
}

proptest! {
    #[test]
    fn assurance_invariants_hold_for_arbitrary_records(
        records in (0usize..16).prop_flat_map(|n| (0..n).map(arb_record).collect::<Vec<_>>()),
        drop_digest in prop::bool::ANY,
    ) {
        let subjects = vec![
            AssuranceSubject {
                cell_id: id("fn:a"),
                label: "a".to_owned(),
                static_tested: true,
                scope_ids: vec![id("scope:shared")],
            },
            AssuranceSubject {
                cell_id: id("fn:b"),
                label: "b".to_owned(),
                static_tested: false,
                scope_ids: vec![id("scope:shared")],
            },
            AssuranceSubject {
                cell_id: id("fn:c"),
                label: "c".to_owned(),
                static_tested: false,
                scope_ids: vec![],
            },
        ];
        let full_digests = BTreeMap::from([("k1".to_owned(), "d1".to_owned())]);
        let cfg = AssuranceEvalConfig::default();
        let report = evaluate_assurance(&subjects, &records, &full_digests, &cfg);

        // 1. Counts partition total_subjects exactly.
        let c = &report.counts;
        prop_assert_eq!(
            c.total_subjects,
            c.unbounded_proof + c.bounded_check + c.executed + c.static_tested + c.unverified
        );

        // 2. Violated subjects never hold a proof tier.
        for entry in &report.entries {
            if entry.violated_proof {
                prop_assert!(entry.tier < AssuranceTier::BoundedCheck);
            }
        }

        // 3. Permutation invariance.
        let mut rev = records.clone();
        rev.reverse();
        let rev_report = evaluate_assurance(&subjects, &rev, &full_digests, &cfg);
        prop_assert_eq!(&report, &rev_report);

        // 4. Dropping required digests never promotes any non-violated subject.
        if drop_digest {
            let empty_report = evaluate_assurance(&subjects, &records, &BTreeMap::new(), &cfg);
            for (before, after) in report.entries.iter().zip(empty_report.entries.iter()) {
                if !before.violated_proof {
                    prop_assert!(after.tier <= before.tier);
                }
            }
        }
    }
}

#[test]
fn watermark_roles_preserve_serde_compat_and_three_state_freshness() {
    let legacy: Watermark = serde_json::from_str(r#"{"key":"src/a.rs","digest":"d1"}"#)
        .expect("legacy watermark deserializes");
    assert_eq!(legacy.role, WatermarkRole::Required);

    let cfg = AssuranceEvalConfig::default();
    let req_ok = Watermark::new("sym", "s1").expect("req");
    let ctx_hint = Watermark::context_hint("file", "f1").expect("ctx");
    let r = rec(
        "ev:ctx",
        "fn:a",
        "xiryu",
        EvidenceVerdict::Verified,
        VerificationScope::UnboundedProof,
        1,
    )
    .with_watermarks(vec![req_ok, ctx_hint.clone()]);

    let digests_fresh = BTreeMap::from([
        ("sym".to_owned(), "s1".to_owned()),
        ("file".to_owned(), "f1".to_owned()),
    ]);
    assert_eq!(
        evaluate_record_freshness(&r, &digests_fresh, &cfg),
        FreshnessState::Fresh
    );

    let digests_ctx = BTreeMap::from([
        ("sym".to_owned(), "s1".to_owned()),
        ("file".to_owned(), "f2".to_owned()),
    ]);
    assert_eq!(
        evaluate_record_freshness(&r, &digests_ctx, &cfg),
        FreshnessState::ContextChanged
    );
    let report_ctx = evaluate_assurance(&[bare_subject("fn:a")], &[r], &digests_ctx, &cfg);
    assert_eq!(report_ctx.entries[0].tier, AssuranceTier::Unverified);
    assert!(report_ctx.entries[0].stale_proof);

    let digests_stale = BTreeMap::from([
        ("sym".to_owned(), "s2".to_owned()),
        ("file".to_owned(), "f1".to_owned()),
    ]);
    let r_stale = rec(
        "ev:s",
        "fn:a",
        "xiryu",
        EvidenceVerdict::Verified,
        VerificationScope::UnboundedProof,
        1,
    )
    .with_watermarks(vec![
        Watermark::new("sym", "s1").expect("req"),
        ctx_hint.clone(),
    ]);
    assert_eq!(
        evaluate_record_freshness(&r_stale, &digests_stale, &cfg),
        FreshnessState::Stale
    );

    let r_hint_only = rec(
        "ev:ho",
        "fn:a",
        "xiryu",
        EvidenceVerdict::Verified,
        VerificationScope::UnboundedProof,
        1,
    )
    .with_watermarks(vec![ctx_hint]);
    assert_eq!(
        evaluate_record_freshness(&r_hint_only, &digests_fresh, &cfg),
        FreshnessState::Stale
    );
}

#[test]
fn tied_non_preferred_coverage_snapshots_are_permutation_invariant() {
    let digests = BTreeMap::from([("k1".to_owned(), "d1".to_owned())]);
    let cfg = AssuranceEvalConfig::default();
    let subjects = vec![bare_subject("fn:a")];

    let lcov_fresh = cov_rec("ev:1", "fn:a", "lcov", 10, 3).with_watermarks(vec![wm("k1", "d1")]);
    let xiryu_stale = cov_rec("ev:2", "fn:a", "xiryu", 10, 3);

    let forward = evaluate_assurance(
        &subjects,
        &[lcov_fresh.clone(), xiryu_stale.clone()],
        &digests,
        &cfg,
    );
    let reversed = evaluate_assurance(&subjects, &[xiryu_stale, lcov_fresh], &digests, &cfg);
    assert_eq!(forward, reversed);
    // Lexicographically smaller kind ("lcov" < "xiryu") wins deterministically.
    assert_eq!(forward.entries[0].tier, AssuranceTier::Executed);
}
