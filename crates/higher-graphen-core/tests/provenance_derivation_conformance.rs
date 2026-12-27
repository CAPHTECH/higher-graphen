//! BoDD Phase A conformance tests for Issue #41 provenance attribution and derivation premise review floor.

use higher_graphen_core::{
    Confidence, CoreError, Derivation, Id, InferenceRule, LifecycleStatus, PremiseStatusLookup,
    Provenance, ReviewStatus, SourceKind, SourceRef, VerificationStatus, Verifier, VerifierKind,
};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn confidence(value: f64) -> Confidence {
    Confidence::new(value).expect("valid confidence")
}

fn provenance(kind: SourceKind, review_status: ReviewStatus) -> Provenance {
    Provenance::new(SourceRef::new(kind), confidence(0.9)).with_review_status(review_status)
}

fn scoped_rule() -> InferenceRule {
    let mut rule = InferenceRule::new(id("rule:1"), "Domain rule").expect("valid rule");
    rule.rule_scope_contexts = vec![id("context:billing")];
    rule
}

fn machine_checked_derivation(premises: Vec<Id>, prov: Provenance) -> Derivation {
    let mut derivation = Derivation::candidate(
        id("derivation:1"),
        id("cell:conclusion"),
        premises,
        scoped_rule(),
        prov,
    );
    derivation.verifier = Some(
        Verifier::new(VerifierKind::ProofChecker, "proof-checker://billing/rule")
            .expect("valid verifier"),
    );
    derivation.verification_status = VerificationStatus::MachineChecked;
    derivation.review_status = LifecycleStatus::Accepted;
    derivation
}

fn assert_malformed_field(err: CoreError, expected_field: &str) {
    match err {
        CoreError::MalformedField { field, .. } => assert_eq!(field, expected_field),
        other => panic!("expected MalformedField({expected_field:?}), got {other:?}"),
    }
}

// Oracle (Issue #41): Accepted AI provenance without reviewer_id must fail validate().
#[test]
fn provenance_validate_rejects_accepted_ai_without_reviewer_id() {
    let prov = provenance(SourceKind::Ai, ReviewStatus::Accepted);
    let err = prov
        .validate()
        .expect_err("accepted AI provenance without reviewer_id must be rejected");
    assert_eq!(
        err,
        CoreError::MalformedField {
            field: "reviewer_id".to_owned(),
            reason: "accepted AI provenance requires a reviewer_id".to_owned(),
        }
    );
}

// Oracle (Issue #41): Deserializing accepted AI provenance with missing reviewer_id must fail.
#[test]
fn provenance_serde_from_str_rejects_accepted_ai_with_missing_reviewer_id() {
    let raw = r#"{"source":{"kind":"ai"},"confidence":0.9,"review_status":"accepted"}"#;
    let err = serde_json::from_str::<Provenance>(raw)
        .expect_err("missing reviewer_id must fail deserialization");
    let message = err.to_string();
    assert!(message.contains("malformed_field"), "got: {message}");
    assert!(message.contains("reviewer_id"), "got: {message}");
}

// Oracle (Issue #41): Deserializing accepted AI provenance with null reviewer_id must fail.
#[test]
fn provenance_serde_from_str_rejects_accepted_ai_with_null_reviewer_id() {
    let raw = r#"{"source":{"kind":"ai"},"confidence":0.9,"review_status":"accepted","reviewer_id":null}"#;
    let err = serde_json::from_str::<Provenance>(raw)
        .expect_err("null reviewer_id must fail deserialization");
    let message = err.to_string();
    assert!(message.contains("malformed_field"), "got: {message}");
    assert!(message.contains("reviewer_id"), "got: {message}");
}

// Oracle (Issue #41): Deserializing accepted AI provenance with whitespace-only reviewer_id must fail.
#[test]
fn provenance_serde_from_str_rejects_accepted_ai_with_whitespace_reviewer_id() {
    let raw = r#"{"source":{"kind":"ai"},"confidence":0.9,"review_status":"accepted","reviewer_id":"   "}"#;
    let err = serde_json::from_str::<Provenance>(raw)
        .expect_err("whitespace-only reviewer_id must fail deserialization");
    let message = err.to_string();
    assert!(message.contains("malformed_field"), "got: {message}");
    assert!(message.contains("reviewer_id"), "got: {message}");
}

// Oracle (Issue #41): Serializing in-memory accepted AI provenance without reviewer_id must fail.
#[test]
fn provenance_serde_to_string_rejects_accepted_ai_without_reviewer_id() {
    let prov = provenance(SourceKind::Ai, ReviewStatus::Accepted);
    let err =
        serde_json::to_string(&prov).expect_err("accepted AI provenance must fail serialization");
    let message = err.to_string();
    assert!(message.contains("malformed_field"), "got: {message}");
    assert!(message.contains("reviewer_id"), "got: {message}");
}

// Oracle (Issue #41): Accepted AI provenance with non-empty reviewer_id passes validate and roundtrips.
#[test]
fn provenance_accepted_ai_with_reviewer_id_succeeds_and_roundtrips() {
    let prov = provenance(SourceKind::Ai, ReviewStatus::Accepted)
        .with_reviewer_id("reviewer:1")
        .expect("valid reviewer_id");
    prov.validate()
        .expect("accepted AI provenance with reviewer_id must be valid");
    let encoded = serde_json::to_string(&prov).expect("serialize");
    let decoded: Provenance = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, prov);
    assert_eq!(decoded.reviewer_id.as_deref(), Some("reviewer:1"));
}

// Oracle (Issue #41): Non-AI sources remain unaffected by the accepted AI reviewer_id rule.
#[test]
fn provenance_non_ai_accepted_without_reviewer_id_remains_valid() {
    let kinds = [
        SourceKind::Human,
        SourceKind::Code,
        SourceKind::Api,
        SourceKind::External,
        SourceKind::Custom("partner_feed".to_owned()),
    ];
    for kind in kinds {
        let prov = provenance(kind.clone(), ReviewStatus::Accepted);
        prov.validate()
            .unwrap_or_else(|e| panic!("{kind:?} accepted without reviewer_id failed: {e}"));
        let encoded = serde_json::to_string(&prov).expect("serialize non-AI");
        let decoded: Provenance = serde_json::from_str(&encoded).expect("deserialize non-AI");
        assert_eq!(decoded, prov);
    }
}

// Oracle (Issue #41): AI provenance in non-Accepted review states does not require reviewer_id.
#[test]
fn provenance_ai_non_accepted_without_reviewer_id_remains_valid() {
    let statuses = [
        ReviewStatus::Candidate,
        ReviewStatus::Unreviewed,
        ReviewStatus::Reviewed,
        ReviewStatus::Rejected,
    ];
    for status in statuses {
        let prov = provenance(SourceKind::Ai, status);
        prov.validate()
            .unwrap_or_else(|e| panic!("AI {status:?} without reviewer_id failed: {e}"));
        let encoded = serde_json::to_string(&prov).expect("serialize AI non-accepted");
        let decoded: Provenance =
            serde_json::from_str(&encoded).expect("deserialize AI non-accepted");
        assert_eq!(decoded, prov);
    }
}

// Oracle (Issue #41): Derivation::validate_acceptance validates provenance even when verifier is None.
#[test]
fn derivation_validate_acceptance_rejects_accepted_ai_without_reviewer_id_even_without_verifier() {
    let mut derivation = machine_checked_derivation(
        vec![id("cell:p1")],
        provenance(SourceKind::Ai, ReviewStatus::Accepted),
    );
    derivation.verifier = None;
    let err = derivation
        .validate_acceptance()
        .expect_err("must reject accepted AI provenance lacking reviewer_id");
    assert_malformed_field(err, "reviewer_id");
}

// Oracle (Issue #41): Derivation::validate_acceptance rejects accepted AI provenance lacking reviewer_id even with verifier.
#[test]
fn derivation_validate_acceptance_rejects_accepted_ai_without_reviewer_id_with_verifier() {
    let derivation = machine_checked_derivation(
        vec![id("cell:p1")],
        provenance(SourceKind::Ai, ReviewStatus::Accepted),
    );
    let err = derivation
        .validate_acceptance()
        .expect_err("must reject accepted AI provenance lacking reviewer_id");
    assert_malformed_field(err, "reviewer_id");
}

// Oracle (Issue #41): Derivation::validate_acceptance rejects every non-Accepted premise_review_floor.
#[test]
fn derivation_validate_acceptance_rejects_non_accepted_premise_review_floors() {
    let rejected_floors = [
        ReviewStatus::Rejected,
        ReviewStatus::Candidate,
        ReviewStatus::Unreviewed,
        ReviewStatus::Reviewed,
    ];
    for floor in rejected_floors {
        let derivation = machine_checked_derivation(
            vec![id("cell:p1")],
            provenance(SourceKind::Human, ReviewStatus::Accepted),
        )
        .with_premise_review_floor(floor);
        assert_eq!(derivation.premise_review_floor, Some(floor));
        let err = derivation
            .validate_acceptance()
            .expect_err("non-Accepted premise_review_floor must be rejected");
        assert_malformed_field(err, "premise_review_floor");
    }
}

// Oracle (Issue #41): Derivation::validate_acceptance accepts None or Some(Accepted) premise_review_floor.
#[test]
fn derivation_validate_acceptance_accepts_none_or_accepted_floor() {
    let d_none = machine_checked_derivation(
        vec![id("cell:p1")],
        provenance(SourceKind::Human, ReviewStatus::Accepted),
    );
    assert_eq!(d_none.premise_review_floor, None);
    d_none.validate_acceptance().expect("floor None accepted");

    let d_accepted = d_none.with_premise_review_floor(ReviewStatus::Accepted);
    assert_eq!(
        d_accepted.premise_review_floor,
        Some(ReviewStatus::Accepted)
    );
    d_accepted
        .validate_acceptance()
        .expect("floor Accepted accepted");
}

// Oracle (Issue #41): validate_acceptance_with rejects empty premises on MachineChecked derivation.
#[test]
fn derivation_validate_acceptance_with_rejects_empty_premises() {
    let derivation = machine_checked_derivation(
        Vec::new(),
        provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
    );
    let statuses = BTreeMap::new();
    let err = derivation
        .validate_acceptance_with(&statuses)
        .expect_err("empty premises must be rejected");
    assert_malformed_field(err, "premises");
}

// Oracle (Issue #41): validate_acceptance_with rejects unknown premises.
#[test]
fn derivation_validate_acceptance_with_rejects_unknown_premise() {
    let derivation = machine_checked_derivation(
        vec![id("cell:p1"), id("cell:unknown")],
        provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
    );
    let statuses = BTreeMap::from([(id("cell:p1"), ReviewStatus::Accepted)]);
    let err = derivation
        .validate_acceptance_with(&statuses)
        .expect_err("unknown premise must be rejected");
    assert_malformed_field(err, "premises");
}

// Oracle (Issue #41): validate_acceptance_with rejects any non-Accepted premise status.
#[test]
fn derivation_validate_acceptance_with_rejects_non_accepted_premises() {
    let non_accepted = [
        ReviewStatus::Unreviewed,
        ReviewStatus::Candidate,
        ReviewStatus::Reviewed,
        ReviewStatus::Rejected,
    ];
    for status in non_accepted {
        let derivation = machine_checked_derivation(
            vec![id("cell:p1"), id("cell:p2")],
            provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
        );
        let statuses = BTreeMap::from([
            (id("cell:p1"), ReviewStatus::Accepted),
            (id("cell:p2"), status),
        ]);
        let err = derivation
            .validate_acceptance_with(&statuses)
            .expect_err("non-Accepted premise must be rejected");
        assert_malformed_field(err, "premises");
    }
}

// Oracle (Issue #41): validate_acceptance_with accepts when all premises are Accepted and floor is None or Accepted.
#[test]
fn derivation_validate_acceptance_with_accepts_all_accepted_premises() {
    let btree = BTreeMap::from([
        (id("cell:p1"), ReviewStatus::Accepted),
        (id("cell:p2"), ReviewStatus::Accepted),
    ]);
    let hash: HashMap<Id, ReviewStatus> = btree.clone().into_iter().collect();
    let btree_ref: &BTreeMap<Id, ReviewStatus> = &btree;

    let d_none = machine_checked_derivation(
        vec![id("cell:p1"), id("cell:p2")],
        provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
    );
    d_none
        .validate_acceptance_with(&btree)
        .expect("BTreeMap all Accepted, floor None");
    d_none
        .validate_acceptance_with(&hash)
        .expect("HashMap all Accepted, floor None");
    d_none
        .validate_acceptance_with(&btree_ref)
        .expect("&BTreeMap all Accepted, floor None");

    let d_accepted = d_none.with_premise_review_floor(ReviewStatus::Accepted);
    d_accepted
        .validate_acceptance_with(&btree)
        .expect("all Accepted, floor Accepted");
}

// Oracle (Issue #41): validate_acceptance_with rejects non-Accepted premise_review_floor even when lookup premises are Accepted.
#[test]
fn derivation_validate_acceptance_with_rejects_non_accepted_floor() {
    let derivation = machine_checked_derivation(
        vec![id("cell:p1")],
        provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
    )
    .with_premise_review_floor(ReviewStatus::Reviewed);
    let statuses = BTreeMap::from([(id("cell:p1"), ReviewStatus::Accepted)]);
    let err = derivation
        .validate_acceptance_with(&statuses)
        .expect_err("non-Accepted premise_review_floor must fail validate_acceptance_with");
    assert_malformed_field(err, "premise_review_floor");
}

// Oracle (Issue #41): Explicit trust rank is Rejected < Candidate < Unreviewed < Reviewed < Accepted
// (distinct from ReviewStatus's derived Ord where Reviewed < Rejected).
#[test]
fn compute_premise_review_floor_respects_explicit_trust_rank() {
    let cases = [
        (
            vec![
                ReviewStatus::Accepted,
                ReviewStatus::Reviewed,
                ReviewStatus::Unreviewed,
                ReviewStatus::Candidate,
                ReviewStatus::Rejected,
            ],
            ReviewStatus::Rejected,
        ),
        (
            vec![ReviewStatus::Reviewed, ReviewStatus::Rejected],
            ReviewStatus::Rejected,
        ),
        (
            vec![
                ReviewStatus::Accepted,
                ReviewStatus::Reviewed,
                ReviewStatus::Unreviewed,
                ReviewStatus::Candidate,
            ],
            ReviewStatus::Candidate,
        ),
        (
            vec![
                ReviewStatus::Accepted,
                ReviewStatus::Reviewed,
                ReviewStatus::Unreviewed,
            ],
            ReviewStatus::Unreviewed,
        ),
        (
            vec![ReviewStatus::Accepted, ReviewStatus::Reviewed],
            ReviewStatus::Reviewed,
        ),
        (
            vec![ReviewStatus::Accepted, ReviewStatus::Accepted],
            ReviewStatus::Accepted,
        ),
    ];

    for (statuses_list, expected) in cases {
        let mut premises = Vec::new();
        let mut lookup = BTreeMap::new();
        for (idx, status) in statuses_list.iter().copied().enumerate() {
            let pid = id(&format!("cell:p{idx}"));
            premises.push(pid.clone());
            lookup.insert(pid, status);
        }
        let derivation = machine_checked_derivation(
            premises,
            provenance(SourceKind::Ai, ReviewStatus::Unreviewed),
        );
        let floor = derivation
            .compute_premise_review_floor(&lookup as &dyn PremiseStatusLookup)
            .expect("compute_premise_review_floor should succeed");
        assert_eq!(floor, expected, "input statuses: {statuses_list:?}");
    }
}

// Oracle (Issue #41): compute_premise_review_floor rejects empty premises.
#[test]
fn compute_premise_review_floor_rejects_empty_premises() {
    let derivation = machine_checked_derivation(
        Vec::new(),
        provenance(SourceKind::Human, ReviewStatus::Accepted),
    );
    let lookup = BTreeMap::new();
    let err = derivation
        .compute_premise_review_floor(&lookup)
        .expect_err("empty premises must error");
    assert_malformed_field(err, "premises");
}

// Oracle (Issue #41): compute_premise_review_floor rejects unknown premises.
#[test]
fn compute_premise_review_floor_rejects_unknown_premises() {
    let derivation = machine_checked_derivation(
        vec![id("cell:p1"), id("cell:missing")],
        provenance(SourceKind::Human, ReviewStatus::Accepted),
    );
    let lookup = BTreeMap::from([(id("cell:p1"), ReviewStatus::Accepted)]);
    let err = derivation
        .compute_premise_review_floor(&lookup)
        .expect_err("unknown premise must error");
    assert_malformed_field(err, "premises");
}

// Oracle (Issue #41): Derivation JSON omitting premise_review_floor deserializes to None,
// and None is omitted during serialization.
#[test]
fn derivation_json_backward_compatibility_for_premise_review_floor() {
    let raw = json!({
        "id": "derivation:legacy",
        "conclusion": "cell:conclusion",
        "premises": ["cell:p1"],
        "inference_rule": {
            "id": "rule:1",
            "name": "Domain rule",
            "rule_scope_contexts": ["context:billing"]
        },
        "verification_status": "machine_checked",
        "failure_mode": "none",
        "provenance": {
            "source": { "kind": "human" },
            "confidence": 0.9,
            "review_status": "accepted"
        },
        "review_status": "accepted"
    });
    let derivation: Derivation =
        serde_json::from_value(raw).expect("legacy Derivation JSON without floor must deserialize");
    assert_eq!(derivation.premise_review_floor, None);

    let reencoded = serde_json::to_value(&derivation).expect("re-serialize legacy derivation");
    assert!(
        reencoded.get("premise_review_floor").is_none(),
        "None premise_review_floor must be skipped on serialization"
    );

    let with_floor = derivation.with_premise_review_floor(ReviewStatus::Accepted);
    let encoded_floor = serde_json::to_value(&with_floor).expect("serialize derivation with floor");
    assert_eq!(encoded_floor["premise_review_floor"], json!("accepted"));
    let decoded_floor: Derivation =
        serde_json::from_value(encoded_floor).expect("deserialize derivation with floor");
    assert_eq!(
        decoded_floor.premise_review_floor,
        Some(ReviewStatus::Accepted)
    );
}

#[test]
fn derivation_validate_acceptance_rejects_empty_premises_explicitly() {
    let derivation = machine_checked_derivation(
        Vec::new(),
        provenance(SourceKind::Human, ReviewStatus::Accepted),
    );
    let err = derivation
        .validate_acceptance()
        .expect_err("empty premises must be rejected");
    match err {
        CoreError::MalformedField { field, reason } => {
            assert_eq!(field, "premises");
            assert!(
                reason.contains("at least one premise"),
                "unexpected reason: {reason}"
            );
        }
        other => panic!("expected MalformedField(premises), got {other:?}"),
    }
}

#[test]
fn derivation_validate_acceptance_rejects_mixed_self_circular_premises() {
    let conclusion = id("cell:conclusion");
    let derivation = machine_checked_derivation(
        vec![id("cell:p1"), conclusion.clone()],
        provenance(SourceKind::Human, ReviewStatus::Accepted),
    );
    let err = derivation
        .validate_acceptance()
        .expect_err("mixed self-circular premises must be rejected");
    assert_malformed_field(err, "premises");

    let lookup = BTreeMap::from([
        (id("cell:p1"), ReviewStatus::Accepted),
        (conclusion, ReviewStatus::Accepted),
    ]);
    let err_with = derivation
        .validate_acceptance_with(&lookup)
        .expect_err("mixed self-circular premises must fail validate_acceptance_with");
    assert_malformed_field(err_with, "premises");
}
