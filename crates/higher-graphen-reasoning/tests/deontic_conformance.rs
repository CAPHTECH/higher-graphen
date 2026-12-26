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
fn agm_revision_postulates() {
    conformance::contract_agm_revision_postulates(&DefaultBeliefReviser);
}
