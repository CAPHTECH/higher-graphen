//! Volatile BoDD Phase B implementation for the deterministic propositional SAT solver.

use super::spec::{sat_error, CnfClause, CnfFormula, SatOptions, SatReport, SatSolver, SatVerdict};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Default deterministic DPLL SAT solver with unit propagation and pure-literal elimination.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultSatSolver;

/// Compact indexed literal used inside the solver and MUS/MCS extractor.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Lit {
    pub(super) var: usize,
    pub(super) negated: bool,
}

impl Lit {
    fn neg(self) -> Self {
        Self {
            var: self.var,
            negated: !self.negated,
        }
    }
}

/// Normalized formula preserving original clause positions (`None` = tautology).
pub(super) struct EncodedFormula {
    pub(super) vars: Vec<Id>,
    pub(super) clauses: Vec<Option<Vec<Lit>>>,
}

/// Verdict produced by the indexed solver.
pub(super) enum EncodedVerdict {
    Sat(Vec<bool>),
    Unsat,
    Unknown(String),
}

/// Report produced by the indexed solver.
pub(super) struct EncodedReport {
    pub(super) verdict: EncodedVerdict,
    pub(super) conflicts: usize,
    pub(super) decisions: usize,
}

enum ClauseState {
    Satisfied,
    Conflict,
    Unit(Lit),
    Unresolved,
}

enum PropPass {
    Conflict,
    Changed,
    Fixpoint,
}

struct DecisionFrame {
    var: usize,
    value: bool,
    trail_len: usize,
    flipped: bool,
}

enum StepOutcome {
    Continue,
    Done(EncodedVerdict),
}

/// Ensures every clause in `formula` has a unique identifier.
pub(super) fn validate_unique_clause_ids(formula: &CnfFormula) -> Result<()> {
    let mut seen: BTreeSet<&Id> = BTreeSet::new();
    for clause in &formula.clauses {
        if !seen.insert(&clause.id) {
            return Err(sat_error(
                "clauses",
                format!("duplicate clause id: {}", clause.id),
            ));
        }
    }
    Ok(())
}

fn collect_vars(formula: &CnfFormula) -> (Vec<Id>, BTreeMap<Id, usize>) {
    let mut var_set: BTreeSet<Id> = BTreeSet::new();
    for clause in &formula.clauses {
        for lit in &clause.literals {
            var_set.insert(lit.variable.clone());
        }
    }
    let vars: Vec<Id> = var_set.into_iter().collect();
    let var_map: BTreeMap<Id, usize> = vars
        .iter()
        .enumerate()
        .map(|(idx, id)| (id.clone(), idx))
        .collect();
    (vars, var_map)
}

fn is_tautology(lits: &BTreeSet<Lit>) -> bool {
    lits.iter().any(|lit| lits.contains(&lit.neg()))
}

fn encode_clause(clause: &CnfClause, var_map: &BTreeMap<Id, usize>) -> Option<Vec<Lit>> {
    let mut lits: BTreeSet<Lit> = BTreeSet::new();
    for raw in &clause.literals {
        if let Some(&var) = var_map.get(&raw.variable) {
            lits.insert(Lit {
                var,
                negated: raw.negated,
            });
        }
    }
    if is_tautology(&lits) {
        None
    } else {
        Some(lits.into_iter().collect())
    }
}

/// Encodes all variables in sorted order and normalizes clauses (dropping tautologies).
pub(super) fn encode_formula(formula: &CnfFormula) -> EncodedFormula {
    let (vars, var_map) = collect_vars(formula);
    let clauses = formula
        .clauses
        .iter()
        .map(|c| encode_clause(c, &var_map))
        .collect();
    EncodedFormula { vars, clauses }
}

fn lit_value(lit: Lit, assignment: &[Option<bool>]) -> Option<bool> {
    assignment
        .get(lit.var)
        .copied()
        .flatten()
        .map(|v| if lit.negated { !v } else { v })
}

fn inspect_clause(clause: &[Lit], assignment: &[Option<bool>]) -> ClauseState {
    let mut unassigned: Option<Lit> = None;
    let mut unassigned_count = 0usize;
    for &lit in clause {
        match lit_value(lit, assignment) {
            Some(true) => return ClauseState::Satisfied,
            Some(false) => {}
            None => {
                unassigned_count += 1;
                unassigned = Some(lit);
            }
        }
    }
    match (unassigned_count, unassigned) {
        (0, _) => ClauseState::Conflict,
        (1, Some(lit)) => ClauseState::Unit(lit),
        _ => ClauseState::Unresolved,
    }
}

fn assign_var(assignment: &mut [Option<bool>], trail: &mut Vec<usize>, var: usize, value: bool) {
    if let Some(slot) = assignment.get_mut(var) {
        if slot.is_none() {
            *slot = Some(value);
            trail.push(var);
        }
    }
}

fn propagate_pass(
    clauses: &[Vec<Lit>],
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
) -> PropPass {
    let mut changed = false;
    for clause in clauses {
        match inspect_clause(clause, assignment) {
            ClauseState::Conflict => return PropPass::Conflict,
            ClauseState::Unit(lit) => {
                assign_var(assignment, trail, lit.var, !lit.negated);
                changed = true;
            }
            ClauseState::Satisfied | ClauseState::Unresolved => {}
        }
    }
    if changed {
        PropPass::Changed
    } else {
        PropPass::Fixpoint
    }
}

fn unit_propagate(
    clauses: &[Vec<Lit>],
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
) -> bool {
    loop {
        match propagate_pass(clauses, assignment, trail) {
            PropPass::Conflict => return false,
            PropPass::Changed => {}
            PropPass::Fixpoint => return true,
        }
    }
}

fn mark_clause_polarities(
    clause: &[Lit],
    assignment: &[Option<bool>],
    seen_pos: &mut [bool],
    seen_neg: &mut [bool],
) {
    if clause
        .iter()
        .any(|&lit| lit_value(lit, assignment) == Some(true))
    {
        return;
    }
    for &lit in clause {
        if lit_value(lit, assignment).is_none() {
            let target = if lit.negated {
                seen_neg.get_mut(lit.var)
            } else {
                seen_pos.get_mut(lit.var)
            };
            if let Some(flag) = target {
                *flag = true;
            }
        }
    }
}

fn assign_pure_literals(
    clauses: &[Vec<Lit>],
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
) {
    let n_vars = assignment.len();
    let mut seen_pos = vec![false; n_vars];
    let mut seen_neg = vec![false; n_vars];
    for clause in clauses {
        mark_clause_polarities(clause, assignment, &mut seen_pos, &mut seen_neg);
    }
    for var in 0..n_vars {
        let pos = seen_pos.get(var).copied().unwrap_or(false);
        let neg = seen_neg.get(var).copied().unwrap_or(false);
        if pos != neg {
            assign_var(assignment, trail, var, pos);
        }
    }
}

fn undo_trail(assignment: &mut [Option<bool>], trail: &mut Vec<usize>, target_len: usize) {
    while trail.len() > target_len {
        if let Some(var) = trail.pop() {
            if let Some(slot) = assignment.get_mut(var) {
                *slot = None;
            }
        }
    }
}

fn backtrack(
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
    frames: &mut Vec<DecisionFrame>,
) -> bool {
    while let Some(mut frame) = frames.pop() {
        undo_trail(assignment, trail, frame.trail_len);
        if !frame.flipped {
            frame.flipped = true;
            let flipped_val = !frame.value;
            assign_var(assignment, trail, frame.var, flipped_val);
            frames.push(frame);
            return true;
        }
    }
    false
}

fn handle_conflict(
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
    frames: &mut Vec<DecisionFrame>,
    conflicts: &mut usize,
    max_conflicts: usize,
) -> StepOutcome {
    *conflicts = conflicts.saturating_add(1);
    if *conflicts > max_conflicts {
        return StepOutcome::Done(EncodedVerdict::Unknown(
            "conflict limit exceeded".to_owned(),
        ));
    }
    if backtrack(assignment, trail, frames) {
        StepOutcome::Continue
    } else {
        StepOutcome::Done(EncodedVerdict::Unsat)
    }
}

fn materialize_model(assignment: &[Option<bool>]) -> Vec<bool> {
    assignment.iter().map(|v| v.unwrap_or(false)).collect()
}

fn branch_or_finish(
    assignment: &mut [Option<bool>],
    trail: &mut Vec<usize>,
    frames: &mut Vec<DecisionFrame>,
    decisions: &mut usize,
) -> StepOutcome {
    match assignment.iter().position(Option::is_none) {
        None => StepOutcome::Done(EncodedVerdict::Sat(materialize_model(assignment))),
        Some(var) => {
            *decisions = decisions.saturating_add(1);
            frames.push(DecisionFrame {
                var,
                value: false,
                trail_len: trail.len(),
                flipped: false,
            });
            assign_var(assignment, trail, var, false);
            StepOutcome::Continue
        }
    }
}

/// Solves a normalized indexed CNF formula using deterministic iterative DPLL.
pub(super) fn solve_encoded(
    n_vars: usize,
    clauses: &[Vec<Lit>],
    max_conflicts: usize,
) -> EncodedReport {
    if clauses.iter().any(Vec::is_empty) {
        return EncodedReport {
            verdict: EncodedVerdict::Unsat,
            conflicts: 0,
            decisions: 0,
        };
    }
    let mut assignment: Vec<Option<bool>> = vec![None; n_vars];
    let mut trail: Vec<usize> = Vec::new();
    let mut frames: Vec<DecisionFrame> = Vec::new();
    let mut conflicts = 0usize;
    let mut decisions = 0usize;
    let verdict = loop {
        let outcome = if unit_propagate(clauses, &mut assignment, &mut trail) {
            assign_pure_literals(clauses, &mut assignment, &mut trail);
            branch_or_finish(&mut assignment, &mut trail, &mut frames, &mut decisions)
        } else {
            handle_conflict(
                &mut assignment,
                &mut trail,
                &mut frames,
                &mut conflicts,
                max_conflicts,
            )
        };
        if let StepOutcome::Done(v) = outcome {
            break v;
        }
    };
    EncodedReport {
        verdict,
        conflicts,
        decisions,
    }
}

fn to_named_model(vars: &[Id], values: &[bool]) -> BTreeMap<Id, bool> {
    vars.iter()
        .enumerate()
        .map(|(idx, id)| (id.clone(), values.get(idx).copied().unwrap_or(false)))
        .collect()
}

impl SatSolver for DefaultSatSolver {
    fn solve(&self, formula: &CnfFormula, options: &SatOptions) -> Result<SatReport> {
        validate_unique_clause_ids(formula)?;
        let encoded = encode_formula(formula);
        let active: Vec<Vec<Lit>> = encoded.clauses.into_iter().flatten().collect();
        let report = solve_encoded(encoded.vars.len(), &active, options.max_conflicts);
        let verdict = match report.verdict {
            EncodedVerdict::Sat(values) => SatVerdict::Sat(to_named_model(&encoded.vars, &values)),
            EncodedVerdict::Unsat => SatVerdict::Unsat,
            EncodedVerdict::Unknown(reason) => SatVerdict::Unknown { reason },
        };
        Ok(SatReport {
            verdict,
            conflicts: report.conflicts,
            decisions: report.decisions,
        })
    }
}
