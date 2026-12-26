//! Game-theoretic Hodge decomposition for finite N-player normal-form games.
//!
//! Lifts a [`NormalFormGame`] into a finite 2-complex [`StrategyGraph`] where
//! strategy profiles are 0-cells, unilateral deviations weighted by payoff delta
//! `du` are oriented 1-cells, and 2-player deviation squares are oriented 2-cells.
//! Decomposes the payoff flow via
//! [`higher_graphen_structure::space::hodge_decompose_1_chains`] to measure
//! `potential_closeness = ||grad||^2 / ||flow||^2`, enumerate pure Nash equilibria,
//! extract deterministic best-response cycle witnesses, and emit
//! [`crate::obstruction::Obstruction`] records when no pure Nash equilibrium exists.

mod exact;
mod exact_kronecker;
mod hodge;
mod model;
#[cfg(test)]
mod tests;
mod validate;

pub use hodge::{
    analyze_game, analyze_game_with_config, analyze_strategy_graph, BestResponseCycle,
    GameAnalysisConfig, GameAnalysisReport,
};
pub use model::{
    build_strategy_graph, DeviationEdge, DeviationSquare, NormalFormGame, StrategyGraph,
    MAX_LIFTED_GRAPH_BYTES, MAX_PROFILE_TABLE_BYTES,
};
