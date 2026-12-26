//! Bounded reachability and Karp-Miller coverability analysis detecting deadlocks,
//! resource starvation, unbounded accumulation (`omega`), and forbidden markings.

use super::coverability_engine::{run_bounded_reachability, run_coverability};
use super::model::{malformed, ExtendedToken, Marking, OmegaMarking, PetriNet};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const DEFAULT_MAX_NODES: usize = 10_000;

/// Upward-closed forbidden marking rule violated when every listed place holds
/// at least its minimum token count (or `omega`).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ForbiddenMarkingRule {
    /// Stable rule identifier.
    pub id: Id,
    /// Human-readable description of the forbidden condition.
    pub description: String,
    /// Minimum token counts required simultaneously to violate this rule.
    pub min_tokens: BTreeMap<Id, u64>,
}

impl ForbiddenMarkingRule {
    /// Creates a validated forbidden marking rule.
    pub fn new(
        id: Id,
        description: impl Into<String>,
        min_tokens: BTreeMap<Id, u64>,
    ) -> Result<Self> {
        let desc = description.into().trim().to_owned();
        if desc.is_empty() {
            return Err(malformed(
                "forbidden_rule.description",
                "description must not be empty",
            ));
        }
        if min_tokens.is_empty() {
            return Err(malformed(
                "forbidden_rule.min_tokens",
                "rule must constrain at least one place",
            ));
        }
        Ok(Self {
            id,
            description: desc,
            min_tokens,
        })
    }

    /// Checks whether `marking` satisfies (violates) this forbidden rule.
    #[must_use]
    pub fn matches_omega(&self, marking: &OmegaMarking) -> (bool, bool) {
        let mut used_omega = false;
        for (place_id, &threshold) in &self.min_tokens {
            let token = marking.tokens_at(place_id);
            if !token.is_at_least(threshold) {
                return (false, false);
            }
            if token.is_omega() {
                used_omega = true;
            }
        }
        (true, used_omega)
    }
}

/// Configuration options for bounded reachability and Karp-Miller coverability analysis.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CoverabilityOptions {
    /// Maximum number of nodes to explore before reporting truncation.
    pub max_nodes: usize,
    /// Optional maximum firing depth from the initial marking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
    /// Forbidden marking rules checked on every discovered marking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_rules: Vec<ForbiddenMarkingRule>,
    /// Optional minimum target token thresholds checked for place starvation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub starvation_thresholds: BTreeMap<Id, u64>,
}

impl Default for CoverabilityOptions {
    fn default() -> Self {
        Self {
            max_nodes: DEFAULT_MAX_NODES,
            max_depth: None,
            forbidden_rules: Vec::new(),
            starvation_thresholds: BTreeMap::new(),
        }
    }
}

impl CoverabilityOptions {
    /// Creates default analysis options (`max_nodes = 10_000`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the node expansion cap.
    #[must_use]
    pub fn with_max_nodes(mut self, max_nodes: usize) -> Self {
        self.max_nodes = max_nodes;
        self
    }

    /// Sets an optional maximum firing depth.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = Some(max_depth);
        self
    }

    /// Adds a forbidden marking rule.
    #[must_use]
    pub fn with_forbidden_rule(mut self, rule: ForbiddenMarkingRule) -> Self {
        self.forbidden_rules.push(rule);
        self
    }

    /// Registers a place starvation threshold (place must reach at least `min_tokens`).
    #[must_use]
    pub fn with_starvation_threshold(mut self, place_id: Id, min_tokens: u64) -> Self {
        self.starvation_thresholds.insert(place_id, min_tokens);
        self
    }
}

/// Completion status of a coverability or reachability exploration.
///
/// Serialized as a scalar string so unknown values are rejected during deserialization.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverabilityStatus {
    /// Exploration completed exhaustively without hitting configured bounds.
    Complete,
    /// Exploration stopped early due to `max_nodes` or `max_depth`.
    Truncated,
}

/// Distinguishes directly replayable firing traces from accelerated symbolic paths.
///
/// Serialized as a scalar string so unknown values are rejected during deserialization.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WitnessKind {
    /// Concrete firing trace verified to replay from `M_0` in the net.
    Executable,
    /// Symbolic path in the coverability tree involving `omega` acceleration.
    SymbolicAccelerated,
}

/// Node in a Karp-Miller coverability tree.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CoverabilityNode {
    /// Zero-based deterministic node identifier.
    pub id: usize,
    /// Extended marking at this node.
    pub marking: OmegaMarking,
    /// Firing depth from the root node.
    pub depth: usize,
    /// Optional parent node identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    /// Transition fired from `parent` to reach this node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_transition: Option<Id>,
    /// Ancestor node identifier when expansion stopped because `marking` matched an ancestor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered_by: Option<usize>,
}

/// Directed edge in a coverability tree or bounded reachability graph.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CoverabilityEdge {
    /// Source node identifier.
    pub from: usize,
    /// Target node identifier.
    pub to: usize,
    /// Transition fired along this edge.
    pub transition_id: Id,
}

/// Witness of a reachable deadlock marking with no enabled transitions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeadlockWitness {
    /// Deadlocked marking.
    pub marking: OmegaMarking,
    /// Firing sequence from `M_0` reaching this deadlock (symbolic when `is_exact` is false).
    pub trace: Vec<Id>,
    /// True when no acceleration occurred along `trace` and it replays to this exact deadlock.
    pub is_exact: bool,
    /// Whether `trace` is executable directly or symbolically accelerated.
    pub witness_kind: WitnessKind,
}

/// Witness of unbounded token accumulation (`omega`) detected by Karp-Miller acceleration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnboundedFinding {
    /// Place whose token count was accelerated to `omega`.
    pub place_id: Id,
    /// Accelerated marking carrying `omega` at `place_id`.
    pub marking: OmegaMarking,
    /// Strictly dominated ancestor marking.
    pub ancestor_marking: OmegaMarking,
    /// Symbolic firing path from `M_0` to `ancestor_marking`.
    pub ancestor_trace: Vec<Id>,
    /// Symbolic pumping firing path from `ancestor_marking` to the dominating successor.
    pub pump_trace: Vec<Id>,
    /// True when replaying `ancestor_trace` followed by `pump_trace` concretely pumps `place_id`.
    pub concrete_pump_verified: bool,
}

/// Category of resource starvation detected during complete analysis.
///
/// Serialized as a scalar string so unknown values are rejected during deserialization.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StarvationKind {
    /// A transition is never enabled at any reachable/coverable marking.
    DeadTransition,
    /// A monitored place never reaches its configured minimum token threshold.
    PlaceBelowThreshold,
}

/// Deterministic starvation finding produced by complete coverability analysis.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StarvationFinding {
    /// Kind of starvation detected.
    pub kind: StarvationKind,
    /// Transition id (for `DeadTransition`) or place id (for `PlaceBelowThreshold`).
    pub target_id: Id,
    /// Human-readable diagnostic explanation.
    pub reason: String,
    /// Maximum token count observed across explored markings (for place starvation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_observed: Option<ExtendedToken>,
}

/// Result of starvation analysis preserving exploration completeness status.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StarvationReport {
    /// Whether the underlying exploration completed exhaustively.
    pub status: CoverabilityStatus,
    /// True when exploration hit configured limits, making starvation inconclusive.
    pub truncated: bool,
    /// Definitive starvation findings (empty when `truncated` is true).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<StarvationFinding>,
}

/// Witness of a forbidden marking rule violation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ForbiddenMarkingWitness {
    /// Identifier of the violated rule.
    pub rule_id: Id,
    /// Description copied from the violated rule.
    pub description: String,
    /// Marking triggering the rule.
    pub marking: OmegaMarking,
    /// Directly executable firing trace verified via replay (present only when exact).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_trace: Option<Vec<Id>>,
    /// Coverability-tree path reaching `marking` (may require pumping when accelerated).
    pub symbolic_path: Vec<Id>,
    /// True when at least one matched place carried `ExtendedToken::Omega`.
    pub matched_by_omega: bool,
    /// Whether `executable_trace` is concrete or only a symbolic accelerated path is available.
    pub witness_kind: WitnessKind,
}

/// Complete deterministic report from Karp-Miller coverability analysis.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CoverabilityReport {
    /// Analyzed Petri net identifier.
    pub net_id: Id,
    /// Whether exploration completed or hit configured limits.
    pub status: CoverabilityStatus,
    /// True when `max_nodes` or `max_depth` stopped exploration early.
    pub truncated: bool,
    /// Total nodes recorded in the coverability tree.
    pub explored_nodes: usize,
    /// Nodes of the coverability tree in deterministic discovery order.
    pub nodes: Vec<CoverabilityNode>,
    /// Edges of the coverability tree.
    pub edges: Vec<CoverabilityEdge>,
    /// Detected deadlock witnesses ordered deterministically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deadlocks: Vec<DeadlockWitness>,
    /// Detected unbounded places keyed deterministically by place identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unbounded_places: BTreeMap<Id, UnboundedFinding>,
    /// Transitions never enabled at any marking (empty when `truncated` is true).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub dead_transitions: BTreeSet<Id>,
    /// Definitive starvation findings (empty when `truncated` is true).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starvation_findings: Vec<StarvationFinding>,
    /// Forbidden marking rule violations discovered during exploration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_witnesses: Vec<ForbiddenMarkingWitness>,
    /// Maximum token count observed per place across all explored nodes.
    pub max_observed_tokens: BTreeMap<Id, ExtendedToken>,
}

/// Report produced by bounded concrete reachability exploration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoundedReachabilityReport {
    /// Analyzed Petri net identifier.
    pub net_id: Id,
    /// Whether the concrete reachable state space was exhausted within bounds.
    pub status: CoverabilityStatus,
    /// True when `max_nodes` or `max_depth` stopped exploration early.
    pub truncated: bool,
    /// Distinct concrete markings visited in BFS order.
    pub markings: Vec<Marking>,
    /// Transitions between discovered concrete marking indices.
    pub edges: Vec<CoverabilityEdge>,
    /// Exact deadlock witnesses ordered deterministically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deadlocks: Vec<DeadlockWitness>,
    /// Forbidden marking witnesses ordered deterministically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_witnesses: Vec<ForbiddenMarkingWitness>,
}

/// Runs Karp-Miller coverability tree analysis on `net`.
///
/// Finite-capacity places are constrained to exact equality during dominance checks,
/// preserving consume-before-produce capacity semantics without promoting bounded places
/// to `omega`.
pub fn analyze_coverability(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<CoverabilityReport> {
    run_coverability(net, options)
}

/// Runs bounded concrete BFS reachability exploration with global visited-set deduplication.
pub fn explore_bounded_reachability(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<BoundedReachabilityReport> {
    run_bounded_reachability(net, options)
}

/// Convenience helper returning deadlock witnesses from coverability analysis.
pub fn find_deadlocks(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<Vec<DeadlockWitness>> {
    Ok(analyze_coverability(net, options)?.deadlocks)
}

/// Convenience helper returning unbounded places from coverability analysis.
pub fn find_unbounded_places(
    net: &PetriNet,
    options: &CoverabilityOptions,
) -> Result<BTreeMap<Id, UnboundedFinding>> {
    Ok(analyze_coverability(net, options)?.unbounded_places)
}

/// Convenience helper returning starvation findings together with completeness status.
pub fn find_starvation(net: &PetriNet, options: &CoverabilityOptions) -> Result<StarvationReport> {
    let report = analyze_coverability(net, options)?;
    Ok(StarvationReport {
        status: report.status,
        truncated: report.truncated,
        findings: report.starvation_findings,
    })
}

/// Convenience helper returning forbidden marking rule violations from coverability analysis.
pub fn check_forbidden_markings(
    net: &PetriNet,
    rules: Vec<ForbiddenMarkingRule>,
    options: &CoverabilityOptions,
) -> Result<Vec<ForbiddenMarkingWitness>> {
    let mut configured = options.clone();
    configured.forbidden_rules = rules;
    Ok(analyze_coverability(net, &configured)?.forbidden_witnesses)
}
