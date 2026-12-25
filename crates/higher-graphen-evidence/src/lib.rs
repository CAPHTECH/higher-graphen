//! Evidence and justification primitives for HigherGraphen.
//!
//! Confidence updates, causal claims, and prover bridge records remain separate
//! conceptual modules under one package boundary.

pub mod causal;
pub mod confidence;
pub mod ledger;
pub mod prover;
