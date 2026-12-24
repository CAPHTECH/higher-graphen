//! Concurrency integration tests for `SqliteSpaceStore`.

use higher_graphen_core::Id;
use higher_graphen_store_sqlite::SqliteSpaceStore;
use higher_graphen_structure::space::{
    Cell, CellQuery, Space, SpacePatch, SpaceReader, SpaceWriter,
};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("hg-sqlite-conc-{label}-{pid}-{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir.join("space.db")
}

fn cleanup_db(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

fn seed_space(path: &Path, space_id: &Id) {
    let mut store = SqliteSpaceStore::open(path).expect("open store");
    store
        .create_space(Space::new(space_id.clone(), "concurrency"))
        .expect("create space");
}

#[test]
fn concurrent_writers_with_immediate_transactions_succeed() {
    let db_path = temp_db_path("immediate");
    let space_id = Id::new("space:conc").expect("space id");
    seed_space(&db_path, &space_id);

    let thread_count = 8usize;
    let barrier = Arc::new(Barrier::new(thread_count));
    let mut handles = Vec::with_capacity(thread_count);

    for idx in 0..thread_count {
        let path = db_path.clone();
        let sp = space_id.clone();
        let start = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> higher_graphen_core::Result<()> {
            let mut store = SqliteSpaceStore::open(&path)?;
            start.wait();
            store.with_transaction(|tx| {
                // Perform a read before writing; under DEFERRED transactions two threads
                // upgrading simultaneously fail immediately with SQLITE_BUSY.
                let _: i64 = tx
                    .connection()
                    .query_row("SELECT COUNT(*) FROM hg_cells", [], |r| r.get(0))
                    .map_err(|err| {
                        higher_graphen_core::CoreError::storage_failure("count", err.to_string())
                    })?;
                let cell_id = Id::new(format!("cell:worker:{idx}"))?;
                let cell = Cell::new(cell_id, sp.clone(), 0, "node").with_label(format!("n{idx}"));
                tx.apply_space_patch(SpacePatch::new(sp.clone()).upsert_cell(cell))?;
                Ok(())
            })?;
            Ok(())
        }));
    }

    for handle in handles {
        handle
            .join()
            .expect("worker thread panicked")
            .expect("concurrent immediate tx should succeed");
    }

    let store = SqliteSpaceStore::open(&db_path).expect("reopen store");
    let cells = store
        .query_cells_view(&CellQuery::new().in_space(space_id))
        .expect("query cells");
    assert_eq!(cells.len(), thread_count);

    cleanup_db(&db_path);
}

#[test]
fn open_initialized_store_succeeds_while_writer_holds_immediate_lock() {
    let db_path = temp_db_path("ro-open");
    let space_id = Id::new("space:ro").expect("space id");
    {
        let mut store = SqliteSpaceStore::open(&db_path).expect("open store");
        store
            .create_space(Space::new(space_id.clone(), "ro-open"))
            .expect("create space");
        let cell = Cell::new(
            Id::new("cell:seed").expect("cell id"),
            space_id.clone(),
            0,
            "node",
        );
        store
            .apply_space_patch(SpacePatch::new(space_id.clone()).upsert_cell(cell))
            .expect("seed cell");
    }

    let writer = Connection::open(&db_path).expect("open raw writer");
    writer
        .execute_batch("BEGIN IMMEDIATE;")
        .expect("acquire immediate lock");

    let reader = SqliteSpaceStore::open(&db_path).expect("open must not require write lock");
    let cells = reader
        .query_cells_view(&CellQuery::new().in_space(space_id))
        .expect("read under active writer must succeed");
    assert_eq!(cells.len(), 1);

    writer.execute_batch("ROLLBACK;").expect("release lock");
    drop(reader);
    drop(writer);
    cleanup_db(&db_path);
}

#[test]
fn twelve_threads_cold_open_wal_database_without_lock_errors() {
    let db_path = temp_db_path("cold-open-12");
    let thread_count = 12usize;
    let barrier = Arc::new(Barrier::new(thread_count));
    let mut handles = Vec::with_capacity(thread_count);

    for _ in 0..thread_count {
        let path = db_path.clone();
        let start = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> higher_graphen_core::Result<()> {
            start.wait();
            let _store = SqliteSpaceStore::open(&path)?;
            Ok(())
        }));
    }

    for handle in handles {
        handle
            .join()
            .expect("worker panicked")
            .expect("cold open WAL retry must succeed");
    }

    cleanup_db(&db_path);
}
