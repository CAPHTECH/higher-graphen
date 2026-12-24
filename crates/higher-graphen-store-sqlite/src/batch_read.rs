//! Batch frontier incidence queries over SQLite using integer surrogate `IN (...)` chunks.

use crate::read::{build_rel_clause, collect_incidences, space_has_undirected, INC_SELECT};
use crate::surrogate::{cell_pk_opt, space_pk_opt};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{Incidence, IncidenceOrientation, TraversalDirection};
use rusqlite::{types::Value, Connection};
use std::collections::{BTreeMap, BTreeSet};

const BATCH_CHUNK_SIZE: usize = 500;

pub(crate) fn incident_edges_batch(
    conn: &Connection,
    space_id: &Id,
    cell_ids: &[Id],
    direction: TraversalDirection,
    relation_types: &[String],
) -> Result<BTreeMap<Id, Vec<Incidence>>> {
    if cell_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let unique_ids: Vec<Id> = cell_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut out: BTreeMap<Id, Vec<Incidence>> = unique_ids
        .iter()
        .map(|id| (id.clone(), Vec::new()))
        .collect();
    let Some(sp_pk) = space_pk_opt(conn, space_id)? else {
        return Ok(out);
    };
    let mut resolved: Vec<(Id, i64)> = Vec::with_capacity(unique_ids.len());
    for id in unique_ids {
        if let Some(pk) = cell_pk_opt(conn, &id)? {
            resolved.push((id, pk));
        }
    }
    let has_undirected = space_has_undirected(conn, space_id)?;
    for chunk in resolved.chunks(BATCH_CHUNK_SIZE) {
        query_chunk(
            conn,
            sp_pk,
            chunk,
            direction,
            relation_types,
            has_undirected,
            &mut out,
        )?;
    }
    Ok(out)
}

fn query_chunk(
    conn: &Connection,
    sp_pk: i64,
    chunk: &[(Id, i64)],
    direction: TraversalDirection,
    relation_types: &[String],
    has_undirected: bool,
    out: &mut BTreeMap<Id, Vec<Incidence>>,
) -> Result<()> {
    let mut args = Vec::with_capacity(1 + chunk.len() + relation_types.len());
    args.push(Value::Integer(sp_pk));
    let in_placeholders = build_in_placeholders(chunk, &mut args);
    let rel_clause = build_rel_clause(relation_types, &mut args);
    let sql = build_batch_sql(direction, has_undirected, &in_placeholders, &rel_clause);
    let incidences = collect_incidences(conn, &sql, args)?;
    let chunk_set: BTreeSet<&Id> = chunk.iter().map(|(id, _)| id).collect();
    for inc in incidences {
        distribute_incidence(inc, direction, &chunk_set, out);
    }
    Ok(())
}

fn build_in_placeholders(chunk: &[(Id, i64)], args: &mut Vec<Value>) -> String {
    let start = args.len() + 1;
    let placeholders: Vec<String> = chunk
        .iter()
        .enumerate()
        .map(|(offset, (_, pk))| {
            args.push(Value::Integer(*pk));
            format!("?{}", start + offset)
        })
        .collect();
    placeholders.join(", ")
}

fn build_batch_sql(
    direction: TraversalDirection,
    has_undirected: bool,
    in_placeholders: &str,
    rel_clause: &str,
) -> String {
    match (direction, has_undirected) {
        (TraversalDirection::Outgoing, false) => format!(
            "{INC_SELECT} WHERE i.space_pk = ?1 AND i.from_pk IN ({in_placeholders}){rel_clause}
             ORDER BY i.inc_id"
        ),
        (TraversalDirection::Incoming, false) => format!(
            "{INC_SELECT} WHERE i.space_pk = ?1 AND i.to_pk IN ({in_placeholders}){rel_clause}
             ORDER BY i.inc_id"
        ),
        (TraversalDirection::Outgoing, true) => format!(
            "{INC_SELECT} WHERE i.space_pk = ?1 AND i.from_pk IN ({in_placeholders}){rel_clause}
             UNION
             {INC_SELECT} WHERE i.space_pk = ?1 AND i.to_pk IN ({in_placeholders}) AND i.orientation = 'undirected'{rel_clause}
             ORDER BY 1"
        ),
        (TraversalDirection::Incoming, true) => format!(
            "{INC_SELECT} WHERE i.space_pk = ?1 AND i.to_pk IN ({in_placeholders}){rel_clause}
             UNION
             {INC_SELECT} WHERE i.space_pk = ?1 AND i.from_pk IN ({in_placeholders}) AND i.orientation = 'undirected'{rel_clause}
             ORDER BY 1"
        ),
        (TraversalDirection::Both, _) => format!(
            "{INC_SELECT} WHERE i.space_pk = ?1 AND i.from_pk IN ({in_placeholders}){rel_clause}
             UNION
             {INC_SELECT} WHERE i.space_pk = ?1 AND i.to_pk IN ({in_placeholders}){rel_clause}
             ORDER BY 1"
        ),
    }
}

fn matches_endpoint(
    is_undir: bool,
    direction: TraversalDirection,
    excluded: TraversalDirection,
    cell_id: &Id,
    chunk_set: &BTreeSet<&Id>,
) -> bool {
    (is_undir || direction != excluded) && chunk_set.contains(cell_id)
}

fn push_endpoint(out: &mut BTreeMap<Id, Vec<Incidence>>, inc: Incidence, use_from: bool) {
    let key = if use_from {
        &inc.from_cell_id
    } else {
        &inc.to_cell_id
    };
    if let Some(bucket) = out.get_mut(key) {
        bucket.push(inc);
    }
}

fn distribute_incidence(
    inc: Incidence,
    direction: TraversalDirection,
    chunk_set: &BTreeSet<&Id>,
    out: &mut BTreeMap<Id, Vec<Incidence>>,
) {
    let is_undir = inc.orientation == IncidenceOrientation::Undirected;
    let match_from = matches_endpoint(
        is_undir,
        direction,
        TraversalDirection::Incoming,
        &inc.from_cell_id,
        chunk_set,
    );
    let match_to = matches_endpoint(
        is_undir,
        direction,
        TraversalDirection::Outgoing,
        &inc.to_cell_id,
        chunk_set,
    );
    if match_from && match_to && inc.from_cell_id != inc.to_cell_id {
        push_endpoint(out, inc.clone(), true);
        push_endpoint(out, inc, false);
    } else if match_from {
        push_endpoint(out, inc, true);
    } else if match_to {
        push_endpoint(out, inc, false);
    }
}
