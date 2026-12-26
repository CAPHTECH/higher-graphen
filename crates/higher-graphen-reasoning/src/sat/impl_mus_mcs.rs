//! Volatile BoDD Phase B implementation stub for MUS/MCS extraction.

use super::spec::{CnfFormula, McsReport, MusMcsExtractor, MusReport, SatOptions};
use higher_graphen_core::Result;

/// Default deterministic MUS and bounded MCS extractor.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultMusMcsExtractor;

impl MusMcsExtractor for DefaultMusMcsExtractor {
    fn extract_mus(
        &self,
        _formula: &CnfFormula,
        _options: &SatOptions,
    ) -> Result<Option<MusReport>> {
        todo!("BoDD Phase A hole: implement DefaultMusMcsExtractor::extract_mus in Phase B")
    }

    fn enumerate_mcs(&self, _formula: &CnfFormula, _options: &SatOptions) -> Result<McsReport> {
        todo!("BoDD Phase A hole: implement DefaultMusMcsExtractor::enumerate_mcs in Phase B")
    }
}
