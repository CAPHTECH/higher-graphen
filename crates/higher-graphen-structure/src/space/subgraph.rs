//! Bounded local-subgraph analytics over any [`SpaceReader`].

use super::graph_analytics::{
    dominator_candidates, require_analytics_seed, require_analytics_space, required_text,
    unique_ids, unique_texts, GraphDominatorCandidate, GraphEdge, GraphView,
};
use super::{InMemorySpaceStore, Incidence, IncidenceOrientation, SpaceReader};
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

    fn validate(&mut self) -> Result<()> {
        self.seed_cell_ids = unique_ids(std::mem::take(&mut self.seed_cell_ids));
        self.relation_types = self
            .relation_types
            .drain(..)
            .map(|relation_type| required_text("relation_types", relation_type))
            .collect::<Result<Vec<_>>>()?;
        self.relation_types = unique_texts(std::mem::take(&mut self.relation_types));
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
}

impl<'a, S: SpaceReader + ?Sized> SubgraphExpansion<'a, S> {
    fn new(store: &'a S, input: &'a SubgraphAnalyticsInput) -> Self {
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

    fn expand_cell(&mut self, cell_id: Id, depth: usize) -> Result<()> {
        let edges = sorted_incident_edges(self.store, self.input, &cell_id)?;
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
        let mut hit_cap = false;
        for edge in edges {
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

    fn at_cell_cap(&self) -> bool {
        self.input
            .max_cells
            .is_some_and(|cap| self.visited.len() >= cap)
    }

    fn into_report(self) -> SubgraphAnalyticsReport {
        let view = build_induced_view(&self.visited, &self.raw_edges);
        let dominators = dominator_candidates(&view, &self.admitted_seeds);
        let boundary_cell_ids =
            build_boundary_cell_ids(&self.visited, &self.raw_edges, &self.frontier);
        let summary_cell_ids = build_summary_cell_ids(
            &dominators,
            &boundary_cell_ids,
            &self.admitted_seeds,
            self.input.summary_limit,
        );
        SubgraphAnalyticsReport {
            space_id: self.input.space_id.clone(),
            seed_cell_ids: self.input.seed_cell_ids.clone(),
            impact_cone_cell_ids: self.impact_cone_cell_ids,
            truncated: self.truncated,
            frontier_cell_ids: self.frontier.into_iter().collect(),
            dominator_candidates: dominators,
            boundary_cell_ids,
            summary_cell_ids,
        }
    }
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
