//! Temporal co-change hypergraph analytics for surfacing hidden (non-static) coupling.
//!
//! Co-change results are strictly observational associations (`ReviewStatus::Unreviewed`)
//! and never imply causal proof without explicit verification.

use higher_graphen_core::{Id, ReviewStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One commit represented as a hyperedge over co-changed artifact identifiers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitHyperedge {
    /// Commit identifier (for example git SHA).
    pub commit_id: String,
    /// Identifiers changed together in this commit.
    pub member_ids: Vec<Id>,
}

/// Bounded input for temporal co-change hypergraph analysis.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CochangeInput {
    /// Historical commit hyperedges.
    pub commits: Vec<CommitHyperedge>,
    /// Known static directed/undirected edges to distinguish hidden coupling.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub static_edges: BTreeSet<(Id, Id)>,
    /// Minimum co-change commit count required to report a pair.
    pub min_cochange_count: usize,
    /// Maximum ranked candidate pairs returned.
    pub max_pairs: usize,
}

/// One co-changing pair ranked by pointwise mutual information and hiddenness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HiddenCouplingCandidate {
    /// Lexicographically smaller member identifier.
    pub left_id: Id,
    /// Lexicographically larger member identifier.
    pub right_id: Id,
    /// Number of commits containing both members.
    pub cochange_count: usize,
    /// Empirical conditional probability `P(right | left)`.
    pub conditional_prob_ab: f64,
    /// Empirical conditional probability `P(left | right)`.
    pub conditional_prob_ba: f64,
    /// Pointwise mutual information `log2(P(a, b) / (P(a) * P(b)))`.
    pub pmi: f64,
    /// True if a static edge already links these members.
    pub has_static_edge: bool,
    /// Always [`ReviewStatus::Unreviewed`] (association never auto-promotes).
    pub review_status: ReviewStatus,
}

/// Output report for temporal co-change hypergraph analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CochangeReport {
    /// Total commits inspected.
    pub total_commits: usize,
    /// Commits admitted after skipping mega-commits (`> 40` files).
    pub total_hyperedges: usize,
    /// Ranked coupling candidates (hidden non-static pairs first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_couplings: Vec<HiddenCouplingCandidate>,
    /// Count of qualifying pairs already explained by static edges.
    pub static_confirmed_pairs: usize,
    /// Explicit association-only epistemic caveat.
    pub caveat: String,
    /// True if results were capped at `max_pairs`.
    pub truncated: bool,
}

const MAX_HYPEREDGE_SIZE: usize = 40;

type CommitCounts = (usize, BTreeMap<Id, usize>, BTreeMap<(Id, Id), usize>);

fn count_commits(commits: &[CommitHyperedge]) -> CommitCounts {
    let mut item_counts: BTreeMap<Id, usize> = BTreeMap::new();
    let mut pair_counts: BTreeMap<(Id, Id), usize> = BTreeMap::new();
    let mut admitted = 0usize;
    for commit in commits {
        let unique: Vec<Id> = commit
            .member_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if unique.len() < 2 || unique.len() > MAX_HYPEREDGE_SIZE {
            continue;
        }
        admitted += 1;
        for m in &unique {
            *item_counts.entry(m.clone()).or_insert(0) += 1;
        }
        for i in 0..unique.len() {
            for j in (i + 1)..unique.len() {
                *pair_counts
                    .entry((unique[i].clone(), unique[j].clone()))
                    .or_insert(0) += 1;
            }
        }
    }
    (admitted, item_counts, pair_counts)
}

/// Analyzes commit co-change hyperedges and highlights hidden pairs missing static edges.
#[must_use]
pub fn analyze_cochange_hypergraph(input: &CochangeInput) -> CochangeReport {
    let (admitted, item_counts, pair_counts) = count_commits(&input.commits);
    let min_cnt = input.min_cochange_count.max(1);
    let n = admitted.max(1) as f64;
    let mut static_confirmed_pairs = 0usize;
    let mut cands = Vec::new();
    for ((a, b), count) in pair_counts {
        if count < min_cnt {
            continue;
        }
        let has_static = input.static_edges.contains(&(a.clone(), b.clone()))
            || input.static_edges.contains(&(b.clone(), a.clone()));
        if has_static {
            static_confirmed_pairs += 1;
        }
        let ca = item_counts.get(&a).copied().unwrap_or(1) as f64;
        let cb = item_counts.get(&b).copied().unwrap_or(1) as f64;
        let pab = (count as f64) / n;
        let pmi = (pab / ((ca / n) * (cb / n)).max(1e-12)).max(1e-12).log2();
        cands.push(HiddenCouplingCandidate {
            left_id: a,
            right_id: b,
            cochange_count: count,
            conditional_prob_ab: (count as f64) / ca,
            conditional_prob_ba: (count as f64) / cb,
            pmi,
            has_static_edge: has_static,
            review_status: ReviewStatus::Unreviewed,
        });
    }
    cands.sort_by(|x, y| {
        x.has_static_edge
            .cmp(&y.has_static_edge)
            .then_with(|| y.cochange_count.cmp(&x.cochange_count))
            .then_with(|| y.pmi.total_cmp(&x.pmi))
            .then_with(|| x.left_id.cmp(&y.left_id))
            .then_with(|| x.right_id.cmp(&y.right_id))
    });
    let truncated = cands.len() > input.max_pairs;
    cands.truncate(input.max_pairs);
    CochangeReport {
        total_commits: input.commits.len(),
        total_hyperedges: admitted,
        hidden_couplings: cands,
        static_confirmed_pairs,
        caveat: "association_only: co-change does not prove causal dependence without inspection"
            .to_owned(),
        truncated,
    }
}
