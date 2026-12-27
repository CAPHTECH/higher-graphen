//! Handlers for `sat`, `argumentation`, `ontology`, and `deontic` primitives.

use super::{
    domain_error, parse_input, strip_empty_arrays_and_objects, strip_object_field, to_json_value,
    to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_reasoning::{
    argumentation::{
        analyze_argumentation, compare_defeasible_theories, evaluate_defeasible_theory,
        ArgumentationFramework, ArgumentationOptions, DefeasibleComparisonInput, DefeasibleTheory,
        DefeasibleTheoryBranch, Literal,
    },
    deontic::{
        check_deontic_norms, revise_belief_base, BeliefBase, DeonticContext, DeonticNorm,
        RevisionOperation,
    },
    ontology::{classify_el_ontology, ElOntology, OntologyOptions},
    sat::{enumerate_mcs, extract_mus, solve_cnf, CnfFormula, SatOptions, SatVerdict},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SatMode {
    #[default]
    Analyze,
    Solve,
    Mus,
    Mcs,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SatRequest {
    #[serde(default)]
    mode: SatMode,
    formula: CnfFormula,
    #[serde(default)]
    options: Option<SatOptions>,
}

pub(crate) fn run_sat(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: SatRequest = parse_input("sat", raw)?;
    let opts = req.options.unwrap_or_default();
    match req.mode {
        SatMode::Analyze => run_sat_analyze(&req.formula, &opts, compact),
        SatMode::Solve => run_sat_solve(&req.formula, &opts),
        SatMode::Mus => run_sat_mus(&req.formula, &opts),
        SatMode::Mcs => run_sat_mcs(&req.formula, &opts),
    }
}

fn run_sat_analyze(
    formula: &CnfFormula,
    opts: &SatOptions,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let sat = solve_cnf(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    match &sat.verdict {
        SatVerdict::Sat(_) => Ok(PrimitiveEnvelope::new(
            "sat",
            "analyze",
            "consistent",
            "exact",
            "CNF formula is satisfiable; satisfying assignment returned.",
            json!({ "sat": sat }),
        )),
        SatVerdict::Unknown { reason } => Ok(PrimitiveEnvelope::new(
            "sat",
            "analyze",
            "unknown",
            "bounded",
            format!("SAT solver reached bound: {reason}"),
            json!({ "sat": sat }),
        )),
        SatVerdict::Unsat => build_sat_unsat_envelope(formula, opts, &sat, compact),
    }
}

fn build_sat_unsat_envelope(
    formula: &CnfFormula,
    opts: &SatOptions,
    sat: &higher_graphen_reasoning::sat::SatReport,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let mus = extract_mus(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    let mcs = enumerate_mcs(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    let mut obstructions = Vec::new();
    if let Some(m) = &mus {
        obstructions.push(to_json_value("sat", &m.obstruction)?);
    }
    if let Some(hard) = &mcs.hard_obstruction {
        obstructions.push(to_json_value("sat", hard)?);
    }
    let candidates = to_value_vec("sat", &mcs.candidates)?;
    let determinism = if mcs.truncated { "bounded" } else { "exact" };
    let mut result = json!({
        "sat": sat,
        "mus": mus.as_ref().map(|m| json!({ "clause_ids": m.clause_ids })),
        "mcs": {
            "satisfiable": mcs.satisfiable,
            "truncated": mcs.truncated,
        },
    });
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
    }
    let summary = format!(
        "UNSAT: MUS has {} clause(s); enumerated {} unreviewed MCS repair(s){}.",
        mus.as_ref().map_or(0, |m| m.clause_ids.len()),
        mcs.candidates.len(),
        if mcs.truncated { " (truncated)" } else { "" }
    );
    Ok(
        PrimitiveEnvelope::new("sat", "analyze", "obstructed", determinism, summary, result)
            .with_obstructions(obstructions)
            .with_unreviewed(candidates)
            .with_information_loss(omitted),
    )
}

fn run_sat_solve(formula: &CnfFormula, opts: &SatOptions) -> Result<PrimitiveEnvelope, CliError> {
    let sat = solve_cnf(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    let (status, determinism, summary) = match &sat.verdict {
        SatVerdict::Sat(_) => ("consistent", "exact", "CNF formula is satisfiable."),
        SatVerdict::Unsat => ("obstructed", "exact", "CNF formula is unsatisfiable."),
        SatVerdict::Unknown { reason } => ("unknown", "bounded", reason.as_str()),
    };
    Ok(PrimitiveEnvelope::new(
        "sat",
        "solve",
        status,
        determinism,
        summary,
        to_json_value("sat", &sat)?,
    ))
}

fn run_sat_mus(formula: &CnfFormula, opts: &SatOptions) -> Result<PrimitiveEnvelope, CliError> {
    let mus = extract_mus(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    match mus {
        Some(m) => {
            let obs = vec![to_json_value("sat", &m.obstruction)?];
            Ok(PrimitiveEnvelope::new(
                "sat",
                "mus",
                "obstructed",
                "exact",
                format!("Extracted MUS with {} clause(s).", m.clause_ids.len()),
                json!({ "clause_ids": m.clause_ids }),
            )
            .with_obstructions(obs))
        }
        None => Ok(PrimitiveEnvelope::new(
            "sat",
            "mus",
            "consistent",
            "exact",
            "No MUS found (formula is satisfiable or solver bound reached).",
            json!(null),
        )),
    }
}

fn run_sat_mcs(formula: &CnfFormula, opts: &SatOptions) -> Result<PrimitiveEnvelope, CliError> {
    let mcs = enumerate_mcs(formula, opts).map_err(|e| domain_error("sat", e.to_string()))?;
    let status = if mcs.candidates.is_empty() && !mcs.truncated {
        "consistent"
    } else {
        "obstructed"
    };
    let determinism = if mcs.truncated { "bounded" } else { "exact" };
    let candidates = to_value_vec("sat", &mcs.candidates)?;
    let obstructions = match &mcs.hard_obstruction {
        Some(hard) => vec![to_json_value("sat", hard)?],
        None => Vec::new(),
    };
    Ok(PrimitiveEnvelope::new(
        "sat",
        "mcs",
        status,
        determinism,
        format!(
            "Enumerated {} unreviewed MCS repair candidate(s).",
            mcs.candidates.len()
        ),
        json!({
            "satisfiable": mcs.satisfiable,
            "truncated": mcs.truncated,
        }),
    )
    .with_obstructions(obstructions)
    .with_unreviewed(candidates))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum ArgumentationRequest {
    Framework {
        framework: ArgumentationFramework,
        #[serde(default)]
        options: Option<ArgumentationOptions>,
    },
    Defeasible {
        theory: DefeasibleTheory,
        #[serde(default)]
        options: Option<ArgumentationOptions>,
    },
    Compare {
        #[serde(default)]
        space_id: Option<Id>,
        #[serde(default)]
        facts: Vec<Literal>,
        left_theory: DefeasibleTheoryBranch,
        right_theory: DefeasibleTheoryBranch,
        #[serde(default)]
        options: Option<ArgumentationOptions>,
    },
}

pub(crate) fn run_argumentation(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: ArgumentationRequest = parse_input("argumentation", raw)?;
    match req {
        ArgumentationRequest::Framework { framework, options } => {
            run_arg_framework(&framework, &options.unwrap_or_default(), compact)
        }
        ArgumentationRequest::Defeasible { theory, options } => {
            run_arg_defeasible(&theory, &options.unwrap_or_default(), compact)
        }
        ArgumentationRequest::Compare {
            space_id,
            facts,
            left_theory,
            right_theory,
            options,
        } => {
            let input = DefeasibleComparisonInput {
                space_id,
                facts,
                left_theory,
                right_theory,
            };
            run_arg_compare(&input, &options.unwrap_or_default(), compact)
        }
    }
}

fn run_arg_framework(
    framework: &ArgumentationFramework,
    opts: &ArgumentationOptions,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report = analyze_argumentation(framework, opts)
        .map_err(|e| domain_error("argumentation", e.to_string()))?;
    let status = if report.truncated {
        "unknown"
    } else if report.obstructions.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let obs = to_value_vec("argumentation", &report.obstructions)?;
    let mut result = to_json_value("argumentation", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
    }
    Ok(PrimitiveEnvelope::new(
        "argumentation",
        "framework",
        status,
        determinism,
        format!(
            "Grounded extension has {} argument(s); {} obstruction(s), truncated={}.",
            report.grounded_extension.len(),
            report.obstructions.len(),
            report.truncated
        ),
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

fn run_arg_defeasible(
    theory: &DefeasibleTheory,
    opts: &ArgumentationOptions,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report = evaluate_defeasible_theory(theory, opts)
        .map_err(|e| domain_error("argumentation", e.to_string()))?;
    let status = if report.obstructions.is_empty() && report.ambiguous_atoms.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let obs = to_value_vec("argumentation", &report.obstructions)?;
    let mut result = to_json_value("argumentation", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
    }
    Ok(PrimitiveEnvelope::new(
        "argumentation",
        "defeasible",
        status,
        "exact",
        format!(
            "{} positive, {} negative, {} ambiguous, {} overridden rule(s).",
            report.provable_positive.len(),
            report.provable_negative.len(),
            report.ambiguous_atoms.len(),
            report.overridden_rules.len()
        ),
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

fn run_arg_compare(
    input: &DefeasibleComparisonInput,
    opts: &ArgumentationOptions,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report = compare_defeasible_theories(input, opts)
        .map_err(|e| domain_error("argumentation", e.to_string()))?;
    let status = if report.divergent_atoms.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let obs = to_value_vec("argumentation", &report.obstructions)?;
    let mut result = to_json_value("argumentation", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
        strip_empty_compare_fields(&mut result, &mut omitted);
    }
    Ok(PrimitiveEnvelope::new(
        "argumentation",
        "compare",
        status,
        "exact",
        format!(
            "Compared {} left and {} right atom tag(s); {} divergent atom(s).",
            report.left_atom_tags.len(),
            report.right_atom_tags.len(),
            report.divergent_atoms.len()
        ),
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

fn strip_empty_compare_fields(value: &mut serde_json::Value, omitted: &mut Vec<&'static str>) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    for key in ["left_atom_tags", "right_atom_tags", "divergent_atoms"] {
        let is_empty = obj.get(key).is_some_and(|entry| {
            entry.as_array().is_some_and(Vec::is_empty)
                || entry.as_object().is_some_and(serde_json::Map::is_empty)
        });
        if is_empty {
            obj.remove(key);
            omitted.push(key);
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OntologyRequest {
    ontology: ElOntology,
    #[serde(default)]
    options: Option<OntologyOptions>,
}

pub(crate) fn run_ontology(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: OntologyRequest = parse_input("ontology", raw)?;
    let opts = req.options.unwrap_or_default();
    let report = classify_el_ontology(&req.ontology, &opts)
        .map_err(|e| domain_error("ontology", e.to_string()))?;
    let status = if report.truncated {
        "unknown"
    } else if report.unsatisfiable_concepts.is_empty() && report.abox_inconsistencies.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let obs = to_value_vec("ontology", &report.obstructions)?;
    let mut result = to_json_value("ontology", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        if strip_object_field(&mut result, "subsumptions") {
            omitted.push("result.subsumptions");
        }
        if strip_object_field(&mut result, "individual_types") {
            omitted.push("result.individual_types");
        }
    }
    let summary = format!(
        "{} unsatisfiable concept(s), {} ABox conflict(s), truncated={}.",
        report.unsatisfiable_concepts.len(),
        report.abox_inconsistencies.len(),
        report.truncated
    );
    Ok(
        PrimitiveEnvelope::new("ontology", "classify", status, determinism, summary, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum DeonticRequest {
    Check {
        norms: Vec<DeonticNorm>,
        #[serde(default)]
        context: Option<DeonticContext>,
    },
    Revise {
        base: BeliefBase,
        operation: RevisionOperation,
        #[serde(default = "default_true")]
        supersedes_lower_versions: bool,
    },
}

fn default_true() -> bool {
    true
}

pub(crate) fn run_deontic(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: DeonticRequest = parse_input("deontic", raw)?;
    match req {
        DeonticRequest::Check { norms, context } => {
            run_deontic_check(&norms, &context.unwrap_or_default(), compact)
        }
        DeonticRequest::Revise {
            base,
            operation,
            supersedes_lower_versions,
        } => run_deontic_revise(&base, &operation, supersedes_lower_versions, compact),
    }
}

fn run_deontic_check(
    norms: &[DeonticNorm],
    ctx: &DeonticContext,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report =
        check_deontic_norms(norms, ctx).map_err(|e| domain_error("deontic", e.to_string()))?;
    let status = if report.conflicts.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let obs = to_value_vec("deontic", &report.obstructions)?;
    let mut result = to_json_value("deontic", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
    }
    Ok(PrimitiveEnvelope::new(
        "deontic",
        "check",
        status,
        "exact",
        format!(
            "{} active norm(s), {} superseded, {} conflict(s).",
            report.active_norm_ids.len(),
            report.superseded_norm_ids.len(),
            report.conflicts.len()
        ),
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

fn run_deontic_revise(
    base: &BeliefBase,
    operation: &RevisionOperation,
    supersedes_lower_versions: bool,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report = revise_belief_base(base, operation, supersedes_lower_versions)
        .map_err(|e| domain_error("deontic", e.to_string()))?;
    let status = if report.unresolved_obstructions.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let obs = to_value_vec("deontic", &report.unresolved_obstructions)?;
    let mut result = to_json_value("deontic", &report)?;
    strip_object_field(&mut result, "unresolved_obstructions");
    let mut omitted = Vec::new();
    if compact {
        strip_empty_arrays_and_objects(&mut result, &mut omitted);
    }
    Ok(PrimitiveEnvelope::new(
        "deontic",
        "revise",
        status,
        "exact",
        format!(
            "Resulting base has {} item(s); {} retracted, {} superseded, {} unresolved.",
            report.resulting_base.items.len(),
            report.retracted_ids.len(),
            report.superseded_ids.len(),
            report.unresolved_obstructions.len()
        ),
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}
