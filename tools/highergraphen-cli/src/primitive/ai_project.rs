//! Adapts any [`PrimitiveEnvelope`] into a token-budgeted [`AiAgentActionProjection`].

use super::{primitive_error, PrimitiveEnvelope};
use crate::cli_error::CliError;
use higher_graphen_core::{ReviewStatus, Severity};
use higher_graphen_projection::{
    project_ai_agent_actions, AiAgentActionInput, AiAgentActionProjection, AiAgentActionStatus,
    AiAgentBudget, AiAgentCandidate, AiAgentQuestion, AiAgentWitness,
};
use serde_json::Value;

pub(crate) fn project_envelope(
    envelope: &PrimitiveEnvelope,
    budget: &AiAgentBudget,
) -> Result<AiAgentActionProjection, CliError> {
    let status = match envelope.status {
        "obstructed" => AiAgentActionStatus::Obstructed,
        "unknown" => AiAgentActionStatus::BoundedUnknown,
        _ => AiAgentActionStatus::Consistent,
    };

    let witnesses: Vec<AiAgentWitness> = envelope
        .obstructions
        .iter()
        .enumerate()
        .map(|(idx, raw)| map_witness(envelope.primitive, idx, raw))
        .collect();

    let (candidates, questions) = if envelope.primitive == "voi" {
        (Vec::new(), map_voi_questions(&envelope.result))
    } else {
        let mapped = envelope
            .unreviewed_candidates
            .iter()
            .enumerate()
            .map(|(idx, raw)| map_candidate(envelope.primitive, idx, raw))
            .collect();
        (mapped, Vec::new())
    };

    let upstream_omitted_fields = envelope
        .information_loss
        .as_ref()
        .and_then(|v| v.get("omitted_fields"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let input = AiAgentActionInput {
        primitive: envelope.primitive.to_owned(),
        mode: envelope.mode.to_owned(),
        status,
        proof_determinism: envelope.proof_determinism.to_owned(),
        summary: envelope.summary.clone(),
        witnesses,
        unreviewed_candidates: candidates,
        next_questions: questions,
        upstream_omitted_fields,
    };

    project_ai_agent_actions(&input, budget).map_err(|e| {
        primitive_error(
            envelope.primitive,
            "ai_agent_projection_error",
            e.to_string(),
            None,
            "verify --max-tokens / --max-items options and input validity",
        )
    })
}

fn map_witness(primitive: &str, idx: usize, raw: &Value) -> AiAgentWitness {
    let id = raw
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{primitive}:obstruction:{idx}"));
    let kind = raw
        .get("obstruction_type")
        .or_else(|| raw.get("kind"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{primitive}_obstruction"));
    let severity = match raw.get("severity").and_then(Value::as_str) {
        Some("critical") => Severity::Critical,
        Some("medium") => Severity::Medium,
        Some("low") => Severity::Low,
        _ => Severity::High,
    };
    let summary = raw
        .get("explanation")
        .and_then(|e| e.get("summary"))
        .or_else(|| raw.get("reason"))
        .or_else(|| raw.get("summary"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{kind} ({id})"));
    AiAgentWitness {
        id,
        kind,
        severity,
        summary,
        payload: raw.clone(),
    }
}

fn map_candidate(primitive: &str, idx: usize, raw: &Value) -> AiAgentCandidate {
    let id = raw
        .get("id")
        .or_else(|| raw.get("action_id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{primitive}:candidate:{idx}"));
    let kind = if raw.get("relax_clause_ids").is_some() {
        "mcs_repair".to_owned()
    } else if raw.get("cochange_count").is_some() {
        "cochange_coupling".to_owned()
    } else {
        format!("{primitive}_candidate")
    };
    let summary = raw
        .get("summary")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("unreviewed {kind} ({id})"));
    AiAgentCandidate {
        id,
        kind,
        review_status: ReviewStatus::Unreviewed,
        summary,
        payload: raw.clone(),
    }
}

fn map_voi_questions(result: &Value) -> Vec<AiAgentQuestion> {
    let Some(recommended) = result
        .get("recommended_action_ids")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let Some(scores) = result
        .get("aggregate_action_scores")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for rec in recommended {
        let Some(rec_id) = rec.as_str() else {
            continue;
        };
        let Some(score) = scores
            .iter()
            .find(|s| s.get("action_id").and_then(Value::as_str) == Some(rec_id))
        else {
            continue;
        };
        let net_value = score
            .get("net_value")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let targets: Vec<String> = score
            .get("claim_ids")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        out.push(AiAgentQuestion {
            action_id: rec_id.to_owned(),
            net_value,
            target_claim_ids: targets.clone(),
            summary: format!(
                "Ask {rec_id} (net_value={net_value:.4}) covering {} claim(s)",
                targets.len()
            ),
        });
    }
    out
}
