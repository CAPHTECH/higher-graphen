use super::*;
use higher_graphen_core::{Confidence, SourceKind, SourceRef};
use higher_graphen_structure::morphism::{LostStructure, MorphismType};

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn accepted_prov() -> Provenance {
    Provenance::new(
        SourceRef::new(SourceKind::Human),
        Confidence::new(1.0).expect("conf"),
    )
    .with_review_status(ReviewStatus::Accepted)
}

fn mk_morphism(mid: &str, src: &str, tgt: &str, name: &str) -> Morphism {
    Morphism {
        id: id(mid),
        source_space_id: id(src),
        target_space_id: id(tgt),
        name: name.to_owned(),
        morphism_type: MorphismType::Refinement,
        cell_mapping: std::collections::BTreeMap::new(),
        relation_mapping: std::collections::BTreeMap::new(),
        preserved_invariant_ids: Vec::new(),
        lost_structure: Vec::new(),
        distortion: Vec::new(),
        composable_with: Vec::new(),
        provenance: accepted_prov(),
    }
}

#[test]
fn detects_all_five_drift_directions_and_forces_unreviewed_obstructions() {
    let mut morphism = mk_morphism(
        "morph:spec_to_code",
        "space:spec",
        "space:code",
        "Spec to Code",
    );
    morphism
        .cell_mapping
        .insert(id("s:src_only"), id("c:src_only"));
    morphism
        .cell_mapping
        .insert(id("s:tgt_only"), id("c:tgt_only"));
    morphism.cell_mapping.insert(id("s:both"), id("c:both"));
    morphism.lost_structure.push(LostStructure {
        source_element_id: id("s:declared_loss"),
        reason: "intentional omission".to_owned(),
        severity: Severity::Low,
    });

    let changed_src = BTreeSet::from([
        id("s:src_only"),
        id("s:both"),
        id("s:unmapped"),
        id("s:declared_loss"),
    ]);
    let changed_tgt = BTreeSet::from([id("c:tgt_only"), id("c:both"), id("c:unmapped")]);

    let report = detect_functorial_drift(&morphism, &changed_src, &changed_tgt, &accepted_prov())
        .expect("drift report");
    assert!(!report.commutative);
    assert_eq!(report.obstructions.len(), 2);
    for obs in &report.obstructions {
        assert_eq!(obs.provenance.review_status, ReviewStatus::Unreviewed);
        assert_eq!(
            obs.obstruction_type,
            ObstructionType::custom("functorial_asymmetric_drift").expect("type")
        );
    }
    let dirs: Vec<DriftDirection> = report.findings.iter().map(|f| f.direction).collect();
    assert_eq!(
        dirs,
        vec![
            DriftDirection::BothChanged,
            DriftDirection::SourceOnly,
            DriftDirection::TargetOnly,
            DriftDirection::UnmappedSource,
            DriftDirection::UnmappedTarget,
        ]
    );
}

#[test]
fn symmetric_change_is_commutative_with_zero_obstructions() {
    let mut morphism = mk_morphism("morph:ok", "space:spec", "space:code", "OK");
    morphism.cell_mapping.insert(id("s:a"), id("c:a"));
    let report = detect_functorial_drift(
        &morphism,
        &BTreeSet::from([id("s:a")]),
        &BTreeSet::from([id("c:a")]),
        &accepted_prov(),
    )
    .expect("report");
    assert!(report.commutative);
    assert!(report.obstructions.is_empty());
    assert_eq!(report.findings[0].direction, DriftDirection::BothChanged);
}
