//! Atomic immediate-transaction or nested-savepoint helper for shared `&Connection` writes.

use crate::codec::sql_err;
use crate::schema::retry_busy;
use higher_graphen_core::CoreError;
use rusqlite::Connection;

struct RollbackGuard<'a> {
    conn: &'a Connection,
    active: bool,
    savepoint: Option<&'static str>,
}

impl<'a> RollbackGuard<'a> {
    fn new_tx(conn: &'a Connection) -> Self {
        Self {
            conn,
            active: true,
            savepoint: None,
        }
    }

    fn new_savepoint(conn: &'a Connection, name: &'static str) -> Self {
        Self {
            conn,
            active: true,
            savepoint: Some(name),
        }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for RollbackGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        match self.savepoint {
            None => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
            Some(name) => {
                let _ = self
                    .conn
                    .execute_batch(&format!("ROLLBACK TO {name}; RELEASE {name};"));
            }
        }
    }
}

/// Runs `f` atomically inside `BEGIN IMMEDIATE` when `conn` is in autocommit mode,
/// or inside a SQLite savepoint when a transaction is already active.
pub(crate) fn with_immediate_or_savepoint<T, E>(
    conn: &Connection,
    op: &str,
    f: impl FnOnce(&Connection) -> std::result::Result<T, E>,
) -> std::result::Result<T, E>
where
    E: From<CoreError>,
{
    if conn.is_autocommit() {
        run_immediate_tx(conn, op, f)
    } else {
        run_savepoint(conn, op, f)
    }
}

fn run_immediate_tx<T, E>(
    conn: &Connection,
    op: &str,
    f: impl FnOnce(&Connection) -> std::result::Result<T, E>,
) -> std::result::Result<T, E>
where
    E: From<CoreError>,
{
    retry_busy(op, || conn.execute_batch("BEGIN IMMEDIATE"))?;
    let mut guard = RollbackGuard::new_tx(conn);
    let value = f(conn)?;
    conn.execute_batch("COMMIT")
        .map_err(|err| sql_err(op, err))?;
    guard.disarm();
    Ok(value)
}

fn run_savepoint<T, E>(
    conn: &Connection,
    op: &str,
    f: impl FnOnce(&Connection) -> std::result::Result<T, E>,
) -> std::result::Result<T, E>
where
    E: From<CoreError>,
{
    const SP_NAME: &str = "hg_nested_op";
    conn.execute_batch(&format!("SAVEPOINT {SP_NAME}"))
        .map_err(|err| sql_err(op, err))?;
    let mut guard = RollbackGuard::new_savepoint(conn, SP_NAME);
    let value = f(conn)?;
    conn.execute_batch(&format!("RELEASE {SP_NAME}"))
        .map_err(|err| sql_err(op, err))?;
    guard.disarm();
    Ok(value)
}
