//! Finite graph analytics over selected HigherGraphen incidence views.

use super::{malformed, InMemorySpaceStore, Incidence, IncidenceOrientation, SpaceReader};
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Bounded graph analytics input over one space.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphAnalyticsInput {
    /// Space to analyze.
    pub space_id: Id,
    /// Seed cells for the impact cone. Empty means the cone is not computed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types. Empty means any relation type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Direction used for the impact cone.
    pub direction: TraversalDirection,
    /// Optional maximum impact-cone traversal depth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
}

impl GraphAnalyticsInput {
    /// Creates graph analytics input for a space.
    #[must_use]
    pub fn new(space_id: Id) -> Self {
        Self {
            space_id,
            seed_cell_ids: Vec::new(),
            relation_types: Vec::new(),
            direction: TraversalDirection::Both,
            max_depth: None,
        }
    }

    /// Returns this input with impact-cone seed cells.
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

    /// Returns this input with an impact-cone direction.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Returns this input with a maximum impact-cone depth.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = Some(max_depth);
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

impl<'de> Deserialize<'de> for GraphAnalyticsInput {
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
            max_depth: Option<usize>,
        }

        let wire = Wire::deserialize(deserializer)?;
        let mut input = Self {
            space_id: wire.space_id,
            seed_cell_ids: wire.seed_cell_ids,
            relation_types: wire.relation_types,
            direction: wire.direction,
            max_depth: wire.max_depth,
        };
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}

/// Connected component in the selected traversal graph view.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphAnalyticsComponent {
    /// Deterministic representative cell.
    pub representative_cell_id: Id,
    /// Cells in the component.
    pub cell_ids: Vec<Id>,
}

/// Degree-style bounded centrality score in the selected graph view.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphCentralityScore {
    /// Cell scored.
    pub cell_id: Id,
    /// Number of selected outgoing neighbor steps from this cell.
    pub outgoing_degree: usize,
}

/// Dominator-style candidate computed from a single seed cell.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphDominatorCandidate {
    /// Cell whose removal disconnects downstream reachable cells from the seed.
    pub dominator_cell_id: Id,
    /// Reachable cells that become unreachable from the seed after removing the dominator.
    pub dominated_cell_ids: Vec<Id>,
}

/// Finite graph analytics report.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphAnalyticsReport {
    /// Space analyzed.
    pub space_id: Id,
    /// Seed cells used by impact-cone traversal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Impact cone from seed cells in traversal order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub impact_cone_cell_ids: Vec<Id>,
    /// Articulation cells in the selected traversal view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub articulation_cell_ids: Vec<Id>,
    /// Bridge incidences in the selected traversal view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bridge_incidence_ids: Vec<Id>,
    /// Connected components in the selected traversal view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connected_components: Vec<GraphAnalyticsComponent>,
    /// Strongly connected components in the selected directed traversal view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strongly_connected_components: Vec<GraphAnalyticsComponent>,
    /// Cells ranked by selected outgoing degree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub centrality_scores: Vec<GraphCentralityScore>,
    /// Cell cut candidates in the selected traversal view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cut_cell_candidate_ids: Vec<Id>,
    /// Dominator candidates from a single seed cell when exactly one seed is supplied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dominator_candidates: Vec<GraphDominatorCandidate>,
    /// Minimum vertex-cut candidates between two seed cells when exactly two seeds are supplied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub min_cut_cell_sets: Vec<Vec<Id>>,
}

/// Runs finite graph analytics over one selected incidence view on any [`SpaceReader`].
pub fn analyze_graph_in<S: SpaceReader + ?Sized>(
    store: &S,
    input: &GraphAnalyticsInput,
) -> Result<GraphAnalyticsReport> {
    let mut input = input.clone();
    input.validate()?;
    require_analytics_space(store, &input.space_id)?;
    for seed_cell_id in &input.seed_cell_ids {
        require_analytics_seed(store, seed_cell_id, &input.space_id)?;
    }
    let cell_ids: Vec<Id> = store
        .list_cells_in_space(&input.space_id)?
        .into_iter()
        .map(|cell| cell.id)
        .collect();
    let view = GraphView::from_reader(store, &input, &cell_ids)?;
    Ok(build_analytics_report(&view, input))
}

pub(super) fn require_analytics_space<S: SpaceReader + ?Sized>(
    store: &S,
    space_id: &Id,
) -> Result<()> {
    if store.get_space(space_id)?.is_some() {
        Ok(())
    } else {
        Err(malformed(
            "space_id",
            format!("identifier {space_id} does not exist in the store"),
        ))
    }
}

pub(super) fn require_analytics_seed<S: SpaceReader + ?Sized>(
    store: &S,
    seed_cell_id: &Id,
    space_id: &Id,
) -> Result<()> {
    let cell = store.get_cell(seed_cell_id)?.ok_or_else(|| {
        malformed(
            "seed_cell_ids",
            format!("identifier {seed_cell_id} does not exist"),
        )
    })?;
    if &cell.space_id == space_id {
        Ok(())
    } else {
        Err(malformed(
            "seed_cell_ids",
            format!(
                "identifier {seed_cell_id} belongs to space {}, expected {space_id}",
                cell.space_id
            ),
        ))
    }
}

fn build_analytics_report(view: &GraphView, input: GraphAnalyticsInput) -> GraphAnalyticsReport {
    let impact_cone_cell_ids = impact_cone(view, &input);
    let connected_components = connected_components(view);
    let strongly_connected_components = strongly_connected_components(view);
    let articulation_cell_ids = articulation_cells(view);
    let bridge_incidence_ids = bridge_incidences(view);
    let centrality_scores = centrality_scores(view);
    let cut_cell_candidate_ids = articulation_cell_ids.clone();
    let dominator_candidates = dominator_candidates(view, &input.seed_cell_ids);
    let min_cut_cell_sets = min_cut_cell_sets(view, &input.seed_cell_ids);
    GraphAnalyticsReport {
        space_id: input.space_id,
        seed_cell_ids: input.seed_cell_ids,
        impact_cone_cell_ids,
        articulation_cell_ids,
        bridge_incidence_ids,
        connected_components,
        strongly_connected_components,
        centrality_scores,
        cut_cell_candidate_ids,
        dominator_candidates,
        min_cut_cell_sets,
    }
}

impl InMemorySpaceStore {
    /// Runs finite graph analytics over one selected incidence view.
    pub fn analyze_graph(&self, input: &GraphAnalyticsInput) -> Result<GraphAnalyticsReport> {
        analyze_graph_in(self, input)
    }
}

#[derive(Clone, Debug)]
pub(super) struct GraphView {
    adjacency: BTreeMap<Id, Vec<GraphEdge>>,
}

impl GraphView {
    pub(super) fn from_adjacency(adjacency: BTreeMap<Id, Vec<GraphEdge>>) -> Self {
        Self { adjacency }
    }

    fn from_reader<S: SpaceReader + ?Sized>(
        store: &S,
        input: &GraphAnalyticsInput,
        cell_ids: &[Id],
    ) -> Result<Self> {
        let allowed_relation_types: BTreeSet<&str> =
            input.relation_types.iter().map(String::as_str).collect();
        let mut adjacency: BTreeMap<Id, Vec<GraphEdge>> = cell_ids
            .iter()
            .map(|cell_id| (cell_id.clone(), Vec::new()))
            .collect();
        for incidence in store.list_incidences_in_space(&input.space_id)? {
            insert_view_edge(
                &mut adjacency,
                &incidence,
                input.direction,
                &allowed_relation_types,
            );
        }
        for edges in adjacency.values_mut() {
            edges.sort_by(|left, right| {
                left.to_cell_id
                    .cmp(&right.to_cell_id)
                    .then_with(|| left.incidence_id.cmp(&right.incidence_id))
            });
        }
        Ok(Self { adjacency })
    }

    fn neighbors(&self, cell_id: &Id) -> Vec<GraphEdge> {
        self.adjacency.get(cell_id).cloned().unwrap_or_default()
    }
}

fn insert_view_edge(
    adjacency: &mut BTreeMap<Id, Vec<GraphEdge>>,
    incidence: &Incidence,
    direction: TraversalDirection,
    allowed_relation_types: &BTreeSet<&str>,
) {
    if !allowed_relation_types.is_empty()
        && !allowed_relation_types.contains(incidence.relation_type.as_str())
    {
        return;
    }
    let undirected = incidence.orientation == IncidenceOrientation::Undirected;
    if matches!(
        direction,
        TraversalDirection::Outgoing | TraversalDirection::Both
    ) || undirected
    {
        adjacency
            .entry(incidence.from_cell_id.clone())
            .or_default()
            .push(GraphEdge {
                incidence_id: incidence.id.clone(),
                to_cell_id: incidence.to_cell_id.clone(),
            });
    }
    if matches!(
        direction,
        TraversalDirection::Incoming | TraversalDirection::Both
    ) || undirected
    {
        adjacency
            .entry(incidence.to_cell_id.clone())
            .or_default()
            .push(GraphEdge {
                incidence_id: incidence.id.clone(),
                to_cell_id: incidence.from_cell_id.clone(),
            });
    }
}

#[derive(Clone, Debug)]
pub(super) struct GraphEdge {
    pub(super) incidence_id: Id,
    pub(super) to_cell_id: Id,
}

fn impact_cone(view: &GraphView, input: &GraphAnalyticsInput) -> Vec<Id> {
    if input.seed_cell_ids.is_empty() {
        return Vec::new();
    }

    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    for seed_cell_id in &input.seed_cell_ids {
        if visited.insert(seed_cell_id.clone()) {
            ordered.push(seed_cell_id.clone());
            queue.push_back((seed_cell_id.clone(), 0usize));
        }
    }

    while let Some((cell_id, depth)) = queue.pop_front() {
        if input.max_depth.is_some_and(|max_depth| depth >= max_depth) {
            continue;
        }
        for edge in view.neighbors(&cell_id) {
            if visited.insert(edge.to_cell_id.clone()) {
                ordered.push(edge.to_cell_id.clone());
                queue.push_back((edge.to_cell_id, depth + 1));
            }
        }
    }

    ordered
}

fn connected_components(view: &GraphView) -> Vec<GraphAnalyticsComponent> {
    let mut remaining = view.adjacency.keys().cloned().collect::<BTreeSet<_>>();
    let mut components = Vec::new();

    while let Some(start) = remaining.iter().next().cloned() {
        let mut queue = VecDeque::from([start.clone()]);
        let mut component = BTreeSet::from([start.clone()]);
        remaining.remove(&start);

        while let Some(cell_id) = queue.pop_front() {
            for edge in view.neighbors(&cell_id) {
                if remaining.remove(&edge.to_cell_id) {
                    component.insert(edge.to_cell_id.clone());
                    queue.push_back(edge.to_cell_id);
                }
            }
        }

        let cell_ids = component.into_iter().collect::<Vec<_>>();
        components.push(GraphAnalyticsComponent {
            representative_cell_id: cell_ids[0].clone(),
            cell_ids,
        });
    }

    components
}

fn strongly_connected_components(view: &GraphView) -> Vec<GraphAnalyticsComponent> {
    let mut remaining = view.adjacency.keys().cloned().collect::<BTreeSet<_>>();
    let mut components = Vec::new();

    while let Some(start) = remaining.iter().next().cloned() {
        let forward = reachable_cells(view, &start);
        let component = forward
            .iter()
            .filter(|cell_id| reachable_cells(view, cell_id).contains(&start))
            .cloned()
            .collect::<BTreeSet<_>>();
        for cell_id in &component {
            remaining.remove(cell_id);
        }
        let cell_ids = component.into_iter().collect::<Vec<_>>();
        components.push(GraphAnalyticsComponent {
            representative_cell_id: cell_ids[0].clone(),
            cell_ids,
        });
    }

    components
}

fn reachable_cells(view: &GraphView, start: &Id) -> BTreeSet<Id> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::from([start.clone()]);
    while let Some(cell_id) = queue.pop_front() {
        if !visited.insert(cell_id.clone()) {
            continue;
        }
        for edge in view.neighbors(&cell_id) {
            queue.push_back(edge.to_cell_id);
        }
    }
    visited
}

pub(super) fn articulation_cells(view: &GraphView) -> Vec<Id> {
    let baseline = connected_components(view).len();
    view.adjacency
        .keys()
        .filter(|cell_id| {
            let reduced = remove_cell(view, cell_id);
            connected_components(&reduced).len() > baseline
        })
        .cloned()
        .collect()
}

pub(super) fn bridge_incidences(view: &GraphView) -> Vec<Id> {
    let baseline = connected_components(view).len();
    let incidence_ids = view
        .adjacency
        .values()
        .flat_map(|edges| edges.iter().map(|edge| edge.incidence_id.clone()))
        .collect::<BTreeSet<_>>();

    incidence_ids
        .into_iter()
        .filter(|incidence_id| {
            let reduced = remove_incidence(view, incidence_id);
            connected_components(&reduced).len() > baseline
        })
        .collect()
}

fn centrality_scores(view: &GraphView) -> Vec<GraphCentralityScore> {
    let mut scores = view
        .adjacency
        .iter()
        .map(|(cell_id, edges)| GraphCentralityScore {
            cell_id: cell_id.clone(),
            outgoing_degree: edges.len(),
        })
        .collect::<Vec<_>>();
    scores.sort_by(|left, right| {
        right
            .outgoing_degree
            .cmp(&left.outgoing_degree)
            .then_with(|| left.cell_id.cmp(&right.cell_id))
    });
    scores
}

pub(super) fn dominator_candidates(
    view: &GraphView,
    seed_cell_ids: &[Id],
) -> Vec<GraphDominatorCandidate> {
    let [seed_cell_id] = seed_cell_ids else {
        return Vec::new();
    };
    let baseline = reachable_cells(view, seed_cell_id);
    let mut candidates = Vec::new();
    for candidate_id in baseline.iter().filter(|cell_id| *cell_id != seed_cell_id) {
        let reduced = remove_cell(view, candidate_id);
        let reachable_without_candidate = reachable_cells(&reduced, seed_cell_id);
        let dominated_cell_ids = baseline
            .difference(&reachable_without_candidate)
            .filter(|cell_id| *cell_id != candidate_id)
            .cloned()
            .collect::<Vec<_>>();
        if !dominated_cell_ids.is_empty() {
            candidates.push(GraphDominatorCandidate {
                dominator_cell_id: candidate_id.clone(),
                dominated_cell_ids,
            });
        }
    }
    candidates.sort_by(|left, right| {
        right
            .dominated_cell_ids
            .len()
            .cmp(&left.dominated_cell_ids.len())
            .then_with(|| left.dominator_cell_id.cmp(&right.dominator_cell_id))
    });
    candidates
}

pub(super) fn bounded_min_cut_cell_sets(
    view: &GraphView,
    seed_cell_ids: &[Id],
    max_cut_size: usize,
    max_vertices: usize,
) -> Vec<Vec<Id>> {
    let [first_id, second_id] = seed_cell_ids else {
        return Vec::new();
    };
    if view.adjacency.len() > max_vertices || max_cut_size == 0 {
        return Vec::new();
    }
    let (source_id, target_id) = if reachable_cells(view, first_id).contains(second_id) {
        (first_id, second_id)
    } else if reachable_cells(view, second_id).contains(first_id) {
        (second_id, first_id)
    } else {
        return vec![Vec::new()];
    };
    let candidates = view
        .adjacency
        .keys()
        .filter(|cell_id| *cell_id != source_id && *cell_id != target_id)
        .cloned()
        .collect::<Vec<_>>();
    let cap = max_cut_size.min(candidates.len());
    for size in 1..=cap {
        let mut cuts = Vec::new();
        let search = CutSearch {
            view,
            source_id,
            target_id,
            candidates: &candidates,
            target_size: size,
        };
        search.collect(0, &mut Vec::new(), &mut cuts);
        if !cuts.is_empty() {
            return cuts;
        }
    }
    Vec::new()
}

fn min_cut_cell_sets(view: &GraphView, seed_cell_ids: &[Id]) -> Vec<Vec<Id>> {
    let [source_id, target_id] = seed_cell_ids else {
        return Vec::new();
    };
    if !reachable_cells(view, source_id).contains(target_id) {
        return vec![Vec::new()];
    }
    let candidates = view
        .adjacency
        .keys()
        .filter(|cell_id| *cell_id != source_id && *cell_id != target_id)
        .cloned()
        .collect::<Vec<_>>();
    for size in 1..=candidates.len() {
        let mut cuts = Vec::new();
        let search = CutSearch {
            view,
            source_id,
            target_id,
            candidates: &candidates,
            target_size: size,
        };
        search.collect(0, &mut Vec::new(), &mut cuts);
        if !cuts.is_empty() {
            return cuts;
        }
    }
    Vec::new()
}

struct CutSearch<'a> {
    view: &'a GraphView,
    source_id: &'a Id,
    target_id: &'a Id,
    candidates: &'a [Id],
    target_size: usize,
}

impl CutSearch<'_> {
    fn collect(&self, start_index: usize, selected: &mut Vec<Id>, cuts: &mut Vec<Vec<Id>>) {
        if selected.len() == self.target_size {
            let reduced = selected.iter().fold(self.view.clone(), |current, cell_id| {
                remove_cell(&current, cell_id)
            });
            if !reachable_cells(&reduced, self.source_id).contains(self.target_id) {
                cuts.push(selected.clone());
            }
            return;
        }
        for index in start_index..self.candidates.len() {
            selected.push(self.candidates[index].clone());
            self.collect(index + 1, selected, cuts);
            selected.pop();
        }
    }
}

fn remove_cell(view: &GraphView, removed_cell_id: &Id) -> GraphView {
    let adjacency = view
        .adjacency
        .iter()
        .filter(|(cell_id, _)| *cell_id != removed_cell_id)
        .map(|(cell_id, edges)| {
            (
                cell_id.clone(),
                edges
                    .iter()
                    .filter(|edge| &edge.to_cell_id != removed_cell_id)
                    .cloned()
                    .collect(),
            )
        })
        .collect();
    GraphView { adjacency }
}

fn remove_incidence(view: &GraphView, removed_incidence_id: &Id) -> GraphView {
    let adjacency = view
        .adjacency
        .iter()
        .map(|(cell_id, edges)| {
            (
                cell_id.clone(),
                edges
                    .iter()
                    .filter(|edge| &edge.incidence_id != removed_incidence_id)
                    .cloned()
                    .collect(),
            )
        })
        .collect();
    GraphView { adjacency }
}

pub(super) fn required_text(field: &'static str, value: impl Into<String>) -> Result<String> {
    let normalized = value.into().trim().to_owned();
    if normalized.is_empty() {
        Err(malformed(field, "value must not be empty after trimming"))
    } else {
        Ok(normalized)
    }
}

pub(super) fn unique_ids(ids: impl IntoIterator<Item = Id>) -> Vec<Id> {
    ids.into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn unique_texts(values: impl IntoIterator<Item = String>) -> Vec<String> {
    values
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "graph_analytics_tests.rs"]
mod tests;
