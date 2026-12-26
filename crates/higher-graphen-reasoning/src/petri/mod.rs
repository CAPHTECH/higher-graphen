//! Resource-sensitive Petri nets with exact P/T-invariants, bounded reachability,
//! Karp-Miller coverability analysis, deadlock/starvation/unbounded witnesses,
//! and obstruction conversion.

mod coverability;
mod coverability_engine;
mod invariants;
mod invariants_hnf;
mod model;
mod obstruction;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_coverability;

pub use coverability::{
    analyze_coverability, check_forbidden_markings, explore_bounded_reachability, find_deadlocks,
    find_starvation, find_unbounded_places, BoundedReachabilityReport, CoverabilityEdge,
    CoverabilityNode, CoverabilityOptions, CoverabilityReport, CoverabilityStatus, DeadlockWitness,
    ForbiddenMarkingRule, ForbiddenMarkingWitness, StarvationFinding, StarvationKind,
    StarvationReport, UnboundedFinding, WitnessKind,
};
pub use invariants::{
    check_marking_conservation, compute_p_invariant_basis, compute_t_invariant_basis,
    normalize_int_vector, verify_p_invariant, verify_p_invariant_rational, verify_t_invariant,
    verify_t_invariant_rational, verify_t_invariant_reproduction, ConservationCheck,
    InvariantVerificationReport, PInvariant, Rational, TInvariant, TInvariantReproductionReport,
};
pub use model::{
    ExtendedToken, FiringStep, Marking, OmegaMarking, PetriNet, Place, TraceReplayReport,
    Transition,
};
pub use obstruction::{
    coverability_report_to_obstructions, deadlock_to_obstruction, forbidden_marking_to_obstruction,
    starvation_to_obstruction, unbounded_to_obstruction, PetriObstructionContext,
};
