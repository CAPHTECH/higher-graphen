//! Default exact `i64` difference-constraint solver using `i128` Bellman-Ford.

use super::spec::{
    constraint_error, make_constraint_obstruction, DifferenceReport, DifferenceSolver,
    DifferenceSystem, NegativeCycleWitness,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Exact integer difference-constraint solver backed by `i128` Bellman-Ford.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDifferenceSolver;

#[derive(Clone, Debug)]
struct DiffEdge {
    from: usize,
    to: usize,
    weight: i128,
    cid: Id,
}

fn default_space_id(space_id: &Option<Id>) -> Result<Id> {
    match space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/default"),
    }
}

fn validate_and_build(system: &DifferenceSystem) -> Result<(Vec<Id>, Vec<DiffEdge>)> {
    let mut seen_ids = BTreeSet::new();
    let mut var_set = BTreeSet::new();
    for c in &system.constraints {
        if !seen_ids.insert(c.id.clone()) {
            return Err(constraint_error(
                "constraints",
                format!("duplicate constraint id `{}`", c.id),
            ));
        }
        var_set.insert(c.lhs.clone());
        var_set.insert(c.rhs.clone());
    }

    let vars: Vec<Id> = var_set.into_iter().collect();
    let mut var_index = BTreeMap::new();
    for (idx, var_id) in vars.iter().enumerate() {
        var_index.insert(var_id.clone(), idx);
    }

    let mut edges = Vec::with_capacity(system.constraints.len());
    for c in &system.constraints {
        let from = *var_index
            .get(&c.rhs)
            .ok_or_else(|| constraint_error("constraints", "missing rhs variable index"))?;
        let to = *var_index
            .get(&c.lhs)
            .ok_or_else(|| constraint_error("constraints", "missing lhs variable index"))?;
        edges.push(DiffEdge {
            from,
            to,
            weight: i128::from(c.upper_bound),
            cid: c.id.clone(),
        });
    }
    Ok((vars, edges))
}

fn relax_pass(
    edges: &[DiffEdge],
    dist: &mut [i128],
    pred: &mut [Option<(usize, usize)>],
) -> Result<Option<usize>> {
    let mut updated = None;
    for (idx, edge) in edges.iter().enumerate() {
        let next = dist[edge.from]
            .checked_add(edge.weight)
            .ok_or_else(|| constraint_error("upper_bound", "distance overflow"))?;
        if next < dist[edge.to] {
            dist[edge.to] = next;
            pred[edge.to] = Some((edge.from, idx));
            updated = Some(edge.to);
        }
    }
    Ok(updated)
}

enum BfOutcome {
    Feasible(Vec<i128>),
    NegativeCycle {
        start: usize,
        pred: Vec<Option<(usize, usize)>>,
    },
}

fn run_bellman_ford(n: usize, edges: &[DiffEdge]) -> Result<BfOutcome> {
    let mut dist = vec![0i128; n];
    let mut pred: Vec<Option<(usize, usize)>> = vec![None; n];
    for pass in 0..n {
        let updated = relax_pass(edges, &mut dist, &mut pred)?;
        let Some(node) = updated else {
            return Ok(BfOutcome::Feasible(dist));
        };
        if pass == n - 1 {
            return Ok(BfOutcome::NegativeCycle { start: node, pred });
        }
    }
    Ok(BfOutcome::Feasible(dist))
}

fn find_cycle_entry(n: usize, start: usize, pred: &[Option<(usize, usize)>]) -> Result<usize> {
    let mut cur = start;
    for _ in 0..n {
        let (prev, _) =
            pred[cur].ok_or_else(|| constraint_error("constraints", "broken predecessor chain"))?;
        cur = prev;
    }
    Ok(cur)
}

fn extract_negative_cycle(
    n: usize,
    start: usize,
    pred: &[Option<(usize, usize)>],
    edges: &[DiffEdge],
) -> Result<NegativeCycleWitness> {
    let entry = find_cycle_entry(n, start, pred)?;
    let mut cycle_edges = Vec::new();
    let mut node = entry;
    loop {
        let (prev, edge_idx) = pred[node]
            .ok_or_else(|| constraint_error("constraints", "broken cycle predecessor"))?;
        cycle_edges.push(edge_idx);
        node = prev;
        if node == entry {
            break;
        }
        if cycle_edges.len() > n {
            return Err(constraint_error(
                "constraints",
                "cycle extraction exceeded node bound",
            ));
        }
    }
    cycle_edges.reverse();

    let mut total_weight = 0i128;
    let mut constraint_ids = Vec::with_capacity(cycle_edges.len());
    for &edge_idx in &cycle_edges {
        total_weight = total_weight
            .checked_add(edges[edge_idx].weight)
            .ok_or_else(|| constraint_error("upper_bound", "cycle weight overflow"))?;
        constraint_ids.push(edges[edge_idx].cid.clone());
    }
    if total_weight >= 0 {
        return Err(constraint_error(
            "constraints",
            "extracted cycle is not strictly negative",
        ));
    }
    Ok(NegativeCycleWitness {
        constraint_ids,
        total_weight,
    })
}

fn build_assignment(vars: &[Id], dist: &[i128]) -> Result<BTreeMap<Id, i64>> {
    let (Some(&min_v), Some(&max_v)) = (dist.iter().min(), dist.iter().max()) else {
        return Ok(BTreeMap::new());
    };
    // Shift origin only when raw values exceed i64 bounds; difference constraints are translation-invariant.
    let i64_min = i128::from(i64::MIN);
    let i64_max = i128::from(i64::MAX);
    let shift = if min_v < i64_min || max_v > i64_max {
        if max_v - min_v > i64_max - i64_min {
            return Err(constraint_error(
                "upper_bound",
                "assignment span exceeds i64 range",
            ));
        }
        i64_min - min_v
    } else {
        0
    };
    let mut assignment = BTreeMap::new();
    for (idx, var_id) in vars.iter().enumerate() {
        let shifted = dist[idx]
            .checked_add(shift)
            .ok_or_else(|| constraint_error("upper_bound", "assignment overflow"))?;
        let val = i64::try_from(shifted)
            .map_err(|_| constraint_error("upper_bound", "assignment overflow"))?;
        assignment.insert(var_id.clone(), val);
    }
    Ok(assignment)
}

impl DifferenceSolver for DefaultDifferenceSolver {
    fn solve(&self, system: &DifferenceSystem) -> Result<DifferenceReport> {
        let (vars, edges) = validate_and_build(system)?;
        if system.constraints.is_empty() {
            return Ok(DifferenceReport {
                satisfiable: true,
                assignment: Some(BTreeMap::new()),
                negative_cycle: None,
                obstructions: Vec::new(),
            });
        }

        match run_bellman_ford(vars.len(), &edges)? {
            BfOutcome::Feasible(dist) => {
                let assignment = build_assignment(&vars, &dist)?;
                Ok(DifferenceReport {
                    satisfiable: true,
                    assignment: Some(assignment),
                    negative_cycle: None,
                    obstructions: Vec::new(),
                })
            }
            BfOutcome::NegativeCycle { start, pred } => {
                let cycle = extract_negative_cycle(vars.len(), start, &pred, &edges)?;
                let space_id = default_space_id(&system.space_id)?;
                let obs = make_constraint_obstruction(
                    Id::new("obs/diff/negative_cycle")?,
                    &space_id,
                    "Difference constraints contain a negative cycle",
                    format!(
                        "Negative cycle over {} constraints with total weight {}",
                        cycle.constraint_ids.len(),
                        cycle.total_weight
                    ),
                )?;
                Ok(DifferenceReport {
                    satisfiable: false,
                    assignment: None,
                    negative_cycle: Some(cycle),
                    obstructions: vec![obs],
                })
            }
        }
    }
}
