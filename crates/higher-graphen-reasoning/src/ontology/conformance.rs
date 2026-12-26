//! Implementation-independent conformance tests for `ontology`.

use super::spec::{
    ABoxAssertion, ElClassifier, ElOntology, OntologyOptions, TBoxAxiom, TBoxAxiomKind,
};
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::BTreeSet;

fn id(s: &str) -> Id {
    Id::new(s).unwrap_or_else(|_| panic!("valid id {s}"))
}

fn ax(aid: &str, kind: TBoxAxiomKind) -> TBoxAxiom {
    TBoxAxiom {
        id: id(aid),
        kind,
        review_status: ReviewStatus::Unreviewed,
        source: None,
    }
}

/// Verifies transitive subsumption and existential propagation across role inclusion.
pub fn contract_subsumption_and_existential<C: ElClassifier>(clf: &C) {
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            ax(
                "a1",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Premium"),
                    sup: id("Paid"),
                },
            ),
            ax(
                "a2",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Paid"),
                    sup: id("Active"),
                },
            ),
            ax(
                "a3",
                TBoxAxiomKind::SubClassOfExists {
                    sub: id("Premium"),
                    role: id("has_direct_support"),
                    filler: id("Engineer"),
                },
            ),
            ax(
                "a4",
                TBoxAxiomKind::RoleInclusion {
                    sub_role: id("has_direct_support"),
                    sup_role: id("has_support"),
                },
            ),
            ax(
                "a5",
                TBoxAxiomKind::ExistsSubClassOf {
                    role: id("has_support"),
                    filler: id("Engineer"),
                    sup: id("EnterpriseReady"),
                },
            ),
        ],
        abox: vec![],
    };
    let rep = clf
        .classify(&ont, &OntologyOptions::default())
        .expect("classify ok");
    assert!(!rep.truncated);
    assert!(rep.unsatisfiable_concepts.is_empty());
    let prem = &rep.subsumptions[&id("Premium")];
    assert!(prem.contains(&id("Paid")));
    assert!(prem.contains(&id("Active")));
    assert!(prem.contains(&id("EnterpriseReady")));
    assert!(rep.obstructions.is_empty());
}

/// Verifies unsatisfiable concept detection with minimal justification excluding irrelevant axioms.
pub fn contract_disjointness_minimal_justification<C: ElClassifier>(clf: &C) {
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            ax(
                "a_vip_prem",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Vip"),
                    sup: id("Premium"),
                },
            ),
            ax(
                "a_prem_paid",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Premium"),
                    sup: id("Paid"),
                },
            ),
            ax(
                "a_vip_free",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Vip"),
                    sup: id("Free"),
                },
            ),
            ax(
                "a_disj",
                TBoxAxiomKind::Disjoint {
                    left: id("Free"),
                    right: id("Paid"),
                },
            ),
            ax(
                "a_noise",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Guest"),
                    sup: id("Visitor"),
                },
            ),
        ],
        abox: vec![],
    };
    let rep = clf
        .classify(&ont, &OntologyOptions::default())
        .expect("classify ok");
    let just = rep
        .unsatisfiable_concepts
        .get(&id("Vip"))
        .and_then(Option::as_ref)
        .expect("Vip must be unsatisfiable with minimal justification");
    assert_eq!(
        just.axiom_ids,
        BTreeSet::from([
            id("a_vip_prem"),
            id("a_prem_paid"),
            id("a_vip_free"),
            id("a_disj")
        ])
    );
    assert!(!rep.obstructions.is_empty());
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}

/// Verifies ABox contradiction detection.
pub fn contract_abox_inconsistency<C: ElClassifier>(clf: &C) {
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            ax(
                "a_prem_paid",
                TBoxAxiomKind::SubClassOf {
                    sub: id("Premium"),
                    sup: id("Paid"),
                },
            ),
            ax(
                "a_disj",
                TBoxAxiomKind::Disjoint {
                    left: id("Free"),
                    right: id("Paid"),
                },
            ),
        ],
        abox: vec![
            ABoxAssertion::ConceptAssertion {
                id: id("f1"),
                individual: id("alice"),
                concept: id("Premium"),
                source: None,
            },
            ABoxAssertion::ConceptAssertion {
                id: id("f2"),
                individual: id("alice"),
                concept: id("Free"),
                source: None,
            },
        ],
    };
    let rep = clf
        .classify(&ont, &OntologyOptions::default())
        .expect("classify ok");
    assert_eq!(rep.abox_inconsistencies.len(), 1);
    assert_eq!(rep.abox_inconsistencies[0].individual, id("alice"));
    assert_eq!(
        rep.abox_inconsistencies[0]
            .justification
            .as_ref()
            .expect("minimal justification")
            .axiom_ids,
        BTreeSet::from([id("a_prem_paid"), id("a_disj"), id("f1"), id("f2")])
    );
    assert!(!rep.obstructions.is_empty());
}

/// Verifies `max_steps` truncation stops safely without panic.
pub fn contract_max_steps_truncation<C: ElClassifier>(clf: &C) {
    let ont = ElOntology {
        space_id: Some(id("space/ont")),
        tbox: vec![
            ax(
                "a1",
                TBoxAxiomKind::SubClassOf {
                    sub: id("A"),
                    sup: id("B"),
                },
            ),
            ax(
                "a2",
                TBoxAxiomKind::SubClassOf {
                    sub: id("B"),
                    sup: id("C"),
                },
            ),
            ax(
                "a3",
                TBoxAxiomKind::SubClassOf {
                    sub: id("C"),
                    sup: id("D"),
                },
            ),
        ],
        abox: vec![],
    };
    let rep = clf
        .classify(&ont, &OntologyOptions { max_steps: 1 })
        .expect("bounded ok");
    assert!(rep.truncated);
    assert!(!rep.obstructions.is_empty());
}
