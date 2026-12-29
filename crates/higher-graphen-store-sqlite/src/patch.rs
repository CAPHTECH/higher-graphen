//! Transactional `SpacePatch` execution matching `InMemorySpaceStore` semantics.

use crate::codec::{malformed, normalize_required, push_unique, sql_err, to_json, unique_ids};
use crate::patch_ops::{
    clear_space_elements, collect_cell_incidences, collect_complexes_for_cell,
    collect_complexes_for_incidence, collect_incoming_coboundary, delete_cell, delete_complex,
    delete_incidence, ensure_same_space, preserve_space_only_contexts, recompute_complex_max_dim,
    require_cell_in_space, sync_space_has_undirected, write_cell, write_complex, write_incidence,
    PatchTracker,
};
use crate::read::{get_cell, get_meta, get_space_row, require_space_exists};
use crate::resolution::{self, AcceptedResolution};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{
    Cell, Complex, ComplexType, DanglingPolicy, Dimension, Incidence, IncidenceOrientation, Space,
    SpacePatch, SpacePatchOp, SpacePatchReceipt,
};
use rusqlite::{params, Connection, Transaction};
use std::collections::BTreeSet;

/// Active SQLite write transaction allowing atomic graph patches and co-located
/// sidecar-table updates inside a single ACID commit.
pub struct SqliteSpaceTx<'a> {
    tx: Transaction<'a>,
}

impl<'a> SqliteSpaceTx<'a> {
    pub(crate) fn new(tx: Transaction<'a>) -> Self {
        Self { tx }
    }

    /// Returns the underlying SQLite connection for co-located app tables.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.tx
    }

    /// Creates an empty space inside this transaction.
    pub fn create_space(&mut self, space: Space) -> Result<Space> {
        create_space_conn(&self.tx, space)
    }

    /// Deletes all cells, incidences, and complexes in `space_id` while retaining the space row.
    pub fn clear_space(&mut self, space_id: &Id) -> Result<()> {
        require_space_exists(&self.tx, space_id)?;
        clear_space_elements(&self.tx, space_id)
    }

    /// Atomically applies a [`SpacePatch`] using a nested SQLite savepoint.
    pub fn apply_space_patch(&mut self, patch: SpacePatch) -> Result<SpacePatchReceipt> {
        let sp = self
            .tx
            .savepoint()
            .map_err(|err| sql_err("apply_patch.savepoint", err))?;
        let receipt = apply_patch_conn(&sp, patch)?;
        sp.commit()
            .map_err(|err| sql_err("apply_patch.savepoint_commit", err))?;
        Ok(receipt)
    }

    /// Writes a metadata key-value entry to `hg_meta` inside this transaction.
    pub fn set_meta(&mut self, key: &str, value: &str) -> Result<()> {
        set_meta_conn(&self.tx, key, value)
    }

    /// Reads a metadata value from `hg_meta` inside this transaction.
    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        get_meta(&self.tx, key)
    }

    /// Inserts or updates a persistent accepted resolution entry inside this transaction.
    pub fn upsert_accepted_resolution(&mut self, resolution: &AcceptedResolution) -> Result<()> {
        resolution::upsert_accepted_resolution(&self.tx, resolution)
    }

    /// Removes a persistent accepted resolution entry inside this transaction.
    pub fn remove_accepted_resolution(
        &mut self,
        space_id: &Id,
        resolution_key: &str,
    ) -> Result<bool> {
        resolution::remove_accepted_resolution(&self.tx, space_id, resolution_key)
    }

    /// Reads a persistent accepted resolution entry inside this transaction.
    pub fn get_accepted_resolution(
        &self,
        space_id: &Id,
        resolution_key: &str,
    ) -> Result<Option<AcceptedResolution>> {
        resolution::get_accepted_resolution(&self.tx, space_id, resolution_key)
    }

    /// Lists persistent accepted resolutions for `space_id` inside this transaction,
    /// optionally filtered by `from_cell_id` and/or `relation_type`.
    pub fn list_accepted_resolutions(
        &self,
        space_id: &Id,
        from_cell_id: Option<&Id>,
        relation_type: Option<&str>,
    ) -> Result<Vec<AcceptedResolution>> {
        resolution::list_accepted_resolutions(&self.tx, space_id, from_cell_id, relation_type)
    }

    /// Lists append-only accepted-resolution history rows inside this transaction.
    pub fn list_resolution_history(
        &self,
        space_id: &Id,
        resolution_key: Option<&str>,
    ) -> Result<Vec<resolution::ResolutionHistoryEntry>> {
        resolution::list_resolution_history(&self.tx, space_id, resolution_key)
    }

    /// Inserts or updates an evidence ledger record inside this transaction.
    pub fn upsert_evidence(
        &mut self,
        record: &higher_graphen_evidence::ledger::LedgerEvidenceRecord,
    ) -> Result<()> {
        crate::evidence::upsert_evidence(&self.tx, record)
    }

    /// Inserts or updates a batch of evidence ledger records inside this transaction.
    pub fn upsert_evidence_batch(
        &mut self,
        records: &[higher_graphen_evidence::ledger::LedgerEvidenceRecord],
    ) -> Result<()> {
        crate::evidence::upsert_evidence_batch(&self.tx, records)
    }

    /// Removes an evidence ledger record by identifier inside this transaction.
    pub fn remove_evidence(&mut self, space_id: &Id, evidence_id: &str) -> Result<bool> {
        crate::evidence::remove_evidence(&self.tx, space_id, evidence_id)
    }

    /// Removes all evidence ledger records of `kind` within `space_id`.
    pub fn remove_evidence_by_kind(&mut self, space_id: &Id, kind: &str) -> Result<usize> {
        crate::evidence::remove_evidence_by_kind(&self.tx, space_id, kind)
    }

    /// Lists append-only evidence history rows inside this transaction.
    pub fn list_evidence_history(
        &self,
        space_id: &Id,
        evidence_id: Option<&str>,
    ) -> Result<Vec<crate::evidence::EvidenceHistoryEntry>> {
        crate::evidence::list_evidence_history(&self.tx, space_id, evidence_id)
    }

    /// Registers or replaces a materialized reachability view and builds its rows.
    pub fn register_materialized_reach_view(
        &mut self,
        spec: &crate::mat_view::MaterializedReachSpec,
    ) -> Result<usize> {
        crate::mat_view::register_view(&self.tx, spec)
    }

    /// Removes a materialized reachability view and all of its rows.
    pub fn remove_materialized_reach_view(&mut self, space_id: &Id, view_id: &str) -> Result<bool> {
        crate::mat_view::remove_view(&self.tx, space_id, view_id)
    }

    /// Rebuilds all materialized reachability rows for `view_id` from scratch.
    pub fn rebuild_materialized_reach_view(
        &mut self,
        space_id: &Id,
        view_id: &str,
    ) -> Result<usize> {
        crate::mat_view::rebuild_view(&self.tx, space_id, view_id)
    }

    pub(crate) fn commit(self) -> Result<()> {
        self.tx.commit().map_err(|err| sql_err("tx.commit", err))
    }
}

pub(crate) fn set_meta_conn(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO hg_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|err| sql_err("set_meta", err))?;
    Ok(())
}

pub(crate) fn create_space_conn(conn: &Connection, mut space: Space) -> Result<Space> {
    space.name = normalize_required("name", space.name)?;
    ensure_empty("cell_ids", &space.cell_ids)?;
    ensure_empty("incidence_ids", &space.incidence_ids)?;
    ensure_empty("complex_ids", &space.complex_ids)?;
    space.context_ids = unique_ids(space.context_ids);
    if get_space_row(conn, &space.id)?.is_some() {
        return Err(malformed(
            "space_id",
            format!("identifier {} already exists in the store", space.id),
        ));
    }
    let ctx_json = to_json("create_space.contexts", &space.context_ids)?;
    conn.execute(
        "INSERT INTO hg_spaces (space_id, name, description, space_only_contexts_json) VALUES (?1, ?2, ?3, ?4)",
        params![space.id.as_str(), space.name, space.description, ctx_json],
    )
    .map_err(|err| sql_err("create_space.insert", err))?;
    Ok(space)
}

fn ensure_empty(field: &str, ids: &[Id]) -> Result<()> {
    if ids.is_empty() {
        Ok(())
    } else {
        Err(malformed(
            field,
            "store-owned membership lists must be populated through insert operations",
        ))
    }
}

fn apply_patch_conn(conn: &Connection, patch: SpacePatch) -> Result<SpacePatchReceipt> {
    require_space_exists(conn, &patch.space_id)?;
    let space_only = preserve_space_only_contexts(conn, &patch.space_id)?;
    let mut tracker = PatchTracker::for_connection(conn)?;
    let mut touched_cells = BTreeSet::new();
    for op in patch.operations {
        apply_op(
            conn,
            &patch.space_id,
            patch.dangling_policy,
            op,
            &mut tracker,
            &mut touched_cells,
        )?;
    }
    let space_only_json = to_json("update_space_only_contexts", &space_only)?;
    conn.execute(
        "UPDATE hg_spaces SET space_only_contexts_json = ?2 WHERE space_id = ?1",
        params![patch.space_id.as_str(), space_only_json],
    )
    .map_err(|err| sql_err("update_space_only_contexts", err))?;
    let (undirected_added, undirected_recheck) = tracker.undirected_flags();
    sync_space_has_undirected(conn, &patch.space_id, undirected_added, undirected_recheck)?;
    verify_touched_cells(conn, &patch.space_id, &touched_cells)?;
    crate::mat_view_sync::sync_views_for_patch(conn, &patch.space_id, &tracker.change_summary())?;
    Ok(tracker.into_receipt(&patch.space_id))
}

fn apply_op(
    conn: &Connection,
    space_id: &Id,
    policy: DanglingPolicy,
    op: SpacePatchOp,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    match op {
        SpacePatchOp::UpsertCell { cell } => {
            apply_upsert_cell(conn, space_id, cell, tracker, touched_cells)
        }
        SpacePatchOp::RemoveCell { cell_id } => {
            apply_remove_cell(conn, space_id, policy, &cell_id, tracker, touched_cells)
        }
        SpacePatchOp::UpsertIncidence { incidence } => {
            apply_upsert_incidence(conn, space_id, incidence, tracker)
        }
        SpacePatchOp::RemoveIncidence { incidence_id } => {
            apply_remove_incidence(conn, space_id, policy, &incidence_id, tracker)
        }
        SpacePatchOp::UpsertComplex { complex } => {
            apply_upsert_complex(conn, space_id, complex, tracker)
        }
        SpacePatchOp::RemoveComplex { complex_id } => {
            apply_remove_complex(conn, space_id, &complex_id, tracker)
        }
    }
}

fn apply_upsert_cell(
    conn: &Connection,
    space_id: &Id,
    mut cell: Cell,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    ensure_same_space("cell.space_id", &cell.id, &cell.space_id, space_id)?;
    cell.cell_type = normalize_required("cell_type", cell.cell_type)?;
    cell.boundary = unique_ids(cell.boundary);
    cell.coboundary = unique_ids(cell.coboundary);
    cell.context_ids = unique_ids(cell.context_ids);

    let prev = tracker.touch_cell(conn, &cell.id)?;
    let is_new = prev.is_none();
    let dim_changed = prepare_existing_cell(
        conn,
        space_id,
        &mut cell,
        prev.as_ref(),
        tracker,
        touched_cells,
    )?;
    let has_links = has_boundary_links(&cell) || prev.as_ref().is_some_and(has_boundary_links);
    if has_boundary_links(&cell) {
        validate_cell_refs(conn, &cell)?;
    }
    write_cell(conn, &cell, is_new)?;
    if has_links {
        touched_cells.insert(cell.id.clone());
    }
    if has_boundary_links(&cell) {
        register_boundary_inverses(conn, &cell, tracker, touched_cells)?;
    }
    if dim_changed {
        refresh_complexes_for_cell(conn, space_id, &cell.id, tracker)?;
    }
    tracker.record_cell_written(cell);
    Ok(())
}

fn has_boundary_links(cell: &Cell) -> bool {
    !cell.boundary.is_empty() || !cell.coboundary.is_empty()
}

fn prepare_existing_cell(
    conn: &Connection,
    space_id: &Id,
    cell: &mut Cell,
    prev: Option<&Cell>,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<bool> {
    let Some(old) = prev else {
        return Ok(false);
    };
    ensure_same_space("cell_id", &cell.id, &old.space_id, space_id)?;
    if !old.boundary.is_empty() {
        detach_boundary_inverses(conn, old, tracker, touched_cells)?;
    }
    for cob_id in collect_incoming_coboundary(conn, space_id, &cell.id)? {
        push_unique(&mut cell.coboundary, cob_id);
    }
    Ok(old.dimension != cell.dimension)
}

fn detach_boundary_inverses(
    conn: &Connection,
    cell: &Cell,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    for bnd_id in &cell.boundary {
        if let Some(mut boundary) = tracker.touch_cell(conn, bnd_id)? {
            boundary.coboundary.retain(|id| id != &cell.id);
            write_cell(conn, &boundary, false)?;
            touched_cells.insert(bnd_id.clone());
            tracker.record_cell_written(boundary);
        }
    }
    Ok(())
}

fn register_boundary_inverses(
    conn: &Connection,
    cell: &Cell,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    for bnd_id in &cell.boundary {
        let mut boundary = require_cell_in_space(conn, "boundary", bnd_id, &cell.space_id)?;
        tracker.touch_cell(conn, bnd_id)?;
        push_unique(&mut boundary.coboundary, cell.id.clone());
        write_cell(conn, &boundary, false)?;
        touched_cells.insert(bnd_id.clone());
        tracker.record_cell_written(boundary);
    }
    for cob_id in &cell.coboundary {
        let mut cob = require_cell_in_space(conn, "coboundary", cob_id, &cell.space_id)?;
        tracker.touch_cell(conn, cob_id)?;
        push_unique(&mut cob.boundary, cell.id.clone());
        write_cell(conn, &cob, false)?;
        touched_cells.insert(cob_id.clone());
        tracker.record_cell_written(cob);
    }
    Ok(())
}

fn validate_cell_refs(conn: &Connection, cell: &Cell) -> Result<()> {
    for bnd_id in &cell.boundary {
        let bnd = require_cell_in_space(conn, "boundary", bnd_id, &cell.space_id)?;
        if bnd.dimension >= cell.dimension {
            return Err(malformed(
                "boundary",
                "boundary cells must have lower dimension than the owning cell",
            ));
        }
    }
    for cob_id in &cell.coboundary {
        let cob = require_cell_in_space(conn, "coboundary", cob_id, &cell.space_id)?;
        if cob.dimension <= cell.dimension {
            return Err(malformed(
                "coboundary",
                "coboundary cells must have higher dimension than the owning cell",
            ));
        }
    }
    Ok(())
}

fn apply_remove_cell(
    conn: &Connection,
    space_id: &Id,
    policy: DanglingPolicy,
    cell_id: &Id,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    let existing = tracker.touch_cell(conn, cell_id)?.ok_or_else(|| {
        malformed(
            "cell_id",
            format!("identifier {cell_id} does not exist in the store"),
        )
    })?;
    ensure_same_space("cell_id", cell_id, &existing.space_id, space_id)?;

    let incs = collect_cell_incidences(conn, space_id, cell_id)?;
    let cobs = collect_incoming_coboundary(conn, space_id, cell_id)?;
    let cxs = collect_complexes_for_cell(conn, space_id, cell_id)?;
    let has_refs = !incs.is_empty() || !cobs.is_empty() || !cxs.is_empty();
    if has_refs && policy == DanglingPolicy::Reject {
        return Err(malformed(
            "cell_id",
            format!(
                "cannot remove cell {cell_id}: referenced by incidences {incs:?}, boundary cells {cobs:?}, complexes {cxs:?}"
            ),
        ));
    }
    if policy == DanglingPolicy::Cascade {
        return cascade_remove_cell(conn, space_id, cell_id, tracker, touched_cells);
    }

    detach_boundary_inverses(conn, &existing, tracker, touched_cells)?;
    detach_coboundary_inverses(conn, &existing, tracker, touched_cells)?;
    let removed_pk = delete_cell(conn, cell_id)?;
    touched_cells.remove(cell_id);
    tracker.record_cell_removed(cell_id, removed_pk);
    Ok(())
}

fn detach_coboundary_inverses(
    conn: &Connection,
    cell: &Cell,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    for cob_id in &cell.coboundary {
        if let Some(mut cob) = tracker.touch_cell(conn, cob_id)? {
            cob.boundary.retain(|id| id != &cell.id);
            write_cell(conn, &cob, false)?;
            touched_cells.insert(cob_id.clone());
            tracker.record_cell_written(cob);
        }
    }
    Ok(())
}

fn cascade_remove_cell(
    conn: &Connection,
    space_id: &Id,
    root_cell_id: &Id,
    tracker: &mut PatchTracker,
    touched_cells: &mut BTreeSet<Id>,
) -> Result<()> {
    let doomed_cells = collect_coface_closure(conn, space_id, root_cell_id)?;
    let mut doomed_incs = BTreeSet::new();
    let mut affected_cxs = BTreeSet::new();
    for cid in &doomed_cells {
        doomed_incs.extend(collect_cell_incidences(conn, space_id, cid)?);
        affected_cxs.extend(collect_complexes_for_cell(conn, space_id, cid)?);
    }
    for inc_id in &doomed_incs {
        affected_cxs.extend(collect_complexes_for_incidence(conn, space_id, inc_id)?);
        if let Some(existing_inc) = tracker.touch_incidence(conn, inc_id)? {
            if existing_inc.orientation == IncidenceOrientation::Undirected {
                tracker.mark_undirected_recheck();
            }
        }
        delete_incidence(conn, inc_id)?;
        tracker.record_incidence_removed(inc_id);
    }
    for cid in &doomed_cells {
        if let Some(cell) = tracker.touch_cell(conn, cid)? {
            detach_boundary_inverses(conn, &cell, tracker, touched_cells)?;
        }
    }
    strip_from_complexes(conn, &affected_cxs, &doomed_cells, &doomed_incs, tracker)?;
    for cid in &doomed_cells {
        touched_cells.remove(cid);
        let removed_pk = delete_cell(conn, cid)?;
        tracker.record_cell_removed(cid, removed_pk);
    }
    Ok(())
}

fn collect_coface_closure(
    conn: &Connection,
    space_id: &Id,
    root_cell_id: &Id,
) -> Result<BTreeSet<Id>> {
    let mut doomed = BTreeSet::new();
    let mut stack = vec![root_cell_id.clone()];
    while let Some(current) = stack.pop() {
        if doomed.insert(current.clone()) {
            stack.extend(collect_incoming_coboundary(conn, space_id, &current)?);
        }
    }
    Ok(doomed)
}

fn strip_from_complexes(
    conn: &Connection,
    cx_ids: &BTreeSet<Id>,
    doomed_cells: &BTreeSet<Id>,
    doomed_incs: &BTreeSet<Id>,
    tracker: &mut PatchTracker,
) -> Result<()> {
    for cx_id in cx_ids {
        let Some(mut cx) = tracker.touch_complex(conn, cx_id)? else {
            continue;
        };
        cx.cell_ids.retain(|id| !doomed_cells.contains(id));
        cx.incidence_ids.retain(|id| !doomed_incs.contains(id));
        cx.max_dimension = recompute_complex_max_dim(conn, &cx)?;
        write_complex(conn, &cx)?;
        tracker.record_complex_written(cx);
    }
    Ok(())
}

fn apply_upsert_incidence(
    conn: &Connection,
    space_id: &Id,
    mut inc: Incidence,
    tracker: &mut PatchTracker,
) -> Result<()> {
    ensure_same_space("incidence.space_id", &inc.id, &inc.space_id, space_id)?;
    inc.relation_type = normalize_required("relation_type", inc.relation_type)?;
    if let Some(prev) = tracker.touch_incidence(conn, &inc.id)? {
        ensure_same_space("incidence_id", &inc.id, &prev.space_id, space_id)?;
        if prev.orientation == IncidenceOrientation::Undirected
            && inc.orientation == IncidenceOrientation::Directed
        {
            tracker.mark_undirected_recheck();
        }
    }
    tracker.require_cell_space(conn, "from_cell_id", &inc.from_cell_id, space_id)?;
    tracker.require_cell_space(conn, "to_cell_id", &inc.to_cell_id, space_id)?;
    if let Some(weight) = inc.weight {
        if !weight.is_finite() {
            return Err(malformed("weight", "incidence weight must be finite"));
        }
    }
    if inc.orientation == IncidenceOrientation::Undirected {
        tracker.mark_undirected_added();
    }
    write_incidence(conn, &inc)?;
    tracker.record_incidence_written(inc);
    Ok(())
}

fn apply_remove_incidence(
    conn: &Connection,
    space_id: &Id,
    policy: DanglingPolicy,
    incidence_id: &Id,
    tracker: &mut PatchTracker,
) -> Result<()> {
    let existing = tracker
        .touch_incidence(conn, incidence_id)?
        .ok_or_else(|| {
            malformed(
                "incidence_id",
                format!("identifier {incidence_id} does not exist in the store"),
            )
        })?;
    ensure_same_space("incidence_id", incidence_id, &existing.space_id, space_id)?;
    let cxs = collect_complexes_for_incidence(conn, space_id, incidence_id)?;
    if !cxs.is_empty() && policy == DanglingPolicy::Reject {
        return Err(malformed(
            "incidence_id",
            format!("cannot remove incidence {incidence_id}: referenced by complexes {cxs:?}"),
        ));
    }
    for cx_id in cxs {
        if let Some(mut cx) = tracker.touch_complex(conn, &cx_id)? {
            cx.incidence_ids.retain(|id| id != incidence_id);
            write_complex(conn, &cx)?;
            tracker.record_complex_written(cx);
        }
    }
    if existing.orientation == IncidenceOrientation::Undirected {
        tracker.mark_undirected_recheck();
    }
    delete_incidence(conn, incidence_id)?;
    tracker.record_incidence_removed(incidence_id);
    Ok(())
}

fn apply_upsert_complex(
    conn: &Connection,
    space_id: &Id,
    mut cx: Complex,
    tracker: &mut PatchTracker,
) -> Result<()> {
    ensure_same_space("complex.space_id", &cx.id, &cx.space_id, space_id)?;
    cx.name = normalize_required("name", cx.name)?;
    cx.complex_type = match cx.complex_type {
        ComplexType::Custom(ext) => ComplexType::custom(ext)?,
        built_in => built_in,
    };
    cx.cell_ids = unique_ids(cx.cell_ids);
    cx.incidence_ids = unique_ids(cx.incidence_ids);
    if let Some(prev) = tracker.touch_complex(conn, &cx.id)? {
        ensure_same_space("complex_id", &cx.id, &prev.space_id, space_id)?;
    }
    cx.max_dimension = validate_complex_refs(conn, &cx, tracker)?;
    write_complex(conn, &cx)?;
    tracker.record_complex_written(cx);
    Ok(())
}

fn validate_complex_refs(
    conn: &Connection,
    cx: &Complex,
    tracker: &mut PatchTracker,
) -> Result<Dimension> {
    for inc_id in &cx.incidence_ids {
        let inc = tracker.touch_incidence(conn, inc_id)?.ok_or_else(|| {
            malformed(
                "incidence_ids",
                format!("identifier {inc_id} does not exist in the store"),
            )
        })?;
        ensure_same_space("incidence_ids", inc_id, &inc.space_id, &cx.space_id)?;
        if !cx.cell_ids.contains(&inc.from_cell_id) || !cx.cell_ids.contains(&inc.to_cell_id) {
            return Err(malformed(
                "incidence_ids",
                format!("incidence {inc_id} endpoints must both be included in complex cell_ids"),
            ));
        }
    }
    let mut max_dim = 0;
    for cell_id in &cx.cell_ids {
        let cell = require_cell_in_space(conn, "cell_ids", cell_id, &cx.space_id)?;
        max_dim = max_dim.max(cell.dimension);
    }
    Ok(max_dim)
}

fn apply_remove_complex(
    conn: &Connection,
    space_id: &Id,
    complex_id: &Id,
    tracker: &mut PatchTracker,
) -> Result<()> {
    let existing = tracker.touch_complex(conn, complex_id)?.ok_or_else(|| {
        malformed(
            "complex_id",
            format!("identifier {complex_id} does not exist in the store"),
        )
    })?;
    ensure_same_space("complex_id", complex_id, &existing.space_id, space_id)?;
    delete_complex(conn, complex_id)?;
    tracker.record_complex_removed(complex_id);
    Ok(())
}

fn refresh_complexes_for_cell(
    conn: &Connection,
    space_id: &Id,
    cell_id: &Id,
    tracker: &mut PatchTracker,
) -> Result<()> {
    for cx_id in collect_complexes_for_cell(conn, space_id, cell_id)? {
        if let Some(mut cx) = tracker.touch_complex(conn, &cx_id)? {
            cx.max_dimension = recompute_complex_max_dim(conn, &cx)?;
            write_complex(conn, &cx)?;
            tracker.record_complex_written(cx);
        }
    }
    Ok(())
}

fn verify_touched_cells(
    conn: &Connection,
    space_id: &Id,
    touched_cells: &BTreeSet<Id>,
) -> Result<()> {
    for cell_id in touched_cells {
        let Some(cell) = get_cell(conn, cell_id)? else {
            continue;
        };
        validate_cell_refs(conn, &cell)?;
        verify_inverse_links(conn, space_id, &cell)?;
    }
    Ok(())
}

fn verify_inverse_links(conn: &Connection, space_id: &Id, cell: &Cell) -> Result<()> {
    for bnd_id in &cell.boundary {
        let bnd = require_cell_in_space(conn, "boundary", bnd_id, space_id)?;
        if !bnd.coboundary.contains(&cell.id) {
            return Err(malformed(
                "coboundary",
                format!(
                    "boundary cell {bnd_id} is missing inverse coboundary link to {}",
                    cell.id
                ),
            ));
        }
    }
    for cob_id in &cell.coboundary {
        let cob = require_cell_in_space(conn, "coboundary", cob_id, space_id)?;
        if !cob.boundary.contains(&cell.id) {
            return Err(malformed(
                "boundary",
                format!(
                    "coboundary cell {cob_id} is missing inverse boundary link to {}",
                    cell.id
                ),
            ));
        }
    }
    Ok(())
}
