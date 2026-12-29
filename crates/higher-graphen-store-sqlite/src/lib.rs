//! Domain-neutral SQLite storage adapter for HigherGraphen spaces, patches, and queries.
//!
//! [`SqliteSpaceStore`] implements [`SpaceReader`] and [`SpaceWriter`] using WAL-mode
//! SQLite tables prefixed with `hg_` so downstream applications can co-locate domain
//! sidecar tables inside the same database file and commit them in the same ACID
//! transaction via [`SqliteSpaceStore::with_transaction`].

mod batch_read;
mod codec;
mod evidence;
mod mat_view;
mod mat_view_sync;
mod morphism;
mod patch;
mod patch_ops;
mod read;
mod resolution;
mod schema;
mod schema_migrate;
mod session;
mod surrogate;
mod tx_guard;

use codec::sql_err;
use higher_graphen_core::{CoreError, Id, Result};
use higher_graphen_structure::space::{
    analyze_graph_in, find_simple_cycles_in, matches_path_pattern_in, reachable_in, walk_paths_in,
    Cell, CellQuery, Complex, CycleSearchOptions, GraphAnalyticsInput, GraphAnalyticsReport,
    GraphPath, InMemorySpaceStore, Incidence, IncidenceQuery, PathPattern, PathPatternMatch,
    ReachabilityQuery, ReachabilityResult, Space, SpacePatch, SpacePatchReceipt, SpaceReader,
    SpaceSnapshot, SpaceWriter, TraversalDirection,
};
use higher_graphen_structure::topology::SimpleCycleIndicator;
use rusqlite::{params, Connection, TransactionBehavior};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub use evidence::EvidenceHistoryEntry;
pub use higher_graphen_evidence::ledger::{
    AssuranceCounts, AssuranceEvalConfig, AssuranceReport, AssuranceSubject, AssuranceTier,
    EvidenceQuery, EvidenceVerdict, FreshnessState, LedgerEvidenceRecord, SymbolAssuranceEntry,
    VerificationScope, Watermark, WatermarkRole,
};
pub use mat_view::MaterializedReachSpec;
pub use patch::SqliteSpaceTx;
pub use resolution::{AcceptedResolution, ResolutionHistoryEntry};
pub use schema::SQLITE_SCHEMA_VERSION;
pub use session::SessionReviewRow;

/// Persistent SQLite-backed store implementing [`SpaceReader`] and [`SpaceWriter`].
pub struct SqliteSpaceStore {
    conn: Connection,
}

impl SqliteSpaceStore {
    /// Opens or creates a SQLite space store at `path` and ensures the `hg_*` schema exists.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|err| CoreError::storage_failure("create_dir_all", err.to_string()))?;
            }
        }
        let mut conn = Connection::open(path).map_err(|err| sql_err("open", err))?;
        schema::initialize_schema(&mut conn)?;
        Ok(Self { conn })
    }

    /// Creates an ephemeral in-memory SQLite space store (useful for tests).
    pub fn open_in_memory() -> Result<Self> {
        let mut conn =
            Connection::open_in_memory().map_err(|err| sql_err("open_in_memory", err))?;
        schema::initialize_schema(&mut conn)?;
        Ok(Self { conn })
    }

    /// Returns a shared reference to the underlying SQLite connection for co-located queries.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Reads a metadata value from `hg_meta`.
    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        read::get_meta(&self.conn, key)
    }

    /// Writes a metadata key-value pair to `hg_meta`.
    pub fn set_meta(&mut self, key: &str, value: &str) -> Result<()> {
        patch::set_meta_conn(&self.conn, key, value)
    }

    /// Inserts or updates a persistent accepted resolution entry in `hg_accepted_resolutions`.
    pub fn upsert_accepted_resolution(&mut self, resolution: &AcceptedResolution) -> Result<()> {
        self.with_transaction(|tx| tx.upsert_accepted_resolution(resolution))
    }

    /// Removes a persistent accepted resolution entry from `hg_accepted_resolutions`.
    pub fn remove_accepted_resolution(
        &mut self,
        space_id: &Id,
        resolution_key: &str,
    ) -> Result<bool> {
        self.with_transaction(|tx| tx.remove_accepted_resolution(space_id, resolution_key))
    }

    /// Reads a persistent accepted resolution entry from `hg_accepted_resolutions`.
    pub fn get_accepted_resolution(
        &self,
        space_id: &Id,
        resolution_key: &str,
    ) -> Result<Option<AcceptedResolution>> {
        resolution::get_accepted_resolution(&self.conn, space_id, resolution_key)
    }

    /// Lists persistent accepted resolutions for `space_id`, optionally filtered by
    /// `from_cell_id` and/or `relation_type`.
    pub fn list_accepted_resolutions(
        &self,
        space_id: &Id,
        from_cell_id: Option<&Id>,
        relation_type: Option<&str>,
    ) -> Result<Vec<AcceptedResolution>> {
        resolution::list_accepted_resolutions(&self.conn, space_id, from_cell_id, relation_type)
    }

    /// Lists append-only accepted-resolution history rows in chronological `history_id` order.
    pub fn list_resolution_history(
        &self,
        space_id: &Id,
        resolution_key: Option<&str>,
    ) -> Result<Vec<ResolutionHistoryEntry>> {
        resolution::list_resolution_history(&self.conn, space_id, resolution_key)
    }

    /// Inserts or updates an evidence ledger record in `hg_evidence`.
    ///
    /// Uses a single atomic SQLite upsert statement so callers holding a shared
    /// `&SqliteSpaceStore` reference can record evidence without exclusive `&mut` access.
    pub fn upsert_evidence(&self, record: &LedgerEvidenceRecord) -> Result<()> {
        evidence::upsert_evidence(&self.conn, record)
    }

    /// Inserts or updates a batch of evidence ledger records atomically in `hg_evidence`.
    pub fn upsert_evidence_batch(&mut self, records: &[LedgerEvidenceRecord]) -> Result<()> {
        self.with_transaction(|tx| tx.upsert_evidence_batch(records))
    }

    /// Removes an evidence ledger record from `hg_evidence`.
    pub fn remove_evidence(&mut self, space_id: &Id, evidence_id: &str) -> Result<bool> {
        self.with_transaction(|tx| tx.remove_evidence(space_id, evidence_id))
    }

    /// Removes all evidence ledger records of `kind` within `space_id`.
    pub fn remove_evidence_by_kind(&mut self, space_id: &Id, kind: &str) -> Result<usize> {
        self.with_transaction(|tx| tx.remove_evidence_by_kind(space_id, kind))
    }

    /// Counts evidence ledger records stored for `space_id`.
    pub fn count_evidence(&self, space_id: &Id) -> Result<usize> {
        evidence::count_evidence(&self.conn, space_id)
    }

    /// Reads one evidence ledger record from `hg_evidence`.
    pub fn get_evidence(
        &self,
        space_id: &Id,
        evidence_id: &str,
    ) -> Result<Option<LedgerEvidenceRecord>> {
        evidence::get_evidence(&self.conn, space_id, evidence_id)
    }

    /// Lists evidence ledger records matching `query` in deterministic `evidence_id` order.
    pub fn list_evidence(
        &self,
        space_id: &Id,
        query: &EvidenceQuery,
    ) -> Result<Vec<LedgerEvidenceRecord>> {
        evidence::list_evidence(&self.conn, space_id, query)
    }

    /// Lists append-only evidence history rows in chronological `history_id` order.
    pub fn list_evidence_history(
        &self,
        space_id: &Id,
        evidence_id: Option<&str>,
    ) -> Result<Vec<EvidenceHistoryEntry>> {
        evidence::list_evidence_history(&self.conn, space_id, evidence_id)
    }

    /// Registers or replaces a materialized reachability view and populates `hg_mat_reach`.
    pub fn register_materialized_reach_view(
        &mut self,
        spec: &MaterializedReachSpec,
    ) -> Result<usize> {
        self.with_transaction(|tx| tx.register_materialized_reach_view(spec))
    }

    /// Removes a materialized reachability view definition and all of its rows.
    pub fn remove_materialized_reach_view(&mut self, space_id: &Id, view_id: &str) -> Result<bool> {
        self.with_transaction(|tx| tx.remove_materialized_reach_view(space_id, view_id))
    }

    /// Lists materialized reachability view definitions registered for `space_id`.
    pub fn list_materialized_reach_views(
        &self,
        space_id: &Id,
    ) -> Result<Vec<MaterializedReachSpec>> {
        mat_view::list_views(&self.conn, space_id)
    }

    /// Rebuilds all rows of `view_id` from scratch.
    pub fn rebuild_materialized_reach_view(
        &mut self,
        space_id: &Id,
        view_id: &str,
    ) -> Result<usize> {
        self.with_transaction(|tx| tx.rebuild_materialized_reach_view(space_id, view_id))
    }

    /// Lists `(target_cell_id, min_hops)` reachable from `source_cell_id` in `view_id`.
    pub fn query_materialized_reach_from(
        &self,
        space_id: &Id,
        view_id: &str,
        source_cell_id: &Id,
    ) -> Result<Vec<(Id, usize)>> {
        mat_view::query_reach_from(&self.conn, space_id, view_id, source_cell_id)
    }

    /// Lists `(source_cell_id, min_hops)` reaching `target_cell_id` in `view_id`.
    pub fn query_materialized_reach_to(
        &self,
        space_id: &Id,
        view_id: &str,
        target_cell_id: &Id,
    ) -> Result<Vec<(Id, usize)>> {
        mat_view::query_reach_to(&self.conn, space_id, view_id, target_cell_id)
    }

    /// Returns the distinct target cell IDs present in `view_id`.
    pub fn list_materialized_reach_targets(
        &self,
        space_id: &Id,
        view_id: &str,
    ) -> Result<std::collections::BTreeSet<Id>> {
        mat_view::list_reach_targets(&self.conn, space_id, view_id)
    }

    /// Lists `(target_cell_id, min_hops, has_priority)` reachable from `source_cell_id`.
    pub fn query_materialized_reach_from_with_priority(
        &self,
        space_id: &Id,
        view_id: &str,
        source_cell_id: &Id,
    ) -> Result<Vec<(Id, usize, bool)>> {
        mat_view::query_reach_from_with_priority(&self.conn, space_id, view_id, source_cell_id)
    }

    /// Lists `(source_cell_id, min_hops, has_priority)` reaching `target_cell_id`.
    pub fn query_materialized_reach_to_with_priority(
        &self,
        space_id: &Id,
        view_id: &str,
        target_cell_id: &Id,
    ) -> Result<Vec<(Id, usize, bool)>> {
        mat_view::query_reach_to_with_priority(&self.conn, space_id, view_id, target_cell_id)
    }

    /// Inserts or updates a persistent [`higher_graphen_structure::morphism::Morphism`].
    pub fn upsert_morphism(
        &mut self,
        morphism: &higher_graphen_structure::morphism::Morphism,
    ) -> Result<()> {
        self.with_transaction(|tx| tx.upsert_morphism(morphism))
    }

    /// Removes a persistent morphism from `hg_morphisms`.
    pub fn remove_morphism(&mut self, morphism_id: &Id) -> Result<bool> {
        self.with_transaction(|tx| tx.remove_morphism(morphism_id))
    }

    /// Reads one persistent morphism from `hg_morphisms`.
    pub fn get_morphism(
        &self,
        morphism_id: &Id,
    ) -> Result<Option<higher_graphen_structure::morphism::Morphism>> {
        morphism::get_morphism(&self.conn, morphism_id)
    }

    /// Lists persistent morphisms filtered by optional source and/or target space IDs.
    pub fn list_morphisms(
        &self,
        source_space_id: Option<&Id>,
        target_space_id: Option<&Id>,
    ) -> Result<Vec<higher_graphen_structure::morphism::Morphism>> {
        morphism::list_morphisms(&self.conn, source_space_id, target_space_id)
    }

    /// Executes `f` inside a single ACID SQLite transaction.
    ///
    /// Returns the closure result after committing, or rolls back automatically on error.
    pub fn with_transaction<T>(
        &mut self,
        f: impl FnOnce(&mut SqliteSpaceTx<'_>) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|err| sql_err("begin_transaction", err))?;
        let mut space_tx = SqliteSpaceTx::new(tx);
        let value = f(&mut space_tx)?;
        space_tx.commit()?;
        Ok(value)
    }

    /// Validates and imports a [`SpaceSnapshot`] atomically into this store.
    pub fn import_snapshot(&mut self, snapshot: SpaceSnapshot) -> Result<()> {
        let validated = InMemorySpaceStore::from_snapshot(snapshot)?.snapshot();
        self.with_transaction(|tx| {
            for space in validated.spaces {
                let empty = Space {
                    id: space.id,
                    name: space.name,
                    description: space.description,
                    cell_ids: Vec::new(),
                    incidence_ids: Vec::new(),
                    complex_ids: Vec::new(),
                    context_ids: space.context_ids,
                };
                tx.create_space(empty)?;
            }
            for cell in validated.cells {
                let space_id = cell.space_id.clone();
                tx.apply_space_patch(SpacePatch::new(space_id).upsert_cell(cell))?;
            }
            for incidence in validated.incidences {
                let space_id = incidence.space_id.clone();
                tx.apply_space_patch(SpacePatch::new(space_id).upsert_incidence(incidence))?;
            }
            for complex in validated.complexes {
                let space_id = complex.space_id.clone();
                tx.apply_space_patch(SpacePatch::new(space_id).upsert_complex(complex))?;
            }
            Ok(())
        })
    }

    /// Writes a WAL-safe atomic snapshot of this database to `target_path` using
    /// SQLite `VACUUM INTO` followed by atomic rename.
    pub fn vacuum_into(&self, target_path: impl AsRef<Path>) -> Result<()> {
        let target = target_path.as_ref();
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| CoreError::storage_failure("vacuum_mkdir", err.to_string()))?;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let file_name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("space.db");
        let tmp_path = parent.join(format!(
            "{file_name}.snap.{}.{nanos}.tmp",
            std::process::id()
        ));
        let tmp_str = tmp_path.to_str().ok_or_else(|| {
            CoreError::storage_failure("vacuum_into", "snapshot path is not valid UTF-8")
        })?;
        let exec_res = self
            .conn
            .execute("VACUUM INTO ?1", params![tmp_str])
            .map_err(|err| sql_err("vacuum_into", err));
        if let Err(err) = exec_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        fs::rename(&tmp_path, target).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            CoreError::storage_failure("vacuum_rename", err.to_string())
        })
    }

    /// Convenience wrapper over [`reachable_in`].
    pub fn reachable(&self, query: &ReachabilityQuery) -> Result<ReachabilityResult> {
        reachable_in(self, query)
    }

    /// Convenience wrapper over [`walk_paths_in`].
    pub fn walk_paths(&self, query: &ReachabilityQuery) -> Result<Vec<GraphPath>> {
        walk_paths_in(self, query)
    }

    /// Convenience wrapper over [`find_simple_cycles_in`].
    pub fn find_simple_cycles(
        &self,
        space_id: &Id,
        options: &CycleSearchOptions,
    ) -> Result<Vec<SimpleCycleIndicator>> {
        find_simple_cycles_in(self, space_id, options)
    }

    /// Convenience wrapper over [`matches_path_pattern_in`].
    pub fn matches_path_pattern(&self, pattern: &PathPattern) -> Result<Vec<PathPatternMatch>> {
        matches_path_pattern_in(self, pattern)
    }

    /// Convenience wrapper over [`analyze_graph_in`].
    pub fn analyze_graph(&self, input: &GraphAnalyticsInput) -> Result<GraphAnalyticsReport> {
        analyze_graph_in(self, input)
    }
}

impl SpaceReader for SqliteSpaceStore {
    fn get_space(&self, id: &Id) -> Result<Option<Space>> {
        read::get_space(&self.conn, id)
    }

    fn get_cell(&self, id: &Id) -> Result<Option<Cell>> {
        read::get_cell(&self.conn, id)
    }

    fn get_incidence(&self, id: &Id) -> Result<Option<Incidence>> {
        read::get_incidence(&self.conn, id)
    }

    fn get_complex(&self, id: &Id) -> Result<Option<Complex>> {
        read::get_complex(&self.conn, id)
    }

    fn list_spaces(&self) -> Result<Vec<Space>> {
        read::list_spaces(&self.conn)
    }

    fn query_cells_view(&self, query: &CellQuery) -> Result<Vec<Cell>> {
        read::query_cells(&self.conn, query)
    }

    fn query_incidences_view(&self, query: &IncidenceQuery) -> Result<Vec<Incidence>> {
        read::query_incidences(&self.conn, query)
    }

    fn list_cells_in_space(&self, space_id: &Id) -> Result<Vec<Cell>> {
        read::list_cells_in_space(&self.conn, space_id)
    }

    fn list_incidences_in_space(&self, space_id: &Id) -> Result<Vec<Incidence>> {
        read::list_incidences_in_space(&self.conn, space_id)
    }

    fn list_complexes_in_space(&self, space_id: &Id) -> Result<Vec<Complex>> {
        read::list_complexes_in_space(&self.conn, space_id)
    }

    fn incident_edges(
        &self,
        space_id: &Id,
        cell_id: &Id,
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<Vec<Incidence>> {
        read::incident_edges(&self.conn, space_id, cell_id, direction, relation_types)
    }

    fn incident_edges_batch(
        &self,
        space_id: &Id,
        cell_ids: &[Id],
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<BTreeMap<Id, Vec<Incidence>>> {
        batch_read::incident_edges_batch(&self.conn, space_id, cell_ids, direction, relation_types)
    }

    fn count_cells_in_space(&self, space_id: &Id) -> Result<usize> {
        read::count_cells_in_space(&self.conn, space_id)
    }

    fn export_snapshot(&self) -> Result<SpaceSnapshot> {
        read::export_snapshot(&self.conn)
    }
}

impl SpaceWriter for SqliteSpaceStore {
    fn create_space(&mut self, space: Space) -> Result<Space> {
        self.with_transaction(|tx| tx.create_space(space))
    }

    fn apply_space_patch(&mut self, patch: SpacePatch) -> Result<SpacePatchReceipt> {
        self.with_transaction(|tx| tx.apply_space_patch(patch))
    }
}
