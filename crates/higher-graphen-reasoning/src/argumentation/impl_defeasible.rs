//! Volatile BoDD Phase B implementation for priority-aware defeasible logic.

use super::spec::{
    arg_error, make_argumentation_obstruction, ArgumentationOptions, DefeasibleEvaluator,
    DefeasibleReport, DefeasibleRule, DefeasibleTheory, Literal, ProofTag, RuleStrength,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result, Severity};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Default deterministic priority-aware defeasible evaluator.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDefeasibleEvaluator;

/// Precomputed rule metadata and transitive superiority closure.
struct TheoryIndex<'a> {
    rules: &'a [DefeasibleRule],
    topo_order: Vec<usize>,
    superior_closure: Vec<BTreeSet<usize>>,
}

/// Output of one defeasible conflict-resolution pass over currently fired rules.
struct PassResult {
    established: BTreeSet<Literal>,
    ambiguous: BTreeSet<Id>,
    overridden: BTreeSet<Id>,
}

impl DefeasibleEvaluator for DefaultDefeasibleEvaluator {
    fn evaluate(
        &self,
        theory: &DefeasibleTheory,
        _options: &ArgumentationOptions,
    ) -> Result<DefeasibleReport> {
        let index = validate_and_index_theory(theory)?;
        let definite = compute_definite(theory);
        let strict_clashes = find_literal_clashes(&definite);
        let (established, defeasible_ambig, overridden) =
            compute_defeasible(&index, &definite, &strict_clashes);
        let all_atoms = collect_all_atoms(theory);
        let space_id = resolve_space_id(theory)?;
        assemble_report(
            &space_id,
            &all_atoms,
            &definite,
            &strict_clashes,
            &established,
            &defeasible_ambig,
            overridden,
        )
    }
}

fn resolve_space_id(theory: &DefeasibleTheory) -> Result<Id> {
    match &theory.space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/defeasible"),
    }
}

fn validate_and_index_theory(theory: &DefeasibleTheory) -> Result<TheoryIndex<'_>> {
    let mut id_to_idx: BTreeMap<Id, usize> = BTreeMap::new();
    for (idx, rule) in theory.rules.iter().enumerate() {
        if id_to_idx.insert(rule.id.clone(), idx).is_some() {
            return Err(arg_error(
                "rules",
                format!("duplicate rule id: {}", rule.id),
            ));
        }
    }
    let n = theory.rules.len();
    let mut adj = vec![BTreeSet::new(); n];
    for sup in &theory.superiorities {
        let Some(&sup_idx) = id_to_idx.get(&sup.superior) else {
            return Err(arg_error(
                "superiorities",
                format!("unknown superior rule: {}", sup.superior),
            ));
        };
        let Some(&inf_idx) = id_to_idx.get(&sup.inferior) else {
            return Err(arg_error(
                "superiorities",
                format!("unknown inferior rule: {}", sup.inferior),
            ));
        };
        adj[sup_idx].insert(inf_idx);
    }
    let topo_order = topological_sort(n, &adj)?;
    let superior_closure = compute_transitive_closure(n, &adj);
    Ok(TheoryIndex {
        rules: &theory.rules,
        topo_order,
        superior_closure,
    })
}

fn topological_sort(n: usize, adj: &[BTreeSet<usize>]) -> Result<Vec<usize>> {
    let mut indegree = vec![0usize; n];
    for targets in adj {
        for &t in targets {
            indegree[t] += 1;
        }
    }
    let mut queue: VecDeque<usize> = indegree
        .iter()
        .enumerate()
        .filter(|(_, deg)| **deg == 0)
        .map(|(i, _)| i)
        .collect();
    let mut order = Vec::with_capacity(n);
    while let Some(u) = queue.pop_front() {
        order.push(u);
        for &v in &adj[u] {
            indegree[v] -= 1;
            if indegree[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    if order.len() != n {
        return Err(arg_error("superiorities", "superiority cycle detected"));
    }
    Ok(order)
}

fn compute_transitive_closure(n: usize, adj: &[BTreeSet<usize>]) -> Vec<BTreeSet<usize>> {
    let mut closure = vec![BTreeSet::new(); n];
    for start in 0..n {
        let mut queue: VecDeque<usize> = adj[start].iter().copied().collect();
        while let Some(node) = queue.pop_front() {
            if closure[start].insert(node) {
                for &next in &adj[node] {
                    queue.push_back(next);
                }
            }
        }
    }
    closure
}

fn compute_definite(theory: &DefeasibleTheory) -> BTreeSet<Literal> {
    let mut definite: BTreeSet<Literal> = theory.facts.iter().cloned().collect();
    loop {
        let mut changed = false;
        for rule in &theory.rules {
            if rule.strength != RuleStrength::Strict {
                continue;
            }
            if antecedents_hold(rule, &definite) && definite.insert(rule.consequent.clone()) {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    definite
}

fn antecedents_hold(rule: &DefeasibleRule, provable: &BTreeSet<Literal>) -> bool {
    rule.antecedents.iter().all(|lit| provable.contains(lit))
}

fn find_literal_clashes(literals: &BTreeSet<Literal>) -> BTreeSet<Id> {
    let mut clashes = BTreeSet::new();
    for lit in literals {
        if !lit.negated && literals.contains(&lit.complement()) {
            clashes.insert(lit.atom.clone());
        }
    }
    clashes
}

fn compute_defeasible(
    index: &TheoryIndex<'_>,
    definite: &BTreeSet<Literal>,
    strict_clashes: &BTreeSet<Id>,
) -> (BTreeSet<Literal>, BTreeSet<Id>, BTreeSet<Id>) {
    let base: BTreeSet<Literal> = definite
        .iter()
        .filter(|lit| !strict_clashes.contains(&lit.atom))
        .cloned()
        .collect();
    let mut current = base.clone();
    let mut history: Vec<(BTreeSet<Literal>, PassResult)> = Vec::new();
    loop {
        let pass = run_resolution_pass(index, &current, &base);
        let next = pass.established.clone();
        if next == current {
            return (pass.established, pass.ambiguous, pass.overridden);
        }
        if let Some(pos) = history.iter().position(|(state, _)| state == &next) {
            return mark_oscillating_ambiguous(&base, &history[pos..], pass);
        }
        history.push((current, pass));
        current = next;
    }
}

fn mark_oscillating_ambiguous(
    base: &BTreeSet<Literal>,
    cycle: &[(BTreeSet<Literal>, PassResult)],
    last_pass: PassResult,
) -> (BTreeSet<Literal>, BTreeSet<Id>, BTreeSet<Id>) {
    // Aggregate established/ambiguous/overridden across every pass in the oscillation cycle.
    let mut union = BTreeSet::new();
    let mut inter = last_pass.established.clone();
    let mut ambiguous = last_pass.ambiguous;
    let mut overridden = last_pass.overridden;
    union.extend(last_pass.established.iter().cloned());
    for (state, pass) in cycle {
        union.extend(state.iter().cloned());
        union.extend(pass.established.iter().cloned());
        inter.retain(|lit| state.contains(lit) && pass.established.contains(lit));
        ambiguous.extend(pass.ambiguous.iter().cloned());
        overridden.extend(pass.overridden.iter().cloned());
    }
    for lit in &union {
        if !inter.contains(lit) {
            ambiguous.insert(lit.atom.clone());
        }
    }
    let mut stable = base.clone();
    stable.extend(inter);
    stable.retain(|lit| !ambiguous.contains(&lit.atom));
    (stable, ambiguous, overridden)
}

fn run_resolution_pass(
    index: &TheoryIndex<'_>,
    current: &BTreeSet<Literal>,
    base: &BTreeSet<Literal>,
) -> PassResult {
    let n = index.rules.len();
    let fired: Vec<bool> = index
        .rules
        .iter()
        .map(|r| antecedents_hold(r, current))
        .collect();
    let undefeated = compute_undefeated_rules(index, &fired, base);
    let mut overridden = BTreeSet::new();
    for i in 0..n {
        if fired[i] && !undefeated[i] {
            overridden.insert(index.rules[i].id.clone());
        }
    }
    let (established, ambiguous) = extract_conclusions(index, base, &undefeated);
    PassResult {
        established,
        ambiguous,
        overridden,
    }
}

fn compute_undefeated_rules(
    index: &TheoryIndex<'_>,
    fired: &[bool],
    base: &BTreeSet<Literal>,
) -> Vec<bool> {
    let n = index.rules.len();
    let mut undefeated = vec![false; n];
    // Pass 1: strict rules are never defeated by non-strict rules.
    for (i, rule) in index.rules.iter().enumerate() {
        if fired[i] && rule.strength == RuleStrength::Strict {
            undefeated[i] = true;
        }
    }
    // Pass 2: evaluate non-strict rules in superiority topological order.
    for &i in &index.topo_order {
        if !fired[i] || index.rules[i].strength == RuleStrength::Strict {
            continue;
        }
        let blocked_by_fact = base.contains(&index.rules[i].consequent.complement());
        if !blocked_by_fact && !is_defeated_by_active(i, index, &undefeated) {
            undefeated[i] = true;
        }
    }
    undefeated
}

fn is_defeated_by_active(target: usize, index: &TheoryIndex<'_>, undefeated: &[bool]) -> bool {
    let target_comp = index.rules[target].consequent.complement();
    for (other, &is_active) in undefeated.iter().enumerate() {
        if !is_active || index.rules[other].consequent != target_comp {
            continue;
        }
        if rule_beats(other, target, index) {
            return true;
        }
    }
    false
}

fn rule_beats(attacker: usize, target: usize, index: &TheoryIndex<'_>) -> bool {
    if index.rules[target].strength == RuleStrength::Strict {
        return false;
    }
    if index.rules[attacker].strength == RuleStrength::Strict {
        return true;
    }
    index.superior_closure[attacker].contains(&target)
}

fn extract_conclusions(
    index: &TheoryIndex<'_>,
    base: &BTreeSet<Literal>,
    undefeated: &[bool],
) -> (BTreeSet<Literal>, BTreeSet<Id>) {
    let mut strict_supporting = BTreeSet::new();
    let mut defeasible_supporting = BTreeSet::new();
    let mut defeater_blocks = BTreeSet::new();
    for (i, &is_active) in undefeated.iter().enumerate() {
        if !is_active {
            continue;
        }
        match index.rules[i].strength {
            RuleStrength::Strict => {
                strict_supporting.insert(index.rules[i].consequent.clone());
            }
            RuleStrength::Defeasible => {
                defeasible_supporting.insert(index.rules[i].consequent.clone());
            }
            RuleStrength::Defeater => {
                defeater_blocks.insert(index.rules[i].consequent.clone());
            }
        }
    }
    let mut supporting = strict_supporting.clone();
    supporting.extend(defeasible_supporting.iter().cloned());
    let mut ambiguous = BTreeSet::new();
    let mut established = base.clone();
    for lit in &supporting {
        let atom = &lit.atom;
        let has_base = base.contains(&Literal::pos(atom.clone()))
            || base.contains(&Literal::neg(atom.clone()));
        if has_base {
            continue;
        }
        let blocked_by_defeater =
            !strict_supporting.contains(lit) && defeater_blocks.contains(&lit.complement());
        if supporting.contains(&lit.complement()) || blocked_by_defeater {
            ambiguous.insert(atom.clone());
        } else {
            established.insert(lit.clone());
        }
    }
    (established, ambiguous)
}

fn collect_all_atoms(theory: &DefeasibleTheory) -> BTreeSet<Id> {
    let mut atoms = BTreeSet::new();
    for fact in &theory.facts {
        atoms.insert(fact.atom.clone());
    }
    for rule in &theory.rules {
        for ant in &rule.antecedents {
            atoms.insert(ant.atom.clone());
        }
        atoms.insert(rule.consequent.atom.clone());
    }
    atoms
}

struct ReportBuilder<'a> {
    space_id: &'a Id,
    definite: &'a BTreeSet<Literal>,
    strict_clashes: &'a BTreeSet<Id>,
    established: &'a BTreeSet<Literal>,
    defeasible_ambig: &'a BTreeSet<Id>,
    atom_tags: BTreeMap<Id, ProofTag>,
    provable_positive: BTreeSet<Id>,
    provable_negative: BTreeSet<Id>,
    ambiguous_atoms: BTreeSet<Id>,
    obstructions: Vec<Obstruction>,
}

fn assemble_report(
    space_id: &Id,
    all_atoms: &BTreeSet<Id>,
    definite: &BTreeSet<Literal>,
    strict_clashes: &BTreeSet<Id>,
    established: &BTreeSet<Literal>,
    defeasible_ambig: &BTreeSet<Id>,
    overridden_rules: BTreeSet<Id>,
) -> Result<DefeasibleReport> {
    let mut builder = ReportBuilder {
        space_id,
        definite,
        strict_clashes,
        established,
        defeasible_ambig,
        atom_tags: BTreeMap::new(),
        provable_positive: BTreeSet::new(),
        provable_negative: BTreeSet::new(),
        ambiguous_atoms: BTreeSet::new(),
        obstructions: Vec::new(),
    };
    for (idx, atom) in all_atoms.iter().enumerate() {
        record_atom_verdict(&mut builder, idx, atom)?;
    }
    Ok(DefeasibleReport {
        atom_tags: builder.atom_tags,
        provable_positive: builder.provable_positive,
        provable_negative: builder.provable_negative,
        ambiguous_atoms: builder.ambiguous_atoms,
        overridden_rules,
        obstructions: builder.obstructions,
    })
}

fn record_atom_verdict(builder: &mut ReportBuilder<'_>, idx: usize, atom: &Id) -> Result<()> {
    let pos = Literal::pos(atom.clone());
    let neg = Literal::neg(atom.clone());
    if builder.strict_clashes.contains(atom) {
        builder.atom_tags.insert(atom.clone(), ProofTag::Ambiguous);
        builder.ambiguous_atoms.insert(atom.clone());
        builder.obstructions.push(make_argumentation_obstruction(
            Id::new(format!("obs/defeasible/strict-clash/{idx}"))?,
            builder.space_id,
            format!("Strict contradiction on atom {atom}"),
            format!("Both {atom} and ¬{atom} are strictly provable"),
            Severity::High,
        )?);
        return Ok(());
    }
    if builder.definite.contains(&pos) {
        builder
            .atom_tags
            .insert(atom.clone(), ProofTag::DefiniteProvable);
        builder.provable_positive.insert(atom.clone());
        return Ok(());
    }
    if builder.definite.contains(&neg) {
        builder
            .atom_tags
            .insert(atom.clone(), ProofTag::DefiniteRefuted);
        builder.provable_negative.insert(atom.clone());
        return Ok(());
    }
    record_defeasible_verdict(builder, idx, atom, &pos, &neg)
}

fn record_defeasible_verdict(
    builder: &mut ReportBuilder<'_>,
    idx: usize,
    atom: &Id,
    pos: &Literal,
    neg: &Literal,
) -> Result<()> {
    if builder.defeasible_ambig.contains(atom) {
        builder.atom_tags.insert(atom.clone(), ProofTag::Ambiguous);
        builder.ambiguous_atoms.insert(atom.clone());
        builder.obstructions.push(make_argumentation_obstruction(
            Id::new(format!("obs/defeasible/ambiguous/{idx}"))?,
            builder.space_id,
            format!("Unreconciled defeasible conflict on atom {atom}"),
            format!(
                "Atom {atom} is unresolved due to competing rules, an undefeated defeater, or an oscillation cycle"
            ),
            Severity::Medium,
        )?);
    } else if builder.established.contains(pos) {
        builder
            .atom_tags
            .insert(atom.clone(), ProofTag::DefeasiblyProvable);
        builder.provable_positive.insert(atom.clone());
    } else if builder.established.contains(neg) {
        builder
            .atom_tags
            .insert(atom.clone(), ProofTag::DefeasiblyRefuted);
        builder.provable_negative.insert(atom.clone());
    }
    Ok(())
}
