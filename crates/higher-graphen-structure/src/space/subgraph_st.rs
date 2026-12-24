//! Exact `s-t` path-intersection mode for two-seed bounded subgraph analytics.

use super::super::graph_analytics::{
    articulation_cells, bounded_min_cut_cell_sets, bridge_incidences, dominator_candidates,
    GraphEdge,
};
use super::super::{Cell, SpaceReader};
use super::{
    build_boundary_cell_ids, build_induced_view, build_summary_cell_ids, sorted_incident_edges,
    SubgraphAnalyticsInput, SubgraphAnalyticsReport,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_ST_EXPLORE_CELLS: usize = 8_000;

pub(super) fn analyze_between_seeds<S: SpaceReader + ?Sized>(
    store: &S,
    input: &SubgraphAnalyticsInput,
) -> Result<SubgraphAnalyticsReport> {
    let first = input.seed_cell_ids[0].clone();
    let second = input.seed_cell_ids[1].clone();
    let max_depth = input.max_depth.unwrap_or(usize::MAX);
    let explore_cap = input
        .max_cells
        .unwrap_or(48)
        .max(400)
        .saturating_mul(8)
        .min(MAX_ST_EXPLORE_CELLS);

    let mut cell_cache: BTreeMap<Id, Option<Cell>> = BTreeMap::new();
    let first_res = explore_forward(
        store,
        input,
        &first,
        &second,
        max_depth,
        explore_cap,
        &mut cell_cache,
    )?;
    let (src, dst, dist_fwd, fwd_edges, fwd_truncated) = if first_res.0.contains_key(&second) {
        (first, second, first_res.0, first_res.1, first_res.2)
    } else {
        let second_res = explore_forward(
            store,
            input,
            &second,
            &first,
            max_depth,
            explore_cap,
            &mut cell_cache,
        )?;
        if second_res.0.contains_key(&first) {
            (second, first, second_res.0, second_res.1, second_res.2)
        } else {
            return Ok(disconnected_report(input, first_res.2 || second_res.2));
        }
    };

    let (st_nodes, truncated) = intersect_st_nodes(
        &src,
        &dst,
        &dist_fwd,
        &fwd_edges,
        max_depth,
        input.max_cells,
    );
    Ok(build_st_report(
        input,
        src,
        dst,
        st_nodes,
        &fwd_edges,
        truncated || fwd_truncated,
    ))
}

fn disconnected_report(input: &SubgraphAnalyticsInput, truncated: bool) -> SubgraphAnalyticsReport {
    SubgraphAnalyticsReport {
        space_id: input.space_id.clone(),
        seed_cell_ids: input.seed_cell_ids.clone(),
        impact_cone_cell_ids: input.seed_cell_ids.clone(),
        truncated,
        frontier_cell_ids: Vec::new(),
        dominator_candidates: Vec::new(),
        boundary_cell_ids: Vec::new(),
        summary_cell_ids: input.seed_cell_ids.clone(),
        articulation_cell_ids: Vec::new(),
        bridge_incidence_ids: Vec::new(),
        min_cut_cell_sets: Vec::new(),
    }
}

fn build_st_report(
    input: &SubgraphAnalyticsInput,
    src: Id,
    dst: Id,
    st_nodes: BTreeSet<Id>,
    fwd_edges: &BTreeMap<Id, Vec<GraphEdge>>,
    truncated: bool,
) -> SubgraphAnalyticsReport {
    let view = build_induced_view(&st_nodes, fwd_edges);
    let admitted_seeds = vec![src, dst];
    let dominators = dominator_candidates(&view, &admitted_seeds);
    let frontier = BTreeSet::new();
    let boundary_cell_ids = build_boundary_cell_ids(&st_nodes, fwd_edges, &frontier);
    let summary_cell_ids = build_summary_cell_ids(
        &dominators,
        &boundary_cell_ids,
        &admitted_seeds,
        input.summary_limit,
    );
    let articulation_cell_ids = articulation_cells(&view);
    let bridge_incidence_ids = bridge_incidences(&view);
    let min_cut_cell_sets = bounded_min_cut_cell_sets(&view, &admitted_seeds, 3, 48);

    SubgraphAnalyticsReport {
        space_id: input.space_id.clone(),
        seed_cell_ids: input.seed_cell_ids.clone(),
        impact_cone_cell_ids: st_nodes.into_iter().collect(),
        truncated,
        frontier_cell_ids: Vec::new(),
        dominator_candidates: dominators,
        boundary_cell_ids,
        summary_cell_ids,
        articulation_cell_ids,
        bridge_incidence_ids,
        min_cut_cell_sets,
    }
}

type ForwardExploreResult = (BTreeMap<Id, usize>, BTreeMap<Id, Vec<GraphEdge>>, bool);

fn explore_forward<S: SpaceReader + ?Sized>(
    store: &S,
    input: &SubgraphAnalyticsInput,
    src: &Id,
    _dst: &Id,
    max_depth: usize,
    explore_cap: usize,
    cell_cache: &mut BTreeMap<Id, Option<Cell>>,
) -> Result<ForwardExploreResult> {
    let mut dist: BTreeMap<Id, usize> = BTreeMap::new();
    let mut raw_edges: BTreeMap<Id, Vec<GraphEdge>> = BTreeMap::new();
    let mut queue = VecDeque::new();
    dist.insert(src.clone(), 0);
    queue.push_back((src.clone(), 0usize));
    let mut truncated = false;

    while let Some((cell_id, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        let edges = sorted_incident_edges(store, input, &cell_id)?;
        let mut kept = Vec::with_capacity(edges.len());
        for edge in edges {
            if !input.excluded_cell_types.is_empty()
                && !dist.contains_key(&edge.to_cell_id)
                && is_excluded(store, input, &edge.to_cell_id, cell_cache)?
            {
                continue;
            }
            if !dist.contains_key(&edge.to_cell_id) {
                if dist.len() >= explore_cap {
                    truncated = true;
                    continue;
                }
                dist.insert(edge.to_cell_id.clone(), depth + 1);
                queue.push_back((edge.to_cell_id.clone(), depth + 1));
            }
            kept.push(edge);
        }
        raw_edges.insert(cell_id, kept);
    }
    Ok((dist, raw_edges, truncated))
}

fn is_excluded<S: SpaceReader + ?Sized>(
    store: &S,
    input: &SubgraphAnalyticsInput,
    cell_id: &Id,
    cache: &mut BTreeMap<Id, Option<Cell>>,
) -> Result<bool> {
    if !cache.contains_key(cell_id) {
        cache.insert(cell_id.clone(), store.get_cell(cell_id)?);
    }
    Ok(cache
        .get(cell_id)
        .and_then(Option::as_ref)
        .is_some_and(|cell| {
            input
                .excluded_cell_types
                .iter()
                .any(|ty| ty == &cell.cell_type)
        }))
}

fn intersect_st_nodes(
    src: &Id,
    dst: &Id,
    dist_fwd: &BTreeMap<Id, usize>,
    fwd_edges: &BTreeMap<Id, Vec<GraphEdge>>,
    max_depth: usize,
    max_cells: Option<usize>,
) -> (BTreeSet<Id>, bool) {
    let mut rev: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for (u, edges) in fwd_edges {
        for edge in edges {
            if dist_fwd.contains_key(&edge.to_cell_id) {
                rev.entry(edge.to_cell_id.clone())
                    .or_default()
                    .push(u.clone());
            }
        }
    }

    let mut dist_bwd: BTreeMap<Id, usize> = BTreeMap::new();
    let mut queue = VecDeque::new();
    dist_bwd.insert(dst.clone(), 0);
    queue.push_back((dst.clone(), 0usize));

    while let Some((cur, d)) = queue.pop_front() {
        let Some(preds) = rev.get(&cur) else {
            continue;
        };
        for pred in preds {
            let Some(&df) = dist_fwd.get(pred) else {
                continue;
            };
            if df.saturating_add(d + 1) > max_depth {
                continue;
            }
            if !dist_bwd.contains_key(pred) {
                dist_bwd.insert(pred.clone(), d + 1);
                queue.push_back((pred.clone(), d + 1));
            }
        }
    }

    let mut st: BTreeSet<Id> = dist_bwd.keys().cloned().collect();
    st.insert(src.clone());
    st.insert(dst.clone());

    let Some(cap) = max_cells else {
        return (st, false);
    };
    if st.len() <= cap {
        return (st, false);
    }

    let mut ranked: Vec<(usize, usize, Id)> = st
        .into_iter()
        .filter(|id| id != src && id != dst)
        .map(|id| {
            let df = dist_fwd.get(&id).copied().unwrap_or(usize::MAX / 2);
            let db = dist_bwd.get(&id).copied().unwrap_or(usize::MAX / 2);
            (df.saturating_add(db), df, id)
        })
        .collect();
    ranked.sort();

    let mut kept = BTreeSet::new();
    kept.insert(src.clone());
    kept.insert(dst.clone());
    for (_, _, id) in ranked {
        if kept.len() >= cap {
            break;
        }
        kept.insert(id);
    }
    (kept, true)
}
