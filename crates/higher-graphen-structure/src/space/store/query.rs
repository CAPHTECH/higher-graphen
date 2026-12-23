use super::super::*;
use super::patch::verify_space_integrity;
use super::InMemorySpaceStore;

impl InMemorySpaceStore {
    /// Returns incidences matching all supplied query selectors.
    #[must_use]
    pub fn query_incidences(&self, query: &IncidenceQuery) -> Vec<Incidence> {
        self.incidences
            .values()
            .filter(|incidence| query.matches(incidence))
            .cloned()
            .collect()
    }

    /// Returns all cells belonging to `space_id`, sorted by identifier.
    pub fn cells_in_space(&self, space_id: &Id) -> Result<Vec<Cell>> {
        self.ensure_space_exists(space_id)?;
        Ok(self
            .cells
            .values()
            .filter(|cell| &cell.space_id == space_id)
            .cloned()
            .collect())
    }

    /// Returns all incidences belonging to `space_id`, sorted by identifier.
    pub fn incidences_in_space(&self, space_id: &Id) -> Result<Vec<Incidence>> {
        self.ensure_space_exists(space_id)?;
        Ok(self
            .incidences
            .values()
            .filter(|inc| &inc.space_id == space_id)
            .cloned()
            .collect())
    }

    /// Captures a serializable, deterministic snapshot of all store contents.
    #[must_use]
    pub fn snapshot(&self) -> SpaceSnapshot {
        SpaceSnapshot {
            spaces: self.spaces.values().cloned().collect(),
            cells: self.cells.values().cloned().collect(),
            incidences: self.incidences.values().cloned().collect(),
            complexes: self.complexes.values().cloned().collect(),
        }
    }

    /// Reconstructs and validates a store from a [`SpaceSnapshot`] by replaying insertions.
    pub fn from_snapshot(snapshot: SpaceSnapshot) -> Result<Self> {
        let mut store = Self::new();
        insert_snapshot_spaces(&mut store, snapshot.spaces)?;
        let expected_coboundary = insert_snapshot_cells(&mut store, snapshot.cells)?;
        insert_snapshot_incidences(&mut store, snapshot.incidences)?;
        insert_snapshot_complexes(&mut store, snapshot.complexes)?;
        verify_snapshot_coboundary(&store, &expected_coboundary)?;
        let space_ids: Vec<Id> = store.spaces.keys().cloned().collect();
        for space_id in space_ids {
            verify_space_integrity(&store, &space_id)?;
        }
        Ok(store)
    }

    /// Builds a deterministic [`SpacePatch`] that replaces all cells and incidences
    /// in `space_id` whose `provenance.source.uri` matches `source_uri`.
    ///
    /// This is a Pattern B convenience helper layered purely over [`SpacePatch`].
    pub fn build_replace_by_source_uri_patch(
        &self,
        space_id: Id,
        source_uri: &str,
        new_cells: Vec<Cell>,
        new_incidences: Vec<Incidence>,
        dangling_policy: DanglingPolicy,
    ) -> Result<SpacePatch> {
        super::super::build_replace_origin_patch_from_reader(
            self,
            space_id,
            source_uri,
            new_cells,
            new_incidences,
            dangling_policy,
        )
    }
}

fn insert_snapshot_spaces(store: &mut InMemorySpaceStore, mut spaces: Vec<Space>) -> Result<()> {
    spaces.sort_by(|a, b| a.id.cmp(&b.id));
    for mut space in spaces {
        space.cell_ids.clear();
        space.incidence_ids.clear();
        space.complex_ids.clear();
        store.insert_space(space)?;
    }
    Ok(())
}

fn insert_snapshot_cells(
    store: &mut InMemorySpaceStore,
    mut cells: Vec<Cell>,
) -> Result<Vec<(Id, Vec<Id>)>> {
    cells.sort_by(|a, b| a.dimension.cmp(&b.dimension).then_with(|| a.id.cmp(&b.id)));
    let mut expected_coboundary = Vec::with_capacity(cells.len());
    for mut cell in cells {
        let coboundary = unique_ids(std::mem::take(&mut cell.coboundary));
        expected_coboundary.push((cell.id.clone(), coboundary));
        store.insert_cell(cell)?;
    }
    Ok(expected_coboundary)
}

fn insert_snapshot_incidences(
    store: &mut InMemorySpaceStore,
    mut incidences: Vec<Incidence>,
) -> Result<()> {
    incidences.sort_by(|a, b| a.id.cmp(&b.id));
    for incidence in incidences {
        store.insert_incidence(incidence)?;
    }
    Ok(())
}

fn insert_snapshot_complexes(
    store: &mut InMemorySpaceStore,
    mut complexes: Vec<Complex>,
) -> Result<()> {
    complexes.sort_by(|a, b| a.id.cmp(&b.id));
    for complex in complexes {
        store.insert_complex(complex)?;
    }
    Ok(())
}

fn verify_snapshot_coboundary(
    store: &InMemorySpaceStore,
    expected: &[(Id, Vec<Id>)],
) -> Result<()> {
    for (cell_id, coboundary) in expected {
        let cell = store
            .cell(cell_id)
            .ok_or_else(|| missing("cell_id", cell_id))?;
        for cob_id in coboundary {
            if !cell.coboundary.contains(cob_id) {
                return Err(malformed(
                    "coboundary",
                    format!(
                        "snapshot cell {cell_id} declared coboundary {cob_id} without matching boundary link"
                    ),
                ));
            }
        }
    }
    Ok(())
}
