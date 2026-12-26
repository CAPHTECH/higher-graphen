//! Conditional deontic logic (`O`/`P`/`F`) norm-conflict checker and versioned
//! entrenchment-ordered AGM belief revision.
//!
//! Persistent BoDD boundary (`mod.rs`, `spec.rs`, `conformance.rs`) is separated
//! from volatile implementation modules (`impl_deontic.rs`, `impl_revision.rs`).

pub mod conformance;
mod impl_deontic;
mod impl_revision;
pub mod spec;

pub use impl_deontic::DefaultDeonticChecker;
pub use impl_revision::DefaultBeliefReviser;
pub use spec::*;

use higher_graphen_core::Result;

/// Checks normative consistency using [`DefaultDeonticChecker`].
pub fn check_deontic_norms(
    norms: &[DeonticNorm],
    context: &DeonticContext,
) -> Result<DeonticReport> {
    DefaultDeonticChecker.check(norms, context)
}

/// Applies an AGM-inspired revision operation using [`DefaultBeliefReviser`].
pub fn revise_belief_base(
    base: &BeliefBase,
    operation: &RevisionOperation,
    supersedes_lower_versions: bool,
) -> Result<RevisionReport> {
    DefaultBeliefReviser.apply(base, operation, supersedes_lower_versions)
}
