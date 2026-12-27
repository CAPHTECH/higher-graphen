//! Token-budgeted, deterministic `AiAgent` next-action projection.
//!
//! Distills any primitive envelope into compact witnesses, strictly unreviewed
//! repair candidates, optional VOI-ranked next questions, and a non-silent
//! information-loss report respecting explicit token and item budgets.

use crate::{malformed_field, normalized_text, ProjectionAudience};
use higher_graphen_core::{Result, ReviewStatus, Severity};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Stable JSON Schema identifier for [`AiAgentActionProjection`].
pub const AI_AGENT_PROJECTION_SCHEMA: &str = "highergraphen.ai_agent.projection.v1";

/// High-level consistency verdict emitted for AI agents.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAgentActionStatus {
    /// No obstruction detected within the checked scope.
    Consistent,
    /// At least one concrete contradiction or violation witness was found.
    Obstructed,
    /// Solver reached a resource bound or unsupported problem boundary.
    BoundedUnknown,
}

/// Compact obstruction witness retained under budget pressure.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentWitness {
    /// Stable witness identifier.
    pub id: String,
    /// Obstruction category or witness kind.
    pub kind: String,
    /// Priority severity used for deterministic budget truncation.
    pub severity: Severity,
    /// Short one-line human/agent summary.
    pub summary: String,
    /// Compact structured payload backing this witness.
    pub payload: Value,
}

/// Proposed repair, completion, or coupling candidate (never auto-accepted).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentCandidate {
    /// Stable candidate identifier.
    pub id: String,
    /// Candidate kind (e.g. `mcs_repair`, `cochange_coupling`).
    pub kind: String,
    /// Must not be [`ReviewStatus::Accepted`]; proposals remain reviewable.
    pub review_status: ReviewStatus,
    /// Short one-line summary.
    pub summary: String,
    /// Compact structured candidate payload.
    pub payload: Value,
}

/// Disambiguating question ranked by expected Value of Information.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentQuestion {
    /// Observation or stakeholder action identifier.
    pub action_id: String,
    /// Net value (expected information gain minus normalized shared cost).
    pub net_value: f64,
    /// Target claim identifiers informed by this question.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_claim_ids: Vec<String>,
    /// Short one-line summary.
    pub summary: String,
}

/// Explicit context-window budget for [`project_ai_agent_actions`].
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentBudget {
    /// Approximate maximum serialized JSON tokens (`(bytes + 3) / 4`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<usize>,
    /// Maximum total items across witnesses, candidates, and questions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
}

/// Non-silent accounting of everything omitted during projection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentLossReport {
    /// Obstruction witnesses dropped due to budget limits.
    pub omitted_witness_count: usize,
    /// Unreviewed candidates dropped due to budget limits.
    pub omitted_candidate_count: usize,
    /// VOI-ranked questions dropped due to budget limits.
    pub omitted_question_count: usize,
    /// Field paths already omitted upstream (e.g. via `--compact`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_fields: Vec<String>,
    /// Estimated token footprint of the projected JSON output.
    pub estimated_tokens_used: usize,
    /// Configured token ceiling, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<usize>,
    /// True whenever at least one item was dropped to fit the budget.
    pub budget_enforced: bool,
}

/// Input bundle distilled into an [`AiAgentActionProjection`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentActionInput {
    /// Source primitive or workflow name.
    pub primitive: String,
    /// Execution mode within the primitive.
    pub mode: String,
    /// High-level status verdict.
    pub status: AiAgentActionStatus,
    /// Determinism classification (`"exact"` or `"bounded"`).
    pub proof_determinism: String,
    /// Concise one-line verdict summary.
    pub summary: String,
    /// Obstruction witnesses discovered by the solver.
    #[serde(default)]
    pub witnesses: Vec<AiAgentWitness>,
    /// Unreviewed repair/completion/association candidates.
    #[serde(default)]
    pub unreviewed_candidates: Vec<AiAgentCandidate>,
    /// Optional VOI-ranked disambiguating questions.
    #[serde(default)]
    pub next_questions: Vec<AiAgentQuestion>,
    /// Fields already omitted upstream (propagated into `information_loss`).
    #[serde(default)]
    pub upstream_omitted_fields: Vec<String>,
}

/// Context-window-safe projection designed for autonomous AI agents.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiAgentActionProjection {
    /// Schema identifier ([`AI_AGENT_PROJECTION_SCHEMA`]).
    pub schema: String,
    /// Target audience (always [`ProjectionAudience::AiAgent`]).
    pub audience: ProjectionAudience,
    /// Source primitive or workflow name.
    pub primitive: String,
    /// Execution mode within the primitive.
    pub mode: String,
    /// High-level status verdict.
    pub status: AiAgentActionStatus,
    /// Determinism classification (`"exact"` or `"bounded"`).
    pub proof_determinism: String,
    /// `"unreviewed"` when any witness, candidate, or question requires review; else `"none"`.
    pub candidate_review_status: String,
    /// Concise one-line verdict summary.
    pub summary: String,
    /// Severity-prioritized obstruction witnesses retained within budget.
    pub minimal_witnesses: Vec<AiAgentWitness>,
    /// Unreviewed repair/completion candidates retained within budget.
    pub unreviewed_candidates: Vec<AiAgentCandidate>,
    /// VOI-ranked next questions retained within budget.
    pub next_questions: Vec<AiAgentQuestion>,
    /// Non-silent loss report recording every dropped item and omitted field.
    pub information_loss: AiAgentLossReport,
}

/// Deterministic byte-based token estimator (`ceil(len_bytes / 4)`).
#[must_use]
pub fn estimate_json_tokens(value: &Value) -> usize {
    serde_json::to_string(value).map_or(0, |s| s.len().div_ceil(4))
}

/// Projects `input` into a deterministic, token-budgeted [`AiAgentActionProjection`].
pub fn project_ai_agent_actions(
    input: &AiAgentActionInput,
    budget: &AiAgentBudget,
) -> Result<AiAgentActionProjection> {
    let primitive = normalized_text(&input.primitive, "ai_agent.primitive")?;
    let mode = normalized_text(&input.mode, "ai_agent.mode")?;
    let summary = normalized_text(&input.summary, "ai_agent.summary")?;
    let determinism = normalized_text(&input.proof_determinism, "ai_agent.proof_determinism")?;
    validate_input(input)?;

    let (witnesses, candidates, questions) = sorted_items(input);
    let needs_review = !witnesses.is_empty() || !candidates.is_empty() || !questions.is_empty();
    let candidate_review_status = if needs_review { "unreviewed" } else { "none" }.to_owned();

    let mut used_tokens = estimate_base_tokens(
        &primitive,
        &mode,
        input.status,
        &determinism,
        &candidate_review_status,
        &summary,
        &input.upstream_omitted_fields,
        budget.max_tokens,
    );
    let mut remaining_items = budget.max_items;
    let mut budget_enforced = false;

    let (minimal_witnesses, omitted_witness_count) = take_within_budget(
        witnesses,
        budget.max_tokens,
        &mut used_tokens,
        &mut remaining_items,
        &mut budget_enforced,
    )?;
    let (unreviewed_candidates, omitted_candidate_count) = take_within_budget(
        candidates,
        budget.max_tokens,
        &mut used_tokens,
        &mut remaining_items,
        &mut budget_enforced,
    )?;
    let (next_questions, omitted_question_count) = take_within_budget(
        questions,
        budget.max_tokens,
        &mut used_tokens,
        &mut remaining_items,
        &mut budget_enforced,
    )?;

    let mut projection = AiAgentActionProjection {
        schema: AI_AGENT_PROJECTION_SCHEMA.to_owned(),
        audience: ProjectionAudience::AiAgent,
        primitive,
        mode,
        status: input.status,
        proof_determinism: determinism,
        candidate_review_status,
        summary,
        minimal_witnesses,
        unreviewed_candidates,
        next_questions,
        information_loss: AiAgentLossReport {
            omitted_witness_count,
            omitted_candidate_count,
            omitted_question_count,
            omitted_fields: input.upstream_omitted_fields.clone(),
            estimated_tokens_used: 0,
            max_tokens: budget.max_tokens,
            budget_enforced,
        },
    };
    let final_val = serde_json::to_value(&projection)
        .map_err(|e| malformed_field("ai_agent.projection", e.to_string()))?;
    projection.information_loss.estimated_tokens_used = estimate_json_tokens(&final_val);
    Ok(projection)
}

fn sorted_items(
    input: &AiAgentActionInput,
) -> (
    Vec<AiAgentWitness>,
    Vec<AiAgentCandidate>,
    Vec<AiAgentQuestion>,
) {
    let mut witnesses = input.witnesses.clone();
    witnesses.sort_by(|a, b| {
        severity_rank(b.severity)
            .cmp(&severity_rank(a.severity))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    let mut candidates = input.unreviewed_candidates.clone();
    candidates.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.kind.cmp(&b.kind)));
    let mut questions = input.next_questions.clone();
    questions.sort_by(|a, b| {
        b.net_value
            .total_cmp(&a.net_value)
            .then_with(|| a.action_id.cmp(&b.action_id))
    });
    (witnesses, candidates, questions)
}

#[allow(clippy::too_many_arguments)]
fn estimate_base_tokens(
    primitive: &str,
    mode: &str,
    status: AiAgentActionStatus,
    determinism: &str,
    candidate_review_status: &str,
    summary: &str,
    omitted_fields: &[String],
    max_tokens: Option<usize>,
) -> usize {
    let base_shell = json!({
        "schema": AI_AGENT_PROJECTION_SCHEMA,
        "audience": ProjectionAudience::AiAgent,
        "primitive": primitive,
        "mode": mode,
        "status": status,
        "proof_determinism": determinism,
        "candidate_review_status": candidate_review_status,
        "summary": summary,
        "minimal_witnesses": [],
        "unreviewed_candidates": [],
        "next_questions": [],
        "information_loss": {
            "omitted_witness_count": 0,
            "omitted_candidate_count": 0,
            "omitted_question_count": 0,
            "omitted_fields": omitted_fields,
            "estimated_tokens_used": 0,
            "max_tokens": max_tokens,
            "budget_enforced": false,
        }
    });
    estimate_json_tokens(&base_shell)
}

fn validate_input(input: &AiAgentActionInput) -> Result<()> {
    for candidate in &input.unreviewed_candidates {
        if candidate.review_status == ReviewStatus::Accepted {
            return Err(malformed_field(
                "ai_agent.unreviewed_candidates.review_status",
                format!(
                    "candidate '{}' cannot be marked accepted in an AI action projection",
                    candidate.id
                ),
            ));
        }
    }
    for question in &input.next_questions {
        if !question.net_value.is_finite() {
            return Err(malformed_field(
                "ai_agent.next_questions.net_value",
                format!("question '{}' has non-finite net_value", question.action_id),
            ));
        }
    }
    Ok(())
}

fn take_within_budget<T: Serialize>(
    items: Vec<T>,
    max_tokens: Option<usize>,
    used_tokens: &mut usize,
    remaining_items: &mut Option<usize>,
    budget_enforced: &mut bool,
) -> Result<(Vec<T>, usize)> {
    let mut kept = Vec::new();
    let mut omitted = 0usize;
    for item in items {
        let item_val = serde_json::to_value(&item)
            .map_err(|e| malformed_field("ai_agent.item", e.to_string()))?;
        let cost = estimate_json_tokens(&item_val);
        let item_slot_ok = remaining_items.map_or(true, |r| r > 0);
        let token_ok = max_tokens.map_or(true, |cap| *used_tokens + cost <= cap);
        if item_slot_ok && token_ok {
            *used_tokens += cost;
            if let Some(r) = remaining_items.as_mut() {
                *r -= 1;
            }
            kept.push(item);
        } else {
            omitted += 1;
            *budget_enforced = true;
        }
    }
    Ok((kept, omitted))
}

const fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Critical => 3,
        Severity::High => 2,
        Severity::Medium => 1,
        Severity::Low => 0,
    }
}

#[cfg(test)]
#[path = "ai_agent_tests.rs"]
mod tests;
