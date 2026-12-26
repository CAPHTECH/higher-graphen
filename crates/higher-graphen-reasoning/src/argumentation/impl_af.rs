//! Volatile BoDD Phase B implementation for Dung abstract argumentation.

use super::spec::{
    arg_error, make_argumentation_obstruction, AcceptanceStatus, ArgumentationFramework,
    ArgumentationOptions, ArgumentationReport, ArgumentationSolver, AttackDefenseWitness,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result, Severity};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Default deterministic Dung argumentation solver.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultArgumentationSolver;

/// Compact indexed representation of the defeat graph.
struct DefeatGraph {
    arg_ids: Vec<Id>,
    defeats: BTreeMap<Id, BTreeSet<Id>>,
    attackers: BTreeMap<Id, BTreeSet<Id>>,
    defeats_idx: Vec<Vec<usize>>,
    attackers_idx: Vec<Vec<usize>>,
    self_attacks: Vec<bool>,
}

/// Bounded results of complete, preferred, and stable extension search.
struct CompleteSearchState {
    complete: Vec<BTreeSet<Id>>,
    complete_truncated: bool,
    preferred_raw: Vec<Vec<usize>>,
    stable: Vec<BTreeSet<Id>>,
    stable_truncated: bool,
    max_extensions: usize,
    budget_remaining: usize,
    budget_exhausted: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Label {
    Undecided,
    In,
    Defeated,
    MustOut,
}

impl ArgumentationSolver for DefaultArgumentationSolver {
    fn analyze(
        &self,
        framework: &ArgumentationFramework,
        options: &ArgumentationOptions,
    ) -> Result<ArgumentationReport> {
        let graph = validate_and_build_graph(framework)?;
        let grounded = compute_grounded(&graph);
        let witnesses = build_witnesses(&graph);
        let space_id = resolve_space_id(framework)?;

        if graph.arg_ids.len() > options.max_arguments_for_preferred {
            let obstruction = make_argumentation_obstruction(
                Id::new("obs/arg/size-limit")?,
                &space_id,
                "Argumentation enumeration skipped due to argument count bound",
                format!(
                    "{} arguments exceed max_arguments_for_preferred ({}); only grounded extension computed",
                    graph.arg_ids.len(),
                    options.max_arguments_for_preferred
                ),
                Severity::Medium,
            )?;
            let acceptance = acceptance_from_grounded(&graph.arg_ids, &grounded);
            return Ok(ArgumentationReport {
                grounded_extension: grounded,
                defeats: graph.defeats,
                admissible_extensions: Vec::new(),
                complete_extensions: Vec::new(),
                preferred_extensions: Vec::new(),
                stable_extensions: Vec::new(),
                acceptance,
                witnesses,
                truncated: true,
                obstructions: vec![obstruction],
            });
        }

        let (admissible, adm_truncated) = enumerate_admissible(&graph, options.max_extensions);
        let search = enumerate_complete_family(&graph, &grounded, options.max_extensions);
        let (preferred, pref_truncated) =
            finalize_preferred(&graph.arg_ids, search.preferred_raw, options.max_extensions);
        let truncated = adm_truncated
            || search.complete_truncated
            || search.stable_truncated
            || pref_truncated
            || search.budget_exhausted;
        let acceptance = if truncated {
            acceptance_from_grounded(&graph.arg_ids, &grounded)
        } else {
            compute_acceptance(&graph.arg_ids, &preferred, &grounded)
        };
        let obstructions = build_obstructions(
            &space_id,
            truncated,
            &preferred,
            &search.stable,
            options.max_extensions,
        )?;

        Ok(ArgumentationReport {
            grounded_extension: grounded,
            defeats: graph.defeats,
            admissible_extensions: admissible,
            complete_extensions: search.complete,
            preferred_extensions: preferred,
            stable_extensions: search.stable,
            acceptance,
            witnesses,
            truncated,
            obstructions,
        })
    }
}

fn resolve_space_id(framework: &ArgumentationFramework) -> Result<Id> {
    match &framework.space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/argumentation"),
    }
}

fn validate_and_build_graph(framework: &ArgumentationFramework) -> Result<DefeatGraph> {
    let mut id_set = BTreeSet::new();
    for arg in &framework.arguments {
        if !id_set.insert(arg.id.clone()) {
            return Err(arg_error(
                "arguments",
                format!("duplicate argument id: {}", arg.id),
            ));
        }
    }
    validate_attacks(framework, &id_set)?;
    let blocked = validate_preferences_and_collect_blocked(framework, &id_set)?;
    let arg_ids: Vec<Id> = id_set.into_iter().collect();
    let index_map: BTreeMap<Id, usize> = arg_ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();
    Ok(populate_defeat_graph(
        framework, arg_ids, &index_map, &blocked,
    ))
}

fn validate_attacks(framework: &ArgumentationFramework, id_set: &BTreeSet<Id>) -> Result<()> {
    for atk in &framework.attacks {
        if !id_set.contains(&atk.attacker) || !id_set.contains(&atk.target) {
            return Err(arg_error(
                "attacks",
                format!(
                    "attack references unknown argument: {} -> {}",
                    atk.attacker, atk.target
                ),
            ));
        }
    }
    Ok(())
}

fn validate_preferences_and_collect_blocked(
    framework: &ArgumentationFramework,
    id_set: &BTreeSet<Id>,
) -> Result<BTreeSet<(Id, Id)>> {
    let mut adj: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    for id in id_set {
        adj.insert(id.clone(), BTreeSet::new());
    }
    for pref in &framework.preferences {
        if !id_set.contains(&pref.preferred) || !id_set.contains(&pref.less_preferred) {
            return Err(arg_error(
                "preferences",
                format!(
                    "preference references unknown argument: {} > {}",
                    pref.preferred, pref.less_preferred
                ),
            ));
        }
        if let Some(targets) = adj.get_mut(&pref.preferred) {
            targets.insert(pref.less_preferred.clone());
        }
        // Attack (less_preferred -> preferred) is blocked by (preferred > less_preferred).
        blocked.insert((pref.less_preferred.clone(), pref.preferred.clone()));
    }
    if !is_acyclic(id_set, &adj) {
        return Err(arg_error("preferences", "preference cycle detected"));
    }
    Ok(blocked)
}

fn is_acyclic(nodes: &BTreeSet<Id>, adj: &BTreeMap<Id, BTreeSet<Id>>) -> bool {
    let mut indegree: BTreeMap<Id, usize> = nodes.iter().map(|n| (n.clone(), 0usize)).collect();
    for targets in adj.values() {
        for target in targets {
            if let Some(deg) = indegree.get_mut(target) {
                *deg += 1;
            }
        }
    }
    let mut queue: VecDeque<Id> = indegree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut visited = 0usize;
    while let Some(node) = queue.pop_front() {
        visited += 1;
        decrement_neighbors(&node, adj, &mut indegree, &mut queue);
    }
    visited == nodes.len()
}

fn decrement_neighbors(
    node: &Id,
    adj: &BTreeMap<Id, BTreeSet<Id>>,
    indegree: &mut BTreeMap<Id, usize>,
    queue: &mut VecDeque<Id>,
) {
    let Some(targets) = adj.get(node) else {
        return;
    };
    for target in targets {
        if let Some(deg) = indegree.get_mut(target) {
            *deg -= 1;
            if *deg == 0 {
                queue.push_back(target.clone());
            }
        }
    }
}

fn populate_defeat_graph(
    framework: &ArgumentationFramework,
    arg_ids: Vec<Id>,
    index_map: &BTreeMap<Id, usize>,
    blocked: &BTreeSet<(Id, Id)>,
) -> DefeatGraph {
    let n = arg_ids.len();
    let mut defeats: BTreeMap<Id, BTreeSet<Id>> = arg_ids
        .iter()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    let mut attackers: BTreeMap<Id, BTreeSet<Id>> = arg_ids
        .iter()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    for atk in &framework.attacks {
        if blocked.contains(&(atk.attacker.clone(), atk.target.clone())) {
            continue;
        }
        if let Some(ts) = defeats.get_mut(&atk.attacker) {
            ts.insert(atk.target.clone());
        }
        if let Some(srcs) = attackers.get_mut(&atk.target) {
            srcs.insert(atk.attacker.clone());
        }
    }
    let mut defeats_idx = vec![Vec::new(); n];
    let mut attackers_idx = vec![Vec::new(); n];
    let mut self_attacks = vec![false; n];
    fill_index_lists(&defeats, index_map, &mut defeats_idx, &mut self_attacks);
    fill_index_lists(
        &attackers,
        index_map,
        &mut attackers_idx,
        &mut vec![false; n],
    );
    DefeatGraph {
        arg_ids,
        defeats,
        attackers,
        defeats_idx,
        attackers_idx,
        self_attacks,
    }
}

fn fill_index_lists(
    map: &BTreeMap<Id, BTreeSet<Id>>,
    index_map: &BTreeMap<Id, usize>,
    out: &mut [Vec<usize>],
    self_flags: &mut [bool],
) {
    for (src, targets) in map {
        let Some(&u) = index_map.get(src) else {
            continue;
        };
        for dst in targets {
            if let Some(&v) = index_map.get(dst) {
                out[u].push(v);
                if u == v {
                    self_flags[u] = true;
                }
            }
        }
    }
}

fn compute_grounded(graph: &DefeatGraph) -> BTreeSet<Id> {
    let n = graph.arg_ids.len();
    let mut in_set = vec![false; n];
    loop {
        let mut changed = false;
        for u in 0..n {
            if in_set[u] {
                continue;
            }
            if is_defended_by_mask(u, &in_set, graph) {
                in_set[u] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    mask_to_id_set(&graph.arg_ids, &in_set)
}

fn is_defended_by_mask(u: usize, set_mask: &[bool], graph: &DefeatGraph) -> bool {
    graph.attackers_idx[u]
        .iter()
        .all(|&b| graph.attackers_idx[b].iter().any(|&a| set_mask[a]))
}

fn mask_to_id_set(arg_ids: &[Id], mask: &[bool]) -> BTreeSet<Id> {
    arg_ids
        .iter()
        .enumerate()
        .filter(|(i, _)| mask[*i])
        .map(|(_, id)| id.clone())
        .collect()
}

fn indices_to_id_set(arg_ids: &[Id], indices: &[usize]) -> BTreeSet<Id> {
    indices.iter().map(|&i| arg_ids[i].clone()).collect()
}

fn build_witnesses(graph: &DefeatGraph) -> BTreeMap<Id, AttackDefenseWitness> {
    let mut witnesses = BTreeMap::new();
    for id in &graph.arg_ids {
        let defeated_by = graph.attackers.get(id).cloned().unwrap_or_default();
        let mut defended_by = BTreeSet::new();
        for attacker in &defeated_by {
            if let Some(defenders) = graph.attackers.get(attacker) {
                defended_by.extend(defenders.iter().cloned());
            }
        }
        witnesses.insert(
            id.clone(),
            AttackDefenseWitness {
                argument_id: id.clone(),
                defeated_by,
                defended_by,
            },
        );
    }
    witnesses
}

fn enumerate_admissible(graph: &DefeatGraph, max_extensions: usize) -> (Vec<BTreeSet<Id>>, bool) {
    let n = graph.arg_ids.len();
    let mut chosen = vec![false; n];
    let mut results = Vec::new();
    let mut truncated = false;
    dfs_admissible(
        graph,
        0,
        &mut chosen,
        max_extensions,
        &mut results,
        &mut truncated,
    );
    results.sort();
    (results, truncated)
}

fn dfs_admissible(
    graph: &DefeatGraph,
    start: usize,
    chosen: &mut [bool],
    max_extensions: usize,
    results: &mut Vec<BTreeSet<Id>>,
    truncated: &mut bool,
) {
    if *truncated {
        return;
    }
    if is_set_admissible(chosen, graph) {
        if results.len() >= max_extensions {
            *truncated = true;
            return;
        }
        results.push(mask_to_id_set(&graph.arg_ids, chosen));
    }
    let n = graph.arg_ids.len();
    for i in start..n {
        if !can_add_conflict_free(i, chosen, graph) {
            continue;
        }
        chosen[i] = true;
        dfs_admissible(graph, i + 1, chosen, max_extensions, results, truncated);
        chosen[i] = false;
        if *truncated {
            return;
        }
    }
}

fn is_set_admissible(chosen: &[bool], graph: &DefeatGraph) -> bool {
    for (u, &is_in) in chosen.iter().enumerate() {
        if is_in && !is_defended_by_mask(u, chosen, graph) {
            return false;
        }
    }
    true
}

fn can_add_conflict_free(candidate: usize, chosen: &[bool], graph: &DefeatGraph) -> bool {
    if graph.self_attacks[candidate] {
        return false;
    }
    let no_out_hit = graph.defeats_idx[candidate].iter().all(|&t| !chosen[t]);
    let no_in_hit = graph.attackers_idx[candidate].iter().all(|&a| !chosen[a]);
    no_out_hit && no_in_hit
}

fn enumerate_complete_family(
    graph: &DefeatGraph,
    grounded: &BTreeSet<Id>,
    max_extensions: usize,
) -> CompleteSearchState {
    let n = graph.arg_ids.len();
    let mut labels = vec![Label::Undecided; n];
    let mut state = CompleteSearchState {
        complete: Vec::new(),
        complete_truncated: false,
        preferred_raw: Vec::new(),
        stable: Vec::new(),
        stable_truncated: false,
        max_extensions,
        budget_remaining: 50_000,
        budget_exhausted: false,
    };
    let ok = seed_grounded_labels(graph, grounded, &mut labels);
    if ok {
        search_complete(graph, &mut labels, &mut state);
    }
    state.complete.sort();
    state.stable.sort();
    state
}

fn seed_grounded_labels(
    graph: &DefeatGraph,
    grounded: &BTreeSet<Id>,
    labels: &mut [Label],
) -> bool {
    for (u, id) in graph.arg_ids.iter().enumerate() {
        if grounded.contains(id) && !assign_in(u, graph, labels) {
            return false;
        }
    }
    for (u, &is_self) in graph.self_attacks.iter().enumerate() {
        if is_self && labels[u] == Label::Undecided {
            labels[u] = Label::MustOut;
        }
    }
    propagate(graph, labels)
}

fn assign_in(u: usize, graph: &DefeatGraph, labels: &mut [Label]) -> bool {
    if graph.self_attacks[u] || labels[u] == Label::Defeated || labels[u] == Label::MustOut {
        return false;
    }
    labels[u] = Label::In;
    for &t in &graph.defeats_idx[u] {
        if labels[t] == Label::In {
            return false;
        }
        labels[t] = Label::Defeated;
    }
    for &a in &graph.attackers_idx[u] {
        if labels[a] == Label::In {
            return false;
        }
        if labels[a] == Label::Undecided {
            labels[a] = Label::MustOut;
        }
    }
    true
}

fn propagate(graph: &DefeatGraph, labels: &mut [Label]) -> bool {
    let n = graph.arg_ids.len();
    loop {
        let mut changed = false;
        for u in 0..n {
            if !propagate_node(u, graph, labels, &mut changed) {
                return false;
            }
        }
        if !changed {
            return true;
        }
    }
}

fn propagate_node(u: usize, graph: &DefeatGraph, labels: &mut [Label], changed: &mut bool) -> bool {
    if labels[u] == Label::In {
        return has_all_attackers_defeatable(u, graph, labels);
    }
    if labels[u] == Label::Defeated {
        return true;
    }
    let all_defeated = graph.attackers_idx[u]
        .iter()
        .all(|&a| labels[a] == Label::Defeated);
    if !all_defeated {
        return true;
    }
    if labels[u] == Label::MustOut {
        return false;
    }
    if !assign_in(u, graph, labels) {
        return false;
    }
    *changed = true;
    true
}

fn has_all_attackers_defeatable(u: usize, graph: &DefeatGraph, labels: &[Label]) -> bool {
    graph.attackers_idx[u].iter().all(|&a| {
        labels[a] == Label::Defeated
            || graph.attackers_idx[a]
                .iter()
                .any(|&d| labels[d] == Label::In || labels[d] == Label::Undecided)
    })
}

fn search_complete(graph: &DefeatGraph, labels: &mut [Label], state: &mut CompleteSearchState) {
    if state.budget_remaining == 0 {
        state.budget_exhausted = true;
        return;
    }
    state.budget_remaining -= 1;
    let Some(next) = labels.iter().position(|&l| l == Label::Undecided) else {
        record_complete_leaf(graph, labels, state);
        return;
    };
    let mut branch_in = labels.to_vec();
    if assign_in(next, graph, &mut branch_in) && propagate(graph, &mut branch_in) {
        search_complete(graph, &mut branch_in, state);
    }
    let mut branch_out = labels.to_vec();
    branch_out[next] = Label::MustOut;
    if propagate(graph, &mut branch_out) {
        search_complete(graph, &mut branch_out, state);
    }
}

fn record_complete_leaf(graph: &DefeatGraph, labels: &[Label], state: &mut CompleteSearchState) {
    let in_indices: Vec<usize> = labels
        .iter()
        .enumerate()
        .filter(|(_, &l)| l == Label::In)
        .map(|(i, _)| i)
        .collect();
    let id_set = indices_to_id_set(&graph.arg_ids, &in_indices);
    if state.complete.len() < state.max_extensions {
        state.complete.push(id_set.clone());
    } else {
        state.complete_truncated = true;
    }
    update_maximal_preferred(&mut state.preferred_raw, in_indices);
    if !labels.contains(&Label::MustOut) {
        if state.stable.len() < state.max_extensions {
            state.stable.push(id_set);
        } else {
            state.stable_truncated = true;
        }
    }
}

fn update_maximal_preferred(preferred: &mut Vec<Vec<usize>>, candidate: Vec<usize>) {
    let cand_set: BTreeSet<usize> = candidate.iter().copied().collect();
    let dominated = preferred.iter().any(|existing| {
        let ex_set: BTreeSet<usize> = existing.iter().copied().collect();
        cand_set.is_subset(&ex_set)
    });
    if dominated {
        return;
    }
    preferred.retain(|existing| {
        let ex_set: BTreeSet<usize> = existing.iter().copied().collect();
        !ex_set.is_subset(&cand_set)
    });
    preferred.push(candidate);
}

fn finalize_preferred(
    arg_ids: &[Id],
    raw: Vec<Vec<usize>>,
    max_extensions: usize,
) -> (Vec<BTreeSet<Id>>, bool) {
    let mut sets: Vec<BTreeSet<Id>> = raw
        .iter()
        .map(|idxs| indices_to_id_set(arg_ids, idxs))
        .collect();
    sets.sort();
    if sets.len() > max_extensions {
        sets.truncate(max_extensions);
        (sets, true)
    } else {
        (sets, false)
    }
}

fn acceptance_from_grounded(
    arg_ids: &[Id],
    grounded: &BTreeSet<Id>,
) -> BTreeMap<Id, AcceptanceStatus> {
    let mut acceptance = BTreeMap::new();
    for id in arg_ids {
        let status = if grounded.contains(id) {
            AcceptanceStatus::SkepticallyAccepted
        } else {
            AcceptanceStatus::Rejected
        };
        acceptance.insert(id.clone(), status);
    }
    acceptance
}

fn compute_acceptance(
    arg_ids: &[Id],
    preferred: &[BTreeSet<Id>],
    grounded: &BTreeSet<Id>,
) -> BTreeMap<Id, AcceptanceStatus> {
    if preferred.is_empty() {
        return acceptance_from_grounded(arg_ids, grounded);
    }
    let total = preferred.len();
    let mut acceptance = BTreeMap::new();
    for id in arg_ids {
        let count = preferred.iter().filter(|ext| ext.contains(id)).count();
        let status = if count == total {
            AcceptanceStatus::SkepticallyAccepted
        } else if count > 0 {
            AcceptanceStatus::CredulouslyAccepted
        } else {
            AcceptanceStatus::Rejected
        };
        acceptance.insert(id.clone(), status);
    }
    acceptance
}

fn build_obstructions(
    space_id: &Id,
    truncated: bool,
    preferred: &[BTreeSet<Id>],
    stable: &[BTreeSet<Id>],
    max_extensions: usize,
) -> Result<Vec<Obstruction>> {
    let mut obs = Vec::new();
    if truncated {
        obs.push(make_argumentation_obstruction(
            Id::new("obs/arg/extension-limit")?,
            space_id,
            "Argumentation extension enumeration truncated",
            format!("Enumeration exceeded max_extensions ({max_extensions}) or search budget"),
            Severity::Medium,
        )?);
    }
    if !truncated && preferred.len() > 1 {
        obs.push(make_argumentation_obstruction(
            Id::new("obs/arg/unreconciled-conflict")?,
            space_id,
            "Multiple preferred extensions indicate unreconciled conflict",
            format!("Found {} distinct preferred extensions", preferred.len()),
            Severity::Medium,
        )?);
    }
    if !truncated && stable.is_empty() {
        obs.push(make_argumentation_obstruction(
            Id::new("obs/arg/no-stable-extension")?,
            space_id,
            "No stable extension exists for argumentation framework",
            "Framework contains an unresolved odd attack cycle or self-attacking argument",
            Severity::Medium,
        )?);
    }
    Ok(obs)
}
