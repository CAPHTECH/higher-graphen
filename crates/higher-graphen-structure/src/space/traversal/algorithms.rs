use super::{
    malformed, CycleSearchOptions, GraphPath, NormalizedCellPattern, NormalizedCycleSearchOptions,
    NormalizedPathPattern, NormalizedPathPatternSegment, NormalizedTraversalOptions, PathPattern,
    PathPatternMatch, PathStep, ReachabilityQuery, ReachabilityResult, TraversalDirection,
};
use crate::space::{Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, SpaceReader};
use crate::topology::SimpleCycleIndicator;
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Returns the shortest path witness for a reachability query over any [`SpaceReader`].
pub fn reachable_in<S: SpaceReader + ?Sized>(
    store: &S,
    query: &ReachabilityQuery,
) -> Result<ReachabilityResult> {
    require_cell_in_space(store, "from_cell_id", &query.from_cell_id, &query.space_id)?;
    require_cell_in_space(store, "to_cell_id", &query.to_cell_id, &query.space_id)?;
    let options = NormalizedTraversalOptions::try_from(&query.options)?;

    if query.from_cell_id == query.to_cell_id {
        return Ok(reachable_result(
            query,
            GraphPath::new(query.from_cell_id.clone()),
        ));
    }

    let mut search = ReachabilitySearch::new(store, query, &options);
    search.run()
}

/// Returns simple paths between query endpoints over any [`SpaceReader`].
pub fn walk_paths_in<S: SpaceReader + ?Sized>(
    store: &S,
    query: &ReachabilityQuery,
) -> Result<Vec<GraphPath>> {
    require_cell_in_space(store, "from_cell_id", &query.from_cell_id, &query.space_id)?;
    require_cell_in_space(store, "to_cell_id", &query.to_cell_id, &query.space_id)?;
    let options = NormalizedTraversalOptions::try_from(&query.options)?;
    let max_depth = match options.max_depth {
        Some(limit) => limit,
        None => store
            .count_cells_in_space(&query.space_id)?
            .saturating_sub(1),
    };

    let mut walker = PathWalker::new(store, query, &options, max_depth);
    walker.run()
}

/// Returns simple directed cycles over incidence `from_cell_id -> to_cell_id` edges.
pub fn find_simple_cycles_in<S: SpaceReader + ?Sized>(
    store: &S,
    space_id: &Id,
    options: &CycleSearchOptions,
) -> Result<Vec<SimpleCycleIndicator>> {
    require_space(store, space_id)?;
    let options = NormalizedCycleSearchOptions::try_from(options)?;
    let mut search = SimpleCycleSearch::new(store, space_id, &options)?;
    Ok(search.run())
}

/// Returns paths that satisfy a fixed layer-by-layer path pattern over any [`SpaceReader`].
pub fn matches_path_pattern_in<S: SpaceReader + ?Sized>(
    store: &S,
    pattern: &PathPattern,
) -> Result<Vec<PathPatternMatch>> {
    let pattern = NormalizedPathPattern::try_from(pattern)?;
    require_space(store, &pattern.space_id)?;
    if let Some(cell_id) = &pattern.start.cell_id {
        require_cell_in_space(store, "start.cell_id", cell_id, &pattern.space_id)?;
    }

    let mut matcher = PathPatternMatcher::new(store, &pattern);
    matcher.run()
}

impl InMemorySpaceStore {
    /// Returns the shortest path witness for a reachability query, if one exists.
    pub fn reachable(&self, query: &ReachabilityQuery) -> Result<ReachabilityResult> {
        reachable_in(self, query)
    }

    /// Returns simple paths between the query endpoints.
    pub fn walk_paths(&self, query: &ReachabilityQuery) -> Result<Vec<GraphPath>> {
        walk_paths_in(self, query)
    }

    /// Returns simple directed cycles over incidence `from_cell_id -> to_cell_id` edges.
    pub fn find_simple_cycles(
        &self,
        space_id: &Id,
        options: &CycleSearchOptions,
    ) -> Result<Vec<SimpleCycleIndicator>> {
        find_simple_cycles_in(self, space_id, options)
    }

    /// Returns paths that satisfy a fixed layer-by-layer path pattern.
    pub fn matches_path_pattern(&self, pattern: &PathPattern) -> Result<Vec<PathPatternMatch>> {
        matches_path_pattern_in(self, pattern)
    }
}

fn require_space<S: SpaceReader + ?Sized>(store: &S, space_id: &Id) -> Result<()> {
    if store.get_space(space_id)?.is_some() {
        Ok(())
    } else {
        Err(malformed(
            "space_id",
            format!("identifier {space_id} does not exist in the store"),
        ))
    }
}

fn require_cell_in_space<S: SpaceReader + ?Sized>(
    store: &S,
    field: &str,
    cell_id: &Id,
    space_id: &Id,
) -> Result<Cell> {
    let cell = store
        .get_cell(cell_id)?
        .ok_or_else(|| malformed(field, format!("identifier {cell_id} does not exist")))?;
    if &cell.space_id == space_id {
        Ok(cell)
    } else {
        Err(malformed(
            field,
            format!("identifier {cell_id} belongs to space {}", cell.space_id),
        ))
    }
}

fn cells_matching<S: SpaceReader + ?Sized>(
    store: &S,
    space_id: &Id,
    pattern: &NormalizedCellPattern,
) -> Result<Vec<Cell>> {
    if let Some(cell_id) = &pattern.cell_id {
        return Ok(store
            .get_cell(cell_id)?
            .filter(|cell| &cell.space_id == space_id && pattern.matches(cell))
            .into_iter()
            .collect());
    }
    Ok(store
        .list_cells_in_space(space_id)?
        .into_iter()
        .filter(|cell| pattern.matches(cell))
        .collect())
}

fn neighbor_steps<S: SpaceReader + ?Sized>(
    store: &S,
    space_id: &Id,
    current_cell_id: &Id,
    options: &NormalizedTraversalOptions,
) -> Result<Vec<PathStep>> {
    let rels = options.relation_type_list();
    let incidences = store.incident_edges(space_id, current_cell_id, options.direction, &rels)?;
    Ok(incidences
        .iter()
        .filter_map(|incidence| step_from_incidence(current_cell_id, incidence, options))
        .collect())
}

#[derive(Clone, Debug)]
struct CycleEdge {
    incidence_id: Id,
    to_cell_id: Id,
}

struct SimpleCycleSearch<'a> {
    options: &'a NormalizedCycleSearchOptions,
    cell_ids: Vec<Id>,
    adjacency: BTreeMap<Id, Vec<CycleEdge>>,
    cycles: Vec<SimpleCycleIndicator>,
    seen_cycles: BTreeSet<(Vec<Id>, Vec<Id>)>,
}

impl<'a> SimpleCycleSearch<'a> {
    fn new<S: SpaceReader + ?Sized>(
        store: &S,
        space_id: &Id,
        options: &'a NormalizedCycleSearchOptions,
    ) -> Result<Self> {
        let mut cell_ids: Vec<Id> = store
            .list_cells_in_space(space_id)?
            .into_iter()
            .map(|cell| cell.id)
            .collect();
        cell_ids.sort();
        let adjacency = directed_adjacency(store, space_id, &cell_ids, options)?;
        Ok(Self {
            options,
            cell_ids,
            adjacency,
            cycles: Vec::new(),
            seen_cycles: BTreeSet::new(),
        })
    }

    fn run(&mut self) -> Vec<SimpleCycleIndicator> {
        let starts = self.cell_ids.clone();
        for start_cell_id in starts {
            if self.has_enough_cycles() {
                break;
            }
            let mut visited = BTreeSet::from([start_cell_id.clone()]);
            self.visit(
                &start_cell_id,
                &start_cell_id,
                &mut vec![start_cell_id.clone()],
                &mut Vec::new(),
                &mut visited,
            );
        }
        self.cycles.clone()
    }

    fn visit(
        &mut self,
        start_cell_id: &Id,
        current_cell_id: &Id,
        vertex_cell_ids: &mut Vec<Id>,
        edge_cell_ids: &mut Vec<Id>,
        visited: &mut BTreeSet<Id>,
    ) {
        if self.has_enough_cycles() {
            return;
        }
        let outgoing_edges = self
            .adjacency
            .get(current_cell_id)
            .cloned()
            .unwrap_or_default();
        for edge in outgoing_edges {
            if self.has_enough_cycles() {
                return;
            }
            self.visit_edge(start_cell_id, edge, vertex_cell_ids, edge_cell_ids, visited);
        }
    }

    fn visit_edge(
        &mut self,
        start_cell_id: &Id,
        edge: CycleEdge,
        vertex_cell_ids: &mut Vec<Id>,
        edge_cell_ids: &mut Vec<Id>,
        visited: &mut BTreeSet<Id>,
    ) {
        if self.exceeds_max_path_length(edge_cell_ids.len() + 1) {
            return;
        }
        if &edge.to_cell_id == start_cell_id {
            self.record_cycle(vertex_cell_ids, edge_cell_ids, edge.incidence_id);
            return;
        }
        if &edge.to_cell_id < start_cell_id || visited.contains(&edge.to_cell_id) {
            return;
        }
        visited.insert(edge.to_cell_id.clone());
        vertex_cell_ids.push(edge.to_cell_id.clone());
        edge_cell_ids.push(edge.incidence_id);
        let next_cell_id = vertex_cell_ids.last().expect("just pushed vertex").clone();
        self.visit(
            start_cell_id,
            &next_cell_id,
            vertex_cell_ids,
            edge_cell_ids,
            visited,
        );
        let removed_cell_id = vertex_cell_ids.pop().expect("visited vertex should exist");
        visited.remove(&removed_cell_id);
        edge_cell_ids.pop();
    }

    fn record_cycle(
        &mut self,
        vertex_cell_ids: &[Id],
        path_edge_cell_ids: &[Id],
        witness_edge_id: Id,
    ) {
        let mut edge_cell_ids = path_edge_cell_ids.to_vec();
        edge_cell_ids.push(witness_edge_id.clone());
        let key = (vertex_cell_ids.to_vec(), edge_cell_ids.clone());
        if !self.seen_cycles.insert(key) {
            return;
        }
        self.cycles.push(SimpleCycleIndicator {
            witness_edge_id,
            vertex_cell_ids: vertex_cell_ids.to_vec(),
            edge_cell_ids,
        });
    }

    fn exceeds_max_path_length(&self, length: usize) -> bool {
        self.options
            .max_path_length
            .is_some_and(|max_path_length| length > max_path_length)
    }

    fn has_enough_cycles(&self) -> bool {
        self.options
            .max_cycles
            .is_some_and(|max_cycles| self.cycles.len() >= max_cycles)
    }
}

struct ReachabilitySearch<'a, S: SpaceReader + ?Sized> {
    store: &'a S,
    query: &'a ReachabilityQuery,
    options: &'a NormalizedTraversalOptions,
    frontier: Vec<GraphPath>,
    visited: BTreeSet<Id>,
    visited_order: Vec<Id>,
    depth_by_cell: BTreeMap<Id, usize>,
}

impl<'a, S: SpaceReader + ?Sized> ReachabilitySearch<'a, S> {
    fn new(
        store: &'a S,
        query: &'a ReachabilityQuery,
        options: &'a NormalizedTraversalOptions,
    ) -> Self {
        let start_path = GraphPath::new(query.from_cell_id.clone());
        let mut visited = BTreeSet::new();
        visited.insert(query.from_cell_id.clone());
        Self {
            store,
            query,
            options,
            frontier: vec![start_path],
            visited,
            visited_order: vec![query.from_cell_id.clone()],
            depth_by_cell: BTreeMap::from([(query.from_cell_id.clone(), 0)]),
        }
    }

    fn run(&mut self) -> Result<ReachabilityResult> {
        let rels = self.options.relation_type_list();
        while !self.frontier.is_empty() {
            if self.reached_depth_limit(&self.frontier[0]) {
                break;
            }
            let layer = std::mem::take(&mut self.frontier);
            if let Some(result) = self.expand_layer(layer, &rels)? {
                return Ok(result);
            }
        }

        Ok(unreachable_result(
            self.query,
            self.visited_order.clone(),
            frontier_cell_ids(&self.depth_by_cell),
        ))
    }

    fn expand_layer(
        &mut self,
        layer: Vec<GraphPath>,
        rels: &[String],
    ) -> Result<Option<ReachabilityResult>> {
        let cell_ids: Vec<Id> = layer.iter().map(|path| path.end_cell_id.clone()).collect();
        let batch = self.store.incident_edges_batch(
            &self.query.space_id,
            &cell_ids,
            self.options.direction,
            rels,
        )?;
        for path in layer {
            let incidences = batch
                .get(&path.end_cell_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if let Some(result) = self.expand_path(path, incidences) {
                return Ok(Some(result));
            }
        }
        Ok(None)
    }

    fn expand_path(
        &mut self,
        path: GraphPath,
        incidences: &[Incidence],
    ) -> Option<ReachabilityResult> {
        for incidence in incidences {
            let Some(step) = step_from_incidence(&path.end_cell_id, incidence, self.options) else {
                continue;
            };
            if !self.visited.insert(step.to_cell_id.clone()) {
                continue;
            }
            let next_path = path.append(step);
            self.record_visit(&next_path);
            if next_path.end_cell_id == self.query.to_cell_id {
                return Some(reachable_result(self.query, next_path));
            }
            self.frontier.push(next_path);
        }
        None
    }

    fn reached_depth_limit(&self, path: &GraphPath) -> bool {
        self.options
            .max_depth
            .is_some_and(|max_depth| path.depth() >= max_depth)
    }

    fn record_visit(&mut self, path: &GraphPath) {
        self.visited_order.push(path.end_cell_id.clone());
        self.depth_by_cell
            .insert(path.end_cell_id.clone(), path.depth());
    }
}

struct PathWalker<'a, S: SpaceReader + ?Sized> {
    store: &'a S,
    query: &'a ReachabilityQuery,
    options: &'a NormalizedTraversalOptions,
    max_depth: usize,
    max_paths: usize,
    paths: Vec<GraphPath>,
}

impl<'a, S: SpaceReader + ?Sized> PathWalker<'a, S> {
    fn new(
        store: &'a S,
        query: &'a ReachabilityQuery,
        options: &'a NormalizedTraversalOptions,
        max_depth: usize,
    ) -> Self {
        Self {
            store,
            query,
            options,
            max_depth,
            max_paths: options.max_paths.unwrap_or(usize::MAX),
            paths: Vec::new(),
        }
    }

    fn run(&mut self) -> Result<Vec<GraphPath>> {
        let path = GraphPath::new(self.query.from_cell_id.clone());
        let mut visited = BTreeSet::from([self.query.from_cell_id.clone()]);
        self.visit(path, &mut visited)?;
        Ok(self.paths.clone())
    }

    fn visit(&mut self, path: GraphPath, visited: &mut BTreeSet<Id>) -> Result<()> {
        if self.paths.len() >= self.max_paths {
            return Ok(());
        }
        if path.end_cell_id == self.query.to_cell_id {
            self.paths.push(path);
            return Ok(());
        }
        if path.depth() >= self.max_depth {
            return Ok(());
        }

        for step in neighbor_steps(
            self.store,
            &self.query.space_id,
            &path.end_cell_id,
            self.options,
        )? {
            if visited.contains(&step.to_cell_id) {
                continue;
            }
            visited.insert(step.to_cell_id.clone());
            self.visit(path.append(step.clone()), visited)?;
            visited.remove(&step.to_cell_id);
        }
        Ok(())
    }
}

struct PathPatternMatcher<'a, S: SpaceReader + ?Sized> {
    store: &'a S,
    pattern: &'a NormalizedPathPattern,
    matches: Vec<PathPatternMatch>,
}

impl<'a, S: SpaceReader + ?Sized> PathPatternMatcher<'a, S> {
    fn new(store: &'a S, pattern: &'a NormalizedPathPattern) -> Self {
        Self {
            store,
            pattern,
            matches: Vec::new(),
        }
    }

    fn run(&mut self) -> Result<Vec<PathPatternMatch>> {
        for start in cells_matching(self.store, &self.pattern.space_id, &self.pattern.start)? {
            let path = GraphPath::new(start.id.clone());
            self.match_segment(0, path, vec![start.id.clone()])?;
            if self.has_enough_matches() {
                break;
            }
        }
        Ok(self.matches.clone())
    }

    fn match_segment(
        &mut self,
        index: usize,
        path: GraphPath,
        matched_cell_ids: Vec<Id>,
    ) -> Result<()> {
        if self.has_enough_matches() {
            return Ok(());
        }
        let Some(segment) = self.pattern.segments.get(index) else {
            self.matches.push(PathPatternMatch {
                path,
                matched_cell_ids,
            });
            return Ok(());
        };

        for step in self.neighbor_steps_for_segment(&path.end_cell_id, segment)? {
            let Some(target) = self.store.get_cell(&step.to_cell_id)? else {
                continue;
            };
            if !segment.target.matches(&target) {
                continue;
            }
            let mut next_cell_ids = matched_cell_ids.clone();
            next_cell_ids.push(step.to_cell_id.clone());
            self.match_segment(index + 1, path.append(step), next_cell_ids)?;
        }
        Ok(())
    }

    fn neighbor_steps_for_segment(
        &self,
        current_cell_id: &Id,
        segment: &NormalizedPathPatternSegment,
    ) -> Result<Vec<PathStep>> {
        let options = NormalizedTraversalOptions::for_single_relation(
            self.pattern.direction,
            &segment.relation_type,
        );
        neighbor_steps(
            self.store,
            &self.pattern.space_id,
            current_cell_id,
            &options,
        )
    }

    fn has_enough_matches(&self) -> bool {
        self.pattern
            .max_matches
            .is_some_and(|max_matches| self.matches.len() >= max_matches)
    }
}

fn step_from_incidence(
    current_cell_id: &Id,
    incidence: &Incidence,
    options: &NormalizedTraversalOptions,
) -> Option<PathStep> {
    let to_cell_id = next_cell_id(current_cell_id, incidence, options.direction)?;
    Some(PathStep {
        from_cell_id: current_cell_id.clone(),
        incidence_id: incidence.id.clone(),
        to_cell_id,
        relation_type: incidence.relation_type.clone(),
    })
}

fn next_cell_id(
    current_cell_id: &Id,
    incidence: &Incidence,
    direction: TraversalDirection,
) -> Option<Id> {
    match incidence.orientation {
        IncidenceOrientation::Directed => {
            directed_next_cell_id(current_cell_id, incidence, direction)
        }
        IncidenceOrientation::Undirected => undirected_next_cell_id(current_cell_id, incidence),
    }
}

fn directed_next_cell_id(
    current_cell_id: &Id,
    incidence: &Incidence,
    direction: TraversalDirection,
) -> Option<Id> {
    match direction {
        TraversalDirection::Outgoing if &incidence.from_cell_id == current_cell_id => {
            Some(incidence.to_cell_id.clone())
        }
        TraversalDirection::Incoming if &incidence.to_cell_id == current_cell_id => {
            Some(incidence.from_cell_id.clone())
        }
        TraversalDirection::Both => undirected_next_cell_id(current_cell_id, incidence),
        _ => None,
    }
}

fn undirected_next_cell_id(current_cell_id: &Id, incidence: &Incidence) -> Option<Id> {
    if &incidence.from_cell_id == current_cell_id {
        Some(incidence.to_cell_id.clone())
    } else if &incidence.to_cell_id == current_cell_id {
        Some(incidence.from_cell_id.clone())
    } else {
        None
    }
}

fn directed_adjacency<S: SpaceReader + ?Sized>(
    store: &S,
    space_id: &Id,
    cell_ids: &[Id],
    options: &NormalizedCycleSearchOptions,
) -> Result<BTreeMap<Id, Vec<CycleEdge>>> {
    let mut adjacency: BTreeMap<Id, Vec<CycleEdge>> = cell_ids
        .iter()
        .map(|cell_id| (cell_id.clone(), Vec::new()))
        .collect();
    for incidence in store.list_incidences_in_space(space_id)? {
        if !options.allows_relation(&incidence.relation_type) {
            continue;
        }
        adjacency
            .entry(incidence.from_cell_id)
            .or_default()
            .push(CycleEdge {
                incidence_id: incidence.id,
                to_cell_id: incidence.to_cell_id,
            });
    }
    for edges in adjacency.values_mut() {
        edges.sort_by(|left, right| {
            left.to_cell_id
                .cmp(&right.to_cell_id)
                .then_with(|| left.incidence_id.cmp(&right.incidence_id))
        });
    }
    Ok(adjacency)
}

fn reachable_result(query: &ReachabilityQuery, path: GraphPath) -> ReachabilityResult {
    ReachabilityResult {
        space_id: query.space_id.clone(),
        from_cell_id: query.from_cell_id.clone(),
        to_cell_id: query.to_cell_id.clone(),
        reachable: true,
        visited_cell_ids: path.cell_ids(),
        frontier_cell_ids: Vec::new(),
        shortest_path: Some(path),
    }
}

fn unreachable_result(
    query: &ReachabilityQuery,
    visited_cell_ids: Vec<Id>,
    frontier_cell_ids: Vec<Id>,
) -> ReachabilityResult {
    ReachabilityResult {
        space_id: query.space_id.clone(),
        from_cell_id: query.from_cell_id.clone(),
        to_cell_id: query.to_cell_id.clone(),
        reachable: false,
        shortest_path: None,
        visited_cell_ids,
        frontier_cell_ids,
    }
}

fn frontier_cell_ids(depth_by_cell: &BTreeMap<Id, usize>) -> Vec<Id> {
    let Some(max_depth) = depth_by_cell.values().max() else {
        return Vec::new();
    };
    depth_by_cell
        .iter()
        .filter(|(_, depth)| *depth == max_depth)
        .map(|(cell_id, _)| cell_id.clone())
        .collect()
}
