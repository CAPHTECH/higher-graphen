//! Reasoning primitives and engines for HigherGraphen.
//!
//! This crate groups validation and acceptance-oriented APIs that were
//! previously split across several small packages.

pub mod abstract_interpretation;
pub mod argumentation;
pub mod completion;
pub mod constraint;
pub mod correspondence;
pub mod deontic;
pub mod game;
pub mod gluing;
pub mod incidence;
pub mod invariant;
pub mod model_checking;
pub mod obstruction;
pub mod ontology;
pub mod optimization;
pub mod petri;
pub mod sat;
pub mod sheaf;
pub mod uncertainty;
