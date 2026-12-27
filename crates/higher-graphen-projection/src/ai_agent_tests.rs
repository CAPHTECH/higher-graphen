use super::*;

fn witness(id: &str, severity: Severity) -> AiAgentWitness {
    AiAgentWitness {
        id: id.to_owned(),
        kind: "conflict".to_owned(),
        severity,
        summary: format!("witness {id}"),
        payload: json!({ "detail": id }),
    }
}

fn candidate(id: &str, review_status: ReviewStatus) -> AiAgentCandidate {
    AiAgentCandidate {
        id: id.to_owned(),
        kind: "mcs_repair".to_owned(),
        review_status,
        summary: format!("candidate {id}"),
        payload: json!({ "relax": [id] }),
    }
}

fn question(action_id: &str, net_value: f64) -> AiAgentQuestion {
    AiAgentQuestion {
        action_id: action_id.to_owned(),
        net_value,
        target_claim_ids: vec!["c1".to_owned()],
        summary: format!("ask {action_id}"),
    }
}

fn sample_input() -> AiAgentActionInput {
    AiAgentActionInput {
        primitive: "sat".to_owned(),
        mode: "analyze".to_owned(),
        status: AiAgentActionStatus::Obstructed,
        proof_determinism: "exact".to_owned(),
        summary: "UNSAT with 2 MCS candidates".to_owned(),
        witnesses: vec![
            witness("w_low", Severity::Low),
            witness("w_crit", Severity::Critical),
            witness("w_high", Severity::High),
        ],
        unreviewed_candidates: vec![
            candidate("c2", ReviewStatus::Unreviewed),
            candidate("c1", ReviewStatus::Unreviewed),
        ],
        next_questions: vec![question("q_low", 0.2), question("q_top", 1.5)],
        upstream_omitted_fields: vec!["result.claim_reports".to_owned()],
    }
}

#[test]
fn prioritizes_critical_witnesses_and_conserves_counts() {
    let input = sample_input();
    let budget = AiAgentBudget {
        max_tokens: None,
        max_items: Some(2),
    };
    let proj = project_ai_agent_actions(&input, &budget).expect("project");

    assert_eq!(proj.schema, AI_AGENT_PROJECTION_SCHEMA);
    assert_eq!(proj.audience, ProjectionAudience::AiAgent);
    assert_eq!(proj.candidate_review_status, "unreviewed");
    assert_eq!(proj.minimal_witnesses.len(), 2);
    assert_eq!(proj.minimal_witnesses[0].id, "w_crit");
    assert_eq!(proj.minimal_witnesses[1].id, "w_high");
    assert!(proj.unreviewed_candidates.is_empty());
    assert!(proj.next_questions.is_empty());

    let loss = &proj.information_loss;
    assert!(loss.budget_enforced);
    assert_eq!(loss.omitted_witness_count, 1);
    assert_eq!(loss.omitted_candidate_count, 2);
    assert_eq!(loss.omitted_question_count, 2);
    assert_eq!(loss.omitted_fields, vec!["result.claim_reports"]);
    assert_eq!(
        proj.minimal_witnesses.len() + loss.omitted_witness_count,
        input.witnesses.len()
    );
    assert_eq!(
        proj.unreviewed_candidates.len() + loss.omitted_candidate_count,
        input.unreviewed_candidates.len()
    );
    assert_eq!(
        proj.next_questions.len() + loss.omitted_question_count,
        input.next_questions.len()
    );
}

#[test]
fn token_budget_truncates_and_records_loss() {
    let input = sample_input();
    let full = project_ai_agent_actions(&input, &AiAgentBudget::default()).expect("full");
    let tight_cap = full
        .information_loss
        .estimated_tokens_used
        .saturating_sub(80);
    let bounded = project_ai_agent_actions(
        &input,
        &AiAgentBudget {
            max_tokens: Some(tight_cap),
            max_items: None,
        },
    )
    .expect("bounded");

    assert!(bounded.information_loss.budget_enforced);
    let dropped = bounded.information_loss.omitted_witness_count
        + bounded.information_loss.omitted_candidate_count
        + bounded.information_loss.omitted_question_count;
    assert!(dropped > 0);
}

#[test]
fn output_is_order_invariant_across_shuffled_inputs() {
    let a = sample_input();
    let mut b = sample_input();
    b.witnesses.reverse();
    b.unreviewed_candidates.reverse();
    b.next_questions.reverse();

    let pa =
        serde_json::to_string(&project_ai_agent_actions(&a, &AiAgentBudget::default()).expect("a"))
            .expect("json a");
    let pb =
        serde_json::to_string(&project_ai_agent_actions(&b, &AiAgentBudget::default()).expect("b"))
            .expect("json b");
    assert_eq!(pa, pb);
}

#[test]
fn rejects_accepted_candidate_and_non_finite_net_value() {
    let mut bad_cand = sample_input();
    bad_cand
        .unreviewed_candidates
        .push(candidate("c_bad", ReviewStatus::Accepted));
    assert!(project_ai_agent_actions(&bad_cand, &AiAgentBudget::default()).is_err());

    let mut bad_q = sample_input();
    bad_q.next_questions.push(question("q_nan", f64::NAN));
    assert!(project_ai_agent_actions(&bad_q, &AiAgentBudget::default()).is_err());
}
