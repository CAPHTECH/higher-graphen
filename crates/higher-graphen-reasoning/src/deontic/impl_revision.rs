//! Volatile BoDD Phase B implementation stub for entrenchment-ordered AGM belief revision.

use super::spec::{BeliefBase, BeliefReviser, RevisionOperation, RevisionReport};
use higher_graphen_core::Result;

/// Default deterministic AGM-inspired belief reviser.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultBeliefReviser;

impl BeliefReviser for DefaultBeliefReviser {
    fn apply(
        &self,
        _base: &BeliefBase,
        _operation: &RevisionOperation,
        _supersedes_lower_versions: bool,
    ) -> Result<RevisionReport> {
        todo!("BoDD Phase A hole: implement DefaultBeliefReviser::apply in Phase B")
    }
}
