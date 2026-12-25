//! Persistent DBSP-style materialized reachability view definitions and queries.

use crate::codec::{from_json, malformed, normalize_required, sql_err, to_json, unique_ids};
use crate::mat_view_sync::rebuild_view_rows;
use crate::surrogate::{cell_pk_opt, require_space_pk, space_pk_opt};
use higher_graphen_core::{Id, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Specification of a persistent bounded reachability view stored in `hg_mat_views`.
///
/// The backing `hg_mat_reach` table is maintained atomically inside every
/// `SpacePatch` and `clear_space` transaction.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaterializedReachSpec {
    /// Stable view identifier unique within `space_id`.
    pub view_id: String,
    /// Owning space identifier.
    pub space_id: Id,
    /// Relation types traversed by this view; empty means all relation types.
    #[serde(default)]
    pub relation_types: Vec<String>,
    /// When set, only source cells carrying this context populate rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_context_id: Option<Id>,
    /// Target cells carrying any of these contexts are excluded from rows.
    #[serde(default)]
    pub exclude_target_contexts: Vec<Id>,
    /// Maximum hop depth maintained for shortest-path reachability (`>= 1`).
    pub max_depth: usize,
}

impl MaterializedReachSpec {
    /// Creates a new materialized reachability specification with no context filters.
    #[must_use]
    pub fn new(view_id: impl Into<String>, space_id: Id, max_depth: usize) -> Self {
        Self {
            view_id: view_id.into(),
            space_id,
            relation_types: Vec::new(),
            source_context_id: None,
            exclude_target_contexts: Vec::new(),
            max_depth,
        }
    }

    /// Restricts traversal to the specified relation types.
    #[must_use]
    pub fn with_relation_types(mut self, relation_types: Vec<String>) -> Self {
        self.relation_types = relation_types;
        self
    }

    /// Restricts materialized source rows to cells carrying `context_id`.
    #[must_use]
    pub fn with_source_context(mut self, context_id: Id) -> Self {
        self.source_context_id = Some(context_id);
        self
    }

    /// Excludes target cells carrying any context in `contexts`.
    #[must_use]
    pub fn with_excluded_target_contexts(mut self, contexts: Vec<Id>) -> Self {
        self.exclude_target_contexts = contexts;
        self
    }

    /// Validates and canonicalizes this view specification.
    pub fn normalized(&self) -> Result<Self> {
        let view_id = normalize_required("view_id", self.view_id.clone())?;
        if self.max_depth == 0 {
            return Err(malformed("max_depth", "must be at least 1"));
        }
        let mut rels: BTreeSet<String> = BTreeSet::new();
        for raw in &self.relation_types {
            rels.insert(normalize_required("relation_types", raw.clone())?);
        }
        let mut excluded = unique_ids(self.exclude_target_contexts.clone());
        excluded.sort();
        Ok(Self {
            view_id,
            space_id: self.space_id.clone(),
            relation_types: rels.into_iter().collect(),
            source_context_id: self.source_context_id.clone(),
            exclude_target_contexts: excluded,
            max_depth: self.max_depth,
        })
    }
}

pub(crate) fn register_view(conn: &Connection, spec: &MaterializedReachSpec) -> Result<usize> {
    let sp_pk = require_space_pk(conn, &spec.space_id)?;
    let norm = spec.normalized()?;
    let rels_json = to_json("register_view.relation_types", &norm.relation_types)?;
    let excl_json = to_json(
        "register_view.exclude_target_contexts",
        &norm.exclude_target_contexts,
    )?;
    conn.prepare_cached(
        "INSERT INTO hg_mat_views (
            space_pk, view_id, relation_types_json, source_context_id,
            exclude_target_contexts_json, max_depth
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(space_pk, view_id) DO UPDATE SET
            relation_types_json = excluded.relation_types_json,
            source_context_id = excluded.source_context_id,
            exclude_target_contexts_json = excluded.exclude_target_contexts_json,
            max_depth = excluded.max_depth",
    )
    .map_err(|err| sql_err("register_view.prepare", err))?
    .execute(params![
        sp_pk,
        norm.view_id,
        rels_json,
        norm.source_context_id.as_ref().map(Id::as_str),
        excl_json,
        norm.max_depth as i64,
    ])
    .map_err(|err| sql_err("register_view.exec", err))?;
    rebuild_view_rows(conn, sp_pk, &norm)
}

pub(crate) fn remove_view(conn: &Connection, space_id: &Id, view_id: &str) -> Result<bool> {
    let vid = normalize_required("view_id", view_id.to_owned())?;
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(false);
    };
    conn.prepare_cached("DELETE FROM hg_mat_reach WHERE space_pk = ?1 AND view_id = ?2")
        .map_err(|err| sql_err("remove_view.rows", err))?
        .execute(params![sp_pk, vid])
        .map_err(|err| sql_err("remove_view.rows_exec", err))?;
    let deleted = conn
        .prepare_cached("DELETE FROM hg_mat_views WHERE space_pk = ?1 AND view_id = ?2")
        .map_err(|err| sql_err("remove_view.spec", err))?
        .execute(params![sp_pk, vid])
        .map_err(|err| sql_err("remove_view.spec_exec", err))?;
    Ok(deleted > 0)
}

pub(crate) fn list_views(conn: &Connection, space_id: &Id) -> Result<Vec<MaterializedReachSpec>> {
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(Vec::new());
    };
    list_views_by_space_pk(conn, space_id, sp_pk)
}

pub(crate) fn list_views_by_space_pk(
    conn: &Connection,
    space_id: &Id,
    sp_pk: i64,
) -> Result<Vec<MaterializedReachSpec>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT view_id, relation_types_json, source_context_id, exclude_target_contexts_json, max_depth
             FROM hg_mat_views WHERE space_pk = ?1 ORDER BY view_id",
        )
        .map_err(|err| sql_err("list_views.prepare", err))?;
    let mut rows = stmt
        .query(params![sp_pk])
        .map_err(|err| sql_err("list_views.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|err| sql_err("list_views.next", err))? {
        out.push(decode_view_row(space_id, row)?);
    }
    Ok(out)
}

fn get_view(
    conn: &Connection,
    sp_pk: i64,
    space_id: &Id,
    view_id: &str,
) -> Result<Option<MaterializedReachSpec>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT view_id, relation_types_json, source_context_id, exclude_target_contexts_json, max_depth
             FROM hg_mat_views WHERE space_pk = ?1 AND view_id = ?2",
        )
        .map_err(|err| sql_err("get_view.prepare", err))?;
    let mut rows = stmt
        .query(params![sp_pk, view_id])
        .map_err(|err| sql_err("get_view.query", err))?;
    match rows.next().map_err(|err| sql_err("get_view.next", err))? {
        Some(row) => Ok(Some(decode_view_row(space_id, row)?)),
        None => Ok(None),
    }
}

fn decode_view_row(space_id: &Id, row: &rusqlite::Row<'_>) -> Result<MaterializedReachSpec> {
    let view_id: String = row.get(0).map_err(|err| sql_err("view.id", err))?;
    let rels_json: String = row.get(1).map_err(|err| sql_err("view.rels", err))?;
    let src_ctx_raw: Option<String> = row.get(2).map_err(|err| sql_err("view.src_ctx", err))?;
    let excl_json: String = row.get(3).map_err(|err| sql_err("view.excl", err))?;
    let max_depth: i64 = row.get(4).map_err(|err| sql_err("view.depth", err))?;
    let relation_types: Vec<String> = from_json("decode_view.rels", &rels_json)?;
    let exclude_target_contexts: Vec<Id> = from_json("decode_view.excl", &excl_json)?;
    let source_context_id = src_ctx_raw.map(Id::new).transpose()?;
    Ok(MaterializedReachSpec {
        view_id,
        space_id: space_id.clone(),
        relation_types,
        source_context_id,
        exclude_target_contexts,
        max_depth: max_depth.max(1) as usize,
    })
}

pub(crate) fn rebuild_view(conn: &Connection, space_id: &Id, view_id: &str) -> Result<usize> {
    let vid = normalize_required("view_id", view_id.to_owned())?;
    let sp_pk = require_space_pk(conn, space_id)?;
    let spec = get_view(conn, sp_pk, space_id, &vid)?
        .ok_or_else(|| malformed("view_id", format!("materialized view {vid} not found")))?;
    rebuild_view_rows(conn, sp_pk, &spec)
}

pub(crate) fn query_reach_from(
    conn: &Connection,
    space_id: &Id,
    view_id: &str,
    source_cell_id: &Id,
) -> Result<Vec<(Id, usize)>> {
    let vid = normalize_required("view_id", view_id.to_owned())?;
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(Vec::new());
    };
    let Some(src_pk) = cell_pk_opt(conn, source_cell_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT c.cell_id, r.min_hops
             FROM hg_mat_reach r
             JOIN hg_cells c ON c.cell_pk = r.target_pk
             WHERE r.space_pk = ?1 AND r.view_id = ?2 AND r.source_pk = ?3
             ORDER BY c.cell_id",
        )
        .map_err(|err| sql_err("query_reach_from.prepare", err))?;
    collect_id_hops(&mut stmt, params![sp_pk, vid, src_pk])
}

pub(crate) fn query_reach_to(
    conn: &Connection,
    space_id: &Id,
    view_id: &str,
    target_cell_id: &Id,
) -> Result<Vec<(Id, usize)>> {
    let vid = normalize_required("view_id", view_id.to_owned())?;
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(Vec::new());
    };
    let Some(tgt_pk) = cell_pk_opt(conn, target_cell_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT c.cell_id, r.min_hops
             FROM hg_mat_reach r
             JOIN hg_cells c ON c.cell_pk = r.source_pk
             WHERE r.space_pk = ?1 AND r.view_id = ?2 AND r.target_pk = ?3
             ORDER BY c.cell_id",
        )
        .map_err(|err| sql_err("query_reach_to.prepare", err))?;
    collect_id_hops(&mut stmt, params![sp_pk, vid, tgt_pk])
}

pub(crate) fn list_reach_targets(
    conn: &Connection,
    space_id: &Id,
    view_id: &str,
) -> Result<BTreeSet<Id>> {
    let vid = normalize_required("view_id", view_id.to_owned())?;
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(BTreeSet::new());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT DISTINCT c.cell_id
             FROM hg_mat_reach r
             JOIN hg_cells c ON c.cell_pk = r.target_pk
             WHERE r.space_pk = ?1 AND r.view_id = ?2
             ORDER BY c.cell_id",
        )
        .map_err(|err| sql_err("list_reach_targets.prepare", err))?;
    let rows = stmt
        .query_map(params![sp_pk, vid], |r| r.get::<_, String>(0))
        .map_err(|err| sql_err("list_reach_targets.query", err))?;
    let mut out = BTreeSet::new();
    for item in rows {
        out.insert(Id::new(
            item.map_err(|err| sql_err("list_reach_targets.row", err))?,
        )?);
    }
    Ok(out)
}

fn collect_id_hops(
    stmt: &mut rusqlite::CachedStatement<'_>,
    params: impl rusqlite::Params,
) -> Result<Vec<(Id, usize)>> {
    let rows = stmt
        .query_map(params, |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|err| sql_err("collect_id_hops.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        let (raw_id, hops) = item.map_err(|err| sql_err("collect_id_hops.row", err))?;
        out.push((Id::new(raw_id)?, hops.max(0) as usize));
    }
    Ok(out)
}
