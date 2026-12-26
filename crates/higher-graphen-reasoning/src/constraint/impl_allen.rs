//! Volatile BoDD Phase B implementation stub for Allen's 13-relation interval algebra.

use super::spec::{AllenNetwork, AllenRelationSet, AllenReport, AllenSolver};
use higher_graphen_core::Result;

/// Default deterministic Allen Interval Algebra solver with canonical 13x13 table and PC-2.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultAllenSolver;

impl AllenSolver for DefaultAllenSolver {
    fn converse(&self, _relations: AllenRelationSet) -> AllenRelationSet {
        todo!("BoDD Phase A hole: implement DefaultAllenSolver::converse in Phase B")
    }

    fn compose(&self, _left: AllenRelationSet, _right: AllenRelationSet) -> AllenRelationSet {
        todo!("BoDD Phase A hole: implement DefaultAllenSolver::compose in Phase B")
    }

    fn check_consistency(&self, _network: &AllenNetwork) -> Result<AllenReport> {
        todo!("BoDD Phase A hole: implement DefaultAllenSolver::check_consistency in Phase B")
    }
}
