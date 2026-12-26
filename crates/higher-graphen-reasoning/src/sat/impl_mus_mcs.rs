//! Volatile BoDD Phase B implementation for exact MUS and bounded MCS extraction.

use super::impl_solver::{
    encode_formula, solve_encoded, validate_unique_clause_ids, EncodedFormula, EncodedVerdict, Lit,
};
use super::spec::{
    make_sat_obstruction, CnfFormula, McsCandidate, McsReport, MusMcsExtractor, MusReport,
    SatOptions,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result, ReviewStatus};
use std::collections::BTreeSet;

/// Default deterministic MUS and bounded MCS extractor.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultMusMcsExtractor;

struct MarcoContext<'a> {
    formula: &'a CnfFormula,
    encoded: &'a EncodedFormula,
    hard_indices: &'a [usize],
    soft_indices: &'a [usize],
    options: &'a SatOptions,
}

fn default_space_id(formula: &CnfFormula) -> Result<Id> {
    match &formula.space_id {
        Some(space_id) => Ok(space_id.clone()),
        None => Id::new("space/default"),
    }
}

fn format_clause_ids(ids: &BTreeSet<Id>) -> String {
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn sorted_clause_indices(formula: &CnfFormula, encoded: &EncodedFormula, hard: bool) -> Vec<usize> {
    let mut pairs: Vec<(&Id, usize)> = formula
        .clauses
        .iter()
        .enumerate()
        .filter(|(idx, c)| {
            c.hard == hard && encoded.clauses.get(*idx).and_then(Option::as_ref).is_some()
        })
        .map(|(idx, c)| (&c.id, idx))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    pairs.into_iter().map(|(_, idx)| idx).collect()
}

fn sorted_all_clause_indices(formula: &CnfFormula, encoded: &EncodedFormula) -> Vec<usize> {
    let mut pairs: Vec<(&Id, usize)> = formula
        .clauses
        .iter()
        .enumerate()
        .filter(|(idx, _)| encoded.clauses.get(*idx).and_then(Option::as_ref).is_some())
        .map(|(idx, c)| (&c.id, idx))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    pairs.into_iter().map(|(_, idx)| idx).collect()
}

fn collect_clauses(encoded: &EncodedFormula, indices: &[usize]) -> Vec<Vec<Lit>> {
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        if let Some(Some(lits)) = encoded.clauses.get(idx) {
            out.push(lits.clone());
        }
    }
    out
}

fn collect_clause_ids(formula: &CnfFormula, indices: &[usize]) -> BTreeSet<Id> {
    indices
        .iter()
        .filter_map(|&idx| formula.clauses.get(idx).map(|c| c.id.clone()))
        .collect()
}

fn solve_subset(
    encoded: &EncodedFormula,
    fixed: &[usize],
    selected: &[usize],
    max_conflicts: usize,
) -> EncodedVerdict {
    let mut clauses = collect_clauses(encoded, fixed);
    clauses.extend(collect_clauses(encoded, selected));
    solve_encoded(encoded.vars.len(), &clauses, max_conflicts).verdict
}

fn minimize_unsat(
    encoded: &EncodedFormula,
    fixed: &[usize],
    candidates: &[usize],
    max_conflicts: usize,
) -> Option<Vec<usize>> {
    let mut active: Vec<usize> = candidates.to_vec();
    for &drop_idx in candidates {
        let trial: Vec<usize> = active.iter().copied().filter(|&i| i != drop_idx).collect();
        match solve_subset(encoded, fixed, &trial, max_conflicts) {
            EncodedVerdict::Unsat => active = trial,
            EncodedVerdict::Sat(_) => {}
            EncodedVerdict::Unknown(_) => return None,
        }
    }
    Some(active)
}

fn build_obstruction(
    formula: &CnfFormula,
    obstruction_id: &str,
    label: &str,
    clause_ids: &BTreeSet<Id>,
) -> Result<Obstruction> {
    let space_id = default_space_id(formula)?;
    let summary = format!("{label} of {} clause(s)", clause_ids.len());
    let details = format!("{label} clauses: {}", format_clause_ids(clause_ids));
    make_sat_obstruction(Id::new(obstruction_id)?, &space_id, summary, details)
}

fn soft_subset_indices(soft_indices: &[usize], positions: &BTreeSet<usize>) -> Vec<usize> {
    positions
        .iter()
        .filter_map(|&pos| soft_indices.get(pos).copied())
        .collect()
}

fn grow_mss(ctx: &MarcoContext<'_>, seed: &BTreeSet<usize>) -> Option<BTreeSet<usize>> {
    let mut mss = seed.clone();
    for pos in 0..ctx.soft_indices.len() {
        if mss.contains(&pos) {
            continue;
        }
        let mut trial_pos = mss.clone();
        trial_pos.insert(pos);
        let selected = soft_subset_indices(ctx.soft_indices, &trial_pos);
        match solve_subset(
            ctx.encoded,
            ctx.hard_indices,
            &selected,
            ctx.options.max_conflicts,
        ) {
            EncodedVerdict::Sat(_) => {
                mss.insert(pos);
            }
            EncodedVerdict::Unsat => {}
            EncodedVerdict::Unknown(_) => return None,
        }
    }
    Some(mss)
}

fn positions_to_candidate(ctx: &MarcoContext<'_>, positions: &[usize]) -> McsCandidate {
    let relax_clause_ids = positions
        .iter()
        .filter_map(|&pos| ctx.soft_indices.get(pos))
        .filter_map(|&idx| ctx.formula.clauses.get(idx).map(|c| c.id.clone()))
        .collect();
    McsCandidate {
        relax_clause_ids,
        review_status: ReviewStatus::Unreviewed,
    }
}

fn process_seed(
    ctx: &MarcoContext<'_>,
    seed: &BTreeSet<usize>,
    map_clauses: &mut Vec<Vec<Lit>>,
    candidates: &mut Vec<McsCandidate>,
) -> bool {
    let selected = soft_subset_indices(ctx.soft_indices, seed);
    match solve_subset(
        ctx.encoded,
        ctx.hard_indices,
        &selected,
        ctx.options.max_conflicts,
    ) {
        EncodedVerdict::Unknown(_) => false,
        EncodedVerdict::Sat(_) => record_mss_step(ctx, seed, map_clauses, candidates),
        EncodedVerdict::Unsat => {
            block_soft_mus(ctx, seed, map_clauses);
            true
        }
    }
}

fn record_mss_step(
    ctx: &MarcoContext<'_>,
    seed: &BTreeSet<usize>,
    map_clauses: &mut Vec<Vec<Lit>>,
    candidates: &mut Vec<McsCandidate>,
) -> bool {
    let Some(mss) = grow_mss(ctx, seed) else {
        return false;
    };
    let mcs_pos: Vec<usize> = (0..ctx.soft_indices.len())
        .filter(|pos| !mss.contains(pos))
        .collect();
    candidates.push(positions_to_candidate(ctx, &mcs_pos));
    let block: Vec<Lit> = mcs_pos
        .iter()
        .map(|&var| Lit {
            var,
            negated: false,
        })
        .collect();
    map_clauses.push(block);
    true
}

fn block_soft_mus(ctx: &MarcoContext<'_>, seed: &BTreeSet<usize>, map_clauses: &mut Vec<Vec<Lit>>) {
    let pos_list: Vec<usize> = seed.iter().copied().collect();
    let mut active_pos = pos_list.clone();
    for &drop_pos in &pos_list {
        let trial_pos: BTreeSet<usize> = active_pos
            .iter()
            .copied()
            .filter(|&p| p != drop_pos)
            .collect();
        let selected = soft_subset_indices(ctx.soft_indices, &trial_pos);
        if matches!(
            solve_subset(
                ctx.encoded,
                ctx.hard_indices,
                &selected,
                ctx.options.max_conflicts
            ),
            EncodedVerdict::Unsat
        ) {
            active_pos.retain(|&p| p != drop_pos);
        }
    }
    let block: Vec<Lit> = active_pos
        .iter()
        .map(|&var| Lit { var, negated: true })
        .collect();
    map_clauses.push(block);
}

fn enumerate_with_marco(ctx: &MarcoContext<'_>) -> (Vec<McsCandidate>, bool) {
    let n_soft = ctx.soft_indices.len();
    let mut map_clauses: Vec<Vec<Lit>> = Vec::new();
    let mut candidates: Vec<McsCandidate> = Vec::new();
    let mut truncated = false;
    while candidates.len() < ctx.options.max_mcs {
        let rep = solve_encoded(n_soft, &map_clauses, ctx.options.max_conflicts);
        match rep.verdict {
            EncodedVerdict::Unsat => break,
            EncodedVerdict::Unknown(_) => {
                truncated = true;
                break;
            }
            EncodedVerdict::Sat(model) => {
                let seed: BTreeSet<usize> = model
                    .iter()
                    .enumerate()
                    .filter_map(|(pos, &keep)| keep.then_some(pos))
                    .collect();
                if !process_seed(ctx, &seed, &mut map_clauses, &mut candidates) {
                    truncated = true;
                    break;
                }
            }
        }
    }
    if !truncated && candidates.len() >= ctx.options.max_mcs {
        let probe = solve_encoded(n_soft, &map_clauses, ctx.options.max_conflicts);
        truncated = !matches!(probe.verdict, EncodedVerdict::Unsat);
    }
    candidates.sort_by(|a, b| a.relax_clause_ids.cmp(&b.relax_clause_ids));
    (candidates, truncated)
}

fn empty_mcs_report(
    satisfiable: bool,
    truncated: bool,
    hard_obstruction: Option<Obstruction>,
) -> McsReport {
    McsReport {
        satisfiable,
        candidates: Vec::new(),
        truncated,
        hard_obstruction,
    }
}

impl MusMcsExtractor for DefaultMusMcsExtractor {
    fn extract_mus(&self, formula: &CnfFormula, options: &SatOptions) -> Result<Option<MusReport>> {
        validate_unique_clause_ids(formula)?;
        let encoded = encode_formula(formula);
        let ordered = sorted_all_clause_indices(formula, &encoded);
        let verdict = solve_subset(&encoded, &[], &ordered, options.max_conflicts);
        if !matches!(verdict, EncodedVerdict::Unsat) {
            return Ok(None);
        }
        let Some(mus_indices) = minimize_unsat(&encoded, &[], &ordered, options.max_conflicts)
        else {
            return Ok(None);
        };
        let clause_ids = collect_clause_ids(formula, &mus_indices);
        let obstruction = build_obstruction(formula, "sat/mus", "Unsatisfiable core", &clause_ids)?;
        Ok(Some(MusReport {
            clause_ids,
            obstruction,
        }))
    }

    fn enumerate_mcs(&self, formula: &CnfFormula, options: &SatOptions) -> Result<McsReport> {
        validate_unique_clause_ids(formula)?;
        let encoded = encode_formula(formula);
        let all_indices = sorted_all_clause_indices(formula, &encoded);
        match solve_subset(&encoded, &[], &all_indices, options.max_conflicts) {
            EncodedVerdict::Sat(_) => return Ok(empty_mcs_report(true, false, None)),
            EncodedVerdict::Unknown(_) => return Ok(empty_mcs_report(false, true, None)),
            EncodedVerdict::Unsat => {}
        }
        let hard_indices = sorted_clause_indices(formula, &encoded, true);
        match solve_subset(&encoded, &[], &hard_indices, options.max_conflicts) {
            EncodedVerdict::Unsat => {
                let Some(mus) = minimize_unsat(&encoded, &[], &hard_indices, options.max_conflicts)
                else {
                    return Ok(empty_mcs_report(false, true, None));
                };
                let ids = collect_clause_ids(formula, &mus);
                let obs =
                    build_obstruction(formula, "sat/hard_unsat", "Unsatisfiable hard core", &ids)?;
                return Ok(empty_mcs_report(false, false, Some(obs)));
            }
            EncodedVerdict::Unknown(_) => return Ok(empty_mcs_report(false, true, None)),
            EncodedVerdict::Sat(_) => {}
        }
        let soft_indices = sorted_clause_indices(formula, &encoded, false);
        let ctx = MarcoContext {
            formula,
            encoded: &encoded,
            hard_indices: &hard_indices,
            soft_indices: &soft_indices,
            options,
        };
        let (candidates, truncated) = enumerate_with_marco(&ctx);
        Ok(McsReport {
            satisfiable: false,
            candidates,
            truncated,
            hard_obstruction: None,
        })
    }
}
