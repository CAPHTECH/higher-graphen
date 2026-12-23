//! Incidence query selectors and validated space-store snapshot records.

use super::{Cell, Complex, Incidence, Space};
use higher_graphen_core::{Id, Provenance};
use serde::{Deserialize, Serialize};

/// Incidence query selectors supported by the in-memory store.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceQuery {
    /// Optional owning space filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Optional source cell filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_cell_id: Option<Id>,
    /// Optional target cell filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_cell_id: Option<Id>,
    /// Optional relation type filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation_type: Option<String>,
    /// Optional provenance `SourceRef.uri` filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_uri: Option<String>,
}

impl IncidenceQuery {
    /// Creates an unconstrained incidence query.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns this query with a space filter.
    #[must_use]
    pub fn in_space(mut self, space_id: Id) -> Self {
        self.space_id = Some(space_id);
        self
    }

    /// Returns this query with a source cell filter.
    #[must_use]
    pub fn from_cell(mut self, from_cell_id: Id) -> Self {
        self.from_cell_id = Some(from_cell_id);
        self
    }

    /// Returns this query with a target cell filter.
    #[must_use]
    pub fn to_cell(mut self, to_cell_id: Id) -> Self {
        self.to_cell_id = Some(to_cell_id);
        self
    }

    /// Returns this query with a relation type filter.
    #[must_use]
    pub fn of_relation_type(mut self, relation_type: impl Into<String>) -> Self {
        self.relation_type = Some(relation_type.into().trim().to_owned());
        self
    }

    /// Returns this query with a provenance source URI filter.
    #[must_use]
    pub fn with_source_uri(mut self, source_uri: impl Into<String>) -> Self {
        self.source_uri = Some(source_uri.into().trim().to_owned());
        self
    }

    pub(crate) fn matches(&self, incidence: &Incidence) -> bool {
        matches_opt_eq(&self.space_id, &incidence.space_id)
            && matches_opt_eq(&self.from_cell_id, &incidence.from_cell_id)
            && matches_opt_eq(&self.to_cell_id, &incidence.to_cell_id)
            && matches_opt_eq(&self.relation_type, &incidence.relation_type)
            && matches_source_uri(incidence.provenance.as_ref(), self.source_uri.as_deref())
    }
}

/// Serializable snapshot of an [`super::InMemorySpaceStore`].
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceSnapshot {
    /// Stored spaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<Space>,
    /// Stored cells across all spaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Cell>,
    /// Stored incidences across all spaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incidences: Vec<Incidence>,
    /// Stored complexes across all spaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub complexes: Vec<Complex>,
}

pub(crate) fn matches_opt_eq<T: PartialEq>(filter: &Option<T>, value: &T) -> bool {
    match filter {
        Some(expected) => expected == value,
        None => true,
    }
}

pub(crate) fn matches_source_uri(provenance: Option<&Provenance>, expected: Option<&str>) -> bool {
    match expected {
        Some(expected_uri) => {
            provenance.and_then(|item| item.source.uri.as_deref()) == Some(expected_uri)
        }
        None => true,
    }
}
