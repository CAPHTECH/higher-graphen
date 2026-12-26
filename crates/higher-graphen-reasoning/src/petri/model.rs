//! Petri net model, pre/post/incidence matrices, and deterministic firing semantics.

use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A place in a Petri net holding a non-negative integer number of tokens.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Unique place identifier.
    pub id: Id,
    /// Optional human-readable label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional finite capacity upper bound (`None` means unbounded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<u64>,
}

impl Place {
    /// Creates an unbounded place with no label.
    #[must_use]
    pub fn new(id: Id) -> Self {
        Self {
            id,
            label: None,
            capacity: None,
        }
    }

    /// Attaches a human-readable label to this place.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Attaches a finite token capacity upper bound to this place.
    #[must_use]
    pub fn with_capacity(mut self, capacity: u64) -> Self {
        self.capacity = Some(capacity);
        self
    }
}

/// A transition in a Petri net consuming input tokens and producing output tokens.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    /// Unique transition identifier.
    pub id: Id,
    /// Optional human-readable label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Transition {
    /// Creates a transition with no label.
    #[must_use]
    pub fn new(id: Id) -> Self {
        Self { id, label: None }
    }

    /// Attaches a human-readable label to this transition.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Concrete marking mapping each place identifier to its token count.
#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Marking {
    /// Token counts keyed deterministically by place identifier.
    pub tokens: BTreeMap<Id, u64>,
}

impl Marking {
    /// Creates a marking from an ordered token map.
    #[must_use]
    pub fn new(tokens: BTreeMap<Id, u64>) -> Self {
        Self { tokens }
    }

    /// Returns the token count at `place_id`, defaulting to `0` when absent.
    #[must_use]
    pub fn tokens_at(&self, place_id: &Id) -> u64 {
        self.tokens.get(place_id).copied().unwrap_or(0)
    }

    /// Returns the sum of all tokens across places with checked arithmetic.
    pub fn total_tokens(&self) -> Result<u128> {
        let mut total = 0_u128;
        for &count in self.tokens.values() {
            total = total
                .checked_add(u128::from(count))
                .ok_or_else(|| malformed("marking", "total token count overflowed u128"))?;
        }
        Ok(total)
    }

    /// Converts this finite marking into an [`OmegaMarking`].
    #[must_use]
    pub fn to_omega(&self) -> OmegaMarking {
        let tokens = self
            .tokens
            .iter()
            .map(|(place_id, &count)| (place_id.clone(), ExtendedToken::Finite(count)))
            .collect();
        OmegaMarking { tokens }
    }
}

/// Token count extended with `omega` (unbounded accumulation).
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ExtendedToken {
    /// Exact finite non-negative token count.
    Finite(u64),
    /// Unbounded token count (`omega`).
    Omega,
}

impl ExtendedToken {
    /// Returns true when this entry is unbounded (`omega`).
    #[must_use]
    pub fn is_omega(self) -> bool {
        matches!(self, Self::Omega)
    }

    /// Returns true when this token count is at least `threshold`.
    #[must_use]
    pub fn is_at_least(self, threshold: u64) -> bool {
        match self {
            Self::Finite(value) => value >= threshold,
            Self::Omega => true,
        }
    }

    /// Returns a compact deterministic display label.
    #[must_use]
    pub fn display_value(self) -> String {
        match self {
            Self::Finite(value) => value.to_string(),
            Self::Omega => "omega".to_owned(),
        }
    }
}

/// Extended marking over places where entries may be finite or `omega`.
#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OmegaMarking {
    /// Extended token counts keyed deterministically by place identifier.
    pub tokens: BTreeMap<Id, ExtendedToken>,
}

impl OmegaMarking {
    /// Returns the extended token count at `place_id`, defaulting to `Finite(0)`.
    #[must_use]
    pub fn tokens_at(&self, place_id: &Id) -> ExtendedToken {
        self.tokens
            .get(place_id)
            .copied()
            .unwrap_or(ExtendedToken::Finite(0))
    }

    /// Returns true when at least one place holds `omega`.
    #[must_use]
    pub fn has_omega(&self) -> bool {
        self.tokens.values().any(|&tok| tok.is_omega())
    }

    /// Returns sorted identifiers of places carrying `omega`.
    #[must_use]
    pub fn omega_places(&self) -> Vec<Id> {
        self.tokens
            .iter()
            .filter_map(|(id, &tok)| tok.is_omega().then_some(id.clone()))
            .collect()
    }

    /// Returns true when every place in `self` is greater than or equal to `other`.
    #[must_use]
    pub fn dominates(&self, other: &Self) -> bool {
        let mut places: BTreeSet<&Id> = self.tokens.keys().collect();
        places.extend(other.tokens.keys());
        places
            .into_iter()
            .all(|place_id| self.tokens_at(place_id) >= other.tokens_at(place_id))
    }

    /// Returns true when `self` dominates `other` and strictly exceeds it on at least one place.
    #[must_use]
    pub fn strictly_dominates(&self, other: &Self) -> bool {
        self.dominates(other) && !other.dominates(self)
    }

    /// Converts this omega marking into a concrete finite marking when no place is `omega`.
    #[must_use]
    pub fn to_finite(&self) -> Option<Marking> {
        let mut tokens = BTreeMap::new();
        for (place_id, &tok) in &self.tokens {
            let ExtendedToken::Finite(count) = tok else {
                return None;
            };
            tokens.insert(place_id.clone(), count);
        }
        Some(Marking { tokens })
    }

    /// Formats the marking deterministically for witness explanations.
    #[must_use]
    pub fn summary(&self) -> String {
        let entries: Vec<String> = self
            .tokens
            .iter()
            .map(|(place_id, &tok)| format!("{place_id}={}", tok.display_value()))
            .collect();
        entries.join(", ")
    }
}

/// Single transition firing event inside a witness trace.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FiringStep {
    /// Transition fired at this step.
    pub transition_id: Id,
    /// Marking immediately after firing.
    pub resulting_marking: Marking,
}

/// Result of replaying a firing sequence from a starting marking.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraceReplayReport {
    /// Starting marking.
    pub initial_marking: Marking,
    /// Deterministic sequence of executed steps.
    pub steps: Vec<FiringStep>,
    /// Final marking reached after replaying all transitions.
    pub final_marking: Marking,
    /// Number of times each transition fired in the trace.
    pub firing_count: BTreeMap<Id, u64>,
}

/// Resource-sensitive Place/Transition Petri net with pre/post incidence matrices.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PetriNet {
    /// Stable Petri net identifier.
    pub id: Id,
    /// Places of the net.
    pub places: Vec<Place>,
    /// Transitions of the net.
    pub transitions: Vec<Transition>,
    /// Pre-incidence weights (`pre[place_id][transition_id]`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pre: BTreeMap<Id, BTreeMap<Id, u64>>,
    /// Post-incidence weights (`post[place_id][transition_id]`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post: BTreeMap<Id, BTreeMap<Id, u64>>,
    /// Initial marking `M_0[place_id]`.
    #[serde(default)]
    pub initial_marking: BTreeMap<Id, u64>,
}

impl PetriNet {
    /// Constructs a validated Petri net with places and transitions sorted by identifier.
    pub fn new(
        id: Id,
        mut places: Vec<Place>,
        mut transitions: Vec<Transition>,
        initial_marking: BTreeMap<Id, u64>,
    ) -> Result<Self> {
        places.sort_by(|left, right| left.id.cmp(&right.id));
        transitions.sort_by(|left, right| left.id.cmp(&right.id));
        let net = Self {
            id,
            places,
            transitions,
            pre: BTreeMap::new(),
            post: BTreeMap::new(),
            initial_marking,
        };
        net.validate()?;
        Ok(net)
    }

    /// Adds or replaces a pre-incidence arc weight (`place -> transition`).
    pub fn with_pre_arc(mut self, place_id: Id, transition_id: Id, weight: u64) -> Result<Self> {
        self.ensure_arc_endpoints(&place_id, &transition_id)?;
        set_arc_weight(&mut self.pre, place_id, transition_id, weight);
        Ok(self)
    }

    /// Adds or replaces a post-incidence arc weight (`transition -> place`).
    pub fn with_post_arc(mut self, place_id: Id, transition_id: Id, weight: u64) -> Result<Self> {
        self.ensure_arc_endpoints(&place_id, &transition_id)?;
        set_arc_weight(&mut self.post, place_id, transition_id, weight);
        Ok(self)
    }

    /// Validates net structure, uniqueness, arc endpoints, and place capacities.
    pub fn validate(&self) -> Result<()> {
        let place_map = validate_places(&self.places)?;
        let transition_ids = validate_transitions(&self.transitions)?;
        validate_arc_map("pre", &self.pre, &place_map, &transition_ids)?;
        validate_arc_map("post", &self.post, &place_map, &transition_ids)?;
        validate_marking_map("initial_marking", &self.initial_marking, &place_map)?;
        Ok(())
    }

    /// Returns canonical sorted place identifiers matching matrix row order.
    #[must_use]
    pub fn place_ids(&self) -> Vec<Id> {
        let mut ids: Vec<Id> = self.places.iter().map(|p| p.id.clone()).collect();
        ids.sort();
        ids
    }

    /// Returns canonical sorted transition identifiers matching matrix column order.
    #[must_use]
    pub fn transition_ids(&self) -> Vec<Id> {
        let mut ids: Vec<Id> = self.transitions.iter().map(|t| t.id.clone()).collect();
        ids.sort();
        ids
    }

    /// Returns the canonical initial marking containing an entry for every place.
    pub fn initial_marking(&self) -> Result<Marking> {
        self.validate()?;
        let tokens = self
            .place_ids()
            .into_iter()
            .map(|id| {
                let value = self.initial_marking.get(&id).copied().unwrap_or(0);
                (id, value)
            })
            .collect();
        Ok(Marking { tokens })
    }

    /// Returns the pre-incidence weight `Pre(place, transition)`.
    #[must_use]
    pub fn pre_weight(&self, place_id: &Id, transition_id: &Id) -> u64 {
        lookup_weight(&self.pre, place_id, transition_id)
    }

    /// Returns the post-incidence weight `Post(place, transition)`.
    #[must_use]
    pub fn post_weight(&self, place_id: &Id, transition_id: &Id) -> u64 {
        lookup_weight(&self.post, place_id, transition_id)
    }

    /// Returns the net incidence entry `C(place, transition) = Post - Pre`.
    #[must_use]
    pub fn incidence_entry(&self, place_id: &Id, transition_id: &Id) -> i128 {
        i128::from(self.post_weight(place_id, transition_id))
            - i128::from(self.pre_weight(place_id, transition_id))
    }

    /// Returns the dense pre-incidence matrix `Pre` of shape `|P| x |T|`.
    pub fn pre_matrix(&self) -> Result<Vec<Vec<u64>>> {
        self.validate()?;
        let (places, transitions) = (self.place_ids(), self.transition_ids());
        Ok(places
            .iter()
            .map(|p| transitions.iter().map(|t| self.pre_weight(p, t)).collect())
            .collect())
    }

    /// Returns the dense post-incidence matrix `Post` of shape `|P| x |T|`.
    pub fn post_matrix(&self) -> Result<Vec<Vec<u64>>> {
        self.validate()?;
        let (places, transitions) = (self.place_ids(), self.transition_ids());
        Ok(places
            .iter()
            .map(|p| transitions.iter().map(|t| self.post_weight(p, t)).collect())
            .collect())
    }

    /// Returns the dense net incidence matrix `C = Post - Pre` of shape `|P| x |T|`.
    pub fn incidence_matrix(&self) -> Result<Vec<Vec<i128>>> {
        self.validate()?;
        let (places, transitions) = (self.place_ids(), self.transition_ids());
        Ok(places
            .iter()
            .map(|p| {
                transitions
                    .iter()
                    .map(|t| self.incidence_entry(p, t))
                    .collect()
            })
            .collect())
    }

    /// Checks whether `transition_id` is enabled at finite `marking`.
    ///
    /// Evaluation order is canonical sorted place order: input sufficiency is
    /// checked first, then all bounded-output capacities (returning `Ok(false)`
    /// if any bounded place would exceed its limit), and finally uncapacitated
    /// `u64` overflow (returning `Err`). Thus bounded-output capacity
    /// infeasibility takes precedence over uncapacitated `u64` overflow.
    pub fn is_enabled(&self, marking: &Marking, transition_id: &Id) -> Result<bool> {
        let place_map = self.validated_context(marking, transition_id)?;
        self.is_enabled_unchecked(marking, transition_id, &place_map)
    }

    /// Lists all transitions enabled at finite `marking` in sorted identifier order.
    pub fn enabled_transitions(&self, marking: &Marking) -> Result<Vec<Id>> {
        self.validate()?;
        let place_map = place_capacity_map(&self.places);
        validate_marking_map("marking", &marking.tokens, &place_map)?;
        let mut enabled = Vec::new();
        for transition_id in self.transition_ids() {
            if self.is_enabled_unchecked(marking, &transition_id, &place_map)? {
                enabled.push(transition_id);
            }
        }
        Ok(enabled)
    }

    /// Fires `transition_id` from finite `marking` and returns the canonical successor marking.
    pub fn fire(&self, marking: &Marking, transition_id: &Id) -> Result<Marking> {
        let place_map = self.validated_context(marking, transition_id)?;
        let mut next_tokens = BTreeMap::new();
        for (&place_id, place) in &place_map {
            let current = marking.tokens_at(place_id);
            let pre_w = self.pre_weight(place_id, transition_id);
            let post_w = self.post_weight(place_id, transition_id);
            let next = compute_next_place_tokens(
                place_id,
                transition_id,
                current,
                pre_w,
                post_w,
                place.capacity,
            )?;
            next_tokens.insert(place_id.clone(), next);
        }
        Ok(Marking {
            tokens: next_tokens,
        })
    }

    /// Replays a sequence of transition identifiers from `start`.
    pub fn replay_trace(&self, start: &Marking, trace: &[Id]) -> Result<TraceReplayReport> {
        self.validate()?;
        let place_map = place_capacity_map(&self.places);
        validate_marking_map("start", &start.tokens, &place_map)?;
        let canonical_start = canonicalize_marking(&self.place_ids(), start);
        let mut current = canonical_start.clone();
        let mut steps = Vec::with_capacity(trace.len());
        let mut firing_count = BTreeMap::new();
        for transition_id in trace {
            current = self.fire(&current, transition_id)?;
            *firing_count.entry(transition_id.clone()).or_insert(0) += 1;
            steps.push(FiringStep {
                transition_id: transition_id.clone(),
                resulting_marking: current.clone(),
            });
        }
        Ok(TraceReplayReport {
            initial_marking: canonical_start,
            steps,
            final_marking: current,
            firing_count,
        })
    }

    /// Replays a sequence of transition identifiers starting from `M_0`.
    pub fn replay_from_initial(&self, trace: &[Id]) -> Result<TraceReplayReport> {
        let start = self.initial_marking()?;
        self.replay_trace(&start, trace)
    }

    /// Computes the Parikh firing-count vector of a transition sequence.
    pub fn parikh_vector(&self, trace: &[Id]) -> Result<BTreeMap<Id, u64>> {
        self.validate()?;
        let known: BTreeSet<Id> = self.transition_ids().into_iter().collect();
        let mut counts: BTreeMap<Id, u64> = known.iter().cloned().map(|id| (id, 0)).collect();
        for transition_id in trace {
            if !known.contains(transition_id) {
                return Err(malformed(
                    "transition_id",
                    format!("unknown transition {transition_id}"),
                ));
            }
            let entry = counts
                .get_mut(transition_id)
                .ok_or_else(|| malformed("transition_id", "missing transition counter"))?;
            *entry = entry
                .checked_add(1)
                .ok_or_else(|| malformed("trace", "firing count overflowed u64"))?;
        }
        Ok(counts)
    }

    /// Validates that `marking` references only known places and obeys place capacities.
    pub(crate) fn validate_marking(&self, field: &str, marking: &Marking) -> Result<()> {
        let place_map = place_capacity_map(&self.places);
        validate_marking_map(field, &marking.tokens, &place_map)
    }

    /// Returns identifiers of places that carry a finite capacity bound.
    pub(crate) fn bounded_place_ids(&self) -> BTreeSet<Id> {
        self.places
            .iter()
            .filter_map(|place| place.capacity.is_some().then_some(place.id.clone()))
            .collect()
    }

    /// Checks whether `transition_id` is enabled at an [`OmegaMarking`].
    ///
    /// Checks inputs, then all bounded capacities, then uncapacitated `u64`
    /// overflow in canonical sorted place order so the result never depends
    /// on place insertion order.
    pub(crate) fn is_enabled_omega(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
    ) -> Result<bool> {
        let place_map = place_capacity_map(&self.places);
        self.is_enabled_omega_with_places(marking, transition_id, &place_map)
    }

    fn is_enabled_omega_with_places(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
        place_map: &BTreeMap<&Id, &Place>,
    ) -> Result<bool> {
        if !self.has_inputs_ordered(marking, transition_id, place_map) {
            return Ok(false);
        }
        if !self.within_capacities_ordered(marking, transition_id, place_map) {
            return Ok(false);
        }
        self.check_unbounded_overflow_ordered(marking, transition_id, place_map)?;
        Ok(true)
    }

    fn has_inputs_ordered(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
        place_map: &BTreeMap<&Id, &Place>,
    ) -> bool {
        place_map
            .iter()
            .all(|(&place_id, _)| match marking.tokens_at(place_id) {
                ExtendedToken::Omega => true,
                ExtendedToken::Finite(current) => {
                    current >= self.pre_weight(place_id, transition_id)
                }
            })
    }

    fn within_capacities_ordered(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
        place_map: &BTreeMap<&Id, &Place>,
    ) -> bool {
        place_map.iter().all(|(&place_id, place)| {
            let (Some(limit), ExtendedToken::Finite(current)) =
                (place.capacity, marking.tokens_at(place_id))
            else {
                return true;
            };
            let remaining = current.saturating_sub(self.pre_weight(place_id, transition_id));
            let next_u128 =
                u128::from(remaining) + u128::from(self.post_weight(place_id, transition_id));
            next_u128 <= u128::from(limit)
        })
    }

    fn check_unbounded_overflow_ordered(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
        place_map: &BTreeMap<&Id, &Place>,
    ) -> Result<()> {
        for (&place_id, place) in place_map {
            if place.capacity.is_some() {
                continue;
            }
            let ExtendedToken::Finite(current) = marking.tokens_at(place_id) else {
                continue;
            };
            let pre_w = self.pre_weight(place_id, transition_id);
            let post_w = self.post_weight(place_id, transition_id);
            check_unbounded_overflow(place_id, transition_id, current, pre_w, post_w)?;
        }
        Ok(())
    }

    /// Fires `transition_id` from an [`OmegaMarking`], assuming it is enabled.
    pub(crate) fn fire_omega(
        &self,
        marking: &OmegaMarking,
        transition_id: &Id,
    ) -> Result<OmegaMarking> {
        let mut tokens = BTreeMap::new();
        for place in &self.places {
            let tok = match marking.tokens_at(&place.id) {
                ExtendedToken::Omega => ExtendedToken::Omega,
                ExtendedToken::Finite(current) => {
                    let pre_w = self.pre_weight(&place.id, transition_id);
                    let post_w = self.post_weight(&place.id, transition_id);
                    let next = compute_next_place_tokens(
                        &place.id,
                        transition_id,
                        current,
                        pre_w,
                        post_w,
                        place.capacity,
                    )?;
                    ExtendedToken::Finite(next)
                }
            };
            tokens.insert(place.id.clone(), tok);
        }
        Ok(OmegaMarking { tokens })
    }

    fn ensure_arc_endpoints(&self, place_id: &Id, transition_id: &Id) -> Result<()> {
        if !self.places.iter().any(|p| &p.id == place_id) {
            return Err(malformed("place_id", format!("unknown place {place_id}")));
        }
        if !self.transitions.iter().any(|t| &t.id == transition_id) {
            return Err(malformed(
                "transition_id",
                format!("unknown transition {transition_id}"),
            ));
        }
        Ok(())
    }

    fn validated_context<'a>(
        &'a self,
        marking: &Marking,
        transition_id: &Id,
    ) -> Result<BTreeMap<&'a Id, &'a Place>> {
        self.validate()?;
        if !self.transitions.iter().any(|t| &t.id == transition_id) {
            return Err(malformed(
                "transition_id",
                format!("unknown transition {transition_id}"),
            ));
        }
        let place_map = place_capacity_map(&self.places);
        validate_marking_map("marking", &marking.tokens, &place_map)?;
        Ok(place_map)
    }

    fn is_enabled_unchecked(
        &self,
        marking: &Marking,
        transition_id: &Id,
        place_map: &BTreeMap<&Id, &Place>,
    ) -> Result<bool> {
        self.is_enabled_omega_with_places(&marking.to_omega(), transition_id, place_map)
    }
}

pub(crate) fn malformed(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn set_arc_weight(
    arcs: &mut BTreeMap<Id, BTreeMap<Id, u64>>,
    place_id: Id,
    transition_id: Id,
    weight: u64,
) {
    if weight == 0 {
        if let Some(inner) = arcs.get_mut(&place_id) {
            inner.remove(&transition_id);
            if inner.is_empty() {
                arcs.remove(&place_id);
            }
        }
        return;
    }
    arcs.entry(place_id)
        .or_default()
        .insert(transition_id, weight);
}

fn lookup_weight(arcs: &BTreeMap<Id, BTreeMap<Id, u64>>, place_id: &Id, transition_id: &Id) -> u64 {
    arcs.get(place_id)
        .and_then(|row| row.get(transition_id))
        .copied()
        .unwrap_or(0)
}

fn place_capacity_map(places: &[Place]) -> BTreeMap<&Id, &Place> {
    places.iter().map(|place| (&place.id, place)).collect()
}

fn canonicalize_marking(place_ids: &[Id], marking: &Marking) -> Marking {
    let tokens = place_ids
        .iter()
        .map(|id| (id.clone(), marking.tokens_at(id)))
        .collect();
    Marking { tokens }
}

fn check_unbounded_overflow(
    place_id: &Id,
    transition_id: &Id,
    current: u64,
    pre_w: u64,
    post_w: u64,
) -> Result<()> {
    compute_next_place_tokens(place_id, transition_id, current, pre_w, post_w, None).map(|_| ())
}

fn compute_next_place_tokens(
    place_id: &Id,
    transition_id: &Id,
    current: u64,
    pre_w: u64,
    post_w: u64,
    capacity: Option<u64>,
) -> Result<u64> {
    let remaining = current.checked_sub(pre_w).ok_or_else(|| {
        malformed(
            "transition_id",
            format!("transition {transition_id} is not enabled at place {place_id}"),
        )
    })?;
    let next_u128 = u128::from(remaining) + u128::from(post_w);
    if let Some(limit) = capacity {
        if next_u128 > u128::from(limit) {
            return Err(malformed(
                "capacity",
                format!("firing {transition_id} exceeds capacity {limit} at place {place_id}"),
            ));
        }
    }
    u64::try_from(next_u128).map_err(|_| {
        malformed(
            "marking",
            format!("token overflow at place {place_id} firing {transition_id}"),
        )
    })
}

fn validate_places(places: &[Place]) -> Result<BTreeMap<&Id, &Place>> {
    if places.is_empty() {
        return Err(malformed(
            "places",
            "Petri net must contain at least one place",
        ));
    }
    let mut map = BTreeMap::new();
    for place in places {
        if map.insert(&place.id, place).is_some() {
            return Err(malformed(
                "places",
                format!("duplicate place id {}", place.id),
            ));
        }
    }
    Ok(map)
}

fn validate_transitions(transitions: &[Transition]) -> Result<BTreeSet<&Id>> {
    let mut ids = BTreeSet::new();
    for transition in transitions {
        if !ids.insert(&transition.id) {
            return Err(malformed(
                "transitions",
                format!("duplicate transition id {}", transition.id),
            ));
        }
    }
    Ok(ids)
}

fn validate_arc_map(
    field: &str,
    arcs: &BTreeMap<Id, BTreeMap<Id, u64>>,
    places: &BTreeMap<&Id, &Place>,
    transitions: &BTreeSet<&Id>,
) -> Result<()> {
    for (place_id, row) in arcs {
        if !places.contains_key(place_id) {
            return Err(malformed(field, format!("unknown place id {place_id}")));
        }
        for transition_id in row.keys() {
            if !transitions.contains(transition_id) {
                return Err(malformed(
                    field,
                    format!("unknown transition id {transition_id}"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_marking_map(
    field: &str,
    tokens: &BTreeMap<Id, u64>,
    places: &BTreeMap<&Id, &Place>,
) -> Result<()> {
    for (place_id, &count) in tokens {
        let place = places
            .get(place_id)
            .ok_or_else(|| malformed(field, format!("unknown place id {place_id}")))?;
        if let Some(limit) = place.capacity {
            if count > limit {
                return Err(malformed(
                    field,
                    format!("place {place_id} holds {count} tokens exceeding capacity {limit}"),
                ));
            }
        }
    }
    Ok(())
}
