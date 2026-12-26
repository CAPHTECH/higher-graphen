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
