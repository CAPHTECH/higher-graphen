//! Atomic, domain-neutral patch types for updating a single space in a store.

use super::{Cell, Complex, Incidence};
use higher_graphen_core::Id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Policy governing removal of elements still referenced by other elements.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DanglingPolicy {
    /// Reject the entire patch when any removal would leave dangling references.
    #[default]
    Reject,
    /// Recursively remove higher-dimensional cofaces, dependent incidences, and complex memberships.
    Cascade,
}

/// One structural mutation operation inside a [`SpacePatch`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SpacePatchOp {
    /// Insert a new cell or replace an existing cell with the same identifier.
    UpsertCell {
        /// Cell value to insert or replace.
        cell: Cell,
    },
    /// Remove an existing cell by identifier.
    RemoveCell {
        /// Identifier of the cell to remove.
        cell_id: Id,
    },
    /// Insert a new incidence or replace an existing incidence with the same identifier.
    UpsertIncidence {
        /// Incidence value to insert or replace.
        incidence: Incidence,
    },
    /// Remove an existing incidence by identifier.
    RemoveIncidence {
        /// Identifier of the incidence to remove.
        incidence_id: Id,
    },
    /// Insert a new complex or replace an existing complex with the same identifier.
    UpsertComplex {
        /// Complex value to insert or replace.
        complex: Complex,
    },
    /// Remove an existing complex by identifier.
    RemoveComplex {
        /// Identifier of the complex to remove.
        complex_id: Id,
    },
}

/// Atomic batch of structural mutations targeting a single space.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpacePatch {
    /// Identifier of the target space.
    pub space_id: Id,
    /// Reference-integrity policy applied to removal operations.
    #[serde(default)]
    pub dangling_policy: DanglingPolicy,
    /// Ordered sequence of operations to apply on a staged copy of the store.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<SpacePatchOp>,
}

impl SpacePatch {
    /// Creates an empty patch targeting `space_id` with [`DanglingPolicy::Reject`].
    #[must_use]
    pub fn new(space_id: Id) -> Self {
        Self {
            space_id,
            dangling_policy: DanglingPolicy::Reject,
            operations: Vec::new(),
        }
    }

    /// Returns this patch with the supplied dangling-reference policy.
    #[must_use]
    pub fn with_dangling_policy(mut self, dangling_policy: DanglingPolicy) -> Self {
        self.dangling_policy = dangling_policy;
        self
    }

    /// Returns this patch with one operation appended.
    #[must_use]
    pub fn with_op(mut self, op: SpacePatchOp) -> Self {
        self.operations.push(op);
        self
    }

    /// Appends a cell upsert operation.
    #[must_use]
    pub fn upsert_cell(self, cell: Cell) -> Self {
        self.with_op(SpacePatchOp::UpsertCell { cell })
    }

    /// Appends a cell removal operation.
    #[must_use]
    pub fn remove_cell(self, cell_id: Id) -> Self {
        self.with_op(SpacePatchOp::RemoveCell { cell_id })
    }

    /// Appends an incidence upsert operation.
    #[must_use]
    pub fn upsert_incidence(self, incidence: Incidence) -> Self {
        self.with_op(SpacePatchOp::UpsertIncidence { incidence })
    }

    /// Appends an incidence removal operation.
    #[must_use]
    pub fn remove_incidence(self, incidence_id: Id) -> Self {
        self.with_op(SpacePatchOp::RemoveIncidence { incidence_id })
    }

    /// Appends a complex upsert operation.
    #[must_use]
    pub fn upsert_complex(self, complex: Complex) -> Self {
        self.with_op(SpacePatchOp::UpsertComplex { complex })
    }

    /// Appends a complex removal operation.
    #[must_use]
    pub fn remove_complex(self, complex_id: Id) -> Self {
        self.with_op(SpacePatchOp::RemoveComplex { complex_id })
    }

    /// Returns true when the patch contains no operations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }
}

/// Deterministic summary of net changes committed by applying a [`SpacePatch`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpacePatchReceipt {
    /// Target space modified by the patch.
    pub space_id: Id,
    /// Cell identifiers newly inserted into the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_cell_ids: Vec<Id>,
    /// Cell identifiers present before and after whose stored value changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updated_cell_ids: Vec<Id>,
    /// Cell identifiers removed from the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_cell_ids: Vec<Id>,
    /// Incidence identifiers newly inserted into the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_incidence_ids: Vec<Id>,
    /// Incidence identifiers present before and after whose stored value changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updated_incidence_ids: Vec<Id>,
    /// Incidence identifiers removed from the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_incidence_ids: Vec<Id>,
    /// Complex identifiers newly inserted into the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_complex_ids: Vec<Id>,
    /// Complex identifiers present before and after whose stored value changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updated_complex_ids: Vec<Id>,
    /// Complex identifiers removed from the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_complex_ids: Vec<Id>,
}

impl SpacePatchReceipt {
    /// Returns the sorted, deduplicated union of added, updated, and removed cell IDs.
    ///
    /// Directly compatible with `CheckInput::changed_cells` for incremental evaluation.
    #[must_use]
    pub fn changed_cell_ids(&self) -> Vec<Id> {
        self.added_cell_ids
            .iter()
            .chain(&self.updated_cell_ids)
            .chain(&self.removed_cell_ids)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Returns true when the patch produced no net changes to any element.
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.added_cell_ids.is_empty()
            && self.updated_cell_ids.is_empty()
            && self.removed_cell_ids.is_empty()
            && self.added_incidence_ids.is_empty()
            && self.updated_incidence_ids.is_empty()
            && self.removed_incidence_ids.is_empty()
            && self.added_complex_ids.is_empty()
            && self.updated_complex_ids.is_empty()
            && self.removed_complex_ids.is_empty()
    }
}
