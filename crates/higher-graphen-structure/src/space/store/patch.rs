use super::super::*;
use super::InMemorySpaceStore;
use std::collections::{BTreeMap, BTreeSet};

impl InMemorySpaceStore {
    /// Atomically applies a [`SpacePatch`] to a single space.
    ///
    /// All operations are applied against a staged clone and fully verified
    /// before committing. Any error leaves `self` unmodified.
    pub fn apply_patch(&mut self, patch: SpacePatch) -> Result<SpacePatchReceipt> {
        self.ensure_space_exists(&patch.space_id)?;
        let before = SpaceElements::capture(self, &patch.space_id);
        let space_only_contexts = collect_space_only_contexts(self, &patch.space_id, &before.cells);
        let mut staged = self.clone();

        for op in patch.operations {
            apply_op(&mut staged, &patch.space_id, patch.dangling_policy, op)?;
        }

        rebuild_space_contexts(&mut staged, &patch.space_id, &space_only_contexts);
        verify_space_integrity(&staged, &patch.space_id)?;
        let after = SpaceElements::capture(&staged, &patch.space_id);
        let receipt = before.diff(&patch.space_id, &after);
        *self = staged;
        Ok(receipt)
    }
}

struct SpaceElements {
    cells: BTreeMap<Id, Cell>,
    incidences: BTreeMap<Id, Incidence>,
    complexes: BTreeMap<Id, Complex>,
}

impl SpaceElements {
    fn capture(store: &InMemorySpaceStore, space_id: &Id) -> Self {
        let cells = store
            .cells
            .iter()
            .filter(|(_, cell)| &cell.space_id == space_id)
            .map(|(id, cell)| (id.clone(), cell.clone()))
            .collect();
        let incidences = store
            .incidences
            .iter()
            .filter(|(_, inc)| &inc.space_id == space_id)
            .map(|(id, inc)| (id.clone(), inc.clone()))
            .collect();
        let complexes = store
            .complexes
            .iter()
            .filter(|(_, cx)| &cx.space_id == space_id)
            .map(|(id, cx)| (id.clone(), cx.clone()))
            .collect();
        Self {
            cells,
            incidences,
            complexes,
        }
    }

    fn diff(&self, space_id: &Id, after: &Self) -> SpacePatchReceipt {
        let (added_cell_ids, updated_cell_ids, removed_cell_ids) =
            diff_maps(&self.cells, &after.cells);
        let (added_incidence_ids, updated_incidence_ids, removed_incidence_ids) =
            diff_maps(&self.incidences, &after.incidences);
        let (added_complex_ids, updated_complex_ids, removed_complex_ids) =
            diff_maps(&self.complexes, &after.complexes);
        SpacePatchReceipt {
            space_id: space_id.clone(),
            added_cell_ids,
            updated_cell_ids,
            removed_cell_ids,
            added_incidence_ids,
            updated_incidence_ids,
            removed_incidence_ids,
            added_complex_ids,
            updated_complex_ids,
            removed_complex_ids,
        }
    }
}

fn diff_maps<V: PartialEq>(
    before: &BTreeMap<Id, V>,
    after: &BTreeMap<Id, V>,
) -> (Vec<Id>, Vec<Id>, Vec<Id>) {
    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();
    for (id, next) in after {
        match before.get(id) {
            None => added.push(id.clone()),
            Some(prev) if prev != next => updated.push(id.clone()),
            Some(_) => {}
        }
    }
    for id in before.keys() {
        if !after.contains_key(id) {
            removed.push(id.clone());
        }
    }
    (added, updated, removed)
}

fn apply_op(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    policy: DanglingPolicy,
    op: SpacePatchOp,
) -> Result<()> {
    match op {
        SpacePatchOp::UpsertCell { cell } => apply_upsert_cell(store, space_id, cell),
        SpacePatchOp::RemoveCell { cell_id } => {
            apply_remove_cell(store, space_id, policy, &cell_id)
        }
        SpacePatchOp::UpsertIncidence { incidence } => {
            apply_upsert_incidence(store, space_id, incidence)
        }
        SpacePatchOp::RemoveIncidence { incidence_id } => {
            apply_remove_incidence(store, space_id, policy, &incidence_id)
        }
        SpacePatchOp::UpsertComplex { complex } => apply_upsert_complex(store, space_id, complex),
        SpacePatchOp::RemoveComplex { complex_id } => {
            apply_remove_complex(store, space_id, &complex_id)
        }
    }
}

fn ensure_same_space(field: &str, id: &Id, actual: &Id, expected: &Id) -> Result<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(wrong_space(field, id, expected, actual))
    }
}

fn apply_upsert_cell(store: &mut InMemorySpaceStore, space_id: &Id, mut cell: Cell) -> Result<()> {
    ensure_same_space("cell.space_id", &cell.id, &cell.space_id, space_id)?;
    cell.cell_type = normalize_required("cell_type", cell.cell_type)?;
    cell.boundary = unique_ids(cell.boundary);
    cell.coboundary = unique_ids(cell.coboundary);
    cell.context_ids = unique_ids(cell.context_ids);

    let incoming_coboundary = if let Some(prev) = store.cells.get(&cell.id).cloned() {
        ensure_same_space("cell_id", &cell.id, &prev.space_id, space_id)?;
        detach_boundary_inverses(store, &prev);
        collect_incoming_coboundary(store, space_id, &cell.id)
    } else {
        Vec::new()
    };
    for cob_id in incoming_coboundary {
        push_unique(&mut cell.coboundary, cob_id);
    }

    store.validate_cell_references(&cell)?;
    store.cells.insert(cell.id.clone(), cell.clone());
    store.register_boundary_inverses(&cell);
    refresh_complex_max_dimensions_for_cell(store, space_id, &cell.id);
    Ok(())
}

fn detach_boundary_inverses(store: &mut InMemorySpaceStore, cell: &Cell) {
    for boundary_id in &cell.boundary {
        if let Some(boundary) = store.cells.get_mut(boundary_id) {
            boundary.coboundary.retain(|id| id != &cell.id);
        }
    }
}

fn collect_incoming_coboundary(store: &InMemorySpaceStore, space_id: &Id, cell_id: &Id) -> Vec<Id> {
    store
        .cells
        .values()
        .filter(|other| &other.space_id == space_id && other.boundary.contains(cell_id))
        .map(|other| other.id.clone())
        .collect()
}

fn apply_remove_cell(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    policy: DanglingPolicy,
    cell_id: &Id,
) -> Result<()> {
    let existing = store
        .cells
        .get(cell_id)
        .ok_or_else(|| missing("cell_id", cell_id))?
        .clone();
    ensure_same_space("cell_id", cell_id, &existing.space_id, space_id)?;

    let refs = CellReferences::find(store, space_id, cell_id);
    if !refs.is_empty() && policy == DanglingPolicy::Reject {
        return Err(malformed("cell_id", refs.reject_message(cell_id)));
    }
    if policy == DanglingPolicy::Cascade {
        cascade_remove_cell_closure(store, space_id, cell_id);
        return Ok(());
    }

    detach_boundary_inverses(store, &existing);
    for cob_id in &existing.coboundary {
        if let Some(cob) = store.cells.get_mut(cob_id) {
            cob.boundary.retain(|id| id != cell_id);
        }
    }
    store.cells.remove(cell_id);
    if let Some(space) = store.spaces.get_mut(space_id) {
        space.cell_ids.retain(|id| id != cell_id);
    }
    Ok(())
}

struct CellReferences {
    incidences: Vec<Id>,
    coboundary_cells: Vec<Id>,
    complexes: Vec<Id>,
}

impl CellReferences {
    fn find(store: &InMemorySpaceStore, space_id: &Id, cell_id: &Id) -> Self {
        let incidences = store
            .incidences
            .values()
            .filter(|inc| {
                &inc.space_id == space_id
                    && (&inc.from_cell_id == cell_id || &inc.to_cell_id == cell_id)
            })
            .map(|inc| inc.id.clone())
            .collect();
        let coboundary_cells = collect_incoming_coboundary(store, space_id, cell_id);
        let complexes = store
            .complexes
            .values()
            .filter(|cx| &cx.space_id == space_id && cx.cell_ids.contains(cell_id))
            .map(|cx| cx.id.clone())
            .collect();
        Self {
            incidences,
            coboundary_cells,
            complexes,
        }
    }

    fn is_empty(&self) -> bool {
        self.incidences.is_empty() && self.coboundary_cells.is_empty() && self.complexes.is_empty()
    }

    fn reject_message(&self, cell_id: &Id) -> String {
        format!(
            "cannot remove cell {cell_id}: referenced by incidences {:?}, boundary cells {:?}, complexes {:?}",
            self.incidences, self.coboundary_cells, self.complexes
        )
    }
}

fn collect_coface_closure(
    store: &InMemorySpaceStore,
    space_id: &Id,
    root_cell_id: &Id,
) -> BTreeSet<Id> {
    let mut doomed = BTreeSet::new();
    let mut stack = vec![root_cell_id.clone()];
    while let Some(current) = stack.pop() {
        if !doomed.insert(current.clone()) {
            continue;
        }
        let cofaces = collect_incoming_coboundary(store, space_id, &current);
        stack.extend(cofaces);
    }
    doomed
}

fn cascade_remove_cell_closure(store: &mut InMemorySpaceStore, space_id: &Id, root_cell_id: &Id) {
    let doomed_cells = collect_coface_closure(store, space_id, root_cell_id);
    let removed_incidences: BTreeSet<Id> = store
        .incidences
        .values()
        .filter(|inc| {
            &inc.space_id == space_id
                && (doomed_cells.contains(&inc.from_cell_id)
                    || doomed_cells.contains(&inc.to_cell_id))
        })
        .map(|inc| inc.id.clone())
        .collect();

    for inc_id in &removed_incidences {
        store.incidences.remove(inc_id);
    }
    let doomed_values: Vec<Cell> = doomed_cells
        .iter()
        .filter_map(|id| store.cells.get(id).cloned())
        .collect();
    for cell in &doomed_values {
        detach_boundary_inverses(store, cell);
    }
    let cx_ids: Vec<Id> = store
        .complexes
        .values()
        .filter(|cx| &cx.space_id == space_id)
        .map(|cx| cx.id.clone())
        .collect();
    for cx_id in cx_ids {
        strip_set_from_complex(store, &cx_id, &doomed_cells, &removed_incidences);
    }
    for cell_id in &doomed_cells {
        store.cells.remove(cell_id);
    }
}

fn strip_set_from_complex(
    store: &mut InMemorySpaceStore,
    complex_id: &Id,
    removed_cells: &BTreeSet<Id>,
    removed_incidences: &BTreeSet<Id>,
) {
    let Some(complex) = store.complexes.get_mut(complex_id) else {
        return;
    };
    complex.cell_ids.retain(|id| !removed_cells.contains(id));
    complex
        .incidence_ids
        .retain(|id| !removed_incidences.contains(id));
    let max_dim = complex
        .cell_ids
        .iter()
        .filter_map(|id| store.cells.get(id).map(|cell| cell.dimension))
        .max()
        .unwrap_or(0);
    complex.max_dimension = max_dim;
}

fn apply_upsert_incidence(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    mut incidence: Incidence,
) -> Result<()> {
    ensure_same_space(
        "incidence.space_id",
        &incidence.id,
        &incidence.space_id,
        space_id,
    )?;
    incidence.relation_type = normalize_required("relation_type", incidence.relation_type)?;
    if let Some(prev) = store.incidences.get(&incidence.id) {
        ensure_same_space("incidence_id", &incidence.id, &prev.space_id, space_id)?;
    }
    store.validate_incidence_references(&incidence)?;
    store
        .incidences
        .insert(incidence.id.clone(), incidence.clone());
    Ok(())
}

fn apply_remove_incidence(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    policy: DanglingPolicy,
    incidence_id: &Id,
) -> Result<()> {
    let existing = store
        .incidences
        .get(incidence_id)
        .ok_or_else(|| missing("incidence_id", incidence_id))?
        .clone();
    ensure_same_space("incidence_id", incidence_id, &existing.space_id, space_id)?;

    let complexes: Vec<Id> = store
        .complexes
        .values()
        .filter(|cx| &cx.space_id == space_id && cx.incidence_ids.contains(incidence_id))
        .map(|cx| cx.id.clone())
        .collect();
    if !complexes.is_empty() && policy == DanglingPolicy::Reject {
        return Err(malformed(
            "incidence_id",
            format!(
                "cannot remove incidence {incidence_id}: referenced by complexes {complexes:?}"
            ),
        ));
    }
    for cx_id in complexes {
        if let Some(cx) = store.complexes.get_mut(&cx_id) {
            cx.incidence_ids.retain(|id| id != incidence_id);
        }
    }
    store.incidences.remove(incidence_id);
    if let Some(space) = store.spaces.get_mut(space_id) {
        space.incidence_ids.retain(|id| id != incidence_id);
    }
    Ok(())
}

fn apply_upsert_complex(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    mut complex: Complex,
) -> Result<()> {
    ensure_same_space("complex.space_id", &complex.id, &complex.space_id, space_id)?;
    complex.name = normalize_required("name", complex.name)?;
    complex.complex_type = normalize_complex_type(complex.complex_type)?;
    complex.cell_ids = unique_ids(complex.cell_ids);
    complex.incidence_ids = unique_ids(complex.incidence_ids);
    if let Some(prev) = store.complexes.get(&complex.id) {
        ensure_same_space("complex_id", &complex.id, &prev.space_id, space_id)?;
    }
    complex.max_dimension = store.validate_complex_references(&complex)?;
    store.complexes.insert(complex.id.clone(), complex.clone());
    Ok(())
}

fn apply_remove_complex(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    complex_id: &Id,
) -> Result<()> {
    let existing = store
        .complexes
        .get(complex_id)
        .ok_or_else(|| missing("complex_id", complex_id))?;
    ensure_same_space("complex_id", complex_id, &existing.space_id, space_id)?;
    store.complexes.remove(complex_id);
    if let Some(space) = store.spaces.get_mut(space_id) {
        space.complex_ids.retain(|id| id != complex_id);
    }
    Ok(())
}

fn refresh_complex_max_dimensions_for_cell(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    cell_id: &Id,
) {
    let cx_ids: Vec<Id> = store
        .complexes
        .values()
        .filter(|cx| &cx.space_id == space_id && cx.cell_ids.contains(cell_id))
        .map(|cx| cx.id.clone())
        .collect();
    for cx_id in cx_ids {
        if let Some(cx) = store.complexes.get_mut(&cx_id) {
            let max_dim = cx
                .cell_ids
                .iter()
                .filter_map(|id| store.cells.get(id).map(|cell| cell.dimension))
                .max()
                .unwrap_or(0);
            cx.max_dimension = max_dim;
        }
    }
}

fn collect_space_only_contexts(
    store: &InMemorySpaceStore,
    space_id: &Id,
    before_cells: &BTreeMap<Id, Cell>,
) -> BTreeSet<Id> {
    let Some(space) = store.spaces.get(space_id) else {
        return BTreeSet::new();
    };
    let cell_contexts: BTreeSet<&Id> = before_cells
        .values()
        .flat_map(|cell| cell.context_ids.iter())
        .collect();
    space
        .context_ids
        .iter()
        .filter(|ctx_id| !cell_contexts.contains(ctx_id))
        .cloned()
        .collect()
}

fn rebuild_space_contexts(
    store: &mut InMemorySpaceStore,
    space_id: &Id,
    space_only_contexts: &BTreeSet<Id>,
) {
    let mut cell_ids = Vec::new();
    let mut contexts = space_only_contexts.clone();
    for cell in store.cells.values() {
        if &cell.space_id != space_id {
            continue;
        }
        cell_ids.push(cell.id.clone());
        contexts.extend(cell.context_ids.iter().cloned());
    }
    let incidence_ids: Vec<Id> = store
        .incidences
        .values()
        .filter(|inc| &inc.space_id == space_id)
        .map(|inc| inc.id.clone())
        .collect();
    let complex_ids: Vec<Id> = store
        .complexes
        .values()
        .filter(|cx| &cx.space_id == space_id)
        .map(|cx| cx.id.clone())
        .collect();
    if let Some(space) = store.spaces.get_mut(space_id) {
        space.cell_ids = cell_ids;
        space.incidence_ids = incidence_ids;
        space.complex_ids = complex_ids;
        space.context_ids = contexts.into_iter().collect();
    }
}

pub(super) fn verify_space_integrity(store: &InMemorySpaceStore, space_id: &Id) -> Result<()> {
    for cell in store.cells.values().filter(|c| &c.space_id == space_id) {
        verify_cell_integrity(store, cell)?;
    }
    for inc in store
        .incidences
        .values()
        .filter(|i| &i.space_id == space_id)
    {
        store.validate_incidence_references(inc)?;
    }
    for cx in store.complexes.values().filter(|c| &c.space_id == space_id) {
        let computed = store.validate_complex_references(cx)?;
        if cx.max_dimension != computed {
            return Err(malformed(
                "complex.max_dimension",
                format!(
                    "complex {} has max_dimension {}, expected {computed}",
                    cx.id, cx.max_dimension
                ),
            ));
        }
    }
    Ok(())
}

fn verify_cell_integrity(store: &InMemorySpaceStore, cell: &Cell) -> Result<()> {
    store.validate_cell_references(cell)?;
    for boundary_id in &cell.boundary {
        let boundary = store.cell_in_space("boundary", boundary_id, &cell.space_id)?;
        if !boundary.coboundary.contains(&cell.id) {
            return Err(malformed(
                "coboundary",
                format!(
                    "boundary cell {boundary_id} is missing inverse coboundary link to {}",
                    cell.id
                ),
            ));
        }
    }
    for cob_id in &cell.coboundary {
        let cob = store.cell_in_space("coboundary", cob_id, &cell.space_id)?;
        if !cob.boundary.contains(&cell.id) {
            return Err(malformed(
                "boundary",
                format!(
                    "coboundary cell {cob_id} is missing inverse boundary link to {}",
                    cell.id
                ),
            ));
        }
    }
    Ok(())
}
