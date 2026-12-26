//! SkillMap Tutor: a zero-new-dependency adaptive CLI learning coach built on
//! HigherGraphen mathematical primitives.
//!
//! Combines five engines from `higher-graphen`:
//! 1. **Formal Concept Analysis (FCA)** to uncover prerequisite equivalence and
//!    skill-cluster structure.
//! 2. **Multi-claim Value of Information (VOI)** with binary entropy to pick the
//!    highest-leverage diagnostic question next.
//! 3. **Bayesian confidence updates** to maintain per-skill mastery estimates
//!    with prerequisite propagation.
//! 4. **Tropical max-plus DAG critical path** to compute minimum time-to-goal,
//!    slack, and sole bottleneck skills.
//! 5. **Submodular knapsack maximization** to pack the best review lessons into
//!    a fixed minute budget with diminishing-returns overlap handling.

pub mod engine;
pub mod model;
