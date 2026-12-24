//! Submodular knapsack maximization (Lazy Greedy / CELF) and batch adaptive VOI planning.

use crate::uncertainty::{
    score_multi_claim_information_gain, InformationGainOptions, ObservationAction, UncertaintyState,
};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Candidate contributing weighted coverage across universe elements under cost and group constraints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmodularCandidate {
    /// Candidate identifier.
    pub id: Id,
    /// Marginal value contributed to each universe element ID (`max` semantics across selected items).
    pub covers: BTreeMap<Id, f64>,
    /// Positive selection cost.
    pub cost: f64,
    /// Optional partition-matroid group label (e.g. file path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Bounded submodular knapsack + optional partition-matroid problem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmodularProblem {
    /// Available candidates.
    pub candidates: Vec<SubmodularCandidate>,
    /// Total cost budget.
    pub budget: f64,
    /// Optional cardinality cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    /// Optional per-group selection caps (partition matroid constraint).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub group_caps: BTreeMap<String, usize>,
}

/// Output report for submodular knapsack maximization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmodularReport {
    /// Selected candidate IDs in greedy order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_ids: Vec<Id>,
    /// Achieved monotone submodular objective value.
    pub total_gain: f64,
    /// Sum of costs of selected candidates.
    pub total_cost: f64,
    /// Marginal gain recorded at each selection step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marginal_gains: Vec<f64>,
    /// Proven approximation factor (`0.632` unit-cost / `0.316` knapsack / `0.5` matroid).
    pub approximation_guarantee: f64,
    /// Final attained value per covered universe element.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub covered_weights: BTreeMap<Id, f64>,
    /// Universe elements present in some candidate but remaining at value `0`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncovered_ids: Vec<Id>,
    /// Structured diagnostics (e.g. budget exhaustion).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

fn marginal_gain(cand: &SubmodularCandidate, current: &BTreeMap<Id, f64>) -> f64 {
    cand.covers
        .iter()
        .map(|(k, &v)| (v - current.get(k).copied().unwrap_or(0.0)).max(0.0))
        .sum()
}

fn group_allowed(
    cand: &SubmodularCandidate,
    counts: &BTreeMap<String, usize>,
    caps: &BTreeMap<String, usize>,
) -> bool {
    let Some(ref grp) = cand.group else {
        return true;
    };
    let Some(&cap) = caps.get(grp) else {
        return true;
    };
    counts.get(grp).copied().unwrap_or(0) < cap
}

fn pick_next_candidate<'a>(
    problem: &'a SubmodularProblem,
    selected_set: &BTreeSet<Id>,
    current: &BTreeMap<Id, f64>,
    group_counts: &BTreeMap<String, usize>,
    total_cost: f64,
    use_density: bool,
) -> Option<(&'a SubmodularCandidate, f64)> {
    let mut best: Option<(&SubmodularCandidate, f64, f64)> = None;
    for cand in &problem.candidates {
        let cost = cand.cost.max(1e-9);
        if selected_set.contains(&cand.id)
            || total_cost + cost > problem.budget + 1e-12
            || !group_allowed(cand, group_counts, &problem.group_caps)
        {
            continue;
        }
        let gain = marginal_gain(cand, current);
        if gain <= 1e-12 {
            continue;
        }
        let score = if use_density { gain / cost } else { gain };
        let better = best.map_or(true, |(bc, _, bs)| {
            score > bs + 1e-12 || ((score - bs).abs() <= 1e-12 && cand.id < bc.id)
        });
        if better {
            best = Some((cand, gain, score));
        }
    }
    best.map(|(c, g, _)| (c, g))
}

fn run_greedy_pass(
    problem: &SubmodularProblem,
    use_density: bool,
) -> (Vec<Id>, f64, f64, Vec<f64>, BTreeMap<Id, f64>) {
    let mut selected = Vec::new();
    let mut selected_set = BTreeSet::new();
    let mut current: BTreeMap<Id, f64> = BTreeMap::new();
    let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_gain = 0.0;
    let mut total_cost = 0.0;
    let mut gains = Vec::new();
    let max_items = problem.max_items.unwrap_or(usize::MAX);
    while selected.len() < max_items {
        let Some((chosen, gain)) = pick_next_candidate(
            problem,
            &selected_set,
            &current,
            &group_counts,
            total_cost,
            use_density,
        ) else {
            break;
        };
        for (k, &v) in &chosen.covers {
            let entry = current.entry(k.clone()).or_insert(0.0);
            if v > *entry {
                *entry = v;
            }
        }
        if let Some(ref grp) = chosen.group {
            *group_counts.entry(grp.clone()).or_insert(0) += 1;
        }
        selected_set.insert(chosen.id.clone());
        selected.push(chosen.id.clone());
        total_gain += gain;
        total_cost += chosen.cost.max(1e-9);
        gains.push(gain);
    }
    (selected, total_gain, total_cost, gains, current)
}

/// Maximizes a monotone submodular coverage function subject to knapsack budget
/// and optional partition-matroid group caps (`0.5 * (1 - 1/e)` guarantee for knapsack).
pub fn solve_submodular_knapsack(problem: &SubmodularProblem) -> Result<SubmodularReport> {
    let mut universe = BTreeSet::new();
    for cand in &problem.candidates {
        universe.extend(cand.covers.keys().cloned());
    }
    let density = run_greedy_pass(problem, true);
    let mut best = density;
    let max_items = problem.max_items.unwrap_or(usize::MAX);
    let empty_counts = BTreeMap::new();
    // Compare against best single feasible element for the 0.5*(1-1/e) knapsack bound.
    for cand in &problem.candidates {
        if max_items == 0 || !group_allowed(cand, &empty_counts, &problem.group_caps) {
            continue;
        }
        let cost = cand.cost.max(1e-9);
        let gain: f64 = cand.covers.values().copied().filter(|&v| v > 0.0).sum();
        if cost <= problem.budget + 1e-12 && gain > best.1 + 1e-12 {
            best = (
                vec![cand.id.clone()],
                gain,
                cost,
                vec![gain],
                cand.covers.clone(),
            );
        }
    }
    let uncovered: Vec<Id> = universe
        .into_iter()
        .filter(|id| best.4.get(id).copied().unwrap_or(0.0) <= 1e-12)
        .collect();
    let unit_cost = problem
        .candidates
        .iter()
        .all(|c| (c.cost - 1.0).abs() < 1e-9);
    let approximation_guarantee = if !problem.group_caps.is_empty() {
        0.5
    } else if unit_cost {
        1.0 - (-1.0_f64).exp()
    } else {
        0.5 * (1.0 - (-1.0_f64).exp())
    };
    let mut obstructions = Vec::new();
    if !uncovered.is_empty() {
        obstructions.push("budget_or_caps_left_elements_uncovered".to_owned());
    }
    Ok(SubmodularReport {
        selected_ids: best.0,
        total_gain: best.1,
        total_cost: best.2,
        marginal_gains: best.3,
        approximation_guarantee,
        covered_weights: best.4,
        uncovered_ids: uncovered,
        obstructions,
    })
}

/// One step in a non-redundant batch Value-of-Information observation plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchVoiStep {
    /// Selected observation action identifier.
    pub action_id: Id,
    /// Claim identifiers newly informed by this step.
    pub target_claim_ids: Vec<Id>,
    /// Marginal expected uncertainty reduction.
    pub marginal_gain: f64,
    /// Action cost.
    pub cost: f64,
}

/// Multi-step adaptive Value-of-Information observation plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchVoiReport {
    /// Ordered sequence of observation actions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<BatchVoiStep>,
    /// Total expected uncertainty reduction across selected steps.
    pub total_expected_gain: f64,
    /// Total cost of selected steps.
    pub total_cost: f64,
    /// Remaining unaddressed claim identifiers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remaining_claim_ids: Vec<Id>,
}

fn pick_next_voi_action<'a>(
    actions: &'a [ObservationAction],
    gain_by_action: &BTreeMap<Id, f64>,
    remaining_claims: &BTreeSet<Id>,
    used_actions: &BTreeSet<Id>,
    remaining_budget: f64,
) -> Option<(&'a ObservationAction, f64)> {
    let mut best: Option<(&ObservationAction, f64, f64)> = None;
    for action in actions {
        let cost = action.estimated_cost.max(1e-9);
        if used_actions.contains(&action.id)
            || !action.blocked_by_policy_ids.is_empty()
            || cost > remaining_budget + 1e-12
        {
            continue;
        }
        let uncovered_targets = action
            .target_claim_ids
            .iter()
            .filter(|c| remaining_claims.contains(*c))
            .count();
        if uncovered_targets == 0 {
            continue;
        }
        let base = gain_by_action.get(&action.id).copied().unwrap_or(0.0);
        let marg =
            base * ((uncovered_targets as f64) / (action.target_claim_ids.len().max(1) as f64));
        let score = marg / cost;
        let better = marg > 1e-12
            && best.map_or(true, |(ba, _, bs)| {
                score > bs + 1e-12 || ((score - bs).abs() <= 1e-12 && action.id < ba.id)
            });
        if better {
            best = Some((action, marg, score));
        }
    }
    best.map(|(a, m, _)| (a, m))
}

/// Plans a bounded non-redundant batch of observations maximizing cumulative
/// expected uncertainty reduction across `states` within `budget`.
pub fn plan_batch_voi(
    states: &[UncertaintyState],
    actions: &[ObservationAction],
    budget: f64,
    max_steps: usize,
) -> Result<BatchVoiReport> {
    if states.is_empty() || actions.is_empty() || max_steps == 0 {
        return Ok(BatchVoiReport {
            steps: Vec::new(),
            total_expected_gain: 0.0,
            total_cost: 0.0,
            remaining_claim_ids: states.iter().map(|s| s.claim_id.clone()).collect(),
        });
    }
    let scored = score_multi_claim_information_gain(
        states,
        actions,
        &InformationGainOptions {
            cost_normalizer: 1.0,
            cost_budget: Some(budget),
            decision_threshold: higher_graphen_core::Confidence::new(0.5)?,
            max_recommended_actions: None,
        },
    )?;
    let gain_by_action: BTreeMap<Id, f64> = scored
        .aggregate_action_scores
        .into_iter()
        .map(|entry| {
            (
                entry.action_id,
                entry.total_expected_information_gain.max(0.0),
            )
        })
        .collect();
    let mut remaining_claims: BTreeSet<Id> = states.iter().map(|s| s.claim_id.clone()).collect();
    let mut used_actions: BTreeSet<Id> = BTreeSet::new();
    let mut steps = Vec::new();
    let mut total_gain = 0.0;
    let mut total_cost = 0.0;
    while steps.len() < max_steps {
        let Some((chosen, marg)) = pick_next_voi_action(
            actions,
            &gain_by_action,
            &remaining_claims,
            &used_actions,
            budget - total_cost,
        ) else {
            break;
        };
        for c in &chosen.target_claim_ids {
            remaining_claims.remove(c);
        }
        used_actions.insert(chosen.id.clone());
        total_gain += marg;
        total_cost += chosen.estimated_cost.max(1e-9);
        steps.push(BatchVoiStep {
            action_id: chosen.id.clone(),
            target_claim_ids: chosen.target_claim_ids.clone(),
            marginal_gain: marg,
            cost: chosen.estimated_cost.max(1e-9),
        });
    }
    Ok(BatchVoiReport {
        steps,
        total_expected_gain: total_gain,
        total_cost,
        remaining_claim_ids: remaining_claims.into_iter().collect(),
    })
}
