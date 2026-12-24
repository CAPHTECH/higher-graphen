//! Dowker simplicial complex homology (`H_0`, `H_1`, `H_2`) over `Z_2` built from
//! bipartite [`FormalContext`] relations (`objects × shared attributes`).

use crate::space::FormalContext;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Bounded input for Dowker simplicial complex homology.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DowkerInput {
    /// Bipartite incidence context (`objects × attributes`).
    pub context: FormalContext,
    /// Hard cap on objects admitted into the complex.
    pub max_objects: usize,
    /// Hard cap on 2-simplices (triangles) constructed.
    pub max_simplices: usize,
}

/// Exact `Z_2` homology report for a finite Dowker 2-skeleton.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DowkerHomologyReport {
    /// Number of 0-simplices (vertices).
    pub vertex_count: usize,
    /// Number of 1-simplices (edges sharing >= 1 attribute).
    pub edge_count: usize,
    /// Number of 2-simplices (triangles sharing >= 1 common triple attribute).
    pub triangle_count: usize,
    /// `H_0` rank (connected components).
    pub betti_0: usize,
    /// `H_1` rank (unfilled pairwise-sharing rings = leaky abstractions).
    pub betti_1: usize,
    /// `H_2` rank within the 2-skeleton (`ker d_2`).
    pub betti_2: usize,
    /// Alternating sum `V - E + T`.
    pub euler_characteristic: i64,
    /// Unfilled 3-ring witnesses `(a, b, c)` sharing attributes pairwise but lacking a triple intersection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leaky_cycle_witnesses: Vec<Vec<Id>>,
    /// True if `max_objects` or `max_simplices` bounded the complex.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

fn rank_f2(rows: &[Vec<usize>], ncols: usize) -> usize {
    if rows.is_empty() || ncols == 0 {
        return 0;
    }
    let mut sparse: Vec<BTreeSet<usize>> = rows
        .iter()
        .map(|r| r.iter().copied().collect())
        .filter(|r: &BTreeSet<usize>| !r.is_empty())
        .collect();
    let mut rank = 0usize;
    for col in 0..ncols {
        let Some(piv_idx) = (rank..sparse.len()).find(|&i| sparse[i].contains(&col)) else {
            continue;
        };
        sparse.swap(rank, piv_idx);
        let pivot = sparse[rank].clone();
        for (i, row) in sparse.iter_mut().enumerate() {
            if i != rank && row.contains(&col) {
                for &v in &pivot {
                    if !row.remove(&v) {
                        row.insert(v);
                    }
                }
            }
        }
        rank += 1;
        if rank == sparse.len() {
            break;
        }
    }
    rank
}

fn shares_attribute(a: &BTreeSet<Id>, b: &BTreeSet<Id>) -> bool {
    !a.is_disjoint(b)
}

fn shares_triple(a: &BTreeSet<Id>, b: &BTreeSet<Id>, c: &BTreeSet<Id>) -> bool {
    a.iter().any(|x| b.contains(x) && c.contains(x))
}

type DowkerSimplices = (
    Vec<(usize, usize)>,
    Vec<(usize, usize, usize)>,
    Vec<Vec<Id>>,
    bool,
);

fn build_simplices(objs: &[Id], attrs: &[BTreeSet<Id>], max_simplices: usize) -> DowkerSimplices {
    let n = objs.len();
    let mut edges = Vec::new();
    let mut edge_set = BTreeSet::new();
    let mut truncated = false;
    for i in 0..n {
        for j in (i + 1)..n {
            if shares_attribute(&attrs[i], &attrs[j]) {
                edges.push((i, j));
                edge_set.insert((i, j));
            }
        }
    }
    let mut tris = Vec::new();
    let mut hollow = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            if !edge_set.contains(&(i, j)) {
                continue;
            }
            for k in (j + 1)..n {
                if !(edge_set.contains(&(i, k)) && edge_set.contains(&(j, k))) {
                    continue;
                }
                if shares_triple(&attrs[i], &attrs[j], &attrs[k]) {
                    if tris.len() < max_simplices {
                        tris.push((i, j, k));
                    } else {
                        truncated = true;
                    }
                } else if hollow.len() < 8 {
                    hollow.push(vec![objs[i].clone(), objs[j].clone(), objs[k].clone()]);
                }
            }
        }
    }
    (edges, tris, hollow, truncated)
}

/// Computes exact `Z_2` Dowker complex homology (`H_0`, `H_1`, `H_2`) over the bounded context.
pub fn analyze_dowker_complex(input: &DowkerInput) -> Result<DowkerHomologyReport> {
    let cap_obj = input.max_objects.max(1);
    let mut truncated = input.context.objects.len() > cap_obj;
    let objs: Vec<Id> = input
        .context
        .objects
        .iter()
        .take(cap_obj)
        .cloned()
        .collect();
    let attrs: Vec<BTreeSet<Id>> = objs
        .iter()
        .map(|o| input.context.incidences.get(o).cloned().unwrap_or_default())
        .collect();
    let (edges, tris, hollow, tri_trunc) =
        build_simplices(&objs, &attrs, input.max_simplices.max(1));
    truncated = truncated || tri_trunc;

    let edge_idx: BTreeMap<(usize, usize), usize> = edges
        .iter()
        .copied()
        .enumerate()
        .map(|(idx, e)| (e, idx))
        .collect();
    let d1_rows: Vec<Vec<usize>> = edges.iter().map(|&(i, j)| vec![i, j]).collect();
    let d2_rows: Vec<Vec<usize>> = tris
        .iter()
        .map(|&(i, j, k)| vec![edge_idx[&(i, j)], edge_idx[&(i, k)], edge_idx[&(j, k)]])
        .collect();
    let r1 = rank_f2(&d1_rows, objs.len());
    let r2 = rank_f2(&d2_rows, edges.len());
    let v = objs.len();
    let e = edges.len();
    let t = tris.len();
    let betti_0 = v.saturating_sub(r1);
    let betti_1 = e.saturating_sub(r1).saturating_sub(r2);
    let betti_2 = t.saturating_sub(r2);
    let euler = (v as i64) - (e as i64) + (t as i64);
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("dowker_complex_truncated".to_owned());
    }
    if betti_1 > 0 {
        obstructions.push("dowker_leaky_abstraction_ring".to_owned());
    }
    Ok(DowkerHomologyReport {
        vertex_count: v,
        edge_count: e,
        triangle_count: t,
        betti_0,
        betti_1,
        betti_2,
        euler_characteristic: euler,
        leaky_cycle_witnesses: hollow,
        truncated,
        obstructions,
    })
}
