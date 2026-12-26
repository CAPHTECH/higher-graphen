//! Conversion helpers translating Petri net deadlock, forbidden-marking, unbounded,
//! and starvation findings into [`crate::obstruction::Obstruction`] records.

use super::coverability::{
    CoverabilityReport, DeadlockWitness, ForbiddenMarkingWitness, StarvationFinding,
    UnboundedFinding, WitnessKind,
};
use super::model::{malformed, PetriNet};
use crate::obstruction::{
    Counterexample, Obstruction, ObstructionExplanation, ObstructionType, RequiredResolution,
};
use higher_graphen_core::{Id, Provenance, Result, Severity};

/// Shared ownership and provenance metadata attached to emitted obstructions.
#[derive(Clone, Debug, PartialEq)]
pub struct PetriObstructionContext {
    /// Owning space identifier for emitted obstructions.
    pub space_id: Id,
    /// Prefix used to generate deterministic obstruction identifiers.
    pub id_prefix: String,
    /// Provenance metadata attached to emitted obstructions.
    pub provenance: Provenance,
}

impl PetriObstructionContext {
    /// Creates a validated obstruction conversion context.
    pub fn new(space_id: Id, id_prefix: impl Into<String>, provenance: Provenance) -> Result<Self> {
        let prefix = id_prefix.into().trim().to_owned();
        if prefix.is_empty() {
            return Err(malformed(
                "id_prefix",
                "obstruction id prefix must not be empty",
            ));
        }
        Ok(Self {
            space_id,
            id_prefix: prefix,
            provenance,
        })
    }

    fn make_id(&self, kind: &str, suffix: impl std::fmt::Display) -> Result<Id> {
        Id::new(format!("{}-{kind}-{suffix}", self.id_prefix))
    }
}

/// Converts a deadlock witness into a structured [`Obstruction`].
pub fn deadlock_to_obstruction(
    net: &PetriNet,
    witness: &DeadlockWitness,
    context: &PetriObstructionContext,
    index: usize,
) -> Result<Obstruction> {
    let trace_text = format_trace(&witness.trace);
    let marking_text = witness.marking.summary();
    let trace_kind = witness_kind_label(witness.witness_kind);
    let explanation = ObstructionExplanation::new(format!(
        "Petri net {} reaches a deadlock with no enabled transitions",
        net.id
    ))?
    .with_details(format!(
        "Deadlocked marking: [{marking_text}] via {trace_kind} path [{trace_text}]"
    ))?;
    let counterexample = Counterexample::new("Deadlock witness from Petri net analysis")?
        .with_assignment("finding_kind", "deadlock")?
        .with_assignment("net_id", net.id.as_str())?
        .with_assignment("marking", marking_text)?
        .with_assignment("trace", trace_text)?
        .with_assignment("trace_kind", trace_kind)?
        .with_assignment("is_exact", witness.is_exact.to_string())?;
    let resolution = RequiredResolution::new(
        "Adjust initial marking, arc weights, or resource release transitions to avoid deadlock",
    )?;
    let mut obstruction = Obstruction::new(
        context.make_id("deadlock", index)?,
        context.space_id.clone(),
        ObstructionType::ConstraintUnsatisfied,
        explanation,
        Severity::High,
        context.provenance.clone(),
    )
    .with_counterexample(counterexample)
    .with_required_resolution(resolution);
    for place_id in active_places(&witness.marking.tokens) {
        obstruction = obstruction.with_location_cell(place_id);
    }
    Ok(obstruction)
}

/// Converts a forbidden-marking witness into a structured [`Obstruction`].
pub fn forbidden_marking_to_obstruction(
    net: &PetriNet,
    witness: &ForbiddenMarkingWitness,
    context: &PetriObstructionContext,
    index: usize,
) -> Result<Obstruction> {
    let path_text = format_trace(&witness.symbolic_path);
    let marking_text = witness.marking.summary();
    let trace_kind = witness_kind_label(witness.witness_kind);
    let ce_description = match witness.witness_kind {
        WitnessKind::Executable => "Executable firing trace reaching a forbidden marking",
        WitnessKind::SymbolicAccelerated => {
            "Symbolic coverability-tree path reaching an accelerated forbidden marking"
        }
    };
    let explanation = ObstructionExplanation::new(format!(
        "Petri net {} violates forbidden marking rule {}",
        net.id, witness.rule_id
    ))?
    .with_details(format!(
        "{}: marking [{marking_text}] via {trace_kind} path [{path_text}]",
        witness.description
    ))?;
    let mut counterexample = Counterexample::new(ce_description)?
        .with_assignment("finding_kind", "forbidden_marking")?
        .with_assignment("net_id", net.id.as_str())?
        .with_assignment("rule_id", witness.rule_id.as_str())?
        .with_assignment("marking", marking_text)?
        .with_assignment("symbolic_path", path_text)?
        .with_assignment("trace_kind", trace_kind)?
        .with_assignment("matched_by_omega", witness.matched_by_omega.to_string())?;
    if let Some(exec_trace) = &witness.executable_trace {
        counterexample =
            counterexample.with_assignment("executable_trace", format_trace(exec_trace))?;
    }
    let resolution = RequiredResolution::new(
        "Add guard places, capacities, or mutual-exclusion invariants preventing the forbidden marking",
    )?;
    let mut obstruction = Obstruction::new(
        context.make_id("forbidden", index)?,
        context.space_id.clone(),
        ObstructionType::InvariantViolation,
        explanation,
        Severity::Critical,
        context.provenance.clone(),
    )
    .with_counterexample(counterexample)
    .with_required_resolution(resolution);
    for place_id in active_places(&witness.marking.tokens) {
        obstruction = obstruction.with_location_cell(place_id);
    }
    Ok(obstruction)
}

/// Converts an unbounded accumulation (`omega`) finding into a structured [`Obstruction`].
pub fn unbounded_to_obstruction(
    net: &PetriNet,
    finding: &UnboundedFinding,
    context: &PetriObstructionContext,
) -> Result<Obstruction> {
    let ancestor_text = format_trace(&finding.ancestor_trace);
    let pump_text = format_trace(&finding.pump_trace);
    let marking_text = finding.marking.summary();
    let explanation = ObstructionExplanation::new(format!(
        "Petri net {} exhibits unbounded token accumulation at place {}",
        net.id, finding.place_id
    ))?
    .with_details(format!(
        "Accelerated marking [{marking_text}] via prefix [{ancestor_text}] and pump [{pump_text}] (concrete_pump_verified={})",
        finding.concrete_pump_verified
    ))?;
    let counterexample = Counterexample::new("Pumping cycle witness causing omega accumulation")?
        .with_assignment("finding_kind", "unbounded_accumulation")?
        .with_assignment("net_id", net.id.as_str())?
        .with_assignment("place_id", finding.place_id.as_str())?
        .with_assignment("ancestor_trace", ancestor_text)?
        .with_assignment("pump_trace", pump_text)?
        .with_assignment(
            "concrete_pump_verified",
            finding.concrete_pump_verified.to_string(),
        )?
        .with_assignment("marking", marking_text)?
        .with_path_cell(finding.place_id.clone());
    let resolution = RequiredResolution::new(
        "Bound the place via a capacity constraint, conservation P-invariant, or backpressure arc",
    )?
    .with_target_cell(finding.place_id.clone());
    let obstruction = Obstruction::new(
        context.make_id("unbounded", &finding.place_id)?,
        context.space_id.clone(),
        ObstructionType::ConstraintUnsatisfied,
        explanation,
        Severity::High,
        context.provenance.clone(),
    )
    .with_location_cell(finding.place_id.clone())
    .with_counterexample(counterexample)
    .with_required_resolution(resolution);
    Ok(obstruction)
}

/// Converts a starvation finding into a structured [`Obstruction`].
pub fn starvation_to_obstruction(
    net: &PetriNet,
    finding: &StarvationFinding,
    context: &PetriObstructionContext,
    index: usize,
) -> Result<Obstruction> {
    let kind_label = match finding.kind {
        super::coverability::StarvationKind::DeadTransition => "dead_transition",
        super::coverability::StarvationKind::PlaceBelowThreshold => "place_below_threshold",
    };
    let explanation = ObstructionExplanation::new(format!(
        "Petri net {} exhibits resource starvation at {}",
        net.id, finding.target_id
    ))?
    .with_details(finding.reason.clone())?;
    let mut counterexample = Counterexample::new("Starvation analysis witness")?
        .with_assignment("finding_kind", kind_label)?
        .with_assignment("net_id", net.id.as_str())?
        .with_assignment("target_id", finding.target_id.as_str())?;
    if let Some(observed) = finding.max_observed {
        counterexample =
            counterexample.with_assignment("max_observed", observed.display_value())?;
    }
    let resolution = RequiredResolution::new(
        "Ensure resource supply paths can enable the starved transition or replenish the place",
    )?
    .with_target_cell(finding.target_id.clone());
    let obstruction = Obstruction::new(
        context.make_id("starvation", index)?,
        context.space_id.clone(),
        ObstructionType::UncoveredRegion,
        explanation,
        Severity::Medium,
        context.provenance.clone(),
    )
    .with_location_cell(finding.target_id.clone())
    .with_counterexample(counterexample)
    .with_required_resolution(resolution);
    Ok(obstruction)
}

/// Converts all definitive findings in a [`CoverabilityReport`] into deterministic [`Obstruction`]s.
///
/// Definitive starvation obstructions are suppressed when `report.truncated` is true.
pub fn coverability_report_to_obstructions(
    net: &PetriNet,
    report: &CoverabilityReport,
    context: &PetriObstructionContext,
) -> Result<Vec<Obstruction>> {
    let mut obstructions = Vec::new();
    for (index, witness) in report.deadlocks.iter().enumerate() {
        obstructions.push(deadlock_to_obstruction(net, witness, context, index)?);
    }
    for (index, witness) in report.forbidden_witnesses.iter().enumerate() {
        obstructions.push(forbidden_marking_to_obstruction(
            net, witness, context, index,
        )?);
    }
    for finding in report.unbounded_places.values() {
        obstructions.push(unbounded_to_obstruction(net, finding, context)?);
    }
    if !report.truncated {
        for (index, finding) in report.starvation_findings.iter().enumerate() {
            obstructions.push(starvation_to_obstruction(net, finding, context, index)?);
        }
    }
    Ok(obstructions)
}

fn witness_kind_label(kind: WitnessKind) -> &'static str {
    match kind {
        WitnessKind::Executable => "executable",
        WitnessKind::SymbolicAccelerated => "symbolic_accelerated",
    }
}

fn format_trace(trace: &[Id]) -> String {
    if trace.is_empty() {
        return "<empty>".to_owned();
    }
    trace.iter().map(Id::as_str).collect::<Vec<_>>().join(",")
}

fn active_places(tokens: &std::collections::BTreeMap<Id, super::model::ExtendedToken>) -> Vec<Id> {
    tokens
        .iter()
        .filter_map(|(id, &tok)| {
            (tok != super::model::ExtendedToken::Finite(0)).then_some(id.clone())
        })
        .collect()
}
