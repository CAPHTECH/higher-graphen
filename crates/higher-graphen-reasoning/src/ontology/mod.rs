//! Polynomial-time `EL_bot` description logic classifier and ABox consistency checker.
//!
//! Persistent BoDD boundary (`mod.rs`, `spec.rs`, `conformance.rs`) is separated
//! from volatile implementation modules (`impl_classifier.rs`, `impl_justify.rs`).

pub mod conformance;
mod impl_classifier;
mod impl_justify;
pub mod spec;

pub use impl_classifier::DefaultElClassifier;
pub use impl_justify::minimize_justification;
pub use spec::*;

use higher_graphen_core::Result;

/// Classifies an `EL_bot` ontology using [`DefaultElClassifier`].
pub fn classify_el_ontology(
    ontology: &ElOntology,
    options: &OntologyOptions,
) -> Result<OntologyReport> {
    DefaultElClassifier.classify(ontology, options)
}
