//! Mathematical engines connecting SkillMap Tutor to HigherGraphen primitives.

use crate::model::{AnswerRecord, Curriculum, LearnerProfile, Lesson, Question};
use higher_graphen_core::{Confidence, Id};
use higher_graphen_evidence::confidence::EvidenceLikelihood;
use higher_graphen_reasoning::optimization::{
    solve_submodular_knapsack, SubmodularCandidate, SubmodularProblem,
};
use higher_graphen_reasoning::uncertainty::{
    score_multi_claim_information_gain, InformationGainOptions, ObservationAction,
    UncertaintyMeasure, UncertaintyState,
};
use higher_graphen_structure::space::fca::{compute_concept_lattice, FormalContext};
use higher_graphen_structure::space::tropical::{
    solve_dag_critical_path, DirectedWeightedGraph, WeightedDirectedEdge,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const MIN_MASTERY: f64 = 0.05;
const MAX_MASTERY: f64 = 0.95;
const SETTLED_HIGH: f64 = 0.85;
const SETTLED_LOW: f64 = 0.15;
const DEFAULT_MAX_CONCEPTS: usize = 256;

/// Summary of Formal Concept Analysis over `(skill, transitive_prerequisites)`.
#[derive(Clone, Debug, Serialize)]
pub struct FcaSummary {
    /// Total concepts in the prerequisite lattice.
    pub concept_count: usize,
    /// Number of Hasse diagram covering edges.
    pub hasse_edge_count: usize,
    /// Whether concept enumeration hit the safety cap.
    pub truncated: bool,
    /// Skills sharing identical non-empty prerequisite signatures.
    pub equivalent_skill_groups: Vec<Vec<String>>,
    /// Prerequisites that always appear together across the exact same skills.
    pub bundled_prerequisite_groups: Vec<Vec<String>>,
}

/// Computes the FCA concept lattice on the curriculum's transitive prerequisite relation.
pub fn analyze_curriculum_fca(curriculum: &Curriculum) -> Result<FcaSummary, String> {
    let mut incidences = BTreeMap::new();
    for skill in &curriculum.skills {
        let mut closure = curriculum.ancestor_closure(&skill.id);
        closure.remove(&skill.id);
        let obj = Id::new(skill.id.clone()).map_err(|e| e.to_string())?;
        let attrs: BTreeSet<Id> = closure
            .into_iter()
            .map(Id::new)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        incidences.insert(obj, attrs);
    }
    let ctx = FormalContext::new(incidences);
    let report = compute_concept_lattice(&ctx, DEFAULT_MAX_CONCEPTS).map_err(|e| e.to_string())?;
    let equivalent_skill_groups = report
        .object_equivalence_groups
        .into_iter()
        .map(|g| g.members.into_iter().map(|id| id.to_string()).collect())
        .collect();
    let bundled_prerequisite_groups = report
        .attribute_equivalence_groups
        .into_iter()
        .map(|g| g.members.into_iter().map(|id| id.to_string()).collect())
        .collect();
    Ok(FcaSummary {
        concept_count: report.concepts.len(),
        hasse_edge_count: report.hasse_edges.len(),
        truncated: report.truncated,
        equivalent_skill_groups,
        bundled_prerequisite_groups,
    })
}

/// One scored candidate question produced by multi-claim VOI.
#[derive(Clone, Debug, Serialize)]
pub struct ScoredQuestion {
    /// Question identifier.
    pub question_id: String,
    /// Unsettled skills targeted by this question within the goal cone.
    pub target_skills: Vec<String>,
    /// Total expected binary-entropy reduction across target skills.
    pub expected_info_gain: f64,
    /// Normalized time cost (`est_seconds / cost_normalizer`).
    pub normalized_cost: f64,
    /// Net value (`expected_info_gain - normalized_cost`).
    pub net_value: f64,
}

/// Recommendation returned by [`recommend_next_question`].
#[derive(Clone, Debug, Serialize)]
pub struct QuestionRecommendation {
    /// Best question to ask next.
    pub chosen: ScoredQuestion,
    /// Next runner-ups for transparency.
    pub runner_ups: Vec<ScoredQuestion>,
}

/// Picks the highest value-of-information unanswered question for `goal`.
pub fn recommend_next_question(
    curriculum: &Curriculum,
    profile: &LearnerProfile,
    goal: Option<&str>,
    asked: &BTreeSet<String>,
) -> Result<Option<QuestionRecommendation>, String> {
    let scope: BTreeSet<String> = match goal {
        Some(g) => {
            if curriculum.skill(g).is_none() {
                return Err(format!("unknown goal skill: {g}"));
            }
            curriculum.ancestor_closure(g)
        }
        None => curriculum.skills.iter().map(|s| s.id.clone()).collect(),
    };

    let mut states = Vec::new();
    let mut unsettled = BTreeSet::new();
    for skill_id in &scope {
        let p = profile.mastery_of(skill_id).clamp(MIN_MASTERY, MAX_MASTERY);
        let conf = Confidence::new(p).map_err(|e| e.to_string())?;
        let claim_id = Id::new(skill_id.clone()).map_err(|e| e.to_string())?;
        states.push(UncertaintyState::new(
            claim_id,
            conf,
            conf,
            UncertaintyMeasure::BinaryEntropy,
        ));
        if p > SETTLED_LOW && p < SETTLED_HIGH {
            unsettled.insert(skill_id.clone());
        }
    }

    if unsettled.is_empty() {
        return Ok(None);
    }

    let mut actions = Vec::new();
    for q in &curriculum.questions {
        if asked.contains(&q.id) {
            continue;
        }
        let targets: Vec<String> = q
            .skills
            .iter()
            .filter(|sid| unsettled.contains(*sid))
            .cloned()
            .collect();
        if targets.is_empty() {
            continue;
        }
        let target_ids: Vec<Id> = targets
            .iter()
            .map(|sid| Id::new(sid.clone()))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;

        // Exact Bayesian expected posterior entropy under the Noisy-AND likelihood model.
        let a = q.p_correct_if_mastered;
        let g = q.p_correct_if_unmastered;
        let mut exp_h_sum = 0.0;
        for sid in &targets {
            let p = profile.mastery_of(sid).clamp(MIN_MASTERY, MAX_MASTERY);
            let other_prod: f64 = q
                .skills
                .iter()
                .filter(|other| other.as_str() != sid.as_str())
                .map(|other| profile.mastery_of(other).clamp(MIN_MASTERY, MAX_MASTERY))
                .product();
            let p_c1 = other_prod * a + (1.0 - other_prod) * g;
            let p_c0 = g;
            let p_c = (p * p_c1 + (1.0 - p) * p_c0).clamp(1.0e-6, 1.0 - 1.0e-6);
            let p_w = 1.0 - p_c;
            let post_c = (p * p_c1 / p_c).clamp(MIN_MASTERY, MAX_MASTERY);
            let post_w = (p * (1.0 - p_c1) / p_w).clamp(MIN_MASTERY, MAX_MASTERY);
            exp_h_sum += p_c * binary_entropy(post_c) + p_w * binary_entropy(post_w);
        }
        let avg_exp_h = exp_h_sum / (targets.len() as f64);
        let expected_post =
            Confidence::new(invert_binary_entropy(avg_exp_h)).map_err(|e| e.to_string())?;

        let action_id = Id::new(q.id.clone()).map_err(|e| e.to_string())?;
        let action = ObservationAction::new(
            action_id,
            target_ids,
            "diagnostic_mcq",
            f64::from(q.est_seconds),
        )
        .map_err(|e| e.to_string())?
        .with_expected_posterior_confidence(expected_post);
        actions.push(action);
    }

    if actions.is_empty() {
        return Ok(None);
    }

    // Cost normalizer penalizes slow questions and enables auto-stop when net VOI <= 0.
    let options = InformationGainOptions::new()
        .with_cost_normalizer(450.0)
        .map_err(|e| e.to_string())?;
    let report = score_multi_claim_information_gain(&states, &actions, &options)
        .map_err(|e| e.to_string())?;

    let mut ranked: Vec<ScoredQuestion> = report
        .aggregate_action_scores
        .into_iter()
        .filter(|s| s.net_value > 0.0)
        .map(|s| ScoredQuestion {
            question_id: s.action_id.to_string(),
            target_skills: s.claim_ids.into_iter().map(|id| id.to_string()).collect(),
            expected_info_gain: s.total_expected_information_gain,
            normalized_cost: s.normalized_observation_cost,
            net_value: s.net_value,
        })
        .collect();

    if ranked.is_empty() {
        return Ok(None);
    }
    let chosen = ranked.remove(0);
    ranked.truncate(3);
    Ok(Some(QuestionRecommendation {
        chosen,
        runner_ups: ranked,
    }))
}

/// One skill belief delta produced by answering a question.
#[derive(Clone, Debug, Serialize)]
pub struct SkillDelta {
    /// Updated skill ID.
    pub skill_id: String,
    /// Mastery probability before the update.
    pub before: f64,
    /// Mastery probability after the update.
    pub after: f64,
    /// Whether this was a gentle prerequisite propagation (`true`) or direct evidence.
    pub propagated: bool,
}

/// Result of recording a learner's answer.
#[derive(Clone, Debug, Serialize)]
pub struct AnswerUpdate {
    /// Question answered.
    pub question_id: String,
    /// Whether the answer was correct.
    pub correct: bool,
    /// Bayes log-likelihood ratio applied to direct skills.
    pub log_likelihood_ratio: f64,
    /// Per-skill before/after belief deltas.
    pub deltas: Vec<SkillDelta>,
}

fn binary_entropy(p: f64) -> f64 {
    if p <= 0.0 || p >= 1.0 {
        return 0.0;
    }
    -(p * p.log2() + (1.0 - p) * (1.0 - p).log2())
}

fn invert_binary_entropy(target_h: f64) -> f64 {
    if target_h <= 0.0 {
        return 0.999_999;
    }
    if target_h >= 1.0 {
        return 0.5;
    }
    let mut lo = 0.5;
    let mut hi = 0.999_999;
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if binary_entropy(mid) > target_h {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn noisy_and_likelihoods(
    q: &Question,
    other_mastery_product: f64,
    correct: bool,
) -> Result<EvidenceLikelihood, String> {
    let a = q.p_correct_if_mastered;
    let g = q.p_correct_if_unmastered;
    let m = other_mastery_product.clamp(0.0, 1.0);
    let (raw_given_claim, raw_given_not_claim) = if correct {
        (m * a + (1.0 - m) * g, g)
    } else {
        (m * (1.0 - a) + (1.0 - m) * (1.0 - g), 1.0 - g)
    };
    let given_claim = raw_given_claim.clamp(1.0e-6, 1.0 - 1.0e-6);
    let given_not_claim = raw_given_not_claim.clamp(1.0e-6, 1.0 - 1.0e-6);
    EvidenceLikelihood::new(
        Confidence::new(given_claim).map_err(|e| e.to_string())?,
        Confidence::new(given_not_claim).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn bayes_update(prior: f64, likelihood_ratio: f64) -> f64 {
    let clamped = prior.clamp(MIN_MASTERY, MAX_MASTERY);
    let odds = clamped / (1.0 - clamped);
    let new_odds = odds * likelihood_ratio;
    (new_odds / (1.0 + new_odds)).clamp(MIN_MASTERY, MAX_MASTERY)
}

/// Applies a Noisy-AND Bayesian mastery update using `higher_graphen_evidence::confidence::EvidenceLikelihood`.
pub fn record_answer(
    curriculum: &Curriculum,
    profile: &mut LearnerProfile,
    question_id: &str,
    correct: bool,
) -> Result<AnswerUpdate, String> {
    let q = curriculum
        .question(question_id)
        .ok_or_else(|| format!("unknown question id: {question_id}"))?;

    // Snapshot priors before mutating so co-tested skills are evaluated symmetrically.
    let direct: BTreeSet<String> = q.skills.iter().cloned().collect();
    let priors: BTreeMap<String, f64> = direct
        .iter()
        .map(|sid| {
            (
                sid.clone(),
                profile.mastery_of(sid).clamp(MIN_MASTERY, MAX_MASTERY),
            )
        })
        .collect();

    let mut deltas = Vec::new();
    let mut direct_llrs = Vec::new();
    for sid in &direct {
        let before = priors[sid];
        let other_prod: f64 = direct
            .iter()
            .filter(|other| other.as_str() != sid.as_str())
            .map(|other| priors[other])
            .product();
        let likelihood = noisy_and_likelihoods(q, other_prod, correct)?;
        let lr = likelihood.likelihood_ratio();
        let llr = likelihood.log_likelihood_ratio();
        let after = bayes_update(before, lr);
        profile.mastery.insert(sid.clone(), after);
        deltas.push(SkillDelta {
            skill_id: sid.clone(),
            before,
            after,
            propagated: false,
        });
        direct_llrs.push((sid.clone(), llr));
    }

    // Gentle propagation along prerequisite edges (accumulated damped log-odds per skill).
    let mut propagated_llrs = BTreeMap::<String, f64>::new();
    for (sid, llr) in &direct_llrs {
        if let Some(skill) = curriculum.skill(sid) {
            if correct {
                // Getting an advanced question right gently raises confidence in its prerequisites.
                for pre in &skill.prerequisites {
                    if !direct.contains(pre) {
                        *propagated_llrs.entry(pre.clone()).or_insert(0.0) += 0.25 * llr;
                    }
                }
            }
        }
        if !correct {
            // Missing a skill gently lowers confidence in skills that directly depend on it.
            for other in &curriculum.skills {
                if other.prerequisites.contains(sid) && !direct.contains(&other.id) {
                    *propagated_llrs.entry(other.id.clone()).or_insert(0.0) += 0.25 * llr;
                }
            }
        }
    }
    for (sid, acc_llr) in propagated_llrs {
        let before = profile.mastery_of(&sid);
        let after = bayes_update(before, acc_llr.exp());
        profile.mastery.insert(sid.clone(), after);
        deltas.push(SkillDelta {
            skill_id: sid,
            before,
            after,
            propagated: true,
        });
    }

    let mean_llr = if direct_llrs.is_empty() {
        0.0
    } else {
        direct_llrs.iter().map(|(_, llr)| *llr).sum::<f64>() / (direct_llrs.len() as f64)
    };

    profile.history.push(AnswerRecord {
        question_id: question_id.to_owned(),
        correct,
    });

    Ok(AnswerUpdate {
        question_id: question_id.to_owned(),
        correct,
        log_likelihood_ratio: mean_llr,
        deltas,
    })
}

/// One skill row in a Tropical DAG learning plan.
#[derive(Clone, Debug, Serialize)]
pub struct PlanStep {
    /// Skill identifier.
    pub skill_id: String,
    /// Human-readable title.
    pub title: String,
    /// Current mastery estimate.
    pub mastery: f64,
    /// Remaining study minutes after discounting current mastery.
    pub remaining_minutes: i64,
    /// Earliest start minute along the prerequisite schedule.
    pub earliest_start: i64,
    /// Earliest completion minute.
    pub earliest_finish: i64,
    /// Slack (total float) in minutes before the goal slips.
    pub total_float: i64,
    /// True when this skill lies on a critical path.
    pub is_critical: bool,
    /// True when every critical path to the goal passes through this skill.
    pub is_sole_bottleneck: bool,
}

/// Learning schedule produced by [`compute_learning_plan`].
#[derive(Clone, Debug, Serialize)]
pub struct LearningPlan {
    /// Goal skill identifier.
    pub goal: String,
    /// Mastery threshold above which remaining study time becomes `0`.
    pub mastery_threshold: f64,
    /// Minimum total minutes along the critical path to `goal`.
    pub makespan_minutes: i64,
    /// Ordered skills on the critical path (with positive remaining minutes).
    pub critical_skills: Vec<String>,
    /// Sole-bottleneck skills whose improvement strictly reduces makespan.
    pub sole_bottlenecks: Vec<String>,
    /// Full schedule sorted by earliest finish then skill ID.
    pub steps: Vec<PlanStep>,
}

/// Computes remaining minutes for a skill given current mastery and threshold.
fn remaining_minutes(base_minutes: u32, mastery: f64, threshold: f64) -> i64 {
    if mastery >= threshold {
        return 0;
    }
    let gap = ((threshold - mastery) / threshold).clamp(0.0, 1.0);
    let est = (f64::from(base_minutes) * gap).ceil() as i64;
    est.max(1)
}

/// Solves critical path, slack, and exact bottleneck sensitivity via Tropical max-plus DAG scheduling.
pub fn compute_learning_plan(
    curriculum: &Curriculum,
    profile: &LearnerProfile,
    goal: &str,
    mastery_threshold: f64,
) -> Result<LearningPlan, String> {
    if curriculum.skill(goal).is_none() {
        return Err(format!("unknown goal skill: {goal}"));
    }
    let cone = curriculum.ancestor_closure(goal);

    let mut node_ids = Vec::new();
    let mut edges = Vec::new();
    let start_id = Id::new("src:start").map_err(|e| e.to_string())?;
    node_ids.push(start_id.clone());

    let mut skill_edge_ids = BTreeMap::new();
    let mut remaining_map = BTreeMap::new();

    for sid in &cone {
        let skill = curriculum
            .skill(sid)
            .ok_or_else(|| format!("missing skill: {sid}"))?;
        let in_node = Id::new(format!("in:{sid}")).map_err(|e| e.to_string())?;
        let out_node = Id::new(format!("out:{sid}")).map_err(|e| e.to_string())?;
        node_ids.push(in_node.clone());
        node_ids.push(out_node.clone());

        let rem = remaining_minutes(
            skill.study_minutes,
            profile.mastery_of(sid),
            mastery_threshold,
        );
        remaining_map.insert(sid.clone(), rem);
        let eid = Id::new(format!("skill:{sid}")).map_err(|e| e.to_string())?;
        edges.push(WeightedDirectedEdge::new(
            eid.clone(),
            in_node.clone(),
            out_node,
            rem,
        ));
        skill_edge_ids.insert(sid.clone(), eid);

        let prereqs_in_cone: Vec<&String> = skill
            .prerequisites
            .iter()
            .filter(|p| cone.contains(*p))
            .collect();
        if prereqs_in_cone.is_empty() {
            let e_src = Id::new(format!("start:{sid}")).map_err(|e| e.to_string())?;
            edges.push(WeightedDirectedEdge::new(
                e_src,
                start_id.clone(),
                in_node.clone(),
                0,
            ));
        } else {
            for pre in prereqs_in_cone {
                let pre_out = Id::new(format!("out:{pre}")).map_err(|e| e.to_string())?;
                let e_dep = Id::new(format!("dep:{pre}->{sid}")).map_err(|e| e.to_string())?;
                edges.push(WeightedDirectedEdge::new(
                    e_dep,
                    pre_out,
                    in_node.clone(),
                    0,
                ));
            }
        }
    }

    let graph = DirectedWeightedGraph::new(node_ids, edges);
    let report = solve_dag_critical_path(&graph).map_err(|e| e.to_string())?;

    let mut steps = Vec::new();
    let mut critical_skills = Vec::new();
    let mut sole_bottlenecks = Vec::new();

    for sid in &cone {
        let skill = curriculum
            .skill(sid)
            .ok_or_else(|| format!("missing skill: {sid}"))?;
        let eid = &skill_edge_ids[sid];
        let sched = report
            .edge_schedules
            .get(eid)
            .ok_or_else(|| format!("missing schedule for {eid}"))?;
        let sens = report
            .sensitivity
            .get(eid)
            .ok_or_else(|| format!("missing sensitivity for {eid}"))?;
        let rem = remaining_map[sid];
        let is_sole = sens.is_sole_bottleneck && rem > 0;
        if sched.is_critical && rem > 0 {
            critical_skills.push(sid.clone());
        }
        if is_sole {
            sole_bottlenecks.push(sid.clone());
        }
        steps.push(PlanStep {
            skill_id: sid.clone(),
            title: skill.title.clone(),
            mastery: profile.mastery_of(sid),
            remaining_minutes: rem,
            earliest_start: sched.earliest_start,
            earliest_finish: sched.earliest_finish,
            total_float: sched.total_float,
            is_critical: sched.is_critical,
            is_sole_bottleneck: is_sole,
        });
    }

    steps.sort_by(|a, b| {
        a.earliest_finish
            .cmp(&b.earliest_finish)
            .then_with(|| a.skill_id.cmp(&b.skill_id))
    });
    critical_skills.sort_by(|a, b| {
        let ea = steps
            .iter()
            .find(|s| &s.skill_id == a)
            .map(|s| s.earliest_start);
        let eb = steps
            .iter()
            .find(|s| &s.skill_id == b)
            .map(|s| s.earliest_start);
        ea.cmp(&eb).then_with(|| a.cmp(b))
    });

    Ok(LearningPlan {
        goal: goal.to_owned(),
        mastery_threshold,
        makespan_minutes: report.makespan,
        critical_skills,
        sole_bottlenecks,
        steps,
    })
}

/// One selected lesson in a Submodular review plan.
#[derive(Clone, Debug, Serialize)]
pub struct SelectedLesson {
    /// Lesson identifier.
    pub lesson_id: String,
    /// Lesson title.
    pub title: String,
    /// Time cost in minutes.
    pub minutes: u32,
    /// Marginal weighted gap closed when added at this greedy step.
    pub marginal_gain: f64,
    /// Key summary.
    pub summary: String,
    /// Skills covered by this lesson.
    pub covers: BTreeMap<String, f64>,
}

/// Budgeted review plan produced by [`compute_review_plan`].
#[derive(Clone, Debug, Serialize)]
pub struct ReviewPlan {
    /// Time budget in minutes.
    pub budget_minutes: u32,
    /// Total minutes consumed by selected lessons.
    pub total_minutes: u32,
    /// Total weighted mastery gap closed.
    pub total_gain: f64,
    /// Proven approximation factor from HigherGraphen's submodular solver.
    pub approximation_guarantee: f64,
    /// Selected lessons in greedy order.
    pub selected: Vec<SelectedLesson>,
    /// Target skills left uncovered (`0.0` coverage).
    pub uncovered_skills: Vec<String>,
    /// Diagnostics from the solver.
    pub obstructions: Vec<String>,
}

/// Selects an overlapping set of review lessons maximizing weighted gap closed under `budget_minutes`.
pub fn compute_review_plan(
    curriculum: &Curriculum,
    profile: &LearnerProfile,
    goal: Option<&str>,
    budget_minutes: u32,
) -> Result<ReviewPlan, String> {
    let scope: BTreeSet<String> = match goal {
        Some(g) => {
            if curriculum.skill(g).is_none() {
                return Err(format!("unknown goal skill: {g}"));
            }
            curriculum.ancestor_closure(g)
        }
        None => curriculum.skills.iter().map(|s| s.id.clone()).collect(),
    };
    let dep_counts = curriculum.dependent_counts();

    let mut lesson_map: BTreeMap<String, &Lesson> = BTreeMap::new();
    let mut candidates = Vec::new();
    for lesson in &curriculum.lessons {
        lesson_map.insert(lesson.id.clone(), lesson);
        let mut covers = BTreeMap::new();
        for (sid, &strength) in &lesson.covers {
            if !scope.contains(sid) {
                continue;
            }
            let gap = (1.0 - profile.mastery_of(sid)).clamp(0.0, 1.0);
            let leverage = 1.0 + 0.25 * (dep_counts.get(sid).copied().unwrap_or(0) as f64);
            let weighted = strength * gap * leverage;
            if weighted > 0.0 {
                let id = Id::new(sid.clone()).map_err(|e| e.to_string())?;
                covers.insert(id, weighted);
            }
        }
        if covers.is_empty() {
            continue;
        }
        candidates.push(SubmodularCandidate {
            id: Id::new(lesson.id.clone()).map_err(|e| e.to_string())?,
            covers,
            cost: f64::from(lesson.minutes),
            group: lesson.group.clone(),
        });
    }

    let problem = SubmodularProblem {
        candidates,
        budget: f64::from(budget_minutes),
        max_items: None,
        group_caps: BTreeMap::new(),
    };
    let report = solve_submodular_knapsack(&problem).map_err(|e| e.to_string())?;

    let mut selected = Vec::new();
    let mut total_minutes = 0u32;
    for (idx, id) in report.selected_ids.iter().enumerate() {
        let lid = id.to_string();
        if let Some(lesson) = lesson_map.get(&lid) {
            total_minutes += lesson.minutes;
            selected.push(SelectedLesson {
                lesson_id: lesson.id.clone(),
                title: lesson.title.clone(),
                minutes: lesson.minutes,
                marginal_gain: report.marginal_gains.get(idx).copied().unwrap_or(0.0),
                summary: lesson.summary.clone(),
                covers: lesson.covers.clone(),
            });
        }
    }

    Ok(ReviewPlan {
        budget_minutes,
        total_minutes,
        total_gain: report.total_gain,
        approximation_guarantee: report.approximation_guarantee,
        selected,
        uncovered_skills: report
            .uncovered_ids
            .into_iter()
            .map(|id| id.to_string())
            .collect(),
        obstructions: report.obstructions,
    })
}

/// Finds a question by ID (re-exported helper for interactive CLI).
#[must_use]
pub fn find_question<'a>(curriculum: &'a Curriculum, id: &str) -> Option<&'a Question> {
    curriculum.question(id)
}
