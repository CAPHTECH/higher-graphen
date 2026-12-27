//! Volatile BoDD Phase B implementation for dual-theory defeasible comparison.

use super::spec::{
    make_argumentation_obstruction, ArgumentationOptions, DefeasibleComparator,
    DefeasibleComparisonInput, DefeasibleComparisonReport, DefeasibleEvaluator, DefeasibleTheory,
    DefeasibleTheoryBranch, DivergentAtom, Literal, ProofTag,
};
use super::DefaultDefeasibleEvaluator;
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result, Severity};
use std::collections::{BTreeMap, BTreeSet};

impl DefeasibleComparator for DefaultDefeasibleEvaluator {
    fn compare(
        &self,
        input: &DefeasibleComparisonInput,
        options: &ArgumentationOptions,
    ) -> Result<DefeasibleComparisonReport> {
        let left_theory = build_theory(&input.space_id, &input.facts, &input.left_theory);
        let right_theory = build_theory(&input.space_id, &input.facts, &input.right_theory);
        let left_report = self.evaluate(&left_theory, options)?;
        let right_report = self.evaluate(&right_theory, options)?;
        let space_id = resolve_space_id(&input.space_id)?;
        let (divergent_atoms, obstructions) =
            collect_divergences(&space_id, &left_report.atom_tags, &right_report.atom_tags)?;

        Ok(DefeasibleComparisonReport {
            left_atom_tags: left_report.atom_tags,
            right_atom_tags: right_report.atom_tags,
            divergent_atoms,
            obstructions,
        })
    }
}

fn build_theory(
    space_id: &Option<Id>,
    facts: &[Literal],
    branch: &DefeasibleTheoryBranch,
) -> DefeasibleTheory {
    DefeasibleTheory {
        space_id: space_id.clone(),
        facts: facts.to_vec(),
        rules: branch.rules.clone(),
        superiorities: branch.superiorities.clone(),
    }
}

fn resolve_space_id(space_id: &Option<Id>) -> Result<Id> {
    match space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/defeasible"),
    }
}

fn collect_divergences(
    space_id: &Id,
    left_tags: &BTreeMap<Id, ProofTag>,
    right_tags: &BTreeMap<Id, ProofTag>,
) -> Result<(Vec<DivergentAtom>, Vec<Obstruction>)> {
    let union_atoms: BTreeSet<&Id> = left_tags.keys().chain(right_tags.keys()).collect();
    let mut divergent_atoms = Vec::new();
    let mut obstructions = Vec::new();

    for atom in union_atoms {
        let left_tag = left_tags.get(atom).copied();
        let right_tag = right_tags.get(atom).copied();
        if left_tag == right_tag {
            continue;
        }
        let idx = divergent_atoms.len();
        let obs = make_divergence_obstruction(idx, space_id, atom, left_tag, right_tag)?;
        divergent_atoms.push(DivergentAtom {
            atom: atom.clone(),
            left_tag,
            right_tag,
        });
        obstructions.push(obs);
    }

    Ok((divergent_atoms, obstructions))
}

fn make_divergence_obstruction(
    idx: usize,
    space_id: &Id,
    atom: &Id,
    left_tag: Option<ProofTag>,
    right_tag: Option<ProofTag>,
) -> Result<Obstruction> {
    let obs_id = Id::new(format!("obs/defeasible/compare/{idx}"))?;
    let severity = divergence_severity(left_tag, right_tag);
    let summary = format!("Defeasible theories diverge on atom `{atom}`");
    let details = format!(
        "left={}, right={}",
        tag_label(left_tag),
        tag_label(right_tag)
    );
    make_argumentation_obstruction(obs_id, space_id, summary, details, severity)
}

fn divergence_severity(left: Option<ProofTag>, right: Option<ProofTag>) -> Severity {
    if (is_positive(left) && is_negative(right)) || (is_negative(left) && is_positive(right)) {
        Severity::High
    } else {
        Severity::Medium
    }
}

fn is_positive(tag: Option<ProofTag>) -> bool {
    matches!(
        tag,
        Some(ProofTag::DefiniteProvable | ProofTag::DefeasiblyProvable)
    )
}

fn is_negative(tag: Option<ProofTag>) -> bool {
    matches!(
        tag,
        Some(ProofTag::DefiniteRefuted | ProofTag::DefeasiblyRefuted)
    )
}

fn tag_label(tag: Option<ProofTag>) -> &'static str {
    match tag {
        Some(ProofTag::DefiniteProvable) => "definite_provable",
        Some(ProofTag::DefiniteRefuted) => "definite_refuted",
        Some(ProofTag::DefeasiblyProvable) => "defeasibly_provable",
        Some(ProofTag::DefeasiblyRefuted) => "defeasibly_refuted",
        Some(ProofTag::Ambiguous) => "ambiguous",
        None => "undecided",
    }
}
