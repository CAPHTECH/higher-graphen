//! Volatile BoDD Phase B implementation stub for the polynomial-time `EL_bot` classifier.

use super::spec::{ElClassifier, ElOntology, OntologyOptions, OntologyReport};
use higher_graphen_core::Result;

/// Default deterministic polynomial-time `EL_bot` description logic classifier.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultElClassifier;

impl ElClassifier for DefaultElClassifier {
    fn classify(
        &self,
        _ontology: &ElOntology,
        _options: &OntologyOptions,
    ) -> Result<OntologyReport> {
        todo!("BoDD Phase A hole: implement DefaultElClassifier::classify in Phase B")
    }
}
