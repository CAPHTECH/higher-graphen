//! Low-level SQLite write primitives and touch-tracked diffing for `SpacePatch`.

use crate::codec::{encode_orientation, encode_provenance, malformed, sql_err, to_json};
use crate::read::{get_cell, get_complex, get_incidence, load_ids};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{Cell, Complex, Dimension, Incidence, SpacePatchReceipt};
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct PatchTracker {
    cells: BTreeMap<Id, Option<Cell>>,
    incidences: BTreeMap<Id, Option<Incidence>>,
    complexes: BTreeMap<Id, Option<Complex>>,
}

impl PatchTracker {
    pub(crate) fn touch_cell(&mut self, conn: &Connection, id: &Id) -> Result<()> {
        if !self.cells.contains_key(id) {
            self.cells.insert(id.clone(), get_cell(conn, id)?);
        }
        Ok(())
    }

    pub(crate) fn touch_incidence(&mut self, conn: &Connection, id: &Id) -> Result<()> {
        if !self.incidences.contains_key(id) {
            self.incidences.insert(id.clone(), get_incidence(conn, id)?);
        }
        Ok(())
    }

    pub(crate) fn touch_complex(&mut self, conn: &Connection, id: &Id) -> Result<()> {
        if !self.complexes.contains_key(id) {
            self.complexes.insert(id.clone(), get_complex(conn, id)?);
        }
        Ok(())
    }

    pub(crate) fn into_receipt(
        self,
        conn: &Connection,
        space_id: &Id,
    ) -> Result<SpacePatchReceipt> {
        let (added_cell_ids, updated_cell_ids, removed_cell_ids) =
            diff_tracked(self.cells, |id| get_cell(conn, id))?;
        let (added_incidence_ids, updated_incidence_ids, removed_incidence_ids) =
            diff_tracked(self.incidences, |id| get_incidence(conn, id))?;
        let (added_complex_ids, updated_complex_ids, removed_complex_ids) =
            diff_tracked(self.complexes, |id| get_complex(conn, id))?;
        Ok(SpacePatchReceipt {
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
        })
    }
}

fn diff_tracked<V: PartialEq>(
    tracked: BTreeMap<Id, Option<V>>,
    mut load_after: impl FnMut(&Id) -> Result<Option<V>>,
) -> Result<(Vec<Id>, Vec<Id>, Vec<Id>)> {
    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();
    for (id, before) in tracked {
        let after = load_after(&id)?;
        match (before, after) {
            (None, Some(_)) => added.push(id),
            (Some(prev), Some(next)) if prev != next => updated.push(id),
            (Some(_), None) => removed.push(id),
            _ => {}
        }
    }
    Ok((added, updated, removed))
}

pub(crate) fn write_cell(conn: &Connection, cell: &Cell) -> Result<()> {
    let (uri, local_id, conf, prov_json) = encode_provenance(cell.provenance.as_ref())?;
    let bnd_json = to_json("encode_cell.boundary", &cell.boundary)?;
    let cob_json = to_json("encode_cell.coboundary", &cell.coboundary)?;
    let ctx_json = to_json("encode_cell.contexts", &cell.context_ids)?;
    conn.prepare_cached(
        "INSERT INTO hg_cells
            (cell_id, space_id, dimension, cell_type, label, source_uri, source_local_id, confidence, provenance_json, boundary_json, coboundary_json, contexts_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(cell_id) DO UPDATE SET
            space_id = excluded.space_id,
            dimension = excluded.dimension,
            cell_type = excluded.cell_type,
            label = excluded.label,
            source_uri = excluded.source_uri,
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
        cell.space_id.as_str(),
        cell.dimension,
        cell.cell_type,
        cell.label,
        uri,
        local_id,
        conf,
        prov_json,
        bnd_json,
        cob_json,
        ctx_json,
    ])
    .map_err(|err| sql_err("write_cell.exec", err))?;
    sync_cell_aux_tables(conn, cell)
}

fn sync_cell_aux_tables(conn: &Connection, cell: &Cell) -> Result<()> {
    conn.prepare_cached("DELETE FROM hg_cell_contexts WHERE cell_id = ?1")
        .map_err(|err| sql_err("clear_cell_ctx.prepare", err))?
        .execute(params![cell.id.as_str()])
        .map_err(|err| sql_err("clear_cell_ctx.exec", err))?;
    let mut ins_ctx = conn
        .prepare_cached(
            "INSERT INTO hg_cell_contexts (space_id, cell_id, context_id) VALUES (?1, ?2, ?3)",
        )
        .map_err(|err| sql_err("ins_cell_ctx.prepare", err))?;
    for ctx_id in &cell.context_ids {
        ins_ctx
            .execute(params![
                cell.space_id.as_str(),
                cell.id.as_str(),
                ctx_id.as_str()
            ])
            .map_err(|err| sql_err("ins_cell_ctx.exec", err))?;
    }

    conn.prepare_cached("DELETE FROM hg_cell_boundaries WHERE cell_id = ?1")
        .map_err(|err| sql_err("clear_cell_bnd.prepare", err))?
        .execute(params![cell.id.as_str()])
        .map_err(|err| sql_err("clear_cell_bnd.exec", err))?;
    let mut ins_bnd = conn
        .prepare_cached(
            "INSERT INTO hg_cell_boundaries (space_id, cell_id, boundary_cell_id) VALUES (?1, ?2, ?3)",
        )
        .map_err(|err| sql_err("ins_cell_bnd.prepare", err))?;
    for bnd_id in &cell.boundary {
        ins_bnd
            .execute(params![
                cell.space_id.as_str(),
                cell.id.as_str(),
                bnd_id.as_str()
            ])
            .map_err(|err| sql_err("ins_cell_bnd.exec", err))?;
    }
    Ok(())
}

pub(crate) fn delete_cell(conn: &Connection, cell_id: &Id) -> Result<()> {
    conn.prepare_cached("DELETE FROM hg_cell_contexts WHERE cell_id = ?1")
        .map_err(|err| sql_err("del_cell_ctx.prepare", err))?
        .execute(params![cell_id.as_str()])
        .map_err(|err| sql_err("del_cell_ctx.exec", err))?;
    conn.prepare_cached("DELETE FROM hg_cell_boundaries WHERE cell_id = ?1")
        .map_err(|err| sql_err("del_cell_bnd.prepare", err))?
        .execute(params![cell_id.as_str()])
        .map_err(|err| sql_err("del_cell_bnd.exec", err))?;
    conn.prepare_cached("DELETE FROM hg_cells WHERE cell_id = ?1")
        .map_err(|err| sql_err("del_cell.prepare", err))?
        .execute(params![cell_id.as_str()])
        .map_err(|err| sql_err("del_cell.exec", err))?;
    Ok(())
}

pub(crate) fn write_incidence(conn: &Connection, inc: &Incidence) -> Result<()> {
    let (uri, local_id, conf, prov_json) = encode_provenance(inc.provenance.as_ref())?;
    conn.prepare_cached(
        "INSERT INTO hg_incidences
            (inc_id, space_id, from_cell_id, to_cell_id, relation_type, orientation, weight, source_uri, source_local_id, confidence, provenance_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(inc_id) DO UPDATE SET
            space_id = excluded.space_id,
            from_cell_id = excluded.from_cell_id,
            to_cell_id = excluded.to_cell_id,
            relation_type = excluded.relation_type,
            orientation = excluded.orientation,
            weight = excluded.weight,
            source_uri = excluded.source_uri,
            source_local_id = excluded.source_local_id,
            confidence = excluded.confidence,
            provenance_json = excluded.provenance_json",
    )
    .map_err(|err| sql_err("write_inc.prepare", err))?
    .execute(params![
        inc.id.as_str(),
        inc.space_id.as_str(),
        inc.from_cell_id.as_str(),
        inc.to_cell_id.as_str(),
        inc.relation_type,
        encode_orientation(inc.orientation),
        inc.weight,
        uri,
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
    let mut stmt = conn
        .prepare_cached(
            "SELECT cell_id FROM hg_cell_boundaries WHERE space_id = ?1 AND boundary_cell_id = ?2 ORDER BY cell_id",
        )
        .map_err(|err| sql_err("incoming_cob.prepare", err))?;
    let rows = stmt
        .query_map(params![space_id.as_str(), cell_id.as_str()], |row| {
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
    let mut stmt = conn
        .prepare_cached(
            "SELECT inc_id FROM hg_incidences WHERE space_id = ?1 AND from_cell_id = ?2
             UNION
             SELECT inc_id FROM hg_incidences WHERE space_id = ?1 AND to_cell_id = ?2
             ORDER BY inc_id",
        )
        .map_err(|err| sql_err("cell_incs.prepare", err))?;
    let rows = stmt
        .query_map(params![space_id.as_str(), cell_id.as_str()], |row| {
            row.get::<_, String>(0)
        })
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
    if &cell.space_id == space_id {
        Ok(cell)
    } else {
        Err(malformed(
            field,
            format!(
                "identifier {cell_id} belongs to space {}, expected {space_id}",
                cell.space_id
            ),
        ))
    }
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

pub(crate) fn clear_space_elements(conn: &Connection, space_id: &Id) -> Result<()> {
    for sql in [
        "DELETE FROM hg_complex_incidences WHERE space_id = ?1",
        "DELETE FROM hg_complex_cells WHERE space_id = ?1",
        "DELETE FROM hg_complexes WHERE space_id = ?1",
        "DELETE FROM hg_incidences WHERE space_id = ?1",
        "DELETE FROM hg_cell_boundaries WHERE space_id = ?1",
        "DELETE FROM hg_cell_contexts WHERE space_id = ?1",
        "DELETE FROM hg_cells WHERE space_id = ?1",
    ] {
        conn.execute(sql, params![space_id.as_str()])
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
    let cell_ctxs: BTreeSet<Id> = load_ids(
        conn,
        "SELECT DISTINCT context_id FROM hg_cell_contexts WHERE space_id = ?1",
        space_id,
    )?
    .into_iter()
    .collect();
    Ok(row
        .space_only_contexts
        .into_iter()
        .filter(|ctx| !cell_ctxs.contains(ctx))
        .collect())
}
