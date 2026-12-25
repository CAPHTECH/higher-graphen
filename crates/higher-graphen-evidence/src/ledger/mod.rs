//! Domain-neutral evidence ledger records and fail-closed assurance lattice evaluation.
//!
//! Keeps evidence ingestion strictly separate from acceptance (`ReviewStatus::Unreviewed`
//! by default) and computes conservative per-subject assurance tiers under staleness
//! watermarks, snapshot tie-breaking, and scope-level violation propagation.

mod assurance;
mod model;

pub use assurance::{
    evaluate_assurance, is_record_fresh, select_latest_coverage_snapshots, AssuranceCounts,
    AssuranceEvalConfig, AssuranceReport, AssuranceSubject, SymbolAssuranceEntry,
};
pub use model::{
    AssuranceTier, EvidenceQuery, EvidenceVerdict, LedgerEvidenceRecord, VerificationScope,
    Watermark,
};

#[cfg(test)]
mod tests;
