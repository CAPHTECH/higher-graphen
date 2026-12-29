//! CLI handler for `highergraphen session <subcommand>` (#34).

use super::{parse_input, primitive_error, read_input_text, serialize_value, to_json_value};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_reasoning::deontic::RevisionOperation;
use higher_graphen_runtime::{CompletionReviewDecision, SessionItemKind, SessionManager};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssertRequest {
    id: Id,
    kind: SessionItemKind,
    payload: Value,
    #[serde(default = "default_provenance")]
    provenance: String,
}

fn default_provenance() -> String {
    "cli".to_owned()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyRequest {
    #[serde(default)]
    active_conditions: BTreeSet<Id>,
    #[serde(default)]
    supersedes_lower_versions: bool,
    #[serde(default = "default_true")]
    supersedes_lower_entrenchment: bool,
}

impl Default for VerifyRequest {
    fn default() -> Self {
        Self {
            active_conditions: BTreeSet::new(),
            supersedes_lower_versions: false,
            supersedes_lower_entrenchment: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviseRequest {
    operation: RevisionOperation,
    #[serde(default = "default_true")]
    supersedes_lower_versions: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum SessionOp {
    Create {
        #[serde(default)]
        note: String,
    },
    Assert {
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        expected_seq: Option<i64>,
        request: AssertRequest,
    },
    Branch {
        from: String,
        to: String,
        #[serde(default)]
        switch_active: bool,
    },
    Verify {
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        request: VerifyRequest,
    },
    AskVoi {
        #[serde(default)]
        branch: Option<String>,
        #[serde(default = "default_one")]
        cost_normalizer: f64,
    },
    Revise {
        #[serde(default)]
        branch: Option<String>,
        request: ReviseRequest,
    },
    Review {
        #[serde(default)]
        branch: Option<String>,
        item_id: Id,
        decision: CompletionReviewDecision,
        reviewer_id: String,
        reason: String,
    },
    Diff {
        from: String,
        to: String,
    },
    Rollback {
        #[serde(default)]
        branch: Option<String>,
        seq: i64,
    },
    Export {
        #[serde(default)]
        branch: Option<String>,
    },
    ResolutionHistory {
        space_id: Id,
        #[serde(default)]
        resolution_key: Option<String>,
    },
    EvidenceHistory {
        space_id: Id,
        #[serde(default)]
        evidence_id: Option<String>,
    },
}

fn default_one() -> f64 {
    1.0
}

pub(crate) fn run_session(
    db: &Path,
    session_id: &str,
    input: Option<&Path>,
) -> Result<String, CliError> {
    let raw = read_input_text("session", input)?;
    run_session_raw(db, session_id, &raw)
}

pub(crate) fn run_session_raw(db: &Path, session_id: &str, raw: &str) -> Result<String, CliError> {
    let op: SessionOp = parse_input("session", raw)?;
    let mgr = SessionManager::open(db).map_err(|e| session_err(e.to_string()))?;
    let val = execute_session_op(&mgr, session_id, op)?;
    serialize_value(&val, "session")
}

fn execute_session_op(
    mgr: &SessionManager,
    session_id: &str,
    op: SessionOp,
) -> Result<Value, CliError> {
    match op {
        SessionOp::Create { .. }
        | SessionOp::Assert { .. }
        | SessionOp::Branch { .. }
        | SessionOp::Revise { .. }
        | SessionOp::Review { .. }
        | SessionOp::Rollback { .. } => exec_write_op(mgr, session_id, op),
        SessionOp::Verify { .. }
        | SessionOp::AskVoi { .. }
        | SessionOp::Diff { .. }
        | SessionOp::Export { .. }
        | SessionOp::ResolutionHistory { .. }
        | SessionOp::EvidenceHistory { .. } => exec_query_op(mgr, session_id, op),
    }
}

fn exec_write_op(mgr: &SessionManager, session_id: &str, op: SessionOp) -> Result<Value, CliError> {
    match op {
        SessionOp::Create { note } => {
            let seq = mgr
                .create(session_id, &note)
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "session_id": session_id, "branch": "main", "seq": seq }))
        }
        SessionOp::Assert {
            branch,
            expected_seq,
            request,
        } => exec_assert_op(mgr, session_id, branch, expected_seq, request),
        SessionOp::Branch {
            from,
            to,
            switch_active,
        } => {
            let seq = mgr
                .branch(session_id, &from, &to, switch_active)
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "session_id": session_id, "from": from, "to": to, "seq": seq }))
        }
        SessionOp::Revise { branch, request } => {
            let (seq, report) = mgr
                .revise(
                    session_id,
                    branch.as_deref(),
                    &request.operation,
                    request.supersedes_lower_versions,
                )
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "session_id": session_id, "seq": seq, "report": report }))
        }
        SessionOp::Review {
            branch,
            item_id,
            decision,
            reviewer_id,
            reason,
        } => {
            let seq = mgr
                .review_item(
                    session_id,
                    branch.as_deref(),
                    &item_id,
                    decision,
                    &reviewer_id,
                    &reason,
                )
                .map_err(|e| session_err(e.to_string()))?;
            Ok(
                json!({ "session_id": session_id, "item_id": item_id, "decision": decision, "seq": seq }),
            )
        }
        SessionOp::Rollback { branch, seq } => {
            let new_seq = mgr
                .rollback(session_id, branch.as_deref(), seq)
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "session_id": session_id, "rolled_back_to": seq, "seq": new_seq }))
        }
        _ => unreachable!("write op only"),
    }
}

fn exec_assert_op(
    mgr: &SessionManager,
    session_id: &str,
    branch: Option<String>,
    expected_seq: Option<i64>,
    request: AssertRequest,
) -> Result<Value, CliError> {
    let seq = match expected_seq {
        Some(exp) => mgr.assert_item_cas(
            session_id,
            branch.as_deref(),
            exp,
            request.id.clone(),
            request.kind,
            request.payload,
            &request.provenance,
        ),
        None => mgr.assert_item(
            session_id,
            branch.as_deref(),
            request.id.clone(),
            request.kind,
            request.payload,
            &request.provenance,
        ),
    }
    .map_err(|e| session_err(e.to_string()))?;
    Ok(
        json!({ "session_id": session_id, "item_id": request.id, "review_status": "unreviewed", "seq": seq }),
    )
}

fn exec_query_op(mgr: &SessionManager, session_id: &str, op: SessionOp) -> Result<Value, CliError> {
    match op {
        SessionOp::Verify { branch, request } => {
            let report = mgr
                .verify_with_policy(
                    session_id,
                    branch.as_deref(),
                    request.active_conditions,
                    request.supersedes_lower_versions,
                    request.supersedes_lower_entrenchment,
                )
                .map_err(|e| session_err(e.to_string()))?;
            to_json_value("session", &report)
        }
        SessionOp::AskVoi {
            branch,
            cost_normalizer,
        } => {
            let report = mgr
                .ask_voi(session_id, branch.as_deref(), cost_normalizer)
                .map_err(|e| session_err(e.to_string()))?;
            to_json_value("session", &report)
        }
        SessionOp::Diff { from, to } => {
            let report = mgr
                .diff(session_id, &from, &to)
                .map_err(|e| session_err(e.to_string()))?;
            to_json_value("session", &report)
        }
        SessionOp::Export { branch } => {
            let report = mgr
                .export(session_id, branch.as_deref())
                .map_err(|e| session_err(e.to_string()))?;
            to_json_value("session", &report)
        }
        SessionOp::ResolutionHistory {
            space_id,
            resolution_key,
        } => {
            let entries = mgr
                .resolution_history(&space_id, resolution_key.as_deref())
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "space_id": space_id, "entries": entries }))
        }
        SessionOp::EvidenceHistory {
            space_id,
            evidence_id,
        } => {
            let entries = mgr
                .evidence_history(&space_id, evidence_id.as_deref())
                .map_err(|e| session_err(e.to_string()))?;
            Ok(json!({ "space_id": space_id, "entries": entries }))
        }
        _ => unreachable!("query op only"),
    }
}

fn session_err(message: impl Into<String>) -> CliError {
    primitive_error(
        "session",
        "session_error",
        message,
        None,
        "verify --db <path>, --session <id>, and JSON op payload (create, assert [expected_seq], branch, verify, ask_voi, revise, review, diff, rollback, export, resolution_history, evidence_history)",
    )
}
