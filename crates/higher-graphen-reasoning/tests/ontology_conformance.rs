//! Persistent conformance test runner for `higher_graphen_reasoning::ontology`.

use higher_graphen_reasoning::ontology::{conformance, DefaultElClassifier};

#[test]
fn subsumption_and_existential() {
    conformance::contract_subsumption_and_existential(&DefaultElClassifier);
}

#[test]
fn disjointness_minimal_justification() {
    conformance::contract_disjointness_minimal_justification(&DefaultElClassifier);
}

#[test]
fn abox_inconsistency() {
    conformance::contract_abox_inconsistency(&DefaultElClassifier);
}

#[test]
fn max_steps_truncation() {
    conformance::contract_max_steps_truncation(&DefaultElClassifier);
}

#[test]
fn h2_bottom_propagates_through_existential_restriction() {
    use higher_graphen_core::{Id, ReviewStatus};
    use higher_graphen_reasoning::ontology::{
        classify_el_ontology, ABoxAssertion, ElOntology, OntologyOptions, TBoxAxiom, TBoxAxiomKind,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let ax = |aid: &str, kind| TBoxAxiom {
        id: id(aid),
        kind,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    };
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            ax(
                "t1",
                TBoxAxiomKind::SubClassOfExists {
                    sub: id("A"),
                    role: id("r"),
                    filler: id("B"),
                },
            ),
            ax(
                "t2",
                TBoxAxiomKind::SubClassOf {
                    sub: id("B"),
                    sup: id("C"),
                },
            ),
            ax(
                "t3",
                TBoxAxiomKind::Disjoint {
                    left: id("B"),
                    right: id("C"),
                },
            ),
        ],
        abox: vec![ABoxAssertion::ConceptAssertion {
            id: id("f1"),
            individual: id("a"),
            concept: id("A"),
            source: None,
        }],
    };
    let rep = classify_el_ontology(&ont, &OntologyOptions::default()).expect("ok");
    assert!(rep.unsatisfiable_concepts.contains_key(&id("B")));
    assert!(rep.unsatisfiable_concepts.contains_key(&id("A")));
    assert_eq!(rep.abox_inconsistencies.len(), 1);
    assert_eq!(rep.abox_inconsistencies[0].individual, id("a"));
    assert!(rep.abox_inconsistencies[0].justification.is_some());
}

#[test]
fn m2_truncated_report_uses_none_not_empty_justification() {
    use higher_graphen_core::{Id, ReviewStatus};
    use higher_graphen_reasoning::ontology::{
        classify_el_ontology, ElOntology, OntologyOptions, TBoxAxiom, TBoxAxiomKind,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![TBoxAxiom {
            id: id("d1"),
            kind: TBoxAxiomKind::Disjoint {
                left: id("X"),
                right: id("X"),
            },
            review_status: ReviewStatus::Unreviewed,
            source: None,
        }],
        abox: vec![],
    };
    let rep = classify_el_ontology(&ont, &OntologyOptions { max_steps: 2 }).expect("ok");
    if rep.truncated {
        assert!(rep.unsatisfiable_concepts.values().all(Option::is_none));
    }
}

#[test]
fn m5_ontology_enums_deny_unknown_fields() {
    use higher_graphen_reasoning::ontology::{ABoxAssertion, TBoxAxiomKind};
    let tbox_raw = r#"{"sub_class_of":{"sub":"A","sup":"B","extra":true}}"#;
    assert!(serde_json::from_str::<TBoxAxiomKind>(tbox_raw).is_err());
    let abox_raw = r#"{"concept_assertion":{"id":"f1","individual":"a","concept":"A","extra":1}}"#;
    assert!(serde_json::from_str::<ABoxAssertion>(abox_raw).is_err());
}

#[test]
fn r2_m3_truncated_subsumptions_is_sound_partial_relation() {
    use higher_graphen_core::{Id, ReviewStatus};
    use higher_graphen_reasoning::ontology::{
        classify_el_ontology, ElOntology, OntologyOptions, TBoxAxiom, TBoxAxiomKind,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            TBoxAxiom {
                id: id("a1"),
                kind: TBoxAxiomKind::SubClassOf {
                    sub: id("B"),
                    sup: id("C"),
                },
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
            TBoxAxiom {
                id: id("a2"),
                kind: TBoxAxiomKind::SubClassOf {
                    sub: id("A"),
                    sup: id("B"),
                },
                review_status: ReviewStatus::Unreviewed,
                source: None,
            },
        ],
        abox: vec![],
    };
    let rep = classify_el_ontology(&ont, &OntologyOptions { max_steps: 2 }).expect("ok");
    assert!(rep.truncated);
    assert!(!rep.obstructions.is_empty());
}
