//! Persistent conformance test runner for `higher_graphen_reasoning::deontic`.

use higher_graphen_reasoning::deontic::{conformance, DefaultBeliefReviser, DefaultDeonticChecker};

#[test]
fn deontic_modal_conflicts() {
    conformance::contract_deontic_modal_conflicts(&DefaultDeonticChecker);
}

#[test]
fn version_supersession() {
    conformance::contract_version_supersession(&DefaultDeonticChecker);
}

#[test]
fn entrenchment_supersession_configurable() {
    conformance::contract_entrenchment_supersession_configurable(&DefaultDeonticChecker);
}

#[test]
fn ctd_trigger_for_violated_prohibition() {
    conformance::contract_ctd_trigger_for_violated_prohibition(&DefaultDeonticChecker);
}

#[test]
fn deontic_supersession_serde_backward_compat() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        DeonticContext, DeonticReport, NormSupersession, SupersessionReason,
    };
    use std::collections::{BTreeMap, BTreeSet};

    // Oracle: Rust Default and serde default for DeonticContext must agree.
    let rust_default = DeonticContext::default();
    assert!(rust_default.supersedes_lower_entrenchment);
    assert!(!rust_default.supersedes_lower_versions);

    let json_default: DeonticContext = serde_json::from_str("{}").expect("deserialize default ctx");
    assert_eq!(json_default, rust_default);
    assert!(json_default.supersedes_lower_entrenchment);
    assert!(!json_default.supersedes_lower_versions);

    // Oracle: DeonticReport omits empty superseded_reasons and defaults when absent.
    let empty_report: DeonticReport =
        serde_json::from_str("{}").expect("deserialize legacy report");
    assert!(empty_report.superseded_reasons.is_empty());
    let serialized = serde_json::to_string(&empty_report).expect("serialize empty report");
    assert!(!serialized.contains("superseded_reasons"));

    // Oracle: legacy deserialized report with superseded_norm_ids but omitted superseded_reasons is accepted.
    let legacy_nonempty: DeonticReport = serde_json::from_str(r#"{"superseded_norm_ids":["old"]}"#)
        .expect("deserialize legacy non-empty report");
    assert_eq!(
        legacy_nonempty.superseded_norm_ids,
        BTreeSet::from([Id::new("old").expect("id")])
    );
    assert!(legacy_nonempty.superseded_reasons.is_empty());

    let id = |s: &str| Id::new(s).expect("id");
    let populated = DeonticReport {
        active_norm_ids: BTreeSet::new(),
        superseded_norm_ids: BTreeSet::from([id("n_old")]),
        superseded_reasons: BTreeMap::from([(
            id("n_old"),
            NormSupersession {
                winner_norm_id: id("n_new"),
                reason: SupersessionReason::HigherEntrenchment,
            },
        )]),
        conflicts: vec![],
        obstructions: vec![],
    };
    let raw = serde_json::to_string(&populated).expect("serialize populated report");
    assert!(raw.contains("\"higher_entrenchment\""));
    let roundtrip: DeonticReport = serde_json::from_str(&raw).expect("roundtrip populated report");
    assert_eq!(roundtrip, populated);

    let bad = r#"{"winner_norm_id":"n_new","reason":"higher_entrenchment","extra":1}"#;
    assert!(serde_json::from_str::<NormSupersession>(bad).is_err());
}

#[test]
fn agm_revision_postulates() {
    conformance::contract_agm_revision_postulates(&DefaultBeliefReviser);
}

#[test]
fn h8_agm_revision_maintains_consistency_at_equal_priority() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        revise_belief_base, BeliefBase, BeliefItem, RevisionOperation,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let base = BeliefBase {
        space_id: Some(id("space/agm")),
        items: vec![BeliefItem {
            id: id("b_neg"),
            proposition: id("p"),
            negated: true,
            entrenchment: 1,
            version: 1,
            source: None,
        }],
    };
    let rep = revise_belief_base(
        &base,
        &RevisionOperation::Revise(BeliefItem {
            id: id("b_pos"),
            proposition: id("p"),
            negated: false,
            entrenchment: 1,
            version: 1,
            source: None,
        }),
        false,
    )
    .expect("ok");
    assert!(rep.resulting_base.contains_literal(&id("p"), false));
    assert!(!rep.resulting_base.contains_literal(&id("p"), true));
    assert!(rep.retracted_ids.contains(&id("b_neg")));
    assert!(!rep.unresolved_obstructions.is_empty());
}

#[test]
fn m3_deontic_signed_literal_dualities() {
    use higher_graphen_core::{Id, ReviewStatus};
    use higher_graphen_reasoning::deontic::{
        check_deontic_norms, ActionLiteral, DeonticContext, DeonticModality, DeonticNorm,
    };
    use std::collections::BTreeSet;
    let id = |s: &str| Id::new(s).expect("id");
    let make = |nid: &str, m, neg| DeonticNorm {
        id: id(nid),
        scope: id("s"),
        conditions: BTreeSet::new(),
        modality: m,
        target: if neg {
            ActionLiteral::neg(id("a"))
        } else {
            ActionLiteral::pos(id("a"))
        },
        contrary_to_duty_triggers: vec![],
        entrenchment: 1,
        effective_version: 1,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    };
    let ctx = DeonticContext::default();
    let pairs = [
        (
            DeonticModality::Obligation,
            false,
            DeonticModality::Permission,
            true,
        ),
        (
            DeonticModality::Obligation,
            true,
            DeonticModality::Permission,
            false,
        ),
        (
            DeonticModality::Prohibition,
            false,
            DeonticModality::Prohibition,
            true,
        ),
    ];
    for (m1, n1, m2, n2) in pairs {
        let rep = check_deontic_norms(&[make("n1", m1, n1), make("n2", m2, n2)], &ctx).expect("ok");
        assert_eq!(
            rep.conflicts.len(),
            1,
            "expected conflict for ({m1:?},{n1}) vs ({m2:?},{n2})"
        );
    }
}

#[test]
fn m4_contraction_preserves_unrelated_conflict_obstructions() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        revise_belief_base, BeliefBase, BeliefItem, RevisionOperation,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let base = BeliefBase {
        space_id: Some(id("space/agm")),
        items: vec![
            BeliefItem {
                id: id("p1"),
                proposition: id("p"),
                negated: false,
                entrenchment: 1,
                version: 1,
                source: None,
            },
            BeliefItem {
                id: id("p2"),
                proposition: id("p"),
                negated: true,
                entrenchment: 1,
                version: 1,
                source: None,
            },
            BeliefItem {
                id: id("q1"),
                proposition: id("q"),
                negated: false,
                entrenchment: 1,
                version: 1,
                source: None,
            },
        ],
    };
    let rep = revise_belief_base(
        &base,
        &RevisionOperation::Contract {
            proposition: id("q"),
            negated: false,
        },
        false,
    )
    .expect("ok");
    assert_eq!(rep.retracted_ids.len(), 1);
    assert!(!rep.unresolved_obstructions.is_empty());
}

#[test]
fn m5_revision_operation_denies_unknown_fields() {
    use higher_graphen_reasoning::deontic::RevisionOperation;
    let raw = r#"{"contract":{"proposition":"p","negated":false,"extra":42}}"#;
    assert!(serde_json::from_str::<RevisionOperation>(raw).is_err());
}

#[test]
fn r2_h2_dominated_revision_resolves_existing_polarity_clash() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        revise_belief_base, BeliefBase, BeliefItem, RevisionOperation,
    };
    use std::collections::BTreeSet;
    let id = |s: &str| Id::new(s).expect("id");
    let base = BeliefBase {
        space_id: Some(id("space/agm")),
        items: vec![
            BeliefItem {
                id: id("p_low"),
                proposition: id("p"),
                negated: false,
                entrenchment: 1,
                version: 1,
                source: None,
            },
            BeliefItem {
                id: id("np_high"),
                proposition: id("p"),
                negated: true,
                entrenchment: 2,
                version: 1,
                source: None,
            },
        ],
    };
    let rep = revise_belief_base(
        &base,
        &RevisionOperation::Revise(BeliefItem {
            id: id("p_in"),
            proposition: id("p"),
            negated: false,
            entrenchment: 1,
            version: 2,
            source: None,
        }),
        false,
    )
    .expect("ok");
    assert_eq!(
        rep.polarity_index.get(&id("p")),
        Some(&BTreeSet::from([true]))
    );
    assert!(rep.retracted_ids.contains(&id("p_low")));
    assert!(!rep.unresolved_obstructions.is_empty());
}

#[test]
fn r3_high2_dominated_revision_rank_matrix_keeps_single_polarity() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        revise_belief_base, BeliefBase, BeliefItem, RevisionOperation,
    };
    let id = |s: &str| Id::new(s).expect("id");
    for (p_rank, np_rank, expect_neg) in [(1, 2, true), (2, 2, true), (3, 2, false)] {
        let base = BeliefBase {
            space_id: Some(id("space/agm")),
            items: vec![
                BeliefItem {
                    id: id("p_ex"),
                    proposition: id("p"),
                    negated: false,
                    entrenchment: p_rank,
                    version: 1,
                    source: None,
                },
                BeliefItem {
                    id: id("np_ex"),
                    proposition: id("p"),
                    negated: true,
                    entrenchment: np_rank,
                    version: 1,
                    source: None,
                },
            ],
        };
        let rep = revise_belief_base(
            &base,
            &RevisionOperation::Revise(BeliefItem {
                id: id("p_in"),
                proposition: id("p"),
                negated: false,
                entrenchment: 1,
                version: 2,
                source: None,
            }),
            false,
        )
        .expect("ok");
        let pols = &rep.polarity_index[&id("p")];
        assert_eq!(
            pols.len(),
            1,
            "ranks=({p_rank},{np_rank}) kept both polarities"
        );
        assert!(pols.contains(&expect_neg));
    }
}

#[test]
fn r4_medium1_dominated_revision_honors_version_supersession() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::deontic::{
        revise_belief_base, BeliefBase, BeliefItem, RevisionOperation,
    };
    let id = |s: &str| Id::new(s).expect("id");
    for (p_ver, np_ver, supersedes, expect_neg, expect_superseded) in [
        (2, 1, true, false, Some("np_ex")),
        (1, 2, true, true, Some("p_ex")),
        (2, 1, false, true, None),
    ] {
        let base = BeliefBase {
            space_id: Some(id("space/agm")),
            items: vec![
                BeliefItem {
                    id: id("p_ex"),
                    proposition: id("p"),
                    negated: false,
                    entrenchment: 1,
                    version: p_ver,
                    source: None,
                },
                BeliefItem {
                    id: id("np_ex"),
                    proposition: id("p"),
                    negated: true,
                    entrenchment: 1,
                    version: np_ver,
                    source: None,
                },
            ],
        };
        let rep = revise_belief_base(
            &base,
            &RevisionOperation::Revise(BeliefItem {
                id: id("p_in"),
                proposition: id("p"),
                negated: false,
                entrenchment: 0,
                version: 1,
                source: None,
            }),
            supersedes,
        )
        .expect("ok");
        let pols = &rep.polarity_index[&id("p")];
        assert_eq!(pols.len(), 1);
        assert!(pols.contains(&expect_neg));
        if let Some(sup_id) = expect_superseded {
            assert!(rep.superseded_ids.contains(&id(sup_id)));
        } else {
            assert!(rep.superseded_ids.is_empty());
        }
    }
}
