//! Low-level SQLite write primitives and in-memory touch-tracked diffing for `SpacePatch` (Schema v3).

use crate::codec::{encode_orientation, encode_provenance, malformed, sql_err, to_json};
use crate::read::{get_cell, get_complex, get_incidence, load_ids_i64};
use crate::surrogate::{
    cell_pk_and_space_id, cell_pk_opt, intern_uri_opt, require_cell_pk, require_space_pk,
    space_pk_opt,
};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{Cell, Complex, Dimension, Incidence, SpacePatchReceipt};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct EntityTracker<V> {
    empty_table: bool,
    before: BTreeMap<Id, Option<V>>,
    after: BTreeMap<Id, Option<V>>,
}

impl<V: Clone + PartialEq> EntityTracker<V> {
    fn new(empty_table: bool) -> Self {
        Self {
            empty_table,
            before: BTreeMap::new(),
            after: BTreeMap::new(),
        }
    }

    fn touch(&mut self, id: &Id, load: impl FnOnce(&Id) -> Result<Option<V>>) -> Result<Option<V>> {
        if let Some(current) = self.after.get(id) {
            return Ok(current.clone());
        }
        let prev = if self.empty_table { None } else { load(id)? };
        self.before
            .entry(id.clone())
            .or_insert_with(|| prev.clone());
        Ok(prev)
    }

    fn record_after(&mut self, id: Id, value: Option<V>) {
        self.after.insert(id, value);
    }

    fn changed_pairs(&self) -> Vec<(Option<V>, Option<V>)> {
        let mut out = Vec::new();
        for (id, before) in &self.before {
            let after = self
                .after
                .get(id)
                .cloned()
                .unwrap_or_else(|| before.clone());
            if before != &after {
                out.push((before.clone(), after));
            }
        }
        out
    }

    fn changed_ids(&self) -> BTreeSet<Id> {
        let mut out = BTreeSet::new();
        for (id, before) in &self.before {
            let after = self
                .after
                .get(id)
                .cloned()
                .unwrap_or_else(|| before.clone());
            if before != &after {
                out.insert(id.clone());
            }
        }
        out
    }

    fn into_diff(self) -> (Vec<Id>, Vec<Id>, Vec<Id>) {
        let mut added = Vec::new();
        let mut updated = Vec::new();
        let mut removed = Vec::new();
        for (id, before) in self.before {
            let after = self
                .after
                .get(&id)
                .cloned()
                .unwrap_or_else(|| before.clone());
            match (before, after) {
                (None, Some(_)) => added.push(id),
                (Some(prev), Some(next)) if prev != next => updated.push(id),
                (Some(_), None) => removed.push(id),
                _ => {}
            }
        }
        (added, updated, removed)
    }
}

pub(crate) struct PatchTracker {
    cells: EntityTracker<Cell>,
    incidences: EntityTracker<Incidence>,
    complexes: EntityTracker<Complex>,
    cell_spaces: BTreeMap<Id, Id>,
    removed_cell_pks: BTreeSet<i64>,
    undirected_added: bool,
    undirected_recheck: bool,
}

impl PatchTracker {
    pub(crate) fn for_connection(conn: &Connection) -> Result<Self> {
        Ok(Self {
            cells: EntityTracker::new(table_is_empty(conn, "SELECT 1 FROM hg_cells LIMIT 1")?),
            incidences: EntityTracker::new(table_is_empty(
                conn,
                "SELECT 1 FROM hg_incidences LIMIT 1",
            )?),
            complexes: EntityTracker::new(table_is_empty(
                conn,
                "SELECT 1 FROM hg_complexes LIMIT 1",
            )?),
            cell_spaces: BTreeMap::new(),
            removed_cell_pks: BTreeSet::new(),
            undirected_added: false,
            undirected_recheck: false,
        })
    }

    pub(crate) fn mark_undirected_added(&mut self) {
        self.undirected_added = true;
    }

    pub(crate) fn mark_undirected_recheck(&mut self) {
        self.undirected_recheck = true;
    }

    pub(crate) fn undirected_flags(&self) -> (bool, bool) {
        (self.undirected_added, self.undirected_recheck)
    }

    pub(crate) fn touch_cell(&mut self, conn: &Connection, id: &Id) -> Result<Option<Cell>> {
        self.cells.touch(id, |cid| get_cell(conn, cid))
    }

    pub(crate) fn record_cell_written(&mut self, cell: Cell) {
        self.cell_spaces
            .insert(cell.id.clone(), cell.space_id.clone());
        self.cells.record_after(cell.id.clone(), Some(cell));
    }

    pub(crate) fn record_cell_removed(&mut self, id: &Id, removed_pk: Option<i64>) {
        self.cell_spaces.remove(id);
        if let Some(pk) = removed_pk {
            self.removed_cell_pks.insert(pk);
        }
        self.cells.record_after(id.clone(), None);
    }

    pub(crate) fn change_summary(&self) -> crate::mat_view_sync::PatchChangeSummary {
        crate::mat_view_sync::PatchChangeSummary {
            changed_cell_ids: self.cells.changed_ids(),
            removed_cell_pks: self.removed_cell_pks.clone(),
            changed_incidences: self.incidences.changed_pairs(),
        }
    }

    pub(crate) fn touch_incidence(
        &mut self,
        conn: &Connection,
        id: &Id,
    ) -> Result<Option<Incidence>> {
        self.incidences.touch(id, |iid| get_incidence(conn, iid))
    }

    pub(crate) fn record_incidence_written(&mut self, inc: Incidence) {
        self.incidences.record_after(inc.id.clone(), Some(inc));
    }

    pub(crate) fn record_incidence_removed(&mut self, id: &Id) {
        self.incidences.record_after(id.clone(), None);
    }

    pub(crate) fn touch_complex(&mut self, conn: &Connection, id: &Id) -> Result<Option<Complex>> {
        self.complexes.touch(id, |cx_id| get_complex(conn, cx_id))
    }

    pub(crate) fn record_complex_written(&mut self, cx: Complex) {
        self.complexes.record_after(cx.id.clone(), Some(cx));
    }

    pub(crate) fn record_complex_removed(&mut self, id: &Id) {
        self.complexes.record_after(id.clone(), None);
    }

    pub(crate) fn require_cell_space(
        &mut self,
        conn: &Connection,
        field: &str,
        cell_id: &Id,
        expected_space_id: &Id,
    ) -> Result<()> {
        let actual = if let Some(cached) = self.cell_spaces.get(cell_id) {
            cached.clone()
        } else {
            let (_, sp_id) = cell_pk_and_space_id(conn, field, cell_id)?;
            self.cell_spaces.insert(cell_id.clone(), sp_id.clone());
            sp_id
        };
        ensure_same_space(field, cell_id, &actual, expected_space_id)
    }

    pub(crate) fn into_receipt(self, space_id: &Id) -> SpacePatchReceipt {
        let (added_cell_ids, updated_cell_ids, removed_cell_ids) = self.cells.into_diff();
        let (added_incidence_ids, updated_incidence_ids, removed_incidence_ids) =
            self.incidences.into_diff();
        let (added_complex_ids, updated_complex_ids, removed_complex_ids) =
            self.complexes.into_diff();
        SpacePatchReceipt {
            space_id: space_id.clone(),
            added_cell_ids,
            updated_cell_ids,
            removed_cell_ids,
            added_incidence_ids,
            updated_incidence_ids,
            removed_incidence_ids,
            added_complex_ids,
            updated_complex_ids,
            removed_complex_ids,
        }
    }
}

fn table_is_empty(conn: &Connection, sql: &str) -> Result<bool> {
    let row: Option<i64> = conn
        .query_row(sql, [], |r| r.get(0))
        .optional()
        .map_err(|err| sql_err("table_is_empty", err))?;
    Ok(row.is_none())
}

pub(crate) fn write_cell(conn: &Connection, cell: &Cell, is_new: bool) -> Result<()> {
    let sp_pk = require_space_pk(conn, &cell.space_id)?;
    let (kind, uri, local_id, conf, prov_json) = encode_provenance(cell.provenance.as_ref())?;
    let uri_pk = intern_uri_opt(conn, uri.as_deref())?;
    let bnd_json = to_json("encode_cell.boundary", &cell.boundary)?;
    let cob_json = to_json("encode_cell.coboundary", &cell.coboundary)?;
    let ctx_json = to_json("encode_cell.contexts", &cell.context_ids)?;
    conn.prepare_cached(
        "INSERT INTO hg_cells
            (cell_id, space_pk, dimension, cell_type, label, source_kind, uri_pk, source_local_id, confidence, provenance_json, boundary_json, coboundary_json, contexts_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(cell_id) DO UPDATE SET
            space_pk = excluded.space_pk,
            dimension = excluded.dimension,
            cell_type = excluded.cell_type,
            label = excluded.label,
            source_kind = excluded.source_kind,
            uri_pk = excluded.uri_pk,
            source_local_id = excluded.source_local_id,
            confidence = excluded.confidence,
            provenance_json = excluded.provenance_json,
            boundary_json = excluded.boundary_json,
            coboundary_json = excluded.coboundary_json,
            contexts_json = excluded.contexts_json",
    )
    .map_err(|err| sql_err("write_cell.prepare", err))?
    .execute(params![
        cell.id.as_str(),
        sp_pk,
        cell.dimension,
        cell.cell_type,
        cell.label,
        kind,
        uri_pk,
        local_id,
        conf,
        prov_json,
        bnd_json,
        cob_json,
        ctx_json,
    ])
    .map_err(|err| sql_err("write_cell.exec", err))?;
    let c_pk = require_cell_pk(conn, "cell_id", &cell.id)?;
    sync_cell_aux_tables(conn, sp_pk, c_pk, cell, is_new)
}

fn sync_cell_aux_tables(
    conn: &Connection,
    sp_pk: i64,
    c_pk: i64,
    cell: &Cell,
    is_new: bool,
) -> Result<()> {
    if !is_new {
        conn.prepare_cached("DELETE FROM hg_cell_contexts WHERE cell_pk = ?1")
            .map_err(|err| sql_err("clear_cell_ctx.prepare", err))?
            .execute(params![c_pk])
            .map_err(|err| sql_err("clear_cell_ctx.exec", err))?;
    }
    if !cell.context_ids.is_empty() {
        let mut ins_ctx = conn
            .prepare_cached(
                "INSERT INTO hg_cell_contexts (space_pk, cell_pk, context_id) VALUES (?1, ?2, ?3)",
            )
            .map_err(|err| sql_err("ins_cell_ctx.prepare", err))?;
        for ctx_id in &cell.context_ids {
            ins_ctx
                .execute(params![sp_pk, c_pk, ctx_id.as_str()])
                .map_err(|err| sql_err("ins_cell_ctx.exec", err))?;
        }
    }
    if !is_new {
        conn.prepare_cached("DELETE FROM hg_cell_boundaries WHERE cell_pk = ?1")
            .map_err(|err| sql_err("clear_cell_bnd.prepare", err))?
            .execute(params![c_pk])
            .map_err(|err| sql_err("clear_cell_bnd.exec", err))?;
    }
    if !cell.boundary.is_empty() {
        let mut ins_bnd = conn
            .prepare_cached(
                "INSERT INTO hg_cell_boundaries (space_pk, cell_pk, boundary_cell_id) VALUES (?1, ?2, ?3)",
            )
            .map_err(|err| sql_err("ins_cell_bnd.prepare", err))?;
        for bnd_id in &cell.boundary {
            ins_bnd
                .execute(params![sp_pk, c_pk, bnd_id.as_str()])
                .map_err(|err| sql_err("ins_cell_bnd.exec", err))?;
        }
    }
    Ok(())
}

pub(crate) fn delete_cell(conn: &Connection, cell_id: &Id) -> Result<Option<i64>> {
    let removed = cell_pk_opt(conn, cell_id)?;
    if let Some(c_pk) = removed {
        conn.prepare_cached("DELETE FROM hg_cell_contexts WHERE cell_pk = ?1")
            .map_err(|err| sql_err("del_cell_ctx.prepare", err))?
            .execute(params![c_pk])
            .map_err(|err| sql_err("del_cell_ctx.exec", err))?;
        conn.prepare_cached("DELETE FROM hg_cell_boundaries WHERE cell_pk = ?1")
            .map_err(|err| sql_err("del_cell_bnd.prepare", err))?
            .execute(params![c_pk])
            .map_err(|err| sql_err("del_cell_bnd.exec", err))?;
        conn.prepare_cached("DELETE FROM hg_cells WHERE cell_pk = ?1")
            .map_err(|err| sql_err("del_cell.prepare", err))?
            .execute(params![c_pk])
            .map_err(|err| sql_err("del_cell.exec", err))?;
    }
    Ok(removed)
}

pub(crate) fn write_incidence(conn: &Connection, inc: &Incidence) -> Result<()> {
    let sp_pk = require_space_pk(conn, &inc.space_id)?;
    let from_pk = require_cell_pk(conn, "from_cell_id", &inc.from_cell_id)?;
    let to_pk = require_cell_pk(conn, "to_cell_id", &inc.to_cell_id)?;
    let (kind, uri, local_id, conf, prov_json) = encode_provenance(inc.provenance.as_ref())?;
    let uri_pk = intern_uri_opt(conn, uri.as_deref())?;
    conn.prepare_cached(
        "INSERT INTO hg_incidences
            (inc_id, space_pk, from_pk, to_pk, relation_type, orientation, weight, source_kind, uri_pk, source_local_id, confidence, provenance_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(inc_id) DO UPDATE SET
            space_pk = excluded.space_pk,
            from_pk = excluded.from_pk,
            to_pk = excluded.to_pk,
            relation_type = excluded.relation_type,
            orientation = excluded.orientation,
            weight = excluded.weight,
            source_kind = excluded.source_kind,
            uri_pk = excluded.uri_pk,
            source_local_id = excluded.source_local_id,
            confidence = excluded.confidence,
            provenance_json = excluded.provenance_json",
    )
    .map_err(|err| sql_err("write_inc.prepare", err))?
    .execute(params![
        inc.id.as_str(),
        sp_pk,
        from_pk,
        to_pk,
        inc.relation_type,
        encode_orientation(inc.orientation),
        inc.weight,
        kind,
        uri_pk,
        local_id,
        conf,
        prov_json,
    ])
    .map_err(|err| sql_err("write_inc.exec", err))?;
    Ok(())
}

pub(crate) fn delete_incidence(conn: &Connection, incidence_id: &Id) -> Result<()> {
    conn.prepare_cached("DELETE FROM hg_incidences WHERE inc_id = ?1")
        .map_err(|err| sql_err("del_inc.prepare", err))?
        .execute(params![incidence_id.as_str()])
        .map_err(|err| sql_err("del_inc.exec", err))?;
    Ok(())
}

pub(crate) fn write_complex(conn: &Connection, cx: &Complex) -> Result<()> {
    let type_json = to_json("encode_cx.type", &cx.complex_type)?;
    let cells_json = to_json("encode_cx.cells", &cx.cell_ids)?;
    let incs_json = to_json("encode_cx.incs", &cx.incidence_ids)?;
    conn.prepare_cached(
        "INSERT INTO hg_complexes
            (complex_id, space_id, name, complex_type_json, max_dimension, cell_ids_json, incidence_ids_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(complex_id) DO UPDATE SET
            space_id = excluded.space_id,
            name = excluded.name,
            complex_type_json = excluded.complex_type_json,
            max_dimension = excluded.max_dimension,
            cell_ids_json = excluded.cell_ids_json,
            incidence_ids_json = excluded.incidence_ids_json",
    )
    .map_err(|err| sql_err("write_cx.prepare", err))?
    .execute(params![
        cx.id.as_str(),
        cx.space_id.as_str(),
        cx.name,
        type_json,
        cx.max_dimension,
        cells_json,
        incs_json,
    ])
    .map_err(|err| sql_err("write_cx.exec", err))?;
    sync_complex_aux_tables(conn, cx)
}

fn sync_complex_aux_tables(conn: &Connection, cx: &Complex) -> Result<()> {
    conn.prepare_cached("DELETE FROM hg_complex_cells WHERE complex_id = ?1")
        .map_err(|err| sql_err("clear_cx_cells.prepare", err))?
        .execute(params![cx.id.as_str()])
        .map_err(|err| sql_err("clear_cx_cells.exec", err))?;
    let mut ins_c = conn
        .prepare_cached(
            "INSERT INTO hg_complex_cells (space_id, complex_id, cell_id) VALUES (?1, ?2, ?3)",
        )
        .map_err(|err| sql_err("ins_cx_cell.prepare", err))?;
    for cell_id in &cx.cell_ids {
        ins_c
            .execute(params![
                cx.space_id.as_str(),
                cx.id.as_str(),
                cell_id.as_str()
            ])
            .map_err(|err| sql_err("ins_cx_cell.exec", err))?;
    }

    conn.prepare_cached("DELETE FROM hg_complex_incidences WHERE complex_id = ?1")
        .map_err(|err| sql_err("clear_cx_incs.prepare", err))?
        .execute(params![cx.id.as_str()])
        .map_err(|err| sql_err("clear_cx_incs.exec", err))?;
    let mut ins_i = conn
        .prepare_cached(
            "INSERT INTO hg_complex_incidences (space_id, complex_id, inc_id) VALUES (?1, ?2, ?3)",
        )
        .map_err(|err| sql_err("ins_cx_inc.prepare", err))?;
    for inc_id in &cx.incidence_ids {
        ins_i
            .execute(params![
                cx.space_id.as_str(),
                cx.id.as_str(),
                inc_id.as_str()
            ])
            .map_err(|err| sql_err("ins_cx_inc.exec", err))?;
    }
    Ok(())
}

pub(crate) fn delete_complex(conn: &Connection, complex_id: &Id) -> Result<()> {
    conn.prepare_cached("DELETE FROM hg_complex_cells WHERE complex_id = ?1")
        .map_err(|err| sql_err("del_cx_cells.prepare", err))?
        .execute(params![complex_id.as_str()])
        .map_err(|err| sql_err("del_cx_cells.exec", err))?;
    conn.prepare_cached("DELETE FROM hg_complex_incidences WHERE complex_id = ?1")
        .map_err(|err| sql_err("del_cx_incs.prepare", err))?
        .execute(params![complex_id.as_str()])
        .map_err(|err| sql_err("del_cx_incs.exec", err))?;
    conn.prepare_cached("DELETE FROM hg_complexes WHERE complex_id = ?1")
        .map_err(|err| sql_err("del_cx.prepare", err))?
        .execute(params![complex_id.as_str()])
        .map_err(|err| sql_err("del_cx.exec", err))?;
    Ok(())
}

pub(crate) fn collect_incoming_coboundary(
    conn: &Connection,
    space_id: &Id,
    cell_id: &Id,
) -> Result<Vec<Id>> {
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT c.cell_id
             FROM hg_cell_boundaries b
             JOIN hg_cells c ON c.cell_pk = b.cell_pk
             WHERE b.space_pk = ?1 AND b.boundary_cell_id = ?2
             ORDER BY c.cell_id",
        )
        .map_err(|err| sql_err("incoming_cob.prepare", err))?;
    let rows = stmt
        .query_map(params![sp_pk, cell_id.as_str()], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|err| sql_err("incoming_cob.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(Id::new(
            item.map_err(|err| sql_err("incoming_cob.row", err))?,
        )?);
    }
    Ok(out)
}

pub(crate) fn collect_cell_incidences(
    conn: &Connection,
    space_id: &Id,
    cell_id: &Id,
) -> Result<Vec<Id>> {
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(Vec::new());
    };
    let Some(c_pk) = cell_pk_opt(conn, cell_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT inc_id FROM hg_incidences WHERE space_pk = ?1 AND from_pk = ?2
             UNION
             SELECT inc_id FROM hg_incidences WHERE space_pk = ?1 AND to_pk = ?2
             ORDER BY 1",
        )
        .map_err(|err| sql_err("cell_incs.prepare", err))?;
    let rows = stmt
        .query_map(params![sp_pk, c_pk], |row| row.get::<_, String>(0))
        .map_err(|err| sql_err("cell_incs.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(Id::new(item.map_err(|err| sql_err("cell_incs.row", err))?)?);
    }
    Ok(out)
}

pub(crate) fn collect_complexes_for_cell(
    conn: &Connection,
    space_id: &Id,
    cell_id: &Id,
) -> Result<Vec<Id>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT complex_id FROM hg_complex_cells WHERE space_id = ?1 AND cell_id = ?2 ORDER BY complex_id",
        )
        .map_err(|err| sql_err("cx_for_cell.prepare", err))?;
    let rows = stmt
        .query_map(params![space_id.as_str(), cell_id.as_str()], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|err| sql_err("cx_for_cell.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(Id::new(
            item.map_err(|err| sql_err("cx_for_cell.row", err))?,
        )?);
    }
    Ok(out)
}

pub(crate) fn collect_complexes_for_incidence(
    conn: &Connection,
    space_id: &Id,
    inc_id: &Id,
) -> Result<Vec<Id>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT complex_id FROM hg_complex_incidences WHERE space_id = ?1 AND inc_id = ?2 ORDER BY complex_id",
        )
        .map_err(|err| sql_err("cx_for_inc.prepare", err))?;
    let rows = stmt
        .query_map(params![space_id.as_str(), inc_id.as_str()], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|err| sql_err("cx_for_inc.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(Id::new(
            item.map_err(|err| sql_err("cx_for_inc.row", err))?,
        )?);
    }
    Ok(out)
}

pub(crate) fn recompute_complex_max_dim(conn: &Connection, cx: &Complex) -> Result<Dimension> {
    let mut max_dim = 0;
    let mut stmt = conn
        .prepare_cached("SELECT dimension FROM hg_cells WHERE cell_id = ?1")
        .map_err(|err| sql_err("max_dim.prepare", err))?;
    for cell_id in &cx.cell_ids {
        let dim: u32 = stmt
            .query_row(params![cell_id.as_str()], |row| row.get(0))
            .map_err(|err| sql_err("max_dim.query", err))?;
        max_dim = max_dim.max(dim);
    }
    Ok(max_dim)
}

pub(crate) fn require_cell_in_space(
    conn: &Connection,
    field: &str,
    cell_id: &Id,
    space_id: &Id,
) -> Result<Cell> {
    let cell = get_cell(conn, cell_id)?.ok_or_else(|| {
        malformed(
            field,
            format!("identifier {cell_id} does not exist in the store"),
        )
    })?;
    ensure_same_space(field, cell_id, &cell.space_id, space_id)?;
    Ok(cell)
}

pub(crate) fn ensure_same_space(field: &str, id: &Id, actual: &Id, expected: &Id) -> Result<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(malformed(
            field,
            format!("identifier {id} belongs to space {actual}, expected {expected}"),
        ))
    }
}

pub(crate) fn sync_space_has_undirected(
    conn: &Connection,
    space_id: &Id,
    undirected_added: bool,
    undirected_recheck: bool,
) -> Result<()> {
    if undirected_recheck {
        let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
            return Ok(());
        };
        conn.prepare_cached(
            "UPDATE hg_spaces
             SET has_undirected = CASE
                 WHEN EXISTS (
                     SELECT 1 FROM hg_incidences
                     WHERE space_pk = ?1 AND orientation = 'undirected'
                 ) THEN 1 ELSE 0
             END
             WHERE space_pk = ?1",
        )
        .map_err(|err| sql_err("sync_has_undirected.recheck.prepare", err))?
        .execute(params![sp_pk])
        .map_err(|err| sql_err("sync_has_undirected.recheck.exec", err))?;
    } else if undirected_added {
        conn.prepare_cached("UPDATE hg_spaces SET has_undirected = 1 WHERE space_id = ?1")
            .map_err(|err| sql_err("sync_has_undirected.set.prepare", err))?
            .execute(params![space_id.as_str()])
            .map_err(|err| sql_err("sync_has_undirected.set.exec", err))?;
    }
    Ok(())
}

pub(crate) fn clear_space_elements(conn: &Connection, space_id: &Id) -> Result<()> {
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(());
    };
    for sql in [
        "DELETE FROM hg_complex_incidences WHERE space_id = ?1",
        "DELETE FROM hg_complex_cells WHERE space_id = ?1",
        "DELETE FROM hg_complexes WHERE space_id = ?1",
    ] {
        conn.execute(sql, params![space_id.as_str()])
            .map_err(|err| sql_err("clear_space_elements", err))?;
    }
    for sql in [
        "DELETE FROM hg_mat_reach WHERE space_pk = ?1",
        "DELETE FROM hg_incidences WHERE space_pk = ?1",
        "DELETE FROM hg_cell_boundaries WHERE space_pk = ?1",
        "DELETE FROM hg_cell_contexts WHERE space_pk = ?1",
        "DELETE FROM hg_cells WHERE space_pk = ?1",
        "UPDATE hg_spaces SET has_undirected = 0 WHERE space_pk = ?1",
    ] {
        conn.execute(sql, params![sp_pk])
            .map_err(|err| sql_err("clear_space_elements", err))?;
    }
    Ok(())
}

pub(crate) fn preserve_space_only_contexts(
    conn: &Connection,
    space_id: &Id,
) -> Result<BTreeSet<Id>> {
    let Some(row) = crate::read::get_space_row(conn, space_id)? else {
        return Ok(BTreeSet::new());
    };
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(row.space_only_contexts.into_iter().collect());
    };
    let cell_ctxs: BTreeSet<Id> = load_ids_i64(
        conn,
        "SELECT DISTINCT context_id FROM hg_cell_contexts WHERE space_pk = ?1",
        sp_pk,
    )?
    .into_iter()
    .collect();
    Ok(row
        .space_only_contexts
        .into_iter()
        .filter(|ctx| !cell_ctxs.contains(ctx))
        .collect())
}
