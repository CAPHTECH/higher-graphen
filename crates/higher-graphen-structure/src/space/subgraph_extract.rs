//! Bounded k-hop subgraph extraction from any [`SpaceReader`] into an [`InMemorySpaceStore`].

use super::graph_analytics::{require_analytics_space, required_text, unique_ids, unique_texts};
use super::traversal::TraversalDirection;
use super::{Cell, InMemorySpaceStore, Incidence, Space, SpaceReader};
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Input parameters controlling bounded k-hop extraction into an [`InMemorySpaceStore`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubgraphExtractInput {
    /// Owning space to extract from.
    pub space_id: Id,
    /// Starting seed cell identifiers.
    pub seed_cell_ids: Vec<Id>,
    /// Allowed relation types; empty means all relation types.
    #[serde(default)]
    pub relation_types: Vec<String>,
    /// Edge traversal direction from the seed frontier.
    pub direction: TraversalDirection,
    /// Maximum hop distance expanded from the seed cells.
    pub max_depth: usize,
    /// Maximum number of cells admitted into the extracted store (`>= 1`).
    pub max_cells: usize,
    /// Cell types skipped during neighborhood expansion.
    #[serde(default)]
    pub excluded_cell_types: Vec<String>,
}

impl SubgraphExtractInput {
    /// Creates an extraction request anchored at `space_id` with default bounds.
    #[must_use]
    pub fn new(space_id: Id) -> Self {
        Self {
            space_id,
            seed_cell_ids: Vec::new(),
            relation_types: Vec::new(),
            direction: TraversalDirection::Both,
            max_depth: 2,
            max_cells: 128,
            excluded_cell_types: Vec::new(),
        }
    }

    /// Sets the seed cells for extraction.
    #[must_use]
    pub fn with_seed_cell_ids(mut self, seeds: impl IntoIterator<Item = Id>) -> Self {
        self.seed_cell_ids = unique_ids(seeds);
        self
    }

    /// Restricts traversal to the supplied relation types.
    pub fn with_relation_types(
        mut self,
        relation_types: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self> {
        let mut out = Vec::new();
        for raw in relation_types {
            out.push(required_text("relation_types", raw)?);
        }
        self.relation_types = unique_texts(out);
        Ok(self)
    }

    /// Sets the traversal direction.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets the maximum BFS depth from the seed cells.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// Sets the maximum number of admitted cells (`>= 1`).
    #[must_use]
    pub fn with_max_cells(mut self, max_cells: usize) -> Self {
        self.max_cells = max_cells;
        self
    }

    /// Excludes cells whose `cell_type` matches any supplied value.
    pub fn with_excluded_cell_types(
        mut self,
        types: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self> {
        let mut out = Vec::new();
        for raw in types {
            out.push(required_text("excluded_cell_types", raw)?);
        }
        self.excluded_cell_types = unique_texts(out);
        Ok(self)
    }
}

/// Self-contained extracted subgraph store plus explicit truncation metadata.
#[derive(Clone, Debug)]
pub struct SubgraphExtraction {
    /// Validated in-memory store holding the extracted space, cells, and induced incidences.
    pub store: InMemorySpaceStore,
    /// Deterministically sorted cell IDs admitted into `store`.
    pub admitted_cell_ids: Vec<Id>,
    /// Admitted cells with at least one matching edge to an unadmitted cell (frontier cut).
    pub boundary_cell_ids: Vec<Id>,
    /// True when `max_depth` or `max_cells` prevented admitting at least one reachable cell.
    pub truncated: bool,
}

fn malformed(field: &str, reason: &str) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Extracts a bounded k-hop induced subgraph from `reader` into an [`InMemorySpaceStore`].
pub fn extract_k_hop_store_in(
    reader: &dyn SpaceReader,
    input: &SubgraphExtractInput,
) -> Result<SubgraphExtraction> {
    require_analytics_space(reader, &input.space_id)?;
    let space = reader
        .get_space(&input.space_id)?
        .ok_or_else(|| malformed("space_id", "space not found"))?;
    if input.max_cells == 0 {
        return Err(malformed("max_cells", "must be at least 1"));
    }
    if input.seed_cell_ids.is_empty() {
        return Err(malformed("seed_cell_ids", "must not be empty"));
    }
    let excluded: BTreeSet<&str> = input
        .excluded_cell_types
        .iter()
        .map(String::as_str)
        .collect();
    let expanded = expand_bounded(reader, input, &excluded)?;
    let store = build_extracted_store(&space, &expanded.admitted, &expanded.incs)?;
    let admitted_cell_ids = expanded.admitted.keys().cloned().collect();
    Ok(SubgraphExtraction {
        store,
        admitted_cell_ids,
        boundary_cell_ids: expanded.boundary.into_iter().collect(),
        truncated: expanded.truncated,
    })
}

struct ExpandedSubgraph {
    admitted: BTreeMap<Id, Cell>,
    incs: BTreeMap<Id, Incidence>,
    boundary: BTreeSet<Id>,
    truncated: bool,
}

fn expand_bounded(
    reader: &dyn SpaceReader,
    input: &SubgraphExtractInput,
    excluded: &BTreeSet<&str>,
) -> Result<ExpandedSubgraph> {
    let mut admitted: BTreeMap<Id, Cell> = BTreeMap::new();
    let mut depths: BTreeMap<Id, usize> = BTreeMap::new();
    let mut frontier: VecDeque<Id> = VecDeque::new();
    for seed in &input.seed_cell_ids {
        if admitted.len() >= input.max_cells {
            break;
        }
        if let Some(cell) = reader.get_cell(seed)? {
            let keep = cell.space_id == input.space_id
                && !excluded.contains(cell.cell_type.as_str())
                && !admitted.contains_key(seed);
            if keep {
                admitted.insert(seed.clone(), cell);
                depths.insert(seed.clone(), 0);
                frontier.push_back(seed.clone());
            }
        }
    }
    let mut incs: BTreeMap<Id, Incidence> = BTreeMap::new();
    let mut boundary: BTreeSet<Id> = BTreeSet::new();
    let mut truncated =
        input.seed_cell_ids.len() > admitted.len() && admitted.len() >= input.max_cells;
    while !frontier.is_empty() {
        let batch: Vec<Id> = frontier.drain(..).collect();
        let adj = reader.incident_edges_batch(
            &input.space_id,
            &batch,
            input.direction,
            &input.relation_types,
        )?;
        for src in batch {
            let cur_depth = depths.get(&src).copied().unwrap_or(0);
            let Some(edges) = adj.get(&src) else {
                continue;
            };
            process_frontier_edges(
                reader,
                input,
                excluded,
                &src,
                cur_depth,
                edges,
                &mut admitted,
                &mut depths,
                &mut frontier,
                &mut incs,
                &mut boundary,
                &mut truncated,
            )?;
        }
    }
    Ok(ExpandedSubgraph {
        admitted,
        incs,
        boundary,
        truncated,
    })
}

#[allow(clippy::too_many_arguments)]
fn process_frontier_edges(
    reader: &dyn SpaceReader,
    input: &SubgraphExtractInput,
    excluded: &BTreeSet<&str>,
    src: &Id,
    cur_depth: usize,
    edges: &[Incidence],
    admitted: &mut BTreeMap<Id, Cell>,
    depths: &mut BTreeMap<Id, usize>,
    frontier: &mut VecDeque<Id>,
    incs: &mut BTreeMap<Id, Incidence>,
    boundary: &mut BTreeSet<Id>,
    truncated: &mut bool,
) -> Result<()> {
    for inc in edges {
        let nbr = if &inc.from_cell_id == src {
            &inc.to_cell_id
        } else {
            &inc.from_cell_id
        };
        if admitted.contains_key(nbr) {
            incs.entry(inc.id.clone()).or_insert_with(|| inc.clone());
            continue;
        }
        if cur_depth >= input.max_depth || admitted.len() >= input.max_cells {
            if is_admittable_neighbor(reader, &input.space_id, nbr, excluded)? {
                boundary.insert(src.clone());
                *truncated = true;
            }
            continue;
        }
        if let Some(cell) = reader.get_cell(nbr)? {
            if cell.space_id == input.space_id && !excluded.contains(cell.cell_type.as_str()) {
                admitted.insert(nbr.clone(), cell);
                depths.insert(nbr.clone(), cur_depth + 1);
                frontier.push_back(nbr.clone());
                incs.entry(inc.id.clone()).or_insert_with(|| inc.clone());
            }
        }
    }
    Ok(())
}

fn is_admittable_neighbor(
    reader: &dyn SpaceReader,
    space_id: &Id,
    cell_id: &Id,
    excluded: &BTreeSet<&str>,
) -> Result<bool> {
    let Some(cell) = reader.get_cell(cell_id)? else {
        return Ok(false);
    };
    Ok(cell.space_id == *space_id && !excluded.contains(cell.cell_type.as_str()))
}

fn build_extracted_store(
    space: &Space,
    admitted: &BTreeMap<Id, Cell>,
    incs: &BTreeMap<Id, Incidence>,
) -> Result<InMemorySpaceStore> {
    let mut store = InMemorySpaceStore::new();
    let empty_space = Space {
        id: space.id.clone(),
        name: space.name.clone(),
        description: space.description.clone(),
        cell_ids: Vec::new(),
        incidence_ids: Vec::new(),
        complex_ids: Vec::new(),
        context_ids: space.context_ids.clone(),
    };
    store.insert_space(empty_space)?;
    for cell in admitted.values() {
        let mut copy = cell.clone();
        copy.boundary.retain(|bid| admitted.contains_key(bid));
        copy.coboundary.retain(|cid| admitted.contains_key(cid));
        store.insert_cell(copy)?;
    }
    for inc in incs.values() {
        if admitted.contains_key(&inc.from_cell_id) && admitted.contains_key(&inc.to_cell_id) {
            store.insert_incidence(inc.clone())?;
        }
    }
    Ok(store)
}

#[cfg(test)]
#[path = "subgraph_extract_tests.rs"]
mod tests;
