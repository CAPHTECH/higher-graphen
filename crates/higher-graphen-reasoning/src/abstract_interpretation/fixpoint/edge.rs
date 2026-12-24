//! Edge transfer type for the monotone least-fixpoint engine.

use super::types::AbstractElement;
use higher_graphen_core::Id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One directed edge with a monotone `gen`-only transfer.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AbstractEdge {
    /// Successor node reached by this edge.
    pub target_node_id: Id,
    /// Concrete identifiers introduced into both the must-set and may-set.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub gen_definite: BTreeSet<Id>,
    /// Concrete identifiers introduced into the may-set only.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub gen_possible: BTreeSet<Id>,
    /// When true, incoming definite identifiers are demoted to possible-only across this edge.
    #[serde(default, skip_serializing_if = "is_false")]
    pub demote_definite: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl AbstractEdge {
    /// Creates an identity-transfer edge (no introduced identifiers).
    #[must_use]
    pub fn new(target_node_id: Id) -> Self {
        Self {
            target_node_id,
            gen_definite: BTreeSet::new(),
            gen_possible: BTreeSet::new(),
            demote_definite: false,
        }
    }

    /// Returns this edge with concrete identifiers added to the must-set and may-set.
    #[must_use]
    pub fn with_gen_definite(mut self, gen_definite: impl IntoIterator<Item = Id>) -> Self {
        self.gen_definite = gen_definite.into_iter().collect();
        self
    }

    /// Returns this edge with concrete identifiers added to the may-set only.
    #[must_use]
    pub fn with_gen_possible(mut self, gen_possible: impl IntoIterator<Item = Id>) -> Self {
        self.gen_possible = gen_possible.into_iter().collect();
        self
    }

    /// Returns this edge configured to demote incoming definite members to possible-only.
    #[must_use]
    pub fn with_demote_definite(mut self, demote_definite: bool) -> Self {
        self.demote_definite = demote_definite;
        self
    }

    /// Applies the monotone transfer `f_edge` to an incoming state.
    ///
    /// When `demote_definite` is true, incoming must-set members are dropped from the
    /// must-set while remaining in the may-set. `gen_definite` is unioned into both sets;
    /// `gen_possible` is unioned into the may-set only.
    pub(super) fn transfer(&self, result_id: Id, incoming: &AbstractElement) -> AbstractElement {
        let mut definite = if self.demote_definite {
            BTreeSet::new()
        } else {
            incoming.definite_concrete_ids.clone()
        };
        definite.extend(self.gen_definite.iter().cloned());
        let mut possible = incoming.possible_concrete_ids.clone();
        possible.extend(self.gen_definite.iter().cloned());
        possible.extend(self.gen_possible.iter().cloned());

        let mut state = AbstractElement::new(
            result_id,
            incoming.domain.clone(),
            possible,
            incoming.soundness,
        );
        state.definite_concrete_ids = definite;
        state.source_ids = incoming.source_ids.clone();
        state
    }
}
