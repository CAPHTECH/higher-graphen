//! Volatile BoDD Phase B implementation for dual-theory defeasible comparison.

use super::spec::{
    ArgumentationOptions, DefeasibleComparator, DefeasibleComparisonInput,
    DefeasibleComparisonReport,
};
use super::DefaultDefeasibleEvaluator;
use higher_graphen_core::Result;

impl DefeasibleComparator for DefaultDefeasibleEvaluator {
    fn compare(
        &self,
        _input: &DefeasibleComparisonInput,
        _options: &ArgumentationOptions,
    ) -> Result<DefeasibleComparisonReport> {
        todo!("BoDD Phase B: implement DefeasibleComparator")
    }
}
