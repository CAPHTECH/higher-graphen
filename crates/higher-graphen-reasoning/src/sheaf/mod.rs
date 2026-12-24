//! Cellular sheaf cohomology (`H^0`, `H^1`) over `F_2` and real-valued sheaf Laplacian energy.

mod solver;
#[cfg(test)]
mod tests;
mod typed;
#[cfg(test)]
mod typed_tests;

pub use solver::{
    analyze_sheaf_cohomology, evaluate_sheaf_laplacian_energy, CellularSheaf, EdgeRestriction,
    SheafCohomologyReport, SheafEnergyReport,
};
pub use typed::{
    analyze_typed_effect_sheaf, EffectLayerSheafInput, TypedCallEdge, TypedNodeStalk,
    TypedSheafReport, TypedSheafViolation, TypedSheafViolationKind, EFFECT_DB, EFFECT_IO,
    EFFECT_PANIC, EFFECT_UNSAFE,
};
