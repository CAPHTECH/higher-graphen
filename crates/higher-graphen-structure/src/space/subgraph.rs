//! Bounded local-subgraph analytics over any [`SpaceReader`].

#[path = "subgraph_st.rs"]
mod st;

use super::graph_analytics::{
    articulation_cells, bounded_min_cut_cell_sets, bridge_incidences, dominator_candidates,
    require_analytics_seed, require_analytics_space, required_text, unique_ids, unique_texts,
    GraphDominatorCandidate, GraphEdge, GraphView,
};
use super::{Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, SpaceReader};
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Input parameters for bounded local-subgraph analytics over one space.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubgraphAnalyticsInput {
    /// Space to analyze.
    pub space_id: Id,
    /// Seed cells that anchor the local neighborhood expansion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types. Empty means any relation type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Direction used for neighborhood expansion.
    pub direction: TraversalDirection,
    /// Optional maximum BFS depth from the seed cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
    /// Optional maximum number of cells admitted into the local subgraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cells: Option<usize>,
    /// Optional maximum number of cells returned in `summary_cell_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_limit: Option<usize>,
    /// Optional cell types excluded from neighborhood expansion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_cell_types: Vec<String>,
    /// Optional context IDs admitted and ranked ahead of non-preferred neighbors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferred_context_ids: Vec<Id>,
    /// When `true` and `seed_cell_ids.len() == 2`, restricts the induced subgraph
    /// to cells lying on directed paths between the two seeds (`forward(s) ∩ backward(t)`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_seeds_only: bool,
}

impl SubgraphAnalyticsInput {
    /// Creates local-subgraph analytics input for a space.
    #[must_use]
    pub fn new(space_id: Id) -> Self {
        Self {
            space_id,
            seed_cell_ids: Vec::new(),
            relation_types: Vec::new(),
            direction: TraversalDirection::Both,
            max_depth: None,
            max_cells: None,
            summary_limit: None,
            excluded_cell_types: Vec::new(),
            preferred_context_ids: Vec::new(),
            between_seeds_only: false,
        }
    }

    /// Returns this input with neighborhood seed cells.
    #[must_use]
    pub fn with_seed_cell_ids(mut self, seed_cell_ids: impl IntoIterator<Item = Id>) -> Self {
        self.seed_cell_ids = unique_ids(seed_cell_ids);
        self
    }

    /// Returns this input with an allowed relation type appended.
    pub fn with_relation_type(mut self, relation_type: impl Into<String>) -> Result<Self> {
        self.relation_types
            .push(required_text("relation_types", relation_type)?);
        self.relation_types = unique_texts(std::mem::take(&mut self.relation_types));
        Ok(self)
    }

    /// Returns this input with a traversal direction.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Returns this input with a maximum BFS depth.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = Some(max_depth);
        self
    }

    /// Returns this input with a maximum admitted cell count.
    #[must_use]
    pub fn with_max_cells(mut self, max_cells: usize) -> Self {
        self.max_cells = Some(max_cells);
        self
    }

    /// Returns this input with a cap on `summary_cell_ids`.
    #[must_use]
    pub fn with_summary_limit(mut self, summary_limit: usize) -> Self {
        self.summary_limit = Some(summary_limit);
        self
    }

    /// Returns this input with an excluded cell type appended.
    pub fn with_excluded_cell_type(mut self, cell_type: impl Into<String>) -> Result<Self> {
        self.excluded_cell_types
            .push(required_text("excluded_cell_types", cell_type)?);
        self.excluded_cell_types = unique_texts(std::mem::take(&mut self.excluded_cell_types));
        Ok(self)
    }

    /// Returns this input with a preferred context identifier appended.
    #[must_use]
    pub fn with_preferred_context_id(mut self, context_id: Id) -> Self {
        self.preferred_context_ids.push(context_id);
        self.preferred_context_ids = unique_ids(std::mem::take(&mut self.preferred_context_ids));
        self
    }

    /// Returns this input configured to intersect forward/backward reachability between two seeds.
    #[must_use]
    pub fn with_between_seeds_only(mut self, enabled: bool) -> Self {
        self.between_seeds_only = enabled;
        self
    }

    fn validate(&mut self) -> Result<()> {
        self.seed_cell_ids = unique_ids(std::mem::take(&mut self.seed_cell_ids));
        self.relation_types = self
            .relation_types
            .drain(..)
            .map(|relation_type| required_text("relation_types", relation_type))
            .collect::<Result<Vec<_>>>()?;
        self.relation_types = unique_texts(std::mem::take(&mut self.relation_types));
        self.excluded_cell_types = self
            .excluded_cell_types
            .drain(..)
            .map(|cell_type| required_text("excluded_cell_types", cell_type))
            .collect::<Result<Vec<_>>>()?;
        self.excluded_cell_types = unique_texts(std::mem::take(&mut self.excluded_cell_types));
        self.preferred_context_ids = unique_ids(std::mem::take(&mut self.preferred_context_ids));
        Ok(())
    }
}

impl<'de> Deserialize<'de> for SubgraphAnalyticsInput {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            space_id: Id,
            #[serde(default)]
            seed_cell_ids: Vec<Id>,
            #[serde(default)]
            relation_types: Vec<String>,
            direction: TraversalDirection,
            #[serde(default)]
            max_depth: Option<usize>,
            #[serde(default)]
            max_cells: Option<usize>,
            #[serde(default)]
            summary_limit: Option<usize>,
            #[serde(default)]
            excluded_cell_types: Vec<String>,
            #[serde(default)]
            preferred_context_ids: Vec<Id>,
            #[serde(default)]
            between_seeds_only: bool,
        }

        let wire = Wire::deserialize(deserializer)?;
        let mut input = Self {
            space_id: wire.space_id,
            seed_cell_ids: wire.seed_cell_ids,
            relation_types: wire.relation_types,
            direction: wire.direction,
            max_depth: wire.max_depth,
            max_cells: wire.max_cells,
            summary_limit: wire.summary_limit,
            excluded_cell_types: wire.excluded_cell_types,
            preferred_context_ids: wire.preferred_context_ids,
            between_seeds_only: wire.between_seeds_only,
        };
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}

/// Bounded local-subgraph analytics report.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubgraphAnalyticsReport {
    /// Space analyzed.
    pub space_id: Id,
    /// Normalized seed cells supplied to the expansion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Impact cone cells ordered by BFS depth and deterministic neighbor order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub impact_cone_cell_ids: Vec<Id>,
    /// True when `max_depth` or `max_cells` stopped expansion before exhausting neighbors.
    pub truncated: bool,
    /// Sorted admitted cells where expansion stopped at a depth or cell-count limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frontier_cell_ids: Vec<Id>,
    /// Dominator candidates computed over the induced local subgraph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dominator_candidates: Vec<GraphDominatorCandidate>,
    /// Sorted admitted cells sitting on the truncation frontier or subgraph cut boundary.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundary_cell_ids: Vec<Id>,
    /// Compact summary cell list prioritizing top dominators, boundary cells, and seeds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary_cell_ids: Vec<Id>,
    /// Articulation cells within the induced local subgraph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub articulation_cell_ids: Vec<Id>,
    /// Bridge incidences within the induced local subgraph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bridge_incidence_ids: Vec<Id>,
    /// Bounded minimum vertex-cut sets between two seeds when `seed_cell_ids.len() == 2`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub min_cut_cell_sets: Vec<Vec<Id>>,
}

/// Runs bounded local-subgraph analytics using only neighborhood reads on [`SpaceReader`].
pub fn analyze_subgraph_in<S: SpaceReader + ?Sized>(
    store: &S,
    input: &SubgraphAnalyticsInput,
) -> Result<SubgraphAnalyticsReport> {
    let mut input = input.clone();
    input.validate()?;
    require_analytics_space(store, &input.space_id)?;
    for seed_cell_id in &input.seed_cell_ids {
        require_analytics_seed(store, seed_cell_id, &input.space_id)?;
    }
    if input.seed_cell_ids.is_empty() {
        return Ok(empty_report(input));
    }
    if input.between_seeds_only && input.seed_cell_ids.len() == 2 {
        return st::analyze_between_seeds(store, &input);
    }

    let mut expansion = SubgraphExpansion::new(store, &input);
    expansion.run()?;
    Ok(expansion.into_report())
}

impl InMemorySpaceStore {
    /// Runs bounded local-subgraph analytics over one selected incidence view.
    pub fn analyze_subgraph(
        &self,
        input: &SubgraphAnalyticsInput,
    ) -> Result<SubgraphAnalyticsReport> {
        analyze_subgraph_in(self, input)
    }
}

fn empty_report(input: SubgraphAnalyticsInput) -> SubgraphAnalyticsReport {
    SubgraphAnalyticsReport {
        space_id: input.space_id,
        seed_cell_ids: input.seed_cell_ids,
        impact_cone_cell_ids: Vec::new(),
        truncated: false,
        frontier_cell_ids: Vec::new(),
        dominator_candidates: Vec::new(),
        boundary_cell_ids: Vec::new(),
        summary_cell_ids: Vec::new(),
        articulation_cell_ids: Vec::new(),
        bridge_incidence_ids: Vec::new(),
        min_cut_cell_sets: Vec::new(),
    }
}

struct SubgraphExpansion<'a, S: SpaceReader + ?Sized> {
    store: &'a S,
    input: &'a SubgraphAnalyticsInput,
    visited: BTreeSet<Id>,
    impact_cone_cell_ids: Vec<Id>,
    admitted_seeds: Vec<Id>,
    queue: VecDeque<(Id, usize)>,
    raw_edges: BTreeMap<Id, Vec<GraphEdge>>,
    frontier: BTreeSet<Id>,
    truncated: bool,
    cell_cache: BTreeMap<Id, Option<Cell>>,
    needs_cell_meta: bool,
}

impl<'a, S: SpaceReader + ?Sized> SubgraphExpansion<'a, S> {
    fn new(store: &'a S, input: &'a SubgraphAnalyticsInput) -> Self {
        let needs_cell_meta =
            !input.excluded_cell_types.is_empty() || !input.preferred_context_ids.is_empty();
        Self {
            store,
            input,
            visited: BTreeSet::new(),
            impact_cone_cell_ids: Vec::new(),
            admitted_seeds: Vec::new(),
            queue: VecDeque::new(),
            raw_edges: BTreeMap::new(),
            frontier: BTreeSet::new(),
            truncated: false,
            cell_cache: BTreeMap::new(),
            needs_cell_meta,
        }
    }

    fn run(&mut self) -> Result<()> {
        self.enqueue_seeds();
        while let Some((cell_id, depth)) = self.queue.pop_front() {
            self.expand_cell(cell_id, depth)?;
        }
        Ok(())
    }

    fn enqueue_seeds(&mut self) {
        for seed_id in &self.input.seed_cell_ids {
            if self.at_cell_cap() {
                self.truncated = true;
                break;
            }
            if self.visited.insert(seed_id.clone()) {
                self.admitted_seeds.push(seed_id.clone());
                self.impact_cone_cell_ids.push(seed_id.clone());
                self.queue.push_back((seed_id.clone(), 0));
            }
        }
    }

    fn load_cell_cached(&mut self, cell_id: &Id) -> Result<Option<&Cell>> {
        if !self.cell_cache.contains_key(cell_id) {
            let cell = self.store.get_cell(cell_id)?;
            self.cell_cache.insert(cell_id.clone(), cell);
        }
        Ok(self.cell_cache.get(cell_id).and_then(Option::as_ref))
    }

    fn is_excluded(&mut self, cell_id: &Id) -> Result<bool> {
        if self.input.excluded_cell_types.is_empty() {
            return Ok(false);
        }
        let _ = self.load_cell_cached(cell_id)?;
        let excluded = self
            .cell_cache
            .get(cell_id)
            .and_then(Option::as_ref)
            .is_some_and(|cell| {
                self.input
                    .excluded_cell_types
                    .iter()
                    .any(|ty| ty == &cell.cell_type)
            });
        Ok(excluded)
    }

    fn is_preferred_cached(&self, cell_id: &Id) -> bool {
        if self.input.preferred_context_ids.is_empty() {
            return false;
        }
        self.cell_cache
            .get(cell_id)
            .and_then(Option::as_ref)
            .is_some_and(|cell| {
                cell.context_ids
                    .iter()
                    .any(|ctx| self.input.preferred_context_ids.contains(ctx))
            })
    }

    fn expand_cell(&mut self, cell_id: Id, depth: usize) -> Result<()> {
        let raw = sorted_incident_edges(self.store, self.input, &cell_id)?;
        let mut edges = Vec::with_capacity(raw.len());
        for edge in raw {
            if self.needs_cell_meta && !self.visited.contains(&edge.to_cell_id) {
                if self.is_excluded(&edge.to_cell_id)? {
                    continue;
                }
                if !self.input.preferred_context_ids.is_empty() {
                    let _ = self.load_cell_cached(&edge.to_cell_id)?;
                }
            }
            edges.push(edge);
        }
        let at_depth_limit = self.input.max_depth.is_some_and(|max| depth >= max);
        if at_depth_limit {
            if edges
                .iter()
                .any(|edge| !self.visited.contains(&edge.to_cell_id))
            {
                self.truncated = true;
                self.frontier.insert(cell_id.clone());
            }
            self.raw_edges.insert(cell_id, edges);
            return Ok(());
        }
        self.admit_neighbors(&cell_id, depth, &edges);
        self.raw_edges.insert(cell_id, edges);
        Ok(())
    }

    fn admit_neighbors(&mut self, cell_id: &Id, depth: usize, edges: &[GraphEdge]) {
        let ordered = self.order_candidate_edges(edges);
        let mut hit_cap = false;
        for edge in ordered {
            if self.visited.contains(&edge.to_cell_id) {
                continue;
            }
            if self.at_cell_cap() {
                self.truncated = true;
                hit_cap = true;
                continue;
            }
            self.visited.insert(edge.to_cell_id.clone());
            self.impact_cone_cell_ids.push(edge.to_cell_id.clone());
            self.queue.push_back((edge.to_cell_id.clone(), depth + 1));
        }
        if hit_cap {
            self.frontier.insert(cell_id.clone());
        }
    }

    fn order_candidate_edges<'e>(&self, edges: &'e [GraphEdge]) -> Vec<&'e GraphEdge> {
        let mut ordered: Vec<&GraphEdge> = edges.iter().collect();
        if !self.input.preferred_context_ids.is_empty() {
            ordered.sort_by(|left, right| {
                let lp = self.is_preferred_cached(&left.to_cell_id);
                let rp = self.is_preferred_cached(&right.to_cell_id);
                rp.cmp(&lp)
                    .then_with(|| left.to_cell_id.cmp(&right.to_cell_id))
                    .then_with(|| left.incidence_id.cmp(&right.incidence_id))
            });
        }
        ordered
    }

    fn at_cell_cap(&self) -> bool {
        self.input
            .max_cells
            .is_some_and(|cap| self.visited.len() >= cap)
    }

    fn into_report(self) -> SubgraphAnalyticsReport {
        let view = build_induced_view(&self.visited, &self.raw_edges);
        let preferred_set = self.preferred_cell_set();
        let mut dominators = dominator_candidates(&view, &self.admitted_seeds);
        prioritize_dominators(&mut dominators, &preferred_set);
        let mut boundary_cell_ids =
            build_boundary_cell_ids(&self.visited, &self.raw_edges, &self.frontier);
        prioritize_ids(&mut boundary_cell_ids, &preferred_set);
        let summary_cell_ids = build_summary_cell_ids(
            &dominators,
            &boundary_cell_ids,
            &self.admitted_seeds,
            self.input.summary_limit,
        );
        let articulation_cell_ids = articulation_cells(&view);
        let bridge_incidence_ids = bridge_incidences(&view);
        let min_cut_cell_sets = bounded_min_cut_cell_sets(&view, &self.admitted_seeds, 3, 48);
        SubgraphAnalyticsReport {
            space_id: self.input.space_id.clone(),
            seed_cell_ids: self.input.seed_cell_ids.clone(),
            impact_cone_cell_ids: self.impact_cone_cell_ids,
            truncated: self.truncated,
            frontier_cell_ids: self.frontier.into_iter().collect(),
            dominator_candidates: dominators,
            boundary_cell_ids,
            summary_cell_ids,
            articulation_cell_ids,
            bridge_incidence_ids,
            min_cut_cell_sets,
        }
    }

    fn preferred_cell_set(&self) -> BTreeSet<Id> {
        if self.input.preferred_context_ids.is_empty() {
            return BTreeSet::new();
        }
        self.visited
            .iter()
            .filter(|id| self.is_preferred_cached(id))
            .cloned()
            .collect()
    }
}

fn prioritize_dominators(dominators: &mut [GraphDominatorCandidate], preferred_set: &BTreeSet<Id>) {
    if preferred_set.is_empty() {
        return;
    }
    dominators.sort_by(|left, right| {
        let lp = preferred_set.contains(&left.dominator_cell_id);
        let rp = preferred_set.contains(&right.dominator_cell_id);
        rp.cmp(&lp)
            .then_with(|| {
                right
                    .dominated_cell_ids
                    .len()
                    .cmp(&left.dominated_cell_ids.len())
            })
            .then_with(|| left.dominator_cell_id.cmp(&right.dominator_cell_id))
    });
}

fn prioritize_ids(ids: &mut [Id], preferred_set: &BTreeSet<Id>) {
    if preferred_set.is_empty() {
        return;
    }
    ids.sort_by(|left, right| {
        let lp = preferred_set.contains(left);
        let rp = preferred_set.contains(right);
        rp.cmp(&lp).then_with(|| left.cmp(right))
    });
}

fn sorted_incident_edges<S: SpaceReader + ?Sized>(
    store: &S,
    input: &SubgraphAnalyticsInput,
    cell_id: &Id,
) -> Result<Vec<GraphEdge>> {
    let incidences = store.incident_edges(
        &input.space_id,
        cell_id,
        input.direction,
        &input.relation_types,
    )?;
    let mut edges: Vec<GraphEdge> = incidences
        .iter()
        .filter_map(|incidence| {
            let to_cell_id = target_for_incidence(cell_id, incidence, input.direction)?;
            Some(GraphEdge {
                incidence_id: incidence.id.clone(),
                to_cell_id,
            })
        })
        .collect();
    edges.sort_by(|left, right| {
        left.to_cell_id
            .cmp(&right.to_cell_id)
            .then_with(|| left.incidence_id.cmp(&right.incidence_id))
    });
    Ok(edges)
}

fn target_for_incidence(
    cell_id: &Id,
    incidence: &Incidence,
    direction: TraversalDirection,
) -> Option<Id> {
    let undirected = incidence.orientation == IncidenceOrientation::Undirected;
    let allow_outgoing = undirected
        || matches!(
            direction,
            TraversalDirection::Outgoing | TraversalDirection::Both
        );
    let allow_incoming = undirected
        || matches!(
            direction,
            TraversalDirection::Incoming | TraversalDirection::Both
        );
    if allow_outgoing && &incidence.from_cell_id == cell_id {
        Some(incidence.to_cell_id.clone())
    } else if allow_incoming && &incidence.to_cell_id == cell_id {
        Some(incidence.from_cell_id.clone())
    } else {
        None
    }
}

fn build_induced_view(
    visited: &BTreeSet<Id>,
    raw_edges: &BTreeMap<Id, Vec<GraphEdge>>,
) -> GraphView {
    let adjacency = visited
        .iter()
        .map(|cell_id| {
            let edges = raw_edges
                .get(cell_id)
                .map(|items| {
                    items
                        .iter()
                        .filter(|edge| visited.contains(&edge.to_cell_id))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            (cell_id.clone(), edges)
        })
        .collect();
    GraphView::from_adjacency(adjacency)
}

fn build_boundary_cell_ids(
    visited: &BTreeSet<Id>,
    raw_edges: &BTreeMap<Id, Vec<GraphEdge>>,
    frontier: &BTreeSet<Id>,
) -> Vec<Id> {
    let mut boundary = frontier.clone();
    for (cell_id, edges) in raw_edges {
        if edges.iter().any(|edge| !visited.contains(&edge.to_cell_id)) {
            boundary.insert(cell_id.clone());
        }
    }
    boundary.into_iter().collect()
}

fn build_summary_cell_ids(
    dominators: &[GraphDominatorCandidate],
    boundary_cell_ids: &[Id],
    admitted_seeds: &[Id],
    summary_limit: Option<usize>,
) -> Vec<Id> {
    let mut seen = BTreeSet::new();
    let mut summary = Vec::new();
    let limit = summary_limit.unwrap_or(usize::MAX);
    let candidates = dominators
        .iter()
        .map(|candidate| &candidate.dominator_cell_id)
        .chain(boundary_cell_ids.iter())
        .chain(admitted_seeds.iter());
    for cell_id in candidates {
        if summary.len() >= limit {
            break;
        }
        if seen.insert(cell_id.clone()) {
            summary.push(cell_id.clone());
        }
    }
    summary
}

#[cfg(test)]
#[path = "subgraph_tests.rs"]
mod tests;
