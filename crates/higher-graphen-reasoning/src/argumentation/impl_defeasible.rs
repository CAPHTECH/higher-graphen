//! Volatile BoDD Phase B implementation stub for priority-aware defeasible logic.

use super::spec::{ArgumentationOptions, DefeasibleEvaluator, DefeasibleReport, DefeasibleTheory};
use higher_graphen_core::Result;

/// Default deterministic priority-aware defeasible evaluator.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDefeasibleEvaluator;

impl DefeasibleEvaluator for DefaultDefeasibleEvaluator {
    fn evaluate(
        &self,
        _theory: &DefeasibleTheory,
        _options: &ArgumentationOptions,
    ) -> Result<DefeasibleReport> {
        todo!("BoDD Phase A hole: implement DefaultDefeasibleEvaluator::evaluate in Phase B")
    }
}
