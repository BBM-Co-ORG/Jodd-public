//! Cross-account move/copy bookkeeping (`note_transfers`, roadmap #6).
//! Split out of `db.rs` 2026-11-16.

use super::*;

/// Where a Move to another account stands (migration 36).
pub const TRANSFER_AWAITING_TARGET: &str = "awaiting_target";
/// The copy is on the target's server: the original's deletion may go.
pub const TRANSFER_TARGET_SAFE: &str = "target_safe";

/// One row of `note_transfers` (migration 36): a Move to another account
/// whose original waits for its copy (spec 2026-11-13-cross-account-move-copy
/// §4). `target_uuid` is the uuid the copy was written under; a backend that
/// assigns identity at create rekeys it, so readers resolve it through
/// `resolve_note_uuid` (gotcha #16).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteTransfer {
    pub source_account: String,
    pub source_uuid: String,
    pub target_account: String,
    pub target_uuid: String,
    /// `content_sha256` of the source body that was copied.
    pub source_sha: String,
    /// The source's `sync_state` before the move hid it.
    pub source_prev_state: String,
    pub state: String,
    pub created_at: i64,
}

/// What a worker pass over the open moves did (`Db::settle_transfers`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferSettlement {
    /// Copies now safe: their originals' deletions may go.
    pub safe: Vec<NoteTransfer>,
    /// Moves called off, with why: their originals are back.
    pub called_off: Vec<(NoteTransfer, TransferCallOff)>,
}

/// Why a move was called off. The UI words each one (spec §4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferCallOff {
    /// The target refused the copy for good (`push_blocked_reason`).
    TargetRefused,
    /// The original changed on its own server after the copy was made.
    SourceChanged,
}

pub(super) fn transfers_where_conn(conn: &Connection, filter: &str, p: impl rusqlite::Params) -> SqlResult<Vec<NoteTransfer>> {
    let sql = format!(
        "SELECT source_account, source_uuid, target_account, target_uuid, source_sha,
                source_prev_state, state, created_at
         FROM note_transfers WHERE {filter} ORDER BY created_at, source_account, source_uuid"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(p, |r| {
        Ok(NoteTransfer {
            source_account: r.get(0)?,
            source_uuid: r.get(1)?,
            target_account: r.get(2)?,
            target_uuid: r.get(3)?,
            source_sha: r.get(4)?,
            source_prev_state: r.get(5)?,
            state: r.get(6)?,
            created_at: r.get(7)?,
        })
    })?;
    rows.collect()
}

/// Put a moved original back as it was and forget the move. Only a row the
/// move hid is restored: one whose deletion already went is left alone.
pub(crate) fn call_off_transfer_conn(conn: &Connection, t: &NoteTransfer) -> SqlResult<()> {
    conn.execute(
        "UPDATE notes SET sync_state = ?3
         WHERE account_id = ?1 AND uuid = ?2 AND sync_state = 'deleted_pending'",
        params![t.source_account, t.source_uuid, t.source_prev_state],
    )?;
    conn.execute(
        "DELETE FROM note_transfers WHERE source_account = ?1 AND source_uuid = ?2",
        params![t.source_account, t.source_uuid],
    )?;
    Ok(())
}

impl Db {
    /// The open move of this original, if any (following a rekey alias).
    pub fn open_transfer(&self, source_account: &str, source_uuid: &str) -> SqlResult<Option<NoteTransfer>> {
        let conn = self.conn.lock().unwrap();
        let uuid = Self::resolve_note_uuid_conn(&conn, source_uuid, source_account)?;
        Ok(transfers_where_conn(&conn, "source_account = ?1 AND source_uuid = ?2", params![source_account, uuid])?
            .into_iter()
            .next())
    }

    /// Every open move, oldest first.
    pub fn list_transfers(&self) -> SqlResult<Vec<NoteTransfer>> {
        let conn = self.conn.lock().unwrap();
        transfers_where_conn(&conn, "1 = 1", [])
    }

    /// The worker's pass over the moves still waiting for their copy (spec
    /// §4.2, §4.3), in one transaction:
    ///
    /// - copy `clean` with a remote id → `target_safe`: the original's
    ///   deletion is let through;
    /// - copy gone or itself deleted (the user deleted the moved note) →
    ///   `target_safe` too: nothing to protect, and the user wanted it gone;
    /// - copy refused for good (`push_blocked_reason`) → called off: the
    ///   original comes back, and the copy stays to be seen (gotcha #14).
    pub fn settle_transfers(&self) -> SqlResult<TransferSettlement> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let waiting = transfers_where_conn(&tx, "state = ?1", params![TRANSFER_AWAITING_TARGET])?;
        let mut out = TransferSettlement::default();
        for t in waiting {
            let target_uuid = Self::resolve_note_uuid_conn(&tx, &t.target_uuid, &t.target_account)?;
            let target: Option<(String, String, Option<String>)> = tx
                .query_row(
                    "SELECT id, sync_state, push_blocked_reason FROM notes WHERE account_id = ?1 AND uuid = ?2",
                    params![t.target_account, target_uuid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let safe = match &target {
                None => true,
                Some((_, state, _)) if state == "deleted_pending" => true,
                Some((id, state, _)) => state == "clean" && !id.is_empty(),
            };
            let refused = matches!(&target, Some((_, state, Some(_))) if state != "deleted_pending");
            if safe {
                tx.execute(
                    "UPDATE note_transfers SET state = ?3, target_uuid = ?4
                     WHERE source_account = ?1 AND source_uuid = ?2",
                    params![t.source_account, t.source_uuid, TRANSFER_TARGET_SAFE, target_uuid],
                )?;
                out.safe.push(NoteTransfer { state: TRANSFER_TARGET_SAFE.into(), target_uuid, ..t });
            } else if refused {
                call_off_transfer_conn(&tx, &t)?;
                out.called_off.push((t, TransferCallOff::TargetRefused));
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// Call off the open move of this original: it comes back as it was.
    /// Used when its own server changed it after the copy was made (spec
    /// §4.2's base check). Returns the move, or `None` when there was none.
    pub fn call_off_transfer(&self, source_account: &str, source_uuid: &str) -> SqlResult<Option<NoteTransfer>> {
        let conn = self.conn.lock().unwrap();
        let uuid = Self::resolve_note_uuid_conn(&conn, source_uuid, source_account)?;
        let Some(t) = transfers_where_conn(&conn, "source_account = ?1 AND source_uuid = ?2", params![source_account, uuid])?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        call_off_transfer_conn(&conn, &t)?;
        Ok(Some(t))
    }
}
