//! Deterministic Pareto frontier filtering and bounded minimum hitting set solver.

use higher_graphen_core::{CoreError, Id, Result, ReviewStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Optimization direction for one objective.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveDirection {
    /// Higher score is better.
    Maximize,
    /// Lower score is better.
    Minimize,
}

/// Objective definition used in Pareto ranking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Objective {
    /// Objective identifier.
    pub id: Id,
    /// Optimization direction.
    pub direction: ObjectiveDirection,
    /// Positive weight used for tie-break scalarization.
    pub weight: f64,
    /// Lexicographic priority (lower value = higher priority).
    pub priority: u32,
}

/// Single candidate evaluated across objectives and hard constraints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizationCandidate {
    /// Candidate identifier.
    pub id: Id,
    /// Measured score per objective identifier.
    pub scores: BTreeMap<Id, f64>,
    /// Hard constraint IDs violated by this candidate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violated_hard_constraints: Vec<Id>,
}

/// Finite multi-objective optimization problem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizationProblem {
    /// Problem identifier.
    pub id: Id,
    /// Objectives to optimize.
    pub objectives: Vec<Objective>,
    /// Candidate options.
    pub candidates: Vec<OptimizationCandidate>,
    /// Optional cap on selected top-ranked Pareto candidates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_selected: Option<usize>,
}

/// Feasibility status of an optimization run.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptimizationStatus {
    /// At least one feasible Pareto-optimal candidate was found.
    Optimal,
    /// All candidates violated hard constraints or none were supplied.
    Infeasible,
}

/// Structured output report for multi-objective optimization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizationReport {
    /// Evaluated problem identifier.
    pub problem_id: Id,
    /// Overall feasibility status.
    pub status: OptimizationStatus,
    /// Selected top candidates from the Pareto frontier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_candidate_ids: Vec<Id>,
    /// All feasible candidates ranked by Pareto tier then priority/weight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranked_candidate_ids: Vec<Id>,
    /// Non-dominated feasible candidate identifiers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pareto_frontier: Vec<Id>,
    /// Feasible candidates strictly dominated by another feasible candidate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dominated_candidate_ids: Vec<Id>,
    /// Union of violated hard constraint identifiers across rejected candidates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violated_constraint_ids: Vec<Id>,
    /// Structured diagnostics describing missing scores or infeasibility.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
    /// Recommendations remain unreviewed until accepted by a caller workflow.
    pub review_status: ReviewStatus,
}

fn oriented_score(cand: &OptimizationCandidate, obj: &Objective) -> f64 {
    let raw = cand.scores.get(&obj.id).copied().unwrap_or(0.0);
    match obj.direction {
        ObjectiveDirection::Maximize => raw,
        ObjectiveDirection::Minimize => -raw,
    }
}

fn dominates(
    a: &OptimizationCandidate,
    b: &OptimizationCandidate,
    objectives: &[Objective],
) -> bool {
    let mut strictly_better = false;
    for obj in objectives {
        let sa = oriented_score(a, obj);
        let sb = oriented_score(b, obj);
        if sa < sb - 1e-12 {
            return false;
        }
        if sa > sb + 1e-12 {
            strictly_better = true;
        }
    }
    strictly_better
}

fn weighted_scalar(cand: &OptimizationCandidate, objectives: &[Objective]) -> f64 {
    objectives
        .iter()
        .map(|obj| oriented_score(cand, obj) * obj.weight.max(0.0))
        .sum()
}

fn compare_feasible(
    a: &OptimizationCandidate,
    b: &OptimizationCandidate,
    frontier: &BTreeSet<Id>,
    objectives: &[Objective],
) -> std::cmp::Ordering {
    let fa = frontier.contains(&a.id);
    let fb = frontier.contains(&b.id);
    fb.cmp(&fa)
        .then_with(|| weighted_scalar(b, objectives).total_cmp(&weighted_scalar(a, objectives)))
        .then_with(|| a.id.cmp(&b.id))
}

/// Evaluates hard constraints, extracts the strict Pareto frontier, and ranks candidates.
pub fn solve_pareto_optimization(problem: &OptimizationProblem) -> Result<OptimizationReport> {
    if problem.objectives.is_empty() {
        return Err(CoreError::MalformedField {
            field: "optimization.objectives".to_owned(),
            reason: "at least one objective is required".to_owned(),
        });
    }
    let mut violated = BTreeSet::new();
    let mut obstructions = Vec::new();
    let mut feasible: Vec<&OptimizationCandidate> = Vec::new();
    for cand in &problem.candidates {
        if !cand.violated_hard_constraints.is_empty() {
            violated.extend(cand.violated_hard_constraints.iter().cloned());
            continue;
        }
        if problem
            .objectives
            .iter()
            .any(|o| !cand.scores.contains_key(&o.id))
        {
            obstructions.push(format!("candidate_missing_measurement:{}", cand.id));
        }
        feasible.push(cand);
    }
    let mut pareto_set = BTreeSet::new();
    let mut dominated = BTreeSet::new();
    for i in 0..feasible.len() {
        let is_dom = (0..feasible.len())
            .any(|j| i != j && dominates(feasible[j], feasible[i], &problem.objectives));
        if is_dom {
            dominated.insert(feasible[i].id.clone());
        } else {
            pareto_set.insert(feasible[i].id.clone());
        }
    }
    let mut sorted_objectives = problem.objectives.clone();
    sorted_objectives.sort_by_key(|o| (o.priority, o.id.clone()));
    feasible.sort_by(|a, b| compare_feasible(a, b, &pareto_set, &sorted_objectives));
    let ranked: Vec<Id> = feasible.iter().map(|c| c.id.clone()).collect();
    let mut selected: Vec<Id> = ranked
        .iter()
        .filter(|id| pareto_set.contains(*id))
        .cloned()
        .collect();
    if let Some(cap) = problem.max_selected {
        selected.truncate(cap);
    }
    let status = if feasible.is_empty() {
        obstructions.push("infeasible_constraint_set".to_owned());
        OptimizationStatus::Infeasible
    } else {
        OptimizationStatus::Optimal
    };
    Ok(OptimizationReport {
        problem_id: problem.id.clone(),
        status,
        selected_candidate_ids: selected,
        ranked_candidate_ids: ranked,
        pareto_frontier: pareto_set.into_iter().collect(),
        dominated_candidate_ids: dominated.into_iter().collect(),
        violated_constraint_ids: violated.into_iter().collect(),
        obstructions,
        review_status: ReviewStatus::Unreviewed,
    })
}

/// Finite minimum hitting set problem (`choose min-cost H hitting every non-empty set`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HittingSetProblem {
    /// Non-empty conflict/obligation sets to hit.
    pub universe_sets: Vec<BTreeSet<Id>>,
    /// Non-negative cost per element (defaults to `1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub element_costs: BTreeMap<Id, u64>,
    /// Branch-and-bound node limit before returning best-found / greedy solution.
    pub max_nodes: usize,
}

/// Output report for minimum hitting set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HittingSetReport {
    /// Selected hitting set identifiers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_ids: Vec<Id>,
    /// Total cost of selected elements.
    pub total_cost: u64,
    /// True if optimality was proven within `max_nodes`.
    pub exact: bool,
    /// Search nodes expanded.
    pub nodes_expanded: usize,
    /// Number of sets left unhit (0 when feasible).
    pub unhit_count: usize,
}

struct SearchState<'a> {
    sets: &'a [BTreeSet<Id>],
    costs: &'a BTreeMap<Id, u64>,
    max_nodes: usize,
    nodes_expanded: usize,
    best: Option<(u64, BTreeSet<Id>)>,
    hit_limit: bool,
}

fn elem_cost(costs: &BTreeMap<Id, u64>, id: &Id) -> u64 {
    costs.get(id).copied().unwrap_or(1).max(1)
}

fn bnb_search(state: &mut SearchState<'_>, chosen: &mut BTreeSet<Id>, cost: u64) {
    if state.nodes_expanded >= state.max_nodes {
        state.hit_limit = true;
        return;
    }
    state.nodes_expanded += 1;
    if let Some((best_cost, _)) = state.best {
        if cost >= best_cost {
            return;
        }
    }
    let next_unhit = state
        .sets
        .iter()
        .filter(|s| s.is_disjoint(chosen))
        .min_by_key(|s| s.len());
    let Some(target_set) = next_unhit else {
        state.best = Some((cost, chosen.clone()));
        return;
    };
    for elem in target_set {
        let c = elem_cost(state.costs, elem);
        chosen.insert(elem.clone());
        bnb_search(state, chosen, cost + c);
        chosen.remove(elem);
    }
}

fn greedy_hitting_set(sets: &[BTreeSet<Id>], costs: &BTreeMap<Id, u64>) -> (u64, BTreeSet<Id>) {
    let mut chosen = BTreeSet::new();
    let mut total_cost = 0u64;
    loop {
        let unhit: Vec<&BTreeSet<Id>> = sets.iter().filter(|s| s.is_disjoint(&chosen)).collect();
        if unhit.is_empty() {
            break;
        }
        let mut counts: BTreeMap<&Id, usize> = BTreeMap::new();
        for set in &unhit {
            for e in *set {
                *counts.entry(e).or_insert(0) += 1;
            }
        }
        let best = counts.into_iter().max_by(|(ea, ca), (eb, cb)| {
            let ra = (*ca as f64) / (elem_cost(costs, ea) as f64);
            let rb = (*cb as f64) / (elem_cost(costs, eb) as f64);
            ra.total_cmp(&rb).then_with(|| eb.cmp(ea))
        });
        let Some((elem, _)) = best else {
            break;
        };
        total_cost += elem_cost(costs, elem);
        chosen.insert(elem.clone());
    }
    (total_cost, chosen)
}

/// Solves a bounded minimum hitting set problem via branch-and-bound with greedy fallback.
pub fn solve_minimum_hitting_set(problem: &HittingSetProblem) -> Result<HittingSetReport> {
    let non_empty: Vec<BTreeSet<Id>> = problem
        .universe_sets
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect();
    if non_empty.is_empty() {
        return Ok(HittingSetReport {
            selected_ids: Vec::new(),
            total_cost: 0,
            exact: true,
            nodes_expanded: 0,
            unhit_count: 0,
        });
    }
    let greedy = greedy_hitting_set(&non_empty, &problem.element_costs);
    let mut state = SearchState {
        sets: &non_empty,
        costs: &problem.element_costs,
        max_nodes: problem.max_nodes.max(1),
        nodes_expanded: 0,
        best: Some(greedy),
        hit_limit: false,
    };
    let mut chosen = BTreeSet::new();
    bnb_search(&mut state, &mut chosen, 0);
    let (total_cost, selected) = state.best.unwrap_or((0, BTreeSet::new()));
    let unhit_count = non_empty
        .iter()
        .filter(|s| s.is_disjoint(&selected))
        .count();
    Ok(HittingSetReport {
        selected_ids: selected.into_iter().collect(),
        total_cost,
        exact: !state.hit_limit,
        nodes_expanded: state.nodes_expanded,
        unhit_count,
    })
}
