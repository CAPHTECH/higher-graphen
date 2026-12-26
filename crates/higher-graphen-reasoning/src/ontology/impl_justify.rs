//! Volatile BoDD Phase B implementation for minimal justification extraction.

use higher_graphen_core::Id;
use std::collections::BTreeSet;

/// Deletion-minimizes a candidate axiom set while preserving a contradiction predicate.
pub fn minimize_justification<F>(candidates: &BTreeSet<Id>, mut still_conflicts: F) -> BTreeSet<Id>
where
    F: FnMut(&BTreeSet<Id>) -> bool,
{
    let mut current = candidates.clone();
    for cid in candidates {
        current.remove(cid);
        if !still_conflicts(&current) {
            current.insert(cid.clone());
        }
    }
    current
}
