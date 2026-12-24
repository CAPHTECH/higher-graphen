//! Storage-backend-neutral read and write traits for HigherGraphen spaces.

use super::{
    normalize_required, Cell, CellQuery, Complex, DanglingPolicy, InMemorySpaceStore, Incidence,
    IncidenceOrientation, IncidenceQuery, Space, SpacePatch, SpacePatchOp, SpacePatchReceipt,
    SpaceSnapshot, TraversalDirection,
};
use higher_graphen_core::{Id, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Read-only storage adapter interface for spaces, cells, incidences, and complexes.
///
/// Structural traversal, graph analytics, and reasoning engines accept any
/// `SpaceReader` so they can operate directly on in-memory or persistent stores.
pub trait SpaceReader {
    /// Returns a space by identifier, if present.
    fn get_space(&self, id: &Id) -> Result<Option<Space>>;

    /// Returns a cell by identifier, if present.
    fn get_cell(&self, id: &Id) -> Result<Option<Cell>>;

    /// Returns an incidence by identifier, if present.
    fn get_incidence(&self, id: &Id) -> Result<Option<Incidence>>;

    /// Returns a complex by identifier, if present.
    fn get_complex(&self, id: &Id) -> Result<Option<Complex>>;

    /// Lists all spaces sorted deterministically by space identifier.
    fn list_spaces(&self) -> Result<Vec<Space>>;

    /// Returns all cells matching every selector in `query`, sorted by cell identifier.
    fn query_cells_view(&self, query: &CellQuery) -> Result<Vec<Cell>>;

    /// Returns all incidences matching every selector in `query`, sorted by incidence identifier.
    fn query_incidences_view(&self, query: &IncidenceQuery) -> Result<Vec<Incidence>>;

    /// Returns all cells belonging to `space_id`, sorted by cell identifier.
    fn list_cells_in_space(&self, space_id: &Id) -> Result<Vec<Cell>>;

    /// Returns all incidences belonging to `space_id`, sorted by incidence identifier.
    fn list_incidences_in_space(&self, space_id: &Id) -> Result<Vec<Incidence>>;

    /// Returns all complexes belonging to `space_id`, sorted by complex identifier.
    fn list_complexes_in_space(&self, space_id: &Id) -> Result<Vec<Complex>>;

    /// Returns incidences in `space_id` traversable from `cell_id` under `direction`.
    ///
    /// For [`IncidenceOrientation::Directed`] edges, `Outgoing` matches `from_cell_id == cell_id`,
    /// `Incoming` matches `to_cell_id == cell_id`, and `Both` matches either endpoint.
    /// For [`IncidenceOrientation::Undirected`] edges, either endpoint matches regardless of
    /// `direction`. An empty `relation_types` slice allows all relation types. Results are
    /// sorted deterministically by incidence identifier.
    fn incident_edges(
        &self,
        space_id: &Id,
        cell_id: &Id,
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<Vec<Incidence>>;

    /// Returns incidences in `space_id` traversable from each cell in `cell_ids` under
    /// `direction`, keyed by cell identifier.
    ///
    /// For every unique identifier in `cell_ids`, the returned map contains an entry
    /// matching [`Self::incident_edges`] (possibly empty), sorted deterministically by
    /// incidence identifier.
    fn incident_edges_batch(
        &self,
        space_id: &Id,
        cell_ids: &[Id],
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<BTreeMap<Id, Vec<Incidence>>> {
        let mut out = BTreeMap::new();
        for cell_id in cell_ids {
            if !out.contains_key(cell_id) {
                let edges = self.incident_edges(space_id, cell_id, direction, relation_types)?;
                out.insert(cell_id.clone(), edges);
            }
        }
        Ok(out)
    }

    /// Returns the number of cells stored in `space_id`.
    fn count_cells_in_space(&self, space_id: &Id) -> Result<usize> {
        Ok(self.list_cells_in_space(space_id)?.len())
    }

    /// Exports a deterministic serializable snapshot of all stored spaces and elements.
    fn export_snapshot(&self) -> Result<SpaceSnapshot>;
}

/// Mutating storage adapter interface layered on top of [`SpaceReader`].
pub trait SpaceWriter: SpaceReader {
    /// Creates a new empty space and returns the normalized stored value.
    fn create_space(&mut self, space: Space) -> Result<Space>;

    /// Atomically applies a [`SpacePatch`] and returns its deterministic receipt.
    fn apply_space_patch(&mut self, patch: SpacePatch) -> Result<SpacePatchReceipt>;

    /// Builds a deterministic [`SpacePatch`] that replaces all cells and incidences
    /// in `space_id` whose provenance `source.uri` equals `source_uri`.
    fn build_replace_origin_patch(
        &self,
        space_id: Id,
        source_uri: &str,
        new_cells: Vec<Cell>,
        new_incidences: Vec<Incidence>,
        dangling_policy: DanglingPolicy,
    ) -> Result<SpacePatch> {
        build_replace_origin_patch_from_reader(
            self,
            space_id,
            source_uri,
            new_cells,
            new_incidences,
            dangling_policy,
        )
    }
}

/// Builds a deterministic [`SpacePatch`] replacing every cell and incidence in
/// `space_id` tagged with `source_uri`, using only [`SpaceReader`] queries.
pub fn build_replace_origin_patch_from_reader<S: SpaceReader + ?Sized>(
    reader: &S,
    space_id: Id,
    source_uri: &str,
    new_cells: Vec<Cell>,
    new_incidences: Vec<Incidence>,
    dangling_policy: DanglingPolicy,
) -> Result<SpacePatch> {
    if reader.get_space(&space_id)?.is_none() {
        return Err(super::missing("space_id", &space_id));
    }
    let uri = normalize_required("source_uri", source_uri.to_owned())?;
    let existing_cells = reader.query_cells_view(
        &CellQuery::new()
            .in_space(space_id.clone())
            .with_source_uri(uri.clone()),
    )?;
    let existing_incidences = reader.query_incidences_view(
        &IncidenceQuery::new()
            .in_space(space_id.clone())
            .with_source_uri(uri),
    )?;

    let keep_cell_ids: BTreeSet<Id> = new_cells.iter().map(|cell| cell.id.clone()).collect();
    let keep_inc_ids: BTreeSet<Id> = new_incidences.iter().map(|inc| inc.id.clone()).collect();

    let mut patch = SpacePatch::new(space_id).with_dangling_policy(dangling_policy);
    append_removed_incidences(&mut patch, existing_incidences, &keep_inc_ids);
    append_upserted_cells(&mut patch, new_cells);
    append_removed_cells(&mut patch, existing_cells, &keep_cell_ids);
    append_upserted_incidences(&mut patch, new_incidences);
    Ok(patch)
}

/// Returns true when `incidence` is traversable from `cell_id` under `direction`.
#[must_use]
pub fn incidence_matches_traversal(
    incidence: &Incidence,
    cell_id: &Id,
    direction: TraversalDirection,
) -> bool {
    match incidence.orientation {
        IncidenceOrientation::Undirected => {
            &incidence.from_cell_id == cell_id || &incidence.to_cell_id == cell_id
        }
        IncidenceOrientation::Directed => match direction {
            TraversalDirection::Outgoing => &incidence.from_cell_id == cell_id,
            TraversalDirection::Incoming => &incidence.to_cell_id == cell_id,
            TraversalDirection::Both => {
                &incidence.from_cell_id == cell_id || &incidence.to_cell_id == cell_id
            }
        },
    }
}

impl SpaceReader for InMemorySpaceStore {
    fn get_space(&self, id: &Id) -> Result<Option<Space>> {
        Ok(self.space(id).cloned())
    }

    fn get_cell(&self, id: &Id) -> Result<Option<Cell>> {
        Ok(self.cell(id).cloned())
    }

    fn get_incidence(&self, id: &Id) -> Result<Option<Incidence>> {
        Ok(self.incidence(id).cloned())
    }

    fn get_complex(&self, id: &Id) -> Result<Option<Complex>> {
        Ok(self.complex(id).cloned())
    }

    fn list_spaces(&self) -> Result<Vec<Space>> {
        Ok(self.spaces.values().cloned().collect())
    }

    fn query_cells_view(&self, query: &CellQuery) -> Result<Vec<Cell>> {
        Ok(self.query_cells(query))
    }

    fn query_incidences_view(&self, query: &IncidenceQuery) -> Result<Vec<Incidence>> {
        Ok(self.query_incidences(query))
    }

    fn list_cells_in_space(&self, space_id: &Id) -> Result<Vec<Cell>> {
        self.cells_in_space(space_id)
    }

    fn list_incidences_in_space(&self, space_id: &Id) -> Result<Vec<Incidence>> {
        self.incidences_in_space(space_id)
    }

    fn list_complexes_in_space(&self, space_id: &Id) -> Result<Vec<Complex>> {
        if self.space(space_id).is_none() {
            return Err(super::missing("space_id", space_id));
        }
        Ok(self
            .complexes
            .values()
            .filter(|cx| &cx.space_id == space_id)
            .cloned()
            .collect())
    }

    fn incident_edges(
        &self,
        space_id: &Id,
        cell_id: &Id,
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<Vec<Incidence>> {
        let Some(space) = self.spaces.get(space_id) else {
            return Ok(Vec::new());
        };
        let mut out: Vec<Incidence> = space
            .incidence_ids
            .iter()
            .filter_map(|inc_id| self.incidences.get(inc_id))
            .filter(|inc| allows_relation(relation_types, &inc.relation_type))
            .filter(|inc| incidence_matches_traversal(inc, cell_id, direction))
            .cloned()
            .collect();
        out.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(out)
    }

    fn count_cells_in_space(&self, space_id: &Id) -> Result<usize> {
        Ok(self
            .spaces
            .get(space_id)
            .map_or(0, |space| space.cell_ids.len()))
    }

    fn export_snapshot(&self) -> Result<SpaceSnapshot> {
        Ok(self.snapshot())
    }
}

impl SpaceWriter for InMemorySpaceStore {
    fn create_space(&mut self, space: Space) -> Result<Space> {
        self.insert_space(space)
    }

    fn apply_space_patch(&mut self, patch: SpacePatch) -> Result<SpacePatchReceipt> {
        self.apply_patch(patch)
    }
}

fn allows_relation(relation_types: &[String], relation_type: &str) -> bool {
    relation_types.is_empty()
        || relation_types
            .iter()
            .any(|allowed| allowed == relation_type)
}

fn append_removed_incidences(
    patch: &mut SpacePatch,
    existing: Vec<Incidence>,
    keep_ids: &BTreeSet<Id>,
) {
    let mut ids: Vec<Id> = existing
        .into_iter()
        .map(|inc| inc.id)
        .filter(|id| !keep_ids.contains(id))
        .collect();
    ids.sort();
    for id in ids {
        patch
            .operations
            .push(SpacePatchOp::RemoveIncidence { incidence_id: id });
    }
}

fn append_upserted_cells(patch: &mut SpacePatch, mut new_cells: Vec<Cell>) {
    new_cells.sort_by(|left, right| {
        left.dimension
            .cmp(&right.dimension)
            .then_with(|| left.id.cmp(&right.id))
    });
    for cell in new_cells {
        patch.operations.push(SpacePatchOp::UpsertCell { cell });
    }
}

fn append_removed_cells(patch: &mut SpacePatch, existing: Vec<Cell>, keep_ids: &BTreeSet<Id>) {
    let mut doomed: Vec<Cell> = existing
        .into_iter()
        .filter(|cell| !keep_ids.contains(&cell.id))
        .collect();
    doomed.sort_by(|left, right| {
        Reverse(left.dimension)
            .cmp(&Reverse(right.dimension))
            .then_with(|| left.id.cmp(&right.id))
    });
    for cell in doomed {
        patch
            .operations
            .push(SpacePatchOp::RemoveCell { cell_id: cell.id });
    }
}

fn append_upserted_incidences(patch: &mut SpacePatch, mut new_incidences: Vec<Incidence>) {
    new_incidences.sort_by(|left, right| left.id.cmp(&right.id));
    for incidence in new_incidences {
        patch
            .operations
            .push(SpacePatchOp::UpsertIncidence { incidence });
    }
}
