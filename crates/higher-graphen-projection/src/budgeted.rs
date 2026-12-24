//! Budgeted hierarchical projections over any [`SpaceReader`].

#[path = "budgeted_filter.rs"]
mod budgeted_filter;

use self::budgeted_filter::{
    build_information_loss, build_loss_report, filter_cells_map, load_incidences_batched,
    matches_projection_filters, validate_filter_fields,
};
use crate::{malformed_field, normalized_text, InformationLoss, ProjectionLossReport};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{
    Cell, Dimension, Incidence, IncidenceOrientation, SpaceReader, TraversalDirection,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Input parameters for a budgeted hierarchical projection over a space.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetedProjectionInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Optional projection identifier recorded in the structured loss report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_id: Option<Id>,
    /// Optional complex identifier restricting the projected scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complex_id: Option<Id>,
    /// Optional seed cells anchoring bounded neighborhood scope and priority ordering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types for expansion and connectivity scoring.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Traversal direction for expansion and connectivity scoring.
    pub direction: TraversalDirection,
    /// Optional maximum BFS depth when expanding from `seed_cell_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
    /// Maximum number of cells included in the projected view.
    pub item_budget: usize,
    /// Optional allowlist of cell types; empty permits any cell type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_cell_types: Vec<String>,
    /// Optional denylist of cell types excluded before budgeting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_cell_types: Vec<String>,
    /// Optional allowlist of context IDs; empty permits any context.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_context_ids: Vec<Id>,
    /// Optional minimum cell dimension included in the projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_dimension: Option<Dimension>,
    /// Optional maximum cell dimension included in the projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_dimension: Option<Dimension>,
    /// Optional fixed-point external priority scores (e.g. scaled Local PPR or MDL weights).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_scores: BTreeMap<Id, u64>,
}

impl BudgetedProjectionInput {
    /// Creates a budgeted projection input for `space_id` with an explicit item budget.
    #[must_use]
    pub fn new(space_id: Id, item_budget: usize) -> Self {
        Self {
            space_id,
            projection_id: None,
            complex_id: None,
            seed_cell_ids: Vec::new(),
            relation_types: Vec::new(),
            direction: TraversalDirection::Both,
            max_depth: None,
            item_budget,
            allowed_cell_types: Vec::new(),
            excluded_cell_types: Vec::new(),
            allowed_context_ids: Vec::new(),
            min_dimension: None,
            max_dimension: None,
            custom_scores: BTreeMap::new(),
        }
    }

    /// Returns this input with an explicit projection identifier.
    #[must_use]
    pub fn with_projection_id(mut self, projection_id: Id) -> Self {
        self.projection_id = Some(projection_id);
        self
    }

    /// Returns this input scoped to one complex.
    #[must_use]
    pub fn in_complex(mut self, complex_id: Id) -> Self {
        self.complex_id = Some(complex_id);
        self
    }

    /// Returns this input with normalized seed cells.
    #[must_use]
    pub fn with_seed_cell_ids(mut self, seed_cell_ids: impl IntoIterator<Item = Id>) -> Self {
        self.seed_cell_ids = unique_ids(seed_cell_ids);
        self
    }

    /// Returns this input with an allowed relation type appended.
    pub fn with_relation_type(mut self, relation_type: impl Into<String>) -> Result<Self> {
        self.relation_types
            .push(normalized_text(relation_type, "relation_types")?);
        self.relation_types = unique_texts(std::mem::take(&mut self.relation_types));
        Ok(self)
    }

    /// Returns this input with a traversal direction.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Returns this input with a maximum neighborhood depth.
    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = Some(max_depth);
        self
    }

    /// Returns this input with an updated item budget.
    #[must_use]
    pub fn with_item_budget(mut self, item_budget: usize) -> Self {
        self.item_budget = item_budget;
        self
    }

    /// Returns this input with an allowed cell type appended.
    pub fn with_allowed_cell_type(mut self, cell_type: impl Into<String>) -> Result<Self> {
        self.allowed_cell_types
            .push(normalized_text(cell_type, "allowed_cell_types")?);
        self.allowed_cell_types = unique_texts(std::mem::take(&mut self.allowed_cell_types));
        Ok(self)
    }

    /// Returns this input with an excluded cell type appended.
    pub fn with_excluded_cell_type(mut self, cell_type: impl Into<String>) -> Result<Self> {
        self.excluded_cell_types
            .push(normalized_text(cell_type, "excluded_cell_types")?);
        self.excluded_cell_types = unique_texts(std::mem::take(&mut self.excluded_cell_types));
        Ok(self)
    }

    /// Returns this input with an allowed context identifier appended.
    #[must_use]
    pub fn with_allowed_context_id(mut self, context_id: Id) -> Self {
        self.allowed_context_ids.push(context_id);
        self.allowed_context_ids = unique_ids(std::mem::take(&mut self.allowed_context_ids));
        self
    }

    /// Returns this input with a minimum cell dimension bound.
    #[must_use]
    pub fn with_min_dimension(mut self, min_dimension: Dimension) -> Self {
        self.min_dimension = Some(min_dimension);
        self
    }

    /// Returns this input with a maximum cell dimension bound.
    #[must_use]
    pub fn with_max_dimension(mut self, max_dimension: Dimension) -> Self {
        self.max_dimension = Some(max_dimension);
        self
    }

    /// Returns this input with fixed-point external priority scores (higher sorts first).
    #[must_use]
    pub fn with_custom_scores(mut self, scores: impl IntoIterator<Item = (Id, u64)>) -> Self {
        self.custom_scores = scores.into_iter().collect();
        self
    }

    fn validate(&mut self) -> Result<()> {
        self.seed_cell_ids = unique_ids(std::mem::take(&mut self.seed_cell_ids));
        self.relation_types = self
            .relation_types
            .drain(..)
            .map(|value| normalized_text(value, "relation_types"))
            .collect::<Result<Vec<_>>>()?;
        self.relation_types = unique_texts(std::mem::take(&mut self.relation_types));
        let (allowed, excluded, contexts) = validate_filter_fields(
            std::mem::take(&mut self.allowed_cell_types),
            std::mem::take(&mut self.excluded_cell_types),
            std::mem::take(&mut self.allowed_context_ids),
        )?;
        self.allowed_cell_types = allowed;
        self.excluded_cell_types = excluded;
        self.allowed_context_ids = contexts;
        Ok(())
    }
}

impl<'de> Deserialize<'de> for BudgetedProjectionInput {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            space_id: Id,
            #[serde(default)]
            projection_id: Option<Id>,
            #[serde(default)]
            complex_id: Option<Id>,
            #[serde(default)]
            seed_cell_ids: Vec<Id>,
            #[serde(default)]
            relation_types: Vec<String>,
            direction: TraversalDirection,
            #[serde(default)]
            max_depth: Option<usize>,
            item_budget: usize,
            #[serde(default)]
            allowed_cell_types: Vec<String>,
            #[serde(default)]
            excluded_cell_types: Vec<String>,
            #[serde(default)]
            allowed_context_ids: Vec<Id>,
            #[serde(default)]
            min_dimension: Option<Dimension>,
            #[serde(default)]
            max_dimension: Option<Dimension>,
            #[serde(default)]
            custom_scores: BTreeMap<Id, u64>,
        }

        let wire = Wire::deserialize(deserializer)?;
        let mut input = Self {
            space_id: wire.space_id,
            projection_id: wire.projection_id,
            complex_id: wire.complex_id,
            seed_cell_ids: wire.seed_cell_ids,
            relation_types: wire.relation_types,
            direction: wire.direction,
            max_depth: wire.max_depth,
            item_budget: wire.item_budget,
            allowed_cell_types: wire.allowed_cell_types,
            excluded_cell_types: wire.excluded_cell_types,
            allowed_context_ids: wire.allowed_context_ids,
            min_dimension: wire.min_dimension,
            max_dimension: wire.max_dimension,
            custom_scores: wire.custom_scores,
        };
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}

/// One prioritized cell entry retained by a budgeted hierarchical projection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetedProjectionEntry {
    /// Stable cell identifier.
    pub cell_id: Id,
    /// Cell dimension in the hierarchical space.
    pub dimension: Dimension,
    /// Abstract or downstream-owned cell type.
    pub cell_type: String,
    /// Optional cell display label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Zero-based priority rank within the projected output.
    pub priority_rank: usize,
    /// True when this cell was supplied as a seed.
    pub is_seed: bool,
    /// True when this cell sits on the scope or depth boundary.
    pub is_boundary: bool,
    /// Connectivity score combining selected incidences and structural boundary links.
    pub connectivity: usize,
    /// Optional BFS depth from seed cells when seed-scoped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<usize>,
    /// Lower-dimensional boundary cell identifiers carried by this cell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundary_cell_ids: Vec<Id>,
    /// Higher-dimensional coboundary cell identifiers carried by this cell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coboundary_cell_ids: Vec<Id>,
}

/// Deterministic report produced by a budgeted hierarchical projection.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetedProjectionReport {
    /// Owning space identifier.
    pub space_id: Id,
    /// Optional complex identifier used to scope the projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complex_id: Option<Id>,
    /// Normalized seed cells supplied to the projection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_cell_ids: Vec<Id>,
    /// Maximum number of cells permitted in the projected view.
    pub item_budget: usize,
    /// Total eligible cells in the scoped universe before budgeting.
    pub eligible_cell_count: usize,
    /// Prioritized cell entries retained within `item_budget`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<BudgetedProjectionEntry>,
    /// Cell identifiers retained in deterministic priority order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub included_cell_ids: Vec<Id>,
    /// Scoped cell identifiers omitted under `item_budget`, sorted deterministically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_cell_ids: Vec<Id>,
    /// Number of scoped cells omitted under `item_budget`.
    pub omitted_count: usize,
    /// Fraction of scoped cells retained (`included / eligible`, or `1.0` when empty).
    pub coverage_ratio: f64,
    /// True when at least one scoped cell was omitted under `item_budget`.
    pub truncated: bool,
    /// Explicit information-loss declarations for this budgeted projection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub information_loss: Vec<InformationLoss>,
    /// Structured loss summary consistent with [`crate::measure_projection_loss`].
    pub loss_report: ProjectionLossReport,
}

/// Computes a budgeted hierarchical projection over any [`SpaceReader`].
pub fn project_budgeted_in<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
) -> Result<BudgetedProjectionReport> {
    let mut input = input.clone();
    input.validate()?;
    require_space(store, &input.space_id)?;
    let complex_members = resolve_complex_scope(store, &input)?;
    validate_seeds(store, &input, complex_members.as_ref())?;
    let scope = collect_scope(store, &input, complex_members.as_ref())?;
    build_report(input, scope)
}

struct ResolvedScope {
    cells: BTreeMap<Id, Cell>,
    incidences: BTreeMap<Id, Vec<Incidence>>,
    depths: BTreeMap<Id, usize>,
}

fn require_space<S: SpaceReader + ?Sized>(store: &S, space_id: &Id) -> Result<()> {
    if store.get_space(space_id)?.is_some() {
        Ok(())
    } else {
        Err(malformed_field(
            "space_id",
            format!("identifier {space_id} does not exist in the store"),
        ))
    }
}

fn resolve_complex_scope<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
) -> Result<Option<BTreeSet<Id>>> {
    let Some(complex_id) = &input.complex_id else {
        return Ok(None);
    };
    let complex = store.get_complex(complex_id)?.ok_or_else(|| {
        malformed_field(
            "complex_id",
            format!("identifier {complex_id} does not exist in the store"),
        )
    })?;
    if complex.space_id != input.space_id {
        return Err(malformed_field(
            "complex_id",
            format!(
                "identifier {complex_id} belongs to space {}, expected {}",
                complex.space_id, input.space_id
            ),
        ));
    }
    Ok(Some(complex.cell_ids.into_iter().collect()))
}

fn validate_seeds<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
    complex_members: Option<&BTreeSet<Id>>,
) -> Result<()> {
    for seed_id in &input.seed_cell_ids {
        let cell = store.get_cell(seed_id)?.ok_or_else(|| {
            malformed_field(
                "seed_cell_ids",
                format!("identifier {seed_id} does not exist"),
            )
        })?;
        if cell.space_id != input.space_id {
            return Err(malformed_field(
                "seed_cell_ids",
                format!(
                    "identifier {seed_id} belongs to space {}, expected {}",
                    cell.space_id, input.space_id
                ),
            ));
        }
        if complex_members.is_some_and(|members| !members.contains(seed_id)) {
            return Err(malformed_field(
                "seed_cell_ids",
                format!("identifier {seed_id} does not belong to the requested complex"),
            ));
        }
    }
    Ok(())
}

fn collect_scope<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
    complex_members: Option<&BTreeSet<Id>>,
) -> Result<ResolvedScope> {
    if !input.seed_cell_ids.is_empty() {
        return collect_seeded_scope(store, input, complex_members);
    }
    if let Some(members) = complex_members {
        return collect_complex_scope(store, input, members);
    }
    collect_space_scope(store, input)
}

fn collect_seeded_scope<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
    complex_members: Option<&BTreeSet<Id>>,
) -> Result<ResolvedScope> {
    let mut visited = BTreeSet::new();
    let mut depths = BTreeMap::new();
    let mut queue = VecDeque::new();
    for seed_id in &input.seed_cell_ids {
        if visited.insert(seed_id.clone()) {
            depths.insert(seed_id.clone(), 0);
            queue.push_back((seed_id.clone(), 0usize));
        }
    }
    let mut incidences = BTreeMap::new();
    while let Some((cell_id, depth)) = queue.pop_front() {
        let edges = store.incident_edges(
            &input.space_id,
            &cell_id,
            input.direction,
            &input.relation_types,
        )?;
        enqueue_neighbors(
            &cell_id,
            depth,
            &edges,
            input,
            complex_members,
            &mut visited,
            &mut depths,
            &mut queue,
        );
        incidences.insert(cell_id, edges);
    }
    let all_cells = load_cells_by_id(store, &visited)?;
    let seed_set: BTreeSet<Id> = input.seed_cell_ids.iter().cloned().collect();
    let cells: BTreeMap<Id, Cell> = all_cells
        .into_iter()
        .filter(|(id, cell)| seed_set.contains(id) || matches_projection_filters(cell, input))
        .collect();
    incidences.retain(|id, _| cells.contains_key(id));
    Ok(ResolvedScope {
        cells,
        incidences,
        depths,
    })
}

#[allow(clippy::too_many_arguments)]
fn enqueue_neighbors(
    cell_id: &Id,
    depth: usize,
    edges: &[Incidence],
    input: &BudgetedProjectionInput,
    complex_members: Option<&BTreeSet<Id>>,
    visited: &mut BTreeSet<Id>,
    depths: &mut BTreeMap<Id, usize>,
    queue: &mut VecDeque<(Id, usize)>,
) {
    if input.max_depth.is_some_and(|max| depth >= max) {
        return;
    }
    let mut targets: Vec<Id> = edges
        .iter()
        .filter_map(|inc| target_for_incidence(cell_id, inc, input.direction))
        .collect();
    targets.sort();
    for target_id in targets {
        if complex_members.is_some_and(|members| !members.contains(&target_id)) {
            continue;
        }
        if visited.insert(target_id.clone()) {
            depths.insert(target_id.clone(), depth + 1);
            queue.push_back((target_id, depth + 1));
        }
    }
}

fn collect_complex_scope<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
    members: &BTreeSet<Id>,
) -> Result<ResolvedScope> {
    let cells = filter_cells_map(load_cells_by_id(store, members)?, input);
    let ids: Vec<Id> = cells.keys().cloned().collect();
    let incidences = load_incidences_batched(store, input, &ids)?;
    Ok(ResolvedScope {
        cells,
        incidences,
        depths: BTreeMap::new(),
    })
}

fn collect_space_scope<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
) -> Result<ResolvedScope> {
    let raw_cells: BTreeMap<Id, Cell> = store
        .list_cells_in_space(&input.space_id)?
        .into_iter()
        .map(|cell| (cell.id.clone(), cell))
        .collect();
    let cells = filter_cells_map(raw_cells, input);
    let ids: Vec<Id> = cells.keys().cloned().collect();
    let incidences = load_incidences_batched(store, input, &ids)?;
    Ok(ResolvedScope {
        cells,
        incidences,
        depths: BTreeMap::new(),
    })
}

fn load_cells_by_id<S: SpaceReader + ?Sized>(
    store: &S,
    ids: &BTreeSet<Id>,
) -> Result<BTreeMap<Id, Cell>> {
    let mut cells = BTreeMap::new();
    for cell_id in ids {
        if let Some(cell) = store.get_cell(cell_id)? {
            cells.insert(cell.id.clone(), cell);
        }
    }
    Ok(cells)
}

fn build_report(
    input: BudgetedProjectionInput,
    scope: ResolvedScope,
) -> Result<BudgetedProjectionReport> {
    let eligible_ids: Vec<Id> = scope.cells.keys().cloned().collect();
    let scope_set: BTreeSet<Id> = eligible_ids.iter().cloned().collect();
    let seed_set: BTreeSet<Id> = input.seed_cell_ids.iter().cloned().collect();

    let mut ranked = rank_candidates(
        &scope,
        &scope_set,
        &seed_set,
        input.direction,
        &input.custom_scores,
    );
    let take_count = input.item_budget.min(ranked.len());
    let omitted_tail = ranked.split_off(take_count);

    let entries: Vec<BudgetedProjectionEntry> = ranked
        .into_iter()
        .enumerate()
        .map(|(rank, mut entry)| {
            entry.priority_rank = rank;
            entry
        })
        .collect();
    let included_cell_ids: Vec<Id> = entries.iter().map(|entry| entry.cell_id.clone()).collect();
    let omitted_cell_ids = unique_ids(omitted_tail.into_iter().map(|entry| entry.cell_id));
    let eligible_cell_count = eligible_ids.len();
    let omitted_count = omitted_cell_ids.len();
    let coverage_ratio = coverage_ratio(included_cell_ids.len(), eligible_cell_count);
    let projection_id = resolve_projection_id(&input)?;
    let information_loss =
        build_information_loss(input.item_budget, &included_cell_ids, &omitted_cell_ids)?;
    let loss_report = build_loss_report(
        &projection_id,
        &entries,
        &included_cell_ids,
        &eligible_ids,
        &omitted_cell_ids,
        &information_loss,
    )?;

    Ok(BudgetedProjectionReport {
        space_id: input.space_id,
        complex_id: input.complex_id,
        seed_cell_ids: input.seed_cell_ids,
        item_budget: input.item_budget,
        eligible_cell_count,
        entries,
        included_cell_ids,
        omitted_cell_ids,
        omitted_count,
        coverage_ratio,
        truncated: omitted_count > 0,
        information_loss,
        loss_report,
    })
}

fn rank_candidates(
    scope: &ResolvedScope,
    scope_set: &BTreeSet<Id>,
    seed_set: &BTreeSet<Id>,
    direction: TraversalDirection,
    custom_scores: &BTreeMap<Id, u64>,
) -> Vec<BudgetedProjectionEntry> {
    let mut entries: Vec<BudgetedProjectionEntry> = scope
        .cells
        .values()
        .map(|cell| build_entry(cell, scope, scope_set, seed_set, direction))
        .collect();
    entries.sort_by(|a, b| {
        b.is_seed
            .cmp(&a.is_seed)
            .then_with(|| {
                custom_scores
                    .get(&b.cell_id)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&custom_scores.get(&a.cell_id).copied().unwrap_or(0))
            })
            .then_with(|| compare_entry_priority(a, b))
    });
    entries
}

fn build_entry(
    cell: &Cell,
    scope: &ResolvedScope,
    scope_set: &BTreeSet<Id>,
    seed_set: &BTreeSet<Id>,
    direction: TraversalDirection,
) -> BudgetedProjectionEntry {
    let edges = scope
        .incidences
        .get(&cell.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let is_boundary = has_external_link(cell, edges, scope_set, direction);
    let connectivity = edges.len() + cell.boundary.len() + cell.coboundary.len();
    BudgetedProjectionEntry {
        cell_id: cell.id.clone(),
        dimension: cell.dimension,
        cell_type: cell.cell_type.clone(),
        label: cell.label.clone(),
        priority_rank: 0,
        is_seed: seed_set.contains(&cell.id),
        is_boundary,
        connectivity,
        depth: scope.depths.get(&cell.id).copied(),
        boundary_cell_ids: cell.boundary.clone(),
        coboundary_cell_ids: cell.coboundary.clone(),
    }
}

fn has_external_link(
    cell: &Cell,
    edges: &[Incidence],
    scope_set: &BTreeSet<Id>,
    direction: TraversalDirection,
) -> bool {
    let external_edge = edges.iter().any(|inc| {
        target_for_incidence(&cell.id, inc, direction)
            .is_some_and(|target| !scope_set.contains(&target))
    });
    let external_boundary = cell
        .boundary
        .iter()
        .chain(cell.coboundary.iter())
        .any(|id| !scope_set.contains(id));
    external_edge || external_boundary
}

fn compare_entry_priority(
    left: &BudgetedProjectionEntry,
    right: &BudgetedProjectionEntry,
) -> std::cmp::Ordering {
    right
        .is_seed
        .cmp(&left.is_seed)
        .then_with(|| right.dimension.cmp(&left.dimension))
        .then_with(|| right.is_boundary.cmp(&left.is_boundary))
        .then_with(|| right.connectivity.cmp(&left.connectivity))
        .then_with(|| {
            left.depth
                .unwrap_or(usize::MAX)
                .cmp(&right.depth.unwrap_or(usize::MAX))
        })
        .then_with(|| left.cell_id.cmp(&right.cell_id))
}

fn resolve_projection_id(input: &BudgetedProjectionInput) -> Result<Id> {
    match &input.projection_id {
        Some(id) => Ok(id.clone()),
        None => Id::new(format!("budgeted:{}", input.space_id.as_str())),
    }
}

fn coverage_ratio(included: usize, eligible: usize) -> f64 {
    if eligible == 0 {
        1.0
    } else {
        included as f64 / eligible as f64
    }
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

fn unique_ids(ids: impl IntoIterator<Item = Id>) -> Vec<Id> {
    ids.into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn unique_texts(values: impl IntoIterator<Item = String>) -> Vec<String> {
    values
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "budgeted_tests.rs"]
mod tests;
