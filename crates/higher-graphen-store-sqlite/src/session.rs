//! Lazy SQLite persistence for stateful reasoning sessions, branches, snapshots, and reviews.
//!
//! Uses `CREATE TABLE IF NOT EXISTS hg_session*` on demand so `SQLITE_SCHEMA_VERSION`
//! remains unchanged and existing database migrations stay 100% compatible.

use crate::{codec::sql_err, SqliteSpaceStore};
use higher_graphen_core::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const SESSION_DDL: &str = "
CREATE TABLE IF NOT EXISTS hg_sessions (
    session_id TEXT PRIMARY KEY,
    active_branch TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS hg_session_snapshots (
    session_id TEXT NOT NULL,
    branch_name TEXT NOT NULL,
    seq INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (session_id, branch_name, seq)
);
CREATE TABLE IF NOT EXISTS hg_session_reviews (
    session_id TEXT NOT NULL,
    branch_name TEXT NOT NULL,
    item_id TEXT NOT NULL,
    decision TEXT NOT NULL,
    reviewer_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    seq INTEGER NOT NULL
);
";

/// Audit row recording an explicit review decision on a session item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionReviewRow {
    /// Reviewed item identifier.
    pub item_id: String,
    /// Explicit decision (`accepted` or `rejected`).
    pub decision: String,
    /// Reviewer identifier.
    pub reviewer_id: String,
    /// Recorded review rationale.
    pub reason: String,
    /// Snapshot sequence produced by this review.
    pub seq: i64,
}

fn sess_sql_err(err: rusqlite::Error) -> CoreError {
    sql_err("session", err)
}

fn ensure_session_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(SESSION_DDL).map_err(sess_sql_err)
}

fn session_err(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

impl SqliteSpaceStore {
    /// Creates a new reasoning session with an initial snapshot on `default_branch`.
    pub fn session_create(
        &self,
        session_id: &str,
        default_branch: &str,
        initial_payload_json: &str,
        note: &str,
    ) -> Result<()> {
        ensure_session_tables(&self.conn)?;
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT session_id FROM hg_sessions WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(sess_sql_err)?;
        if exists.is_some() {
            return Err(session_err(
                "session_id",
                format!("session '{session_id}' already exists"),
            ));
        }
        self.conn
            .execute(
                "INSERT INTO hg_sessions (session_id, active_branch, note) VALUES (?1, ?2, ?3)",
                params![session_id, default_branch, note],
            )
            .map_err(sess_sql_err)?;
        self.conn
            .execute(
                "INSERT INTO hg_session_snapshots (session_id, branch_name, seq, payload_json, note) VALUES (?1, ?2, 1, ?3, ?4)",
                params![session_id, default_branch, initial_payload_json, note],
            )
            .map_err(sess_sql_err)?;
        Ok(())
    }

    /// Returns the active branch name for `session_id`.
    pub fn session_active_branch(&self, session_id: &str) -> Result<String> {
        ensure_session_tables(&self.conn)?;
        self.conn
            .query_row(
                "SELECT active_branch FROM hg_sessions WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(sess_sql_err)?
            .ok_or_else(|| session_err("session_id", format!("session '{session_id}' not found")))
    }

    /// Switches the active branch for `session_id`.
    pub fn session_set_active_branch(&self, session_id: &str, branch: &str) -> Result<()> {
        ensure_session_tables(&self.conn)?;
        let _ = self.session_latest_snapshot(session_id, branch)?;
        self.conn
            .execute(
                "UPDATE hg_sessions SET active_branch = ?2 WHERE session_id = ?1",
                params![session_id, branch],
            )
            .map_err(sess_sql_err)?;
        Ok(())
    }

    /// Appends a new monotonic snapshot to `(session_id, branch)` and returns its sequence number.
    pub fn session_append_snapshot(
        &self,
        session_id: &str,
        branch: &str,
        payload_json: &str,
        note: &str,
    ) -> Result<i64> {
        ensure_session_tables(&self.conn)?;
        let max_seq: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(seq) FROM hg_session_snapshots WHERE session_id = ?1 AND branch_name = ?2",
                params![session_id, branch],
                |row| row.get(0),
            )
            .map_err(sess_sql_err)?;
        let next_seq = max_seq.unwrap_or(0) + 1;
        self.conn
            .execute(
                "INSERT INTO hg_session_snapshots (session_id, branch_name, seq, payload_json, note) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session_id, branch, next_seq, payload_json, note],
            )
            .map_err(sess_sql_err)?;
        Ok(next_seq)
    }

    /// Loads the latest snapshot `(seq, payload_json, note)` for `(session_id, branch)`.
    pub fn session_latest_snapshot(
        &self,
        session_id: &str,
        branch: &str,
    ) -> Result<(i64, String, String)> {
        ensure_session_tables(&self.conn)?;
        self.conn
            .query_row(
                "SELECT seq, payload_json, note FROM hg_session_snapshots WHERE session_id = ?1 AND branch_name = ?2 ORDER BY seq DESC LIMIT 1",
                params![session_id, branch],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(sess_sql_err)?
            .ok_or_else(|| {
                session_err(
                    "branch",
                    format!("branch '{branch}' not found in session '{session_id}'"),
                )
            })
    }

    /// Loads a specific snapshot `(seq, payload_json, note)` by sequence number.
    pub fn session_snapshot_at(
        &self,
        session_id: &str,
        branch: &str,
        seq: i64,
    ) -> Result<(i64, String, String)> {
        ensure_session_tables(&self.conn)?;
        self.conn
            .query_row(
                "SELECT seq, payload_json, note FROM hg_session_snapshots WHERE session_id = ?1 AND branch_name = ?2 AND seq = ?3",
                params![session_id, branch, seq],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(sess_sql_err)?
            .ok_or_else(|| {
                session_err(
                    "seq",
                    format!("snapshot seq {seq} not found on branch '{branch}' in session '{session_id}'"),
                )
            })
    }

    /// Lists all branches and their latest snapshot sequence number for `session_id`.
    pub fn session_list_branches(&self, session_id: &str) -> Result<Vec<(String, i64)>> {
        ensure_session_tables(&self.conn)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT branch_name, MAX(seq) FROM hg_session_snapshots WHERE session_id = ?1 GROUP BY branch_name ORDER BY branch_name ASC",
            )
            .map_err(sess_sql_err)?;
        let rows = stmt
            .query_map(params![session_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(sess_sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sess_sql_err)?);
        }
        Ok(out)
    }

    /// Records an explicit review audit row for an item on `(session_id, branch)`.
    #[allow(clippy::too_many_arguments)]
    pub fn session_record_review(
        &self,
        session_id: &str,
        branch: &str,
        item_id: &str,
        decision: &str,
        reviewer_id: &str,
        reason: &str,
        seq: i64,
    ) -> Result<()> {
        ensure_session_tables(&self.conn)?;
        self.conn
            .execute(
                "INSERT INTO hg_session_reviews (session_id, branch_name, item_id, decision, reviewer_id, reason, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![session_id, branch, item_id, decision, reviewer_id, reason, seq],
            )
            .map_err(sess_sql_err)?;
        Ok(())
    }

    /// Lists review audit rows recorded on `(session_id, branch)`.
    pub fn session_list_reviews(
        &self,
        session_id: &str,
        branch: &str,
    ) -> Result<Vec<SessionReviewRow>> {
        ensure_session_tables(&self.conn)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT item_id, decision, reviewer_id, reason, seq FROM hg_session_reviews WHERE session_id = ?1 AND branch_name = ?2 ORDER BY seq ASC, item_id ASC",
            )
            .map_err(sess_sql_err)?;
        let rows = stmt
            .query_map(params![session_id, branch], |row| {
                Ok(SessionReviewRow {
                    item_id: row.get(0)?,
                    decision: row.get(1)?,
                    reviewer_id: row.get(2)?,
                    reason: row.get(3)?,
                    seq: row.get(4)?,
                })
            })
            .map_err(sess_sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sess_sql_err)?);
        }
        Ok(out)
    }
}
