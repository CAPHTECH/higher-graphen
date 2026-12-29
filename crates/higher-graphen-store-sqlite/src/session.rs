//! Schema v7 SQLite persistence for stateful reasoning sessions, branches, snapshots, and reviews.
//!
//! All `hg_session*` tables are created by [`crate::schema::initialize_schema`].
//! Read operations execute pure `SELECT` queries with zero DDL or write locks.
//! Write operations execute atomically inside `BEGIN IMMEDIATE` (or a nested savepoint).

use crate::codec::{normalize_required, sql_err};
use crate::tx_guard::with_immediate_or_savepoint;
use crate::SqliteSpaceStore;
use higher_graphen_core::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Audit row recording an explicit review or rollback decision on a session item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionReviewRow {
    /// Reviewed item identifier (`"*"` for branch-level rollback events).
    pub item_id: String,
    /// Explicit decision (`accepted`, `rejected`, or `rolled_back`).
    pub decision: String,
    /// Reviewer or actor identifier.
    pub reviewer_id: String,
    /// Recorded review or rollback rationale.
    pub reason: String,
    /// Snapshot sequence produced by this review or rollback.
    pub seq: i64,
}

fn sess_sql_err(err: rusqlite::Error) -> CoreError {
    sql_err("session", err)
}

fn session_err(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn active_branch_conn(conn: &Connection, session_id: &str) -> Result<String> {
    conn.query_row(
        "SELECT active_branch FROM hg_sessions WHERE session_id = ?1",
        params![session_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(sess_sql_err)?
    .ok_or_else(|| session_err("session_id", format!("session '{session_id}' not found")))
}

fn resolve_branch_conn(
    conn: &Connection,
    session_id: &str,
    branch: Option<&str>,
) -> Result<String> {
    match branch {
        Some(name) => normalize_required("branch", name.to_owned()),
        None => active_branch_conn(conn, session_id),
    }
}

fn latest_snapshot_conn(
    conn: &Connection,
    session_id: &str,
    branch: &str,
) -> Result<(i64, String, String)> {
    conn.query_row(
        "SELECT seq, payload_json, note
         FROM hg_session_snapshots
         WHERE session_id = ?1 AND branch_name = ?2
         ORDER BY seq DESC LIMIT 1",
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

fn snapshot_at_conn(
    conn: &Connection,
    session_id: &str,
    branch: &str,
    seq: i64,
) -> Result<(i64, String, String)> {
    conn.query_row(
        "SELECT seq, payload_json, note
         FROM hg_session_snapshots
         WHERE session_id = ?1 AND branch_name = ?2 AND seq = ?3",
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

fn max_seq_conn(conn: &Connection, session_id: &str, branch: &str) -> Result<Option<i64>> {
    conn.query_row(
        "SELECT MAX(seq) FROM hg_session_snapshots WHERE session_id = ?1 AND branch_name = ?2",
        params![session_id, branch],
        |row| row.get(0),
    )
    .map_err(sess_sql_err)
}

fn insert_snapshot_conn(
    conn: &Connection,
    session_id: &str,
    branch: &str,
    seq: i64,
    payload_json: &str,
    note: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO hg_session_snapshots (session_id, branch_name, seq, payload_json, note)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![session_id, branch, seq, payload_json, note],
    )
    .map_err(sess_sql_err)?;
    Ok(())
}

fn insert_review_conn(
    conn: &Connection,
    session_id: &str,
    branch: &str,
    row: &SessionReviewRow,
) -> Result<()> {
    conn.execute(
        "INSERT INTO hg_session_reviews
            (session_id, branch_name, item_id, decision, reviewer_id, reason, seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            session_id,
            branch,
            row.item_id,
            row.decision,
            row.reviewer_id,
            row.reason,
            row.seq,
        ],
    )
    .map_err(sess_sql_err)?;
    Ok(())
}

impl SqliteSpaceStore {
    /// Atomically creates a new reasoning session with an initial snapshot on `default_branch`.
    pub fn session_create(
        &self,
        session_id: &str,
        default_branch: &str,
        initial_payload_json: &str,
        note: &str,
    ) -> Result<()> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let branch = normalize_required("branch", default_branch.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_create", |conn| {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT session_id FROM hg_sessions WHERE session_id = ?1",
                    params![sid],
                    |row| row.get(0),
                )
                .optional()
                .map_err(sess_sql_err)?;
            if exists.is_some() {
                return Err(session_err(
                    "session_id",
                    format!("session '{sid}' already exists"),
                ));
            }
            conn.execute(
                "INSERT INTO hg_sessions (session_id, active_branch, note) VALUES (?1, ?2, ?3)",
                params![sid, branch, note],
            )
            .map_err(sess_sql_err)?;
            insert_snapshot_conn(conn, &sid, &branch, 1, initial_payload_json, note)
        })
    }

    /// Returns the active branch name for `session_id` (pure read, zero DDL).
    pub fn session_active_branch(&self, session_id: &str) -> Result<String> {
        active_branch_conn(&self.conn, session_id)
    }

    /// Switches the active branch for `session_id` inside an atomic transaction.
    pub fn session_set_active_branch(&self, session_id: &str, branch: &str) -> Result<()> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let br = normalize_required("branch", branch.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_set_active_branch", |conn| {
            let _ = latest_snapshot_conn(conn, &sid, &br)?;
            conn.execute(
                "UPDATE hg_sessions SET active_branch = ?2 WHERE session_id = ?1",
                params![sid, br],
            )
            .map_err(sess_sql_err)?;
            Ok(())
        })
    }

    /// Appends a new monotonic snapshot to `(session_id, branch)` atomically and returns its sequence number.
    pub fn session_append_snapshot(
        &self,
        session_id: &str,
        branch: &str,
        payload_json: &str,
        note: &str,
    ) -> Result<i64> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let br = normalize_required("branch", branch.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_append_snapshot", |conn| {
            let next_seq = max_seq_conn(conn, &sid, &br)?.unwrap_or(0) + 1;
            insert_snapshot_conn(conn, &sid, &br, next_seq, payload_json, note)?;
            Ok(next_seq)
        })
    }

    /// Appends a snapshot only if the branch's current maximum sequence equals `expected_seq`.
    pub fn session_append_snapshot_cas(
        &self,
        session_id: &str,
        branch: &str,
        expected_seq: i64,
        payload_json: &str,
        note: &str,
    ) -> Result<i64> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let br = normalize_required("branch", branch.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_append_snapshot_cas", |conn| {
            let current = max_seq_conn(conn, &sid, &br)?.unwrap_or(0);
            if current != expected_seq {
                return Err(session_err(
                    "expected_seq",
                    format!(
                        "sequence mismatch on branch '{br}' in session '{sid}': expected {expected_seq}, actual {current}"
                    ),
                ));
            }
            let next_seq = current + 1;
            insert_snapshot_conn(conn, &sid, &br, next_seq, payload_json, note)?;
            Ok(next_seq)
        })
    }

    /// Atomically loads the latest snapshot on `branch` (or active branch), runs `f`,
    /// and appends the returned `(next_payload_json, note)` as `seq + 1` in one transaction.
    pub fn session_update_branch<T, E>(
        &self,
        session_id: &str,
        branch: Option<&str>,
        f: impl FnOnce(&str, i64, &str) -> std::result::Result<(String, String, T), E>,
    ) -> std::result::Result<(i64, T), E>
    where
        E: From<CoreError>,
    {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_update_branch", |conn| {
            let br = resolve_branch_conn(conn, &sid, branch)?;
            let (cur_seq, raw, _) = latest_snapshot_conn(conn, &sid, &br)?;
            let (next_payload, note, value) = f(&br, cur_seq, &raw)?;
            let next_seq = cur_seq + 1;
            insert_snapshot_conn(conn, &sid, &br, next_seq, &next_payload, &note)?;
            Ok((next_seq, value))
        })
    }

    /// Atomically updates a branch snapshot and inserts its matching `hg_session_reviews` audit row.
    #[allow(clippy::too_many_arguments)]
    pub fn session_commit_review<E>(
        &self,
        session_id: &str,
        branch: Option<&str>,
        item_id: &str,
        decision: &str,
        reviewer_id: &str,
        reason: &str,
        f: impl FnOnce(&str, i64, &str) -> std::result::Result<String, E>,
    ) -> std::result::Result<i64, E>
    where
        E: From<CoreError>,
    {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_commit_review", |conn| {
            let br = resolve_branch_conn(conn, &sid, branch)?;
            let (cur_seq, raw, _) = latest_snapshot_conn(conn, &sid, &br)?;
            let next_payload = f(&br, cur_seq, &raw)?;
            let next_seq = cur_seq + 1;
            let note = format!("review:{item_id}:{decision}");
            insert_snapshot_conn(conn, &sid, &br, next_seq, &next_payload, &note)?;
            let row = SessionReviewRow {
                item_id: item_id.to_owned(),
                decision: decision.to_owned(),
                reviewer_id: reviewer_id.to_owned(),
                reason: reason.to_owned(),
                seq: next_seq,
            };
            insert_review_conn(conn, &sid, &br, &row)?;
            Ok(next_seq)
        })
    }

    /// Atomically forks `from_branch` into a brand-new `to_branch` (rejecting collisions).
    pub fn session_fork_branch(
        &self,
        session_id: &str,
        from_branch: &str,
        to_branch: &str,
        switch_active: bool,
    ) -> Result<i64> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let from_br = normalize_required("from_branch", from_branch.to_owned())?;
        let to_br = normalize_required("to_branch", to_branch.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_fork_branch", |conn| {
            if max_seq_conn(conn, &sid, &to_br)?.is_some() {
                return Err(session_err(
                    "to_branch",
                    format!("branch '{to_br}' already exists in session '{sid}'"),
                ));
            }
            let (_, raw, _) = latest_snapshot_conn(conn, &sid, &from_br)?;
            let note = format!("branch_from:{from_br}");
            insert_snapshot_conn(conn, &sid, &to_br, 1, &raw, &note)?;
            if switch_active {
                conn.execute(
                    "UPDATE hg_sessions SET active_branch = ?2 WHERE session_id = ?1",
                    params![sid, to_br],
                )
                .map_err(sess_sql_err)?;
            }
            Ok(1)
        })
    }

    /// Atomically appends a rollback snapshot matching `target_seq` and writes a
    /// compensating `'rolled_back'` audit row into `hg_session_reviews`.
    pub fn session_rollback_to(
        &self,
        session_id: &str,
        branch: Option<&str>,
        target_seq: i64,
        actor: &str,
    ) -> Result<i64> {
        let sid = normalize_required("session_id", session_id.to_owned())?;
        with_immediate_or_savepoint(&self.conn, "session_rollback_to", |conn| {
            let br = resolve_branch_conn(conn, &sid, branch)?;
            let (_, target_raw, _) = snapshot_at_conn(conn, &sid, &br, target_seq)?;
            let (cur_seq, _, _) = latest_snapshot_conn(conn, &sid, &br)?;
            let next_seq = cur_seq + 1;
            let note = format!("rollback_to:{target_seq}");
            insert_snapshot_conn(conn, &sid, &br, next_seq, &target_raw, &note)?;
            let row = SessionReviewRow {
                item_id: "*".to_owned(),
                decision: "rolled_back".to_owned(),
                reviewer_id: actor.to_owned(),
                reason: note.clone(),
                seq: next_seq,
            };
            insert_review_conn(conn, &sid, &br, &row)?;
            Ok(next_seq)
        })
    }

    /// Loads the latest snapshot `(seq, payload_json, note)` for `(session_id, branch)` (pure read).
    pub fn session_latest_snapshot(
        &self,
        session_id: &str,
        branch: &str,
    ) -> Result<(i64, String, String)> {
        latest_snapshot_conn(&self.conn, session_id, branch)
    }

    /// Loads a specific snapshot `(seq, payload_json, note)` by sequence number (pure read).
    pub fn session_snapshot_at(
        &self,
        session_id: &str,
        branch: &str,
        seq: i64,
    ) -> Result<(i64, String, String)> {
        snapshot_at_conn(&self.conn, session_id, branch, seq)
    }

    /// Lists all branches and their latest snapshot sequence number for `session_id` (pure read).
    pub fn session_list_branches(&self, session_id: &str) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT branch_name, MAX(seq)
                 FROM hg_session_snapshots
                 WHERE session_id = ?1
                 GROUP BY branch_name
                 ORDER BY branch_name ASC",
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

    /// Records an explicit review or rollback audit row for an item on `(session_id, branch)`.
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
        let sid = normalize_required("session_id", session_id.to_owned())?;
        let br = normalize_required("branch", branch.to_owned())?;
        let row = SessionReviewRow {
            item_id: item_id.to_owned(),
            decision: decision.to_owned(),
            reviewer_id: reviewer_id.to_owned(),
            reason: reason.to_owned(),
            seq,
        };
        with_immediate_or_savepoint(&self.conn, "session_record_review", |conn| {
            insert_review_conn(conn, &sid, &br, &row)
        })
    }

    /// Lists review and rollback audit rows recorded on `(session_id, branch)` (pure read).
    pub fn session_list_reviews(
        &self,
        session_id: &str,
        branch: &str,
    ) -> Result<Vec<SessionReviewRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT item_id, decision, reviewer_id, reason, seq
                 FROM hg_session_reviews
                 WHERE session_id = ?1 AND branch_name = ?2
                 ORDER BY seq ASC, review_seq ASC, item_id ASC",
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
