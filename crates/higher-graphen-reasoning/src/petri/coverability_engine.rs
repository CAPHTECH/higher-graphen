//! Internal exploration engines for Karp-Miller coverability and bounded reachability.

use super::coverability::{
    BoundedReachabilityReport, CoverabilityEdge, CoverabilityNode, CoverabilityOptions,
    CoverabilityReport, CoverabilityStatus, DeadlockWitness, ForbiddenMarkingRule,
    ForbiddenMarkingWitness, StarvationFinding, StarvationKind, UnboundedFinding, WitnessKind,
};
use super::model::{malformed, ExtendedToken, Marking, OmegaMarking, PetriNet};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

struct CoverabilityState<'a> {
    net: &'a PetriNet,
    options: &'a CoverabilityOptions,
    bounded_places: BTreeSet<Id>,
    nodes: Vec<CoverabilityNode>,
    edges: Vec<CoverabilityEdge>,
    deadlocks: Vec<DeadlockWitness>,
    unbounded: BTreeMap<Id, UnboundedFinding>,
    fired_transitions: BTreeSet<Id>,
    forbidden: Vec<ForbiddenMarkingWitness>,
    max_observed: BTreeMap<Id, ExtendedToken>,
    truncated: bool,
}

struct ReachabilityState {
    markings: Vec<Marking>,
    seen: BTreeMap<Marking, usize>,
    parents: Vec<Option<(usize, Id)>>,
    depths: Vec<usize>,
    edges: Vec<CoverabilityEdge>,
    deadlocks: Vec<DeadlockWitness>,
    forbidden: Vec<ForbiddenMarkingWitness>,
    queue: VecDeque<usize>,
    truncated: bool,
}

pub(crate) fn run_coverability(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<CoverabilityReport> {
    validate_options(net, options)?;
    let root_marking = net.initial_marking()?.to_omega();
    let max_observed = root_marking.tokens.clone();
    let bounded_places = net.bounded_place_ids();
    let root = CoverabilityNode {
        id: 0,
        marking: root_marking,
        depth: 0,
        parent: None,
        via_transition: None,
        covered_by: None,
    };
    let mut state = CoverabilityState {
        net,
        options,
        bounded_places,
        nodes: vec![root],
        edges: Vec::new(),
        deadlocks: Vec::new(),
        unbounded: BTreeMap::new(),
        fired_transitions: BTreeSet::new(),
        forbidden: Vec::new(),
        max_observed,
        truncated: false,
    };
    explore_coverability(&mut state)?;
    Ok(finalize_coverability_report(state))
}

pub(crate) fn run_bounded_reachability(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<BoundedReachabilityReport> {
    validate_options(net, options)?;
    let initial = net.initial_marking()?;
    let mut state = ReachabilityState {
        markings: vec![initial.clone()],
        seen: BTreeMap::from([(initial, 0)]),
        parents: vec![None],
        depths: vec![0_usize],
        edges: Vec::new(),
        deadlocks: Vec::new(),
        forbidden: Vec::new(),
        queue: VecDeque::from([0_usize]),
        truncated: false,
    };
    while let Some(node_id) = state.queue.pop_front() {
        step_reachability_node(net, options, &mut state, node_id)?;
    }
    sort_deadlocks(&mut state.deadlocks);
    sort_forbidden(&mut state.forbidden);
    Ok(BoundedReachabilityReport {
        net_id: net.id.clone(),
        status: status_from_truncated(state.truncated),
        truncated: state.truncated,
        markings: state.markings,
        edges: state.edges,
        deadlocks: state.deadlocks,
        forbidden_witnesses: state.forbidden,
    })
}

fn step_reachability_node(
    net: &PetriNet,
    options: &CoverabilityOptions,
    state: &mut ReachabilityState,
    node_id: usize,
) -> Result<()> {
    let current = state.markings[node_id].clone();
    let depth = state.depths[node_id];
    let trace = reconstruct_trace(&state.parents, node_id);
    record_forbidden_concrete(
        &mut state.forbidden,
        &options.forbidden_rules,
        &current.to_omega(),
        &trace,
    );
    let enabled = net.enabled_transitions(&current)?;
    if enabled.is_empty() {
        state.deadlocks.push(DeadlockWitness {
            marking: current.to_omega(),
            trace,
            is_exact: true,
            witness_kind: WitnessKind::Executable,
        });
        return Ok(());
    }
    if depth_limit_reached(depth, options.max_depth) {
        state.truncated = true;
        return Ok(());
    }
    expand_reachability_node(
        net,
        options.max_nodes,
        state,
        node_id,
        depth,
        &current,
        &enabled,
    )
}

fn validate_options(net: &PetriNet, options: &CoverabilityOptions) -> Result<()> {
    net.validate()?;
    if options.max_nodes == 0 {
        return Err(malformed("max_nodes", "must be greater than zero"));
    }
    let place_ids: BTreeSet<Id> = net.place_ids().into_iter().collect();
    for rule in &options.forbidden_rules {
        validate_rule(rule, &place_ids)?;
    }
    for place_id in options.starvation_thresholds.keys() {
        if !place_ids.contains(place_id) {
            return Err(malformed(
                "starvation_thresholds",
                format!("unknown place id {place_id}"),
            ));
        }
    }
    Ok(())
}

fn validate_rule(rule: &ForbiddenMarkingRule, place_ids: &BTreeSet<Id>) -> Result<()> {
    if rule.description.trim().is_empty() {
        return Err(malformed(
            "forbidden_rule.description",
            "description must not be empty",
        ));
    }
    if rule.min_tokens.is_empty() {
        return Err(malformed(
            "forbidden_rule.min_tokens",
            "rule must constrain at least one place",
        ));
    }
    for place_id in rule.min_tokens.keys() {
        if !place_ids.contains(place_id) {
            return Err(malformed(
                "forbidden_rule.min_tokens",
                format!("unknown place id {place_id}"),
            ));
        }
    }
    Ok(())
}

fn explore_coverability(state: &mut CoverabilityState<'_>) -> Result<()> {
    let transitions = state.net.transition_ids();
    let mut queue = VecDeque::from([0_usize]);
    while let Some(node_id) = queue.pop_front() {
        let current = state.nodes[node_id].marking.clone();
        let depth = state.nodes[node_id].depth;
        let trace = node_trace(&state.nodes, node_id);
        let has_accelerated_ancestor = path_has_omega(&state.nodes, node_id);
        record_forbidden_coverability(
            state.net,
            &mut state.forbidden,
            &state.options.forbidden_rules,
            &current,
            &trace,
            has_accelerated_ancestor,
        );
        let enabled = enabled_omega_transitions(state.net, &current, &transitions)?;
        if enabled.is_empty() {
            let is_exact = !has_accelerated_ancestor;
            let witness_kind = if is_exact {
                WitnessKind::Executable
            } else {
                WitnessKind::SymbolicAccelerated
            };
            state.deadlocks.push(DeadlockWitness {
                marking: current,
                trace,
                is_exact,
                witness_kind,
            });
            continue;
        }
        for transition_id in &enabled {
            state.fired_transitions.insert(transition_id.clone());
        }
        if depth_limit_reached(depth, state.options.max_depth) {
            state.truncated = true;
            continue;
        }
        expand_coverability_node(state, node_id, depth, &current, &enabled, &mut queue)?;
    }
    Ok(())
}

fn expand_coverability_node(
    state: &mut CoverabilityState<'_>,
    node_id: usize,
    depth: usize,
    current: &OmegaMarking,
    enabled: &[Id],
    queue: &mut VecDeque<usize>,
) -> Result<()> {
    let ancestors = ancestor_chain(&state.nodes, node_id);
    for transition_id in enabled {
        if state.nodes.len() >= state.options.max_nodes {
            state.truncated = true;
            return Ok(());
        }
        let raw_next = state.net.fire_omega(current, transition_id)?;
        let (accelerated, new_unbounded) = accelerate_with_ancestors(
            state.net,
            &state.nodes,
            &ancestors,
            &state.bounded_places,
            raw_next,
            transition_id,
        );
        record_max_observed(&mut state.max_observed, &accelerated);
        for finding in new_unbounded {
            state
                .unbounded
                .entry(finding.place_id.clone())
                .or_insert(finding);
        }
        let covered_by = find_equal_ancestor(&state.nodes, &ancestors, &accelerated);
        let child_id = state.nodes.len();
        state.nodes.push(CoverabilityNode {
            id: child_id,
            marking: accelerated,
            depth: depth + 1,
            parent: Some(node_id),
            via_transition: Some(transition_id.clone()),
            covered_by,
        });
        state.edges.push(CoverabilityEdge {
            from: node_id,
            to: child_id,
            transition_id: transition_id.clone(),
        });
        if covered_by.is_none() {
            queue.push_back(child_id);
        }
    }
    Ok(())
}

/// Accelerates `candidate` strictly against path ancestors using the capacity-safe
/// well-quasi-order: bounded places must match identically (`==`), and only
/// uncapacitated places may be promoted to `omega`.
fn accelerate_with_ancestors(
    net: &PetriNet,
    nodes: &[CoverabilityNode],
    ancestors: &[usize],
    bounded_places: &BTreeSet<Id>,
    mut candidate: OmegaMarking,
    last_transition: &Id,
) -> (OmegaMarking, Vec<UnboundedFinding>) {
    let mut findings = Vec::new();
    let parent_id = ancestors.last().copied();
    let mut changed = true;
    while changed {
        changed = false;
        for &anc_id in ancestors {
            let ancestor = &nodes[anc_id].marking;
            if !dominates_respecting_capacities(&candidate, ancestor, bounded_places) {
                continue;
            }
            let promoted = promote_unbounded_places(&mut candidate, ancestor, bounded_places);
            if promoted.is_empty() {
                continue;
            }
            changed = true;
            let ancestor_trace = node_trace(nodes, anc_id);
            let pump_trace = build_pump_trace(nodes, anc_id, parent_id, last_transition);
            for place_id in promoted {
                let verified = verify_concrete_pump(net, &ancestor_trace, &pump_trace, &place_id);
                findings.push(UnboundedFinding {
                    place_id,
                    marking: candidate.clone(),
                    ancestor_marking: ancestor.clone(),
                    ancestor_trace: ancestor_trace.clone(),
                    pump_trace: pump_trace.clone(),
                    concrete_pump_verified: verified,
                });
            }
        }
    }
    (candidate, findings)
}

fn dominates_respecting_capacities(
    candidate: &OmegaMarking,
    ancestor: &OmegaMarking,
    bounded_places: &BTreeSet<Id>,
) -> bool {
    let mut places: BTreeSet<&Id> = candidate.tokens.keys().collect();
    places.extend(ancestor.tokens.keys());
    places.into_iter().all(|place_id| {
        let cand_tok = candidate.tokens_at(place_id);
        let anc_tok = ancestor.tokens_at(place_id);
        if bounded_places.contains(place_id) {
            cand_tok == anc_tok
        } else {
            cand_tok >= anc_tok
        }
    })
}

fn promote_unbounded_places(
    candidate: &mut OmegaMarking,
    ancestor: &OmegaMarking,
    bounded_places: &BTreeSet<Id>,
) -> Vec<Id> {
    let mut promoted = Vec::new();
    let keys: Vec<Id> = candidate.tokens.keys().cloned().collect();
    for place_id in keys {
        if bounded_places.contains(&place_id) {
            continue;
        }
        let cand_tok = candidate.tokens_at(&place_id);
        let anc_tok = ancestor.tokens_at(&place_id);
        if cand_tok > anc_tok && !cand_tok.is_omega() {
            candidate
                .tokens
                .insert(place_id.clone(), ExtendedToken::Omega);
            promoted.push(place_id);
        }
    }
    promoted
}

fn verify_concrete_pump(
    net: &PetriNet,
    ancestor_trace: &[Id],
    pump_trace: &[Id],
    place_id: &Id,
) -> bool {
    let Ok(prefix) = net.replay_from_initial(ancestor_trace) else {
        return false;
    };
    let Ok(pump) = net.replay_trace(&prefix.final_marking, pump_trace) else {
        return false;
    };
    let before = prefix.final_marking.to_omega();
    let after = pump.final_marking.to_omega();
    after.dominates(&before) && after.tokens_at(place_id) > before.tokens_at(place_id)
}

fn build_pump_trace(
    nodes: &[CoverabilityNode],
    ancestor_id: usize,
    parent_id: Option<usize>,
    last_transition: &Id,
) -> Vec<Id> {
    let mut suffix = Vec::new();
    let mut cursor = parent_id;
    while let Some(id) = cursor {
        if id == ancestor_id {
            break;
        }
        if let Some(transition) = &nodes[id].via_transition {
            suffix.push(transition.clone());
        }
        cursor = nodes[id].parent;
    }
    suffix.reverse();
    suffix.push(last_transition.clone());
    suffix
}

fn find_equal_ancestor(
    nodes: &[CoverabilityNode],
    ancestors: &[usize],
    marking: &OmegaMarking,
) -> Option<usize> {
    ancestors
        .iter()
        .copied()
        .find(|&anc_id| &nodes[anc_id].marking == marking)
}

fn ancestor_chain(nodes: &[CoverabilityNode], node_id: usize) -> Vec<usize> {
    let mut chain = Vec::new();
    let mut cursor = Some(node_id);
    while let Some(id) = cursor {
        chain.push(id);
        cursor = nodes[id].parent;
    }
    chain.reverse();
    chain
}

fn path_has_omega(nodes: &[CoverabilityNode], node_id: usize) -> bool {
    let mut cursor = Some(node_id);
    while let Some(id) = cursor {
        if nodes[id].marking.has_omega() {
            return true;
        }
        cursor = nodes[id].parent;
    }
    false
}

fn node_trace(nodes: &[CoverabilityNode], node_id: usize) -> Vec<Id> {
    let mut trace = Vec::new();
    let mut cursor = Some(node_id);
    while let Some(id) = cursor {
        if let Some(transition) = &nodes[id].via_transition {
            trace.push(transition.clone());
        }
        cursor = nodes[id].parent;
    }
    trace.reverse();
    trace
}

fn enabled_omega_transitions(
    net: &PetriNet,
    marking: &OmegaMarking,
    transitions: &[Id],
) -> Result<Vec<Id>> {
    let mut enabled = Vec::new();
    for transition_id in transitions {
        if net.is_enabled_omega(marking, transition_id)? {
            enabled.push(transition_id.clone());
        }
    }
    Ok(enabled)
}

fn record_max_observed(max_observed: &mut BTreeMap<Id, ExtendedToken>, marking: &OmegaMarking) {
    for (place_id, &token) in &marking.tokens {
        let entry = max_observed
            .entry(place_id.clone())
            .or_insert(ExtendedToken::Finite(0));
        if token > *entry {
            *entry = token;
        }
    }
}

fn record_forbidden_concrete(
    witnesses: &mut Vec<ForbiddenMarkingWitness>,
    rules: &[ForbiddenMarkingRule],
    marking: &OmegaMarking,
    trace: &[Id],
) {
    for rule in rules {
        let (matched, used_omega) = rule.matches_omega(marking);
        if matched {
            witnesses.push(ForbiddenMarkingWitness {
                rule_id: rule.id.clone(),
                description: rule.description.clone(),
                marking: marking.clone(),
                executable_trace: Some(trace.to_vec()),
                symbolic_path: trace.to_vec(),
                matched_by_omega: used_omega,
                witness_kind: WitnessKind::Executable,
            });
        }
    }
}

fn record_forbidden_coverability(
    net: &PetriNet,
    witnesses: &mut Vec<ForbiddenMarkingWitness>,
    rules: &[ForbiddenMarkingRule],
    marking: &OmegaMarking,
    path: &[Id],
    has_accelerated_ancestor: bool,
) {
    for rule in rules {
        let (matched, used_omega) = rule.matches_omega(marking);
        if !matched {
            continue;
        }
        let verified_exact =
            !used_omega && !has_accelerated_ancestor && verify_forbidden_replay(net, rule, path);
        let (executable_trace, witness_kind) = if verified_exact {
            (Some(path.to_vec()), WitnessKind::Executable)
        } else {
            (None, WitnessKind::SymbolicAccelerated)
        };
        witnesses.push(ForbiddenMarkingWitness {
            rule_id: rule.id.clone(),
            description: rule.description.clone(),
            marking: marking.clone(),
            executable_trace,
            symbolic_path: path.to_vec(),
            matched_by_omega: used_omega,
            witness_kind,
        });
    }
}

fn verify_forbidden_replay(net: &PetriNet, rule: &ForbiddenMarkingRule, trace: &[Id]) -> bool {
    let Ok(report) = net.replay_from_initial(trace) else {
        return false;
    };
    rule.matches_omega(&report.final_marking.to_omega()).0
}

fn finalize_coverability_report(mut state: CoverabilityState<'_>) -> CoverabilityReport {
    let (dead_transitions, starvation_findings) = if state.truncated {
        (BTreeSet::new(), Vec::new())
    } else {
        let dead: BTreeSet<Id> = state
            .net
            .transition_ids()
            .into_iter()
            .filter(|id| !state.fired_transitions.contains(id))
            .collect();
        let starvation = build_starvation_findings(
            &dead,
            &state.options.starvation_thresholds,
            &state.max_observed,
        );
        (dead, starvation)
    };
    sort_deadlocks(&mut state.deadlocks);
    sort_forbidden(&mut state.forbidden);
    CoverabilityReport {
        net_id: state.net.id.clone(),
        status: status_from_truncated(state.truncated),
        truncated: state.truncated,
        explored_nodes: state.nodes.len(),
        nodes: state.nodes,
        edges: state.edges,
        deadlocks: state.deadlocks,
        unbounded_places: state.unbounded,
        dead_transitions,
        starvation_findings,
        forbidden_witnesses: state.forbidden,
        max_observed_tokens: state.max_observed,
    }
}

fn build_starvation_findings(
    dead_transitions: &BTreeSet<Id>,
    thresholds: &BTreeMap<Id, u64>,
    max_observed: &BTreeMap<Id, ExtendedToken>,
) -> Vec<StarvationFinding> {
    let mut findings = Vec::new();
    for transition_id in dead_transitions {
        findings.push(StarvationFinding {
            kind: StarvationKind::DeadTransition,
            target_id: transition_id.clone(),
            reason: format!(
                "transition {transition_id} was never enabled in any reachable marking"
            ),
            max_observed: None,
        });
    }
    for (place_id, &min_tokens) in thresholds {
        let observed = max_observed
            .get(place_id)
            .copied()
            .unwrap_or(ExtendedToken::Finite(0));
        if !observed.is_at_least(min_tokens) {
            findings.push(StarvationFinding {
                kind: StarvationKind::PlaceBelowThreshold,
                target_id: place_id.clone(),
                reason: format!(
                    "place {place_id} peaked at {} below required threshold {min_tokens}",
                    observed.display_value()
                ),
                max_observed: Some(observed),
            });
        }
    }
    findings
}

fn expand_reachability_node(
    net: &PetriNet,
    max_nodes: usize,
    state: &mut ReachabilityState,
    node_id: usize,
    depth: usize,
    current: &Marking,
    enabled: &[Id],
) -> Result<()> {
    for transition_id in enabled {
        let next = net.fire(current, transition_id)?;
        if let Some(&existing_id) = state.seen.get(&next) {
            state.edges.push(CoverabilityEdge {
                from: node_id,
                to: existing_id,
                transition_id: transition_id.clone(),
            });
            continue;
        }
        if state.markings.len() >= max_nodes {
            state.truncated = true;
            return Ok(());
        }
        let child_id = state.markings.len();
        state.seen.insert(next.clone(), child_id);
        state.markings.push(next);
        state.parents.push(Some((node_id, transition_id.clone())));
        state.depths.push(depth + 1);
        state.edges.push(CoverabilityEdge {
            from: node_id,
            to: child_id,
            transition_id: transition_id.clone(),
        });
        state.queue.push_back(child_id);
    }
    Ok(())
}

fn reconstruct_trace(parents: &[Option<(usize, Id)>], node_id: usize) -> Vec<Id> {
    let mut trace = Vec::new();
    let mut cursor = node_id;
    while let Some((parent, transition_id)) = &parents[cursor] {
        trace.push(transition_id.clone());
        cursor = *parent;
    }
    trace.reverse();
    trace
}

fn depth_limit_reached(depth: usize, max_depth: Option<usize>) -> bool {
    matches!(max_depth, Some(limit) if depth >= limit)
}

fn status_from_truncated(truncated: bool) -> CoverabilityStatus {
    if truncated {
        CoverabilityStatus::Truncated
    } else {
        CoverabilityStatus::Complete
    }
}

fn sort_deadlocks(deadlocks: &mut [DeadlockWitness]) {
    deadlocks.sort_by(|a, b| {
        a.trace
            .len()
            .cmp(&b.trace.len())
            .then_with(|| a.trace.cmp(&b.trace))
            .then_with(|| a.marking.cmp(&b.marking))
    });
}

fn sort_forbidden(witnesses: &mut [ForbiddenMarkingWitness]) {
    witnesses.sort_by(|a, b| {
        a.rule_id
            .cmp(&b.rule_id)
            .then_with(|| a.symbolic_path.len().cmp(&b.symbolic_path.len()))
            .then_with(|| a.symbolic_path.cmp(&b.symbolic_path))
    });
}
