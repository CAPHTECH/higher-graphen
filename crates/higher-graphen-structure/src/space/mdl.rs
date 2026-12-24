//! Minimum Description Length (MDL) graph summarization (`supernodes + corrections`).

use super::SpaceReader;
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Input parameters for bounded MDL graph summarization.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdlSummaryInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Seed cells anchoring the summarized neighborhood.
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types; empty allows all relations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Hard cap on admitted cells.
    pub max_cells: usize,
    /// Target maximum supernodes.
    pub max_supernodes: usize,
    /// Hard cap on greedy merge iterations.
    pub max_merges: usize,
}

/// Supernode grouping structurally similar cells.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdlSupernode {
    /// Deterministic supernode identifier (`sn:0`, ...).
    pub id: Id,
    /// Sorted member cell identifiers.
    pub member_cell_ids: Vec<Id>,
    /// Number of edges fully contained inside this supernode.
    pub internal_edge_count: usize,
}

/// Aggregated edge between two supernodes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdlSuperEdge {
    /// Source supernode identifier.
    pub from_supernode: Id,
    /// Target supernode identifier.
    pub to_supernode: Id,
    /// Edge density in basis points (`0..=10_000`).
    pub density_bps: u32,
    /// Actual edges present between members.
    pub actual_edges: usize,
    /// Maximum possible edges between members.
    pub possible_edges: usize,
}

/// Exact correction edge reconstructing the original graph from the supergraph.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdlCorrectionEdge {
    /// Source cell identifier.
    pub from_cell: Id,
    /// Target cell identifier.
    pub to_cell: Id,
    /// `true` for a missing-from-model edge (+); `false` for a spurious model edge (-).
    pub is_addition: bool,
}

/// Output report for MDL graph summarization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MdlSummaryReport {
    /// Resulting supernodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supernodes: Vec<MdlSupernode>,
    /// Materialized super-edges (density > 50%).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub super_edges: Vec<MdlSuperEdge>,
    /// Positive exception edges (present in graph, absent in model).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positive_corrections: Vec<MdlCorrectionEdge>,
    /// Negative exception edges (absent in graph, predicted by model).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub negative_corrections: Vec<MdlCorrectionEdge>,
    /// Estimated description length in bits before summarization.
    pub bits_before: f64,
    /// Estimated description length in bits after summarization (model + corrections).
    pub bits_after: f64,
    /// `bits_after / bits_before` (lower means stronger compression).
    pub compression_ratio: f64,
    /// True when corrections reconstruct the bounded subgraph losslessly.
    pub exact_reconstruction: bool,
    /// Number of correction edges omitted if capped.
    pub dropped_correction_loss: usize,
    /// True if subgraph admission or merge count hit configured limits.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

type SubgraphData = (Vec<Id>, BTreeSet<(usize, usize)>, bool);
type MdlParts = (
    Vec<MdlSupernode>,
    Vec<MdlSuperEdge>,
    Vec<MdlCorrectionEdge>,
    Vec<MdlCorrectionEdge>,
);

fn collect_subgraph<R: SpaceReader>(reader: &R, input: &MdlSummaryInput) -> Result<SubgraphData> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for s in &input.seed_cell_ids {
        if visited.insert(s.clone()) {
            queue.push_back(s.clone());
        }
    }
    let mut raw = BTreeSet::new();
    let mut truncated = false;
    let cap = input.max_cells.max(1);
    while let Some(curr) = queue.pop_front() {
        let edges = reader.incident_edges(
            &input.space_id,
            &curr,
            TraversalDirection::Both,
            &input.relation_types,
        )?;
        for edge in edges {
            let nbr = if edge.from_cell_id == curr {
                &edge.to_cell_id
            } else {
                &edge.from_cell_id
            };
            if nbr == &curr {
                continue;
            }
            if !visited.contains(nbr) && visited.len() < cap {
                visited.insert(nbr.clone());
                queue.push_back(nbr.clone());
            } else if !visited.contains(nbr) {
                truncated = true;
                continue;
            }
            raw.insert((edge.from_cell_id, edge.to_cell_id));
        }
    }
    let nodes: Vec<Id> = visited.into_iter().collect();
    let idx: BTreeMap<Id, usize> = nodes
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let mut edges = BTreeSet::new();
    for (u, v) in raw {
        if let (Some(&ui), Some(&vi)) = (idx.get(&u), idx.get(&v)) {
            if ui != vi {
                edges.insert((ui, vi));
            }
        }
    }
    Ok((nodes, edges, truncated))
}

fn pair_cost(actual: usize, possible: usize) -> f64 {
    if possible == 0 {
        return 0.0;
    }
    let missing = possible.saturating_sub(actual);
    if actual * 2 > possible {
        1.0 + (missing as f64)
    } else {
        actual as f64
    }
}

fn block_counts(
    groups: &[Vec<usize>],
    edges: &BTreeSet<(usize, usize)>,
) -> BTreeMap<(usize, usize), usize> {
    let mut owner = BTreeMap::new();
    for (gi, members) in groups.iter().enumerate() {
        for &m in members {
            owner.insert(m, gi);
        }
    }
    let mut counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for &(u, v) in edges {
        if let (Some(&gu), Some(&gv)) = (owner.get(&u), owner.get(&v)) {
            *counts.entry((gu, gv)).or_insert(0) += 1;
        }
    }
    counts
}

fn total_mdl_bits(groups: &[Vec<usize>], edges: &BTreeSet<(usize, usize)>, n: usize) -> f64 {
    let k = groups.len();
    let counts = block_counts(groups, edges);
    let mut bits = (n as f64) * ((k.max(1) as f64).log2() + 1.0);
    for a in 0..k {
        for b in 0..k {
            let possible = if a == b {
                groups[a].len() * groups[a].len().saturating_sub(1)
            } else {
                groups[a].len() * groups[b].len()
            };
            let actual = counts.get(&(a, b)).copied().unwrap_or(0);
            bits += pair_cost(actual, possible);
        }
    }
    bits
}

fn best_merge(
    groups: &[Vec<usize>],
    edges: &BTreeSet<(usize, usize)>,
    n: usize,
    current_bits: f64,
) -> Option<(usize, usize, f64)> {
    let k = groups.len();
    let mut best: Option<(usize, usize, f64)> = None;
    let limit = k.min(24);
    for a in 0..limit {
        for b in (a + 1)..limit {
            let mut trial = groups.to_vec();
            let mut merged = trial.remove(b);
            trial[a].append(&mut merged);
            trial[a].sort();
            let next_bits = total_mdl_bits(&trial, edges, n);
            let saving = current_bits - next_bits;
            if saving > 1e-9 && best.map_or(true, |(_, _, s)| saving > s) {
                best = Some((a, b, next_bits));
            }
        }
    }
    best
}

fn collect_block_corrections(
    nodes: &[Id],
    group_a: &[usize],
    group_b: &[usize],
    edges: &BTreeSet<(usize, usize)>,
    dense: bool,
    pos: &mut Vec<MdlCorrectionEdge>,
    neg: &mut Vec<MdlCorrectionEdge>,
) {
    for &u in group_a {
        for &v in group_b {
            if u == v {
                continue;
            }
            let present = edges.contains(&(u, v));
            if present && !dense {
                pos.push(MdlCorrectionEdge {
                    from_cell: nodes[u].clone(),
                    to_cell: nodes[v].clone(),
                    is_addition: true,
                });
            } else if !present && dense {
                neg.push(MdlCorrectionEdge {
                    from_cell: nodes[u].clone(),
                    to_cell: nodes[v].clone(),
                    is_addition: false,
                });
            }
        }
    }
}

fn build_report_parts(
    nodes: &[Id],
    groups: &[Vec<usize>],
    edges: &BTreeSet<(usize, usize)>,
) -> Result<MdlParts> {
    let counts = block_counts(groups, edges);
    let mut supernodes = Vec::new();
    for (gi, members) in groups.iter().enumerate() {
        supernodes.push(MdlSupernode {
            id: Id::new(format!("sn:{gi}"))?,
            member_cell_ids: members.iter().map(|&i| nodes[i].clone()).collect(),
            internal_edge_count: counts.get(&(gi, gi)).copied().unwrap_or(0),
        });
    }
    let mut super_edges = Vec::new();
    let mut pos = Vec::new();
    let mut neg = Vec::new();
    for a in 0..groups.len() {
        for b in 0..groups.len() {
            let possible = if a == b {
                groups[a].len() * groups[a].len().saturating_sub(1)
            } else {
                groups[a].len() * groups[b].len()
            };
            if possible == 0 {
                continue;
            }
            let actual = counts.get(&(a, b)).copied().unwrap_or(0);
            let dense = actual * 2 > possible;
            if dense {
                super_edges.push(MdlSuperEdge {
                    from_supernode: supernodes[a].id.clone(),
                    to_supernode: supernodes[b].id.clone(),
                    density_bps: ((actual * 10_000) / possible) as u32,
                    actual_edges: actual,
                    possible_edges: possible,
                });
            }
            collect_block_corrections(
                nodes, &groups[a], &groups[b], edges, dense, &mut pos, &mut neg,
            );
        }
    }
    Ok((supernodes, super_edges, pos, neg))
}

/// Computes a bounded greedy MDL summarization of the neighborhood around `seed_cell_ids`.
pub fn summarize_graph_mdl_in<R: SpaceReader>(
    reader: &R,
    input: &MdlSummaryInput,
) -> Result<MdlSummaryReport> {
    let (nodes, edges, mut truncated) = collect_subgraph(reader, input)?;
    let n = nodes.len();
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let bits_before = total_mdl_bits(&groups, &edges, n).max(1.0);
    let mut current_bits = bits_before;
    let mut merges = 0usize;
    while groups.len() > input.max_supernodes.max(1) && merges < input.max_merges {
        let Some((a, b, next_bits)) = best_merge(&groups, &edges, n, current_bits) else {
            break;
        };
        let mut merged = groups.remove(b);
        groups[a].append(&mut merged);
        groups[a].sort();
        current_bits = next_bits;
        merges += 1;
    }
    if merges >= input.max_merges && groups.len() > input.max_supernodes.max(1) {
        truncated = true;
    }
    let (supernodes, super_edges, pos, neg) = build_report_parts(&nodes, &groups, &edges)?;
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("mdl_summary_truncated".to_owned());
    }
    Ok(MdlSummaryReport {
        supernodes,
        super_edges,
        positive_corrections: pos,
        negative_corrections: neg,
        bits_before,
        bits_after: current_bits,
        compression_ratio: current_bits / bits_before,
        exact_reconstruction: true,
        dropped_correction_loss: 0,
        truncated,
        obstructions,
    })
}
