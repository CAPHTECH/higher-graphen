//! Shared bounded priority-aware BFS rebuild and incremental DBSP maintenance for `hg_mat_reach`.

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
    fwd: BTreeMap<i64, Vec<(i64, bool)>>,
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
    let excluded_types = load_excluded_type_pks(conn, sp_pk, &spec.exclude_target_cell_types)?;
    let adj = load_adj_graph(
        conn,
        sp_pk,
        &spec.relation_types,
        &spec.priority_relation_types,
        &excluded_types,
    )?;
    let mut excluded = load_excluded_pks(conn, sp_pk, &spec.exclude_target_contexts)?;
    excluded.extend(excluded_types);
    let sources = load_source_pks(conn, sp_pk, spec)?;
    let mut inserted = 0usize;
    for src_pk in sources {
        inserted += insert_source_reach(conn, sp_pk, spec, src_pk, &adj.fwd, &excluded)?;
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
    let excluded_types = load_excluded_type_pks(conn, sp_pk, &spec.exclude_target_cell_types)?;
    let adj = load_adj_graph(
        conn,
        sp_pk,
        &spec.relation_types,
        &spec.priority_relation_types,
        &excluded_types,
    )?;
    let mut excluded = load_excluded_pks(conn, sp_pk, &spec.exclude_target_contexts)?;
    excluded.extend(excluded_types);
    let affected = reverse_bfs(&seed_pks, &adj.rev, spec.max_depth);
    for src_pk in affected {
        delete_source_rows(conn, sp_pk, &spec.view_id, src_pk)?;
        if source_matches_filter(conn, src_pk, spec)? {
            insert_source_reach(conn, sp_pk, spec, src_pk, &adj.fwd, &excluded)?;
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

fn record_fwd(
    fwd_map: &mut BTreeMap<i64, BTreeMap<i64, bool>>,
    from_pk: i64,
    to_pk: i64,
    edge_prio: bool,
) {
    fwd_map
        .entry(from_pk)
        .or_default()
        .entry(to_pk)
        .and_modify(|prev| *prev = *prev || edge_prio)
        .or_insert(edge_prio);
}

fn record_rev(rev_map: &mut BTreeMap<i64, BTreeSet<i64>>, from_pk: i64, to_pk: i64) {
    rev_map.entry(to_pk).or_default().insert(from_pk);
}

fn load_adj_graph(
    conn: &Connection,
    sp_pk: i64,
    relation_types: &[String],
    priority_types: &[String],
    excluded_type_pks: &BTreeSet<i64>,
) -> Result<AdjGraph> {
    let mut fwd_map: BTreeMap<i64, BTreeMap<i64, bool>> = BTreeMap::new();
    let mut rev_map: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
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
        // Keep reverse edges for excluded types so type reclassification invalidates upstream sources.
        record_rev(&mut rev_map, from_pk, to_pk);
        if orient == "undirected" {
            record_rev(&mut rev_map, to_pk, from_pk);
        }
        if excluded_type_pks.contains(&from_pk) || excluded_type_pks.contains(&to_pk) {
            continue;
        }
        let edge_prio = priority_types.is_empty() || priority_types.iter().any(|r| r == &rel);
        record_fwd(&mut fwd_map, from_pk, to_pk, edge_prio);
        if orient == "undirected" {
            record_fwd(&mut fwd_map, to_pk, from_pk, edge_prio);
        }
    }
    let fwd = fwd_map
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();
    let rev = rev_map
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();
    Ok(AdjGraph { fwd, rev })
}

fn load_excluded_type_pks(
    conn: &Connection,
    sp_pk: i64,
    excluded_types: &[String],
) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    if excluded_types.is_empty() {
        return Ok(out);
    }
    let mut stmt = conn
        .prepare_cached("SELECT cell_pk FROM hg_cells WHERE space_pk = ?1 AND cell_type = ?2")
        .map_err(|err| sql_err("mat_excl_type.prepare", err))?;
    for ctype in excluded_types {
        let rows = stmt
            .query_map(params![sp_pk, ctype], |r| r.get::<_, i64>(0))
            .map_err(|err| sql_err("mat_excl_type.query", err))?;
        for item in rows {
            out.insert(item.map_err(|err| sql_err("mat_excl_type.row", err))?);
        }
    }
    Ok(out)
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
    spec: &MaterializedReachSpec,
) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    let (sql, ctx_val) = match &spec.source_context_id {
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
    if spec.source_cell_types.is_empty() {
        return Ok(out);
    }
    let mut filtered = BTreeSet::new();
    for pk in out {
        if cell_matches_types(conn, pk, &spec.source_cell_types)? {
            filtered.insert(pk);
        }
    }
    Ok(filtered)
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

fn cell_matches_types(conn: &Connection, cell_pk: i64, allowed: &[String]) -> Result<bool> {
    if allowed.is_empty() {
        return Ok(true);
    }
    let ctype: Option<String> = conn
        .prepare_cached("SELECT cell_type FROM hg_cells WHERE cell_pk = ?1")
        .map_err(|err| sql_err("mat_src_type.prepare", err))?
        .query_row(params![cell_pk], |r| r.get(0))
        .optional()
        .map_err(|err| sql_err("mat_src_type.query", err))?;
    Ok(ctype.is_some_and(|t| allowed.iter().any(|a| a == &t)))
}

fn source_matches_filter(
    conn: &Connection,
    src_pk: i64,
    spec: &MaterializedReachSpec,
) -> Result<bool> {
    if let Some(ref ctx) = spec.source_context_id {
        let found: Option<i64> = conn
            .prepare_cached("SELECT 1 FROM hg_cell_contexts WHERE cell_pk = ?1 AND context_id = ?2")
            .map_err(|err| sql_err("mat_src_ctx.prepare", err))?
            .query_row(params![src_pk, ctx.as_str()], |r| r.get(0))
            .optional()
            .map_err(|err| sql_err("mat_src_ctx.query", err))?;
        if found.is_none() {
            return Ok(false);
        }
    }
    cell_matches_types(conn, src_pk, &spec.source_cell_types)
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
    fwd: &BTreeMap<i64, Vec<(i64, bool)>>,
    max_depth: usize,
    max_visited: Option<usize>,
) -> BTreeMap<i64, (usize, bool)> {
    let mut reached: BTreeMap<i64, (usize, bool)> = BTreeMap::new();
    let mut visited: BTreeMap<i64, (usize, bool)> = BTreeMap::from([(src_pk, (0, true))]);
    let mut queue: VecDeque<(i64, usize, bool)> = VecDeque::from([(src_pk, 0, true)]);
    while let Some((curr, depth, is_prio)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        let Some(succs) = fwd.get(&curr) else {
            continue;
        };
        for &(next, edge_prio) in succs {
            let (nh, nd) = (depth + 1, is_prio && edge_prio);
            if !should_enqueue(next, nh, nd, max_visited, &mut visited) {
                continue;
            }
            if next != src_pk {
                update_reached(&mut reached, next, nh, nd);
            }
            queue.push_back((next, nh, nd));
        }
    }
    reached
}

fn should_enqueue(
    next: i64,
    nh: usize,
    nd: bool,
    max_visited: Option<usize>,
    visited: &mut BTreeMap<i64, (usize, bool)>,
) -> bool {
    match visited.get_mut(&next) {
        Some((ph, pd)) => {
            if nh < *ph || (nd && !*pd) {
                *ph = (*ph).min(nh);
                *pd = *pd || nd;
                true
            } else {
                false
            }
        }
        None => {
            if max_visited.is_some_and(|cap| visited.len() >= cap) {
                return false;
            }
            visited.insert(next, (nh, nd));
            true
        }
    }
}

fn update_reached(reached: &mut BTreeMap<i64, (usize, bool)>, tgt: i64, nh: usize, nd: bool) {
    reached
        .entry(tgt)
        .and_modify(|(ph, pd)| {
            *ph = (*ph).min(nh);
            *pd = *pd || nd;
        })
        .or_insert((nh, nd));
}

fn insert_source_reach(
    conn: &Connection,
    sp_pk: i64,
    spec: &MaterializedReachSpec,
    src_pk: i64,
    fwd: &BTreeMap<i64, Vec<(i64, bool)>>,
    excluded: &BTreeSet<i64>,
) -> Result<usize> {
    let reached = forward_bfs(src_pk, fwd, spec.max_depth, spec.max_visited_per_source);
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO hg_mat_reach (space_pk, view_id, source_pk, target_pk, min_hops, has_priority)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(|err| sql_err("mat_insert.prepare", err))?;
    let mut count = 0usize;
    for (tgt_pk, (hops, has_prio)) in reached {
        if excluded.contains(&tgt_pk) {
            continue;
        }
        stmt.execute(params![
            sp_pk,
            spec.view_id,
            src_pk,
            tgt_pk,
            hops as i64,
            i64::from(has_prio),
        ])
        .map_err(|err| sql_err("mat_insert.exec", err))?;
        count += 1;
    }
    Ok(count)
}
