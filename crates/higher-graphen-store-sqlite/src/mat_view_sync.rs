//! Shared bounded BFS rebuild and localized incremental DBSP maintenance for `hg_mat_reach`.

use crate::codec::sql_err;
use crate::mat_view::{list_views_by_space_pk, MaterializedReachSpec};
use crate::surrogate::{cell_pk_opt, space_pk_opt};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::Incidence;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) struct PatchChangeSummary {
    pub(crate) changed_cell_ids: BTreeSet<Id>,
    pub(crate) removed_cell_pks: BTreeSet<i64>,
    pub(crate) changed_incidences: Vec<(Option<Incidence>, Option<Incidence>)>,
}

struct AdjGraph {
    fwd: BTreeMap<i64, Vec<i64>>,
    rev: BTreeMap<i64, Vec<i64>>,
}

pub(crate) fn sync_views_for_patch(
    conn: &Connection,
    space_id: &Id,
    summary: &PatchChangeSummary,
) -> Result<()> {
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(());
    };
    let views = list_views_by_space_pk(conn, space_id, sp_pk)?;
    if views.is_empty() {
        return Ok(());
    }
    for spec in &views {
        sync_single_view(conn, sp_pk, spec, summary)?;
    }
    Ok(())
}

pub(crate) fn rebuild_view_rows(
    conn: &Connection,
    sp_pk: i64,
    spec: &MaterializedReachSpec,
) -> Result<usize> {
    conn.prepare_cached("DELETE FROM hg_mat_reach WHERE space_pk = ?1 AND view_id = ?2")
        .map_err(|err| sql_err("rebuild_view.delete", err))?
        .execute(params![sp_pk, spec.view_id])
        .map_err(|err| sql_err("rebuild_view.delete_exec", err))?;
    let adj = load_adj_graph(conn, sp_pk, &spec.relation_types)?;
    let excluded = load_excluded_pks(conn, sp_pk, &spec.exclude_target_contexts)?;
    let sources = load_source_pks(conn, sp_pk, spec.source_context_id.as_ref())?;
    let mut inserted = 0usize;
    for src_pk in sources {
        inserted += insert_source_reach(
            conn,
            sp_pk,
            &spec.view_id,
            src_pk,
            &adj.fwd,
            &excluded,
            spec.max_depth,
        )?;
    }
    Ok(inserted)
}

fn sync_single_view(
    conn: &Connection,
    sp_pk: i64,
    spec: &MaterializedReachSpec,
    summary: &PatchChangeSummary,
) -> Result<()> {
    delete_removed_pks(conn, sp_pk, &spec.view_id, &summary.removed_cell_pks)?;
    let seed_ids = collect_seed_ids(spec, summary);
    if seed_ids.is_empty() {
        return Ok(());
    }
    let seed_pks = resolve_surviving_pks(conn, &seed_ids)?;
    if seed_pks.is_empty() {
        return Ok(());
    }
    let adj = load_adj_graph(conn, sp_pk, &spec.relation_types)?;
    let excluded = load_excluded_pks(conn, sp_pk, &spec.exclude_target_contexts)?;
    let affected = reverse_bfs(&seed_pks, &adj.rev, spec.max_depth);
    let src_ctx = spec.source_context_id.as_ref();
    for src_pk in affected {
        delete_source_rows(conn, sp_pk, &spec.view_id, src_pk)?;
        if source_matches_context(conn, src_pk, src_ctx)? {
            insert_source_reach(
                conn,
                sp_pk,
                &spec.view_id,
                src_pk,
                &adj.fwd,
                &excluded,
                spec.max_depth,
            )?;
        }
    }
    Ok(())
}

fn delete_removed_pks(
    conn: &Connection,
    sp_pk: i64,
    view_id: &str,
    removed_pks: &BTreeSet<i64>,
) -> Result<()> {
    if removed_pks.is_empty() {
        return Ok(());
    }
    let mut del_src = conn
        .prepare_cached(
            "DELETE FROM hg_mat_reach WHERE space_pk = ?1 AND view_id = ?2 AND source_pk = ?3",
        )
        .map_err(|err| sql_err("mat_sync.del_src", err))?;
    let mut del_tgt = conn
        .prepare_cached(
            "DELETE FROM hg_mat_reach WHERE space_pk = ?1 AND view_id = ?2 AND target_pk = ?3",
        )
        .map_err(|err| sql_err("mat_sync.del_tgt", err))?;
    for &pk in removed_pks {
        del_src
            .execute(params![sp_pk, view_id, pk])
            .map_err(|err| sql_err("mat_sync.del_src_exec", err))?;
        del_tgt
            .execute(params![sp_pk, view_id, pk])
            .map_err(|err| sql_err("mat_sync.del_tgt_exec", err))?;
    }
    Ok(())
}

fn delete_source_rows(conn: &Connection, sp_pk: i64, view_id: &str, src_pk: i64) -> Result<()> {
    conn.prepare_cached(
        "DELETE FROM hg_mat_reach WHERE space_pk = ?1 AND view_id = ?2 AND source_pk = ?3",
    )
    .map_err(|err| sql_err("mat_sync.clear_src", err))?
    .execute(params![sp_pk, view_id, src_pk])
    .map_err(|err| sql_err("mat_sync.clear_src_exec", err))?;
    Ok(())
}

fn collect_seed_ids(spec: &MaterializedReachSpec, summary: &PatchChangeSummary) -> BTreeSet<Id> {
    let mut seeds = summary.changed_cell_ids.clone();
    for (before, after) in &summary.changed_incidences {
        add_matching_inc_endpoints(before.as_ref(), &spec.relation_types, &mut seeds);
        add_matching_inc_endpoints(after.as_ref(), &spec.relation_types, &mut seeds);
    }
    seeds
}

fn add_matching_inc_endpoints(
    inc: Option<&Incidence>,
    rel_filter: &[String],
    seeds: &mut BTreeSet<Id>,
) {
    let Some(inc) = inc else {
        return;
    };
    let matches = rel_filter.is_empty() || rel_filter.iter().any(|r| r == &inc.relation_type);
    if matches {
        seeds.insert(inc.from_cell_id.clone());
        seeds.insert(inc.to_cell_id.clone());
    }
}

fn resolve_surviving_pks(conn: &Connection, ids: &BTreeSet<Id>) -> Result<BTreeSet<i64>> {
    let mut pks = BTreeSet::new();
    for id in ids {
        if let Some(pk) = cell_pk_opt(conn, id)? {
            pks.insert(pk);
        }
    }
    Ok(pks)
}

fn load_adj_graph(conn: &Connection, sp_pk: i64, relation_types: &[String]) -> Result<AdjGraph> {
    let mut fwd: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut rev: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut stmt = conn
        .prepare_cached(
            "SELECT from_pk, to_pk, relation_type, orientation FROM hg_incidences WHERE space_pk = ?1",
        )
        .map_err(|err| sql_err("mat_adj.prepare", err))?;
    let rows = stmt
        .query_map(params![sp_pk], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|err| sql_err("mat_adj.query", err))?;
    for row in rows {
        let (from_pk, to_pk, rel, orient) = row.map_err(|err| sql_err("mat_adj.row", err))?;
        if !relation_types.is_empty() && !relation_types.iter().any(|r| r == &rel) {
            continue;
        }
        fwd.entry(from_pk).or_default().push(to_pk);
        rev.entry(to_pk).or_default().push(from_pk);
        if orient == "undirected" {
            fwd.entry(to_pk).or_default().push(from_pk);
            rev.entry(from_pk).or_default().push(to_pk);
        }
    }
    Ok(AdjGraph { fwd, rev })
}

fn load_excluded_pks(
    conn: &Connection,
    sp_pk: i64,
    excluded_contexts: &[Id],
) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    if excluded_contexts.is_empty() {
        return Ok(out);
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT cell_pk FROM hg_cell_contexts WHERE space_pk = ?1 AND context_id = ?2",
        )
        .map_err(|err| sql_err("mat_excl.prepare", err))?;
    for ctx in excluded_contexts {
        let rows = stmt
            .query_map(params![sp_pk, ctx.as_str()], |r| r.get::<_, i64>(0))
            .map_err(|err| sql_err("mat_excl.query", err))?;
        for item in rows {
            out.insert(item.map_err(|err| sql_err("mat_excl.row", err))?);
        }
    }
    Ok(out)
}

fn load_source_pks(
    conn: &Connection,
    sp_pk: i64,
    source_context: Option<&Id>,
) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    let (sql, ctx_val) = match source_context {
        Some(ctx) => (
            "SELECT cell_pk FROM hg_cell_contexts WHERE space_pk = ?1 AND context_id = ?2",
            Some(ctx.as_str()),
        ),
        None => ("SELECT cell_pk FROM hg_cells WHERE space_pk = ?1", None),
    };
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| sql_err("mat_src.prepare", err))?;
    let rows = match ctx_val {
        Some(ctx) => stmt.query(params![sp_pk, ctx]),
        None => stmt.query(params![sp_pk]),
    }
    .map_err(|err| sql_err("mat_src.query", err))?;
    collect_pks(rows, &mut out)?;
    Ok(out)
}

fn collect_pks(mut rows: rusqlite::Rows<'_>, out: &mut BTreeSet<i64>) -> Result<()> {
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("collect_pks.next", err))?
    {
        out.insert(
            row.get::<_, i64>(0)
                .map_err(|err| sql_err("collect_pks.get", err))?,
        );
    }
    Ok(())
}

fn source_matches_context(
    conn: &Connection,
    src_pk: i64,
    source_context: Option<&Id>,
) -> Result<bool> {
    let Some(ctx) = source_context else {
        return Ok(true);
    };
    let found: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM hg_cell_contexts WHERE cell_pk = ?1 AND context_id = ?2")
        .map_err(|err| sql_err("mat_src_ctx.prepare", err))?
        .query_row(params![src_pk, ctx.as_str()], |r| r.get(0))
        .optional()
        .map_err(|err| sql_err("mat_src_ctx.query", err))?;
    Ok(found.is_some())
}

fn reverse_bfs(
    seeds: &BTreeSet<i64>,
    rev: &BTreeMap<i64, Vec<i64>>,
    max_depth: usize,
) -> BTreeSet<i64> {
    let mut visited = seeds.clone();
    let mut queue: VecDeque<(i64, usize)> = seeds.iter().map(|&pk| (pk, 0)).collect();
    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        let Some(preds) = rev.get(&curr) else {
            continue;
        };
        for &p in preds {
            if visited.insert(p) {
                queue.push_back((p, depth + 1));
            }
        }
    }
    visited
}

fn forward_bfs(
    src_pk: i64,
    fwd: &BTreeMap<i64, Vec<i64>>,
    max_depth: usize,
) -> BTreeMap<i64, usize> {
    let mut visited = BTreeMap::new();
    let mut queue: VecDeque<(i64, usize)> = VecDeque::from([(src_pk, 0)]);
    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        let Some(succs) = fwd.get(&curr) else {
            continue;
        };
        for &next in succs {
            if next != src_pk && !visited.contains_key(&next) {
                visited.insert(next, depth + 1);
                queue.push_back((next, depth + 1));
            }
        }
    }
    visited
}

fn insert_source_reach(
    conn: &Connection,
    sp_pk: i64,
    view_id: &str,
    src_pk: i64,
    fwd: &BTreeMap<i64, Vec<i64>>,
    excluded: &BTreeSet<i64>,
    max_depth: usize,
) -> Result<usize> {
    let reached = forward_bfs(src_pk, fwd, max_depth);
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO hg_mat_reach (space_pk, view_id, source_pk, target_pk, min_hops)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .map_err(|err| sql_err("mat_insert.prepare", err))?;
    let mut count = 0usize;
    for (tgt_pk, hops) in reached {
        if excluded.contains(&tgt_pk) {
            continue;
        }
        stmt.execute(params![sp_pk, view_id, src_pk, tgt_pk, hops as i64])
            .map_err(|err| sql_err("mat_insert.exec", err))?;
        count += 1;
    }
    Ok(count)
}
