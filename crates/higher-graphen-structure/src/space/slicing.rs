//! Post-dominator analysis, control dependence, backward slicing, and noninterference checks.

use super::{IncidenceOrientation, SpaceReader};
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Output report for post-dominator and control-dependence analysis.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDominatorReport {
    /// Sink / exit cells detected in the bounded subgraph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exit_cell_ids: Vec<Id>,
    /// Immediate post-dominator mapping (`cell_id -> ipdom_cell_id`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub immediate_post_dominators: BTreeMap<Id, Id>,
    /// Control dependence mapping (`cell_id -> controlling_branch_cell_ids`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub control_dependence: BTreeMap<Id, Vec<Id>>,
    /// True if subgraph admission hit `max_cells`.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

/// Output report for bounded backward program slicing.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SliceReport {
    /// Target cells from which the backward slice was computed.
    pub target_cell_ids: Vec<Id>,
    /// Union of target, data-dependent, and control-dependent cells in the slice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slice_cell_ids: Vec<Id>,
    /// Cells included via control dependence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub control_dependent_cell_ids: Vec<Id>,
    /// Cells included via direct/transitive data or call dependence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_dependent_cell_ids: Vec<Id>,
    /// True if bounded expansion hit `max_cells`.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

/// Verdict of a bounded noninterference (taint-flow) check.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoninterferenceStatus {
    /// No unsanitized path exists within the exhaustively explored region.
    Verified,
    /// At least one unsanitized path from a high source to a low sink exists.
    Violated,
    /// No path was found, but traversal hit `max_cells`.
    BoundedUnknown,
}

/// Output report for bounded noninterference checking.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoninterferenceReport {
    /// Verification status.
    pub status: NoninterferenceStatus,
    /// Concrete unsanitized paths from high sources to low sinks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub witness_paths: Vec<Vec<Id>>,
    /// Candidate sanitizer cut cells lying strictly inside witness paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sanitizer_cut_cells: Vec<Id>,
    /// True if traversal hit `max_cells`.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

type DirectedGraphRegion = (
    BTreeSet<Id>,
    BTreeMap<Id, Vec<Id>>,
    BTreeMap<Id, Vec<Id>>,
    bool,
);

fn expand_directed<R: SpaceReader>(
    reader: &R,
    space_id: &Id,
    seeds: &[Id],
    relation_types: &[String],
    direction: TraversalDirection,
    max_cells: usize,
) -> Result<DirectedGraphRegion> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for s in seeds {
        if visited.insert(s.clone()) {
            queue.push_back(s.clone());
        }
    }
    let mut fwd: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    let mut rev: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    let mut truncated = false;
    while let Some(curr) = queue.pop_front() {
        let edges = reader.incident_edges(space_id, &curr, direction, relation_types)?;
        for edge in edges {
            if edge.orientation != IncidenceOrientation::Directed {
                continue;
            }
            let (src, dst) = (&edge.from_cell_id, &edge.to_cell_id);
            if src == dst {
                continue;
            }
            let next = if src == &curr { dst } else { src };
            if !visited.contains(next) && visited.len() < max_cells {
                visited.insert(next.clone());
                queue.push_back(next.clone());
            } else if !visited.contains(next) {
                truncated = true;
                continue;
            }
            fwd.entry(src.clone()).or_default().insert(dst.clone());
            rev.entry(dst.clone()).or_default().insert(src.clone());
        }
    }
    let to_vec = |m: BTreeMap<Id, BTreeSet<Id>>| {
        m.into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect()
    };
    Ok((visited, to_vec(fwd), to_vec(rev), truncated))
}

fn intersect_sets(sets: &[&BTreeSet<Id>]) -> BTreeSet<Id> {
    let Some(first) = sets.first() else {
        return BTreeSet::new();
    };
    let mut acc = (*first).clone();
    for set in &sets[1..] {
        acc.retain(|x| set.contains(x));
    }
    acc
}

fn compute_post_dom_sets(
    nodes: &BTreeSet<Id>,
    exits: &BTreeSet<Id>,
    fwd: &BTreeMap<Id, Vec<Id>>,
) -> BTreeMap<Id, BTreeSet<Id>> {
    let mut pdom: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for n in nodes {
        if exits.contains(n) {
            pdom.insert(n.clone(), BTreeSet::from([n.clone()]));
        } else {
            pdom.insert(n.clone(), nodes.clone());
        }
    }
    let max_iters = nodes.len().clamp(1, 64);
    for _ in 0..max_iters {
        let mut changed = false;
        for n in nodes {
            if exits.contains(n) {
                continue;
            }
            let succs: Vec<&BTreeSet<Id>> = fwd
                .get(n)
                .into_iter()
                .flatten()
                .filter_map(|s| pdom.get(s))
                .collect();
            let mut next = intersect_sets(&succs);
            next.insert(n.clone());
            if pdom.get(n) != Some(&next) {
                pdom.insert(n.clone(), next);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    pdom
}

fn extract_ipdoms(pdom: &BTreeMap<Id, BTreeSet<Id>>, exits: &BTreeSet<Id>) -> BTreeMap<Id, Id> {
    let mut ipdom = BTreeMap::new();
    for (n, set) in pdom {
        if exits.contains(n) {
            continue;
        }
        let strict: Vec<&Id> = set.iter().filter(|x| *x != n).collect();
        // Immediate post-dominator has the largest post-dominator set size among strict post-dominators.
        if let Some(best) = strict.into_iter().max_by(|a, b| {
            let sa = pdom.get(*a).map_or(0, BTreeSet::len);
            let sb = pdom.get(*b).map_or(0, BTreeSet::len);
            sa.cmp(&sb).then_with(|| b.cmp(a))
        }) {
            ipdom.insert(n.clone(), best.clone());
        }
    }
    ipdom
}

fn compute_control_dependence(
    nodes: &BTreeSet<Id>,
    fwd: &BTreeMap<Id, Vec<Id>>,
    ipdom: &BTreeMap<Id, Id>,
    pdom: &BTreeMap<Id, BTreeSet<Id>>,
) -> BTreeMap<Id, Vec<Id>> {
    let mut cd: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for branch in nodes {
        let Some(succs) = fwd.get(branch) else {
            continue;
        };
        if succs.len() < 2 {
            continue;
        }
        let branch_ipdom = ipdom.get(branch);
        for succ in succs {
            if let Some(s_pdom) = pdom.get(succ) {
                for cand in s_pdom {
                    if cand != branch && branch_ipdom != Some(cand) {
                        cd.entry(cand.clone()).or_default().insert(branch.clone());
                    }
                }
            }
        }
    }
    cd.into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

/// Computes bounded post-dominators and control dependence starting from `root_cell_ids`.
pub fn compute_post_dominators_in<R: SpaceReader>(
    reader: &R,
    space_id: &Id,
    root_cell_ids: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<PostDominatorReport> {
    let (nodes, fwd, _rev, truncated) = expand_directed(
        reader,
        space_id,
        root_cell_ids,
        relation_types,
        TraversalDirection::Outgoing,
        max_cells.max(1),
    )?;
    let exits: BTreeSet<Id> = nodes
        .iter()
        .filter(|n| fwd.get(*n).map_or(true, Vec::is_empty))
        .cloned()
        .collect();
    let pdom = compute_post_dom_sets(&nodes, &exits, &fwd);
    let ipdom = extract_ipdoms(&pdom, &exits);
    let control_dependence = compute_control_dependence(&nodes, &fwd, &ipdom, &pdom);
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("post_dominator_max_cells_reached".to_owned());
    }
    if exits.is_empty() && !nodes.is_empty() {
        obstructions.push("no_exit_cells_in_region".to_owned());
    }
    Ok(PostDominatorReport {
        exit_cell_ids: exits.into_iter().collect(),
        immediate_post_dominators: ipdom,
        control_dependence,
        truncated,
        obstructions,
    })
}

/// Computes a bounded backward slice combining incoming dependence and control dependence.
pub fn compute_backward_slice_in<R: SpaceReader>(
    reader: &R,
    space_id: &Id,
    target_cell_ids: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<SliceReport> {
    let (data_nodes, fwd, _rev, truncated) = expand_directed(
        reader,
        space_id,
        target_cell_ids,
        relation_types,
        TraversalDirection::Incoming,
        max_cells.max(1),
    )?;
    let exits: BTreeSet<Id> = data_nodes
        .iter()
        .filter(|n| fwd.get(*n).map_or(true, Vec::is_empty))
        .cloned()
        .collect();
    let pdom = compute_post_dom_sets(&data_nodes, &exits, &fwd);
    let ipdom = extract_ipdoms(&pdom, &exits);
    let cd = compute_control_dependence(&data_nodes, &fwd, &ipdom, &pdom);
    let mut control_nodes = BTreeSet::new();
    for target in target_cell_ids {
        if let Some(deps) = cd.get(target) {
            control_nodes.extend(deps.iter().cloned());
        }
    }
    let targets: BTreeSet<Id> = target_cell_ids.iter().cloned().collect();
    let mut data_only = data_nodes.clone();
    for t in &targets {
        data_only.remove(t);
    }
    let mut slice_all = data_nodes;
    slice_all.extend(control_nodes.iter().cloned());
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("slice_max_cells_reached".to_owned());
    }
    Ok(SliceReport {
        target_cell_ids: targets.into_iter().collect(),
        slice_cell_ids: slice_all.into_iter().collect(),
        control_dependent_cell_ids: control_nodes.into_iter().collect(),
        data_dependent_cell_ids: data_only.into_iter().collect(),
        truncated,
        obstructions,
    })
}

fn find_unsanitized_path<R: SpaceReader>(
    reader: &R,
    space_id: &Id,
    source: &Id,
    sinks: &BTreeSet<Id>,
    sanitizers: &BTreeSet<Id>,
    relation_types: &[String],
    max_cells: usize,
) -> Result<(Option<Vec<Id>>, bool)> {
    let mut visited = BTreeSet::from([source.clone()]);
    let mut parent: BTreeMap<Id, Id> = BTreeMap::new();
    let mut queue = VecDeque::from([source.clone()]);
    let mut truncated = false;
    while let Some(curr) = queue.pop_front() {
        if sinks.contains(&curr) {
            let mut path = vec![curr.clone()];
            let mut cur = &curr;
            while let Some(p) = parent.get(cur) {
                path.push(p.clone());
                cur = p;
            }
            path.reverse();
            return Ok((Some(path), truncated));
        }
        let edges = reader.incident_edges(
            space_id,
            &curr,
            TraversalDirection::Outgoing,
            relation_types,
        )?;
        for edge in edges {
            if edge.orientation != IncidenceOrientation::Directed || edge.from_cell_id != curr {
                continue;
            }
            let next = edge.to_cell_id;
            if sanitizers.contains(&next) || visited.contains(&next) {
                continue;
            }
            if visited.len() >= max_cells {
                truncated = true;
                continue;
            }
            visited.insert(next.clone());
            parent.insert(next.clone(), curr.clone());
            queue.push_back(next);
        }
    }
    Ok((None, truncated))
}

/// Checks whether any unsanitized directed path connects `high_sources` to `low_sinks`.
pub fn check_noninterference_in<R: SpaceReader>(
    reader: &R,
    space_id: &Id,
    high_sources: &[Id],
    low_sinks: &[Id],
    sanitizers: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<NoninterferenceReport> {
    let sink_set: BTreeSet<Id> = low_sinks.iter().cloned().collect();
    let san_set: BTreeSet<Id> = sanitizers.iter().cloned().collect();
    let mut witness_paths = Vec::new();
    let mut truncated = false;
    for src in high_sources {
        let (path, hit_cap) = find_unsanitized_path(
            reader,
            space_id,
            src,
            &sink_set,
            &san_set,
            relation_types,
            max_cells.max(1),
        )?;
        truncated = truncated || hit_cap;
        if let Some(p) = path {
            witness_paths.push(p);
        }
    }
    let mut cut_cells = BTreeSet::new();
    for path in &witness_paths {
        if path.len() > 2 {
            for mid in &path[1..path.len() - 1] {
                cut_cells.insert(mid.clone());
            }
        }
    }
    let mut obstructions = Vec::new();
    let status = if !witness_paths.is_empty() {
        obstructions.push("unsanitized_flow_detected".to_owned());
        NoninterferenceStatus::Violated
    } else if truncated {
        obstructions.push("noninterference_search_truncated".to_owned());
        NoninterferenceStatus::BoundedUnknown
    } else {
        NoninterferenceStatus::Verified
    };
    Ok(NoninterferenceReport {
        status,
        witness_paths,
        sanitizer_cut_cells: cut_cells.into_iter().collect(),
        truncated,
        obstructions,
    })
}
