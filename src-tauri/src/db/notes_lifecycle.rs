//! Note lifecycle: deletion, UUID rekeying, account removal, batch moves/deletes, pruning, and pending queues.
//! Split out of `db.rs`.

use super::*;

/// How recently a row may have been synced and still be pruned by a full
/// pull: twice Gmail's 5-minute label-map cache, which also covers a full
/// listing that takes minutes. See `Db::prune_clean`.
pub const PRUNE_GRACE_MS: i64 = 10 * 60 * 1000;

/// The full `PRUNE_GRACE_MS` horizon, measured from now.
pub fn prune_horizon_ms() -> i64 {
    now_ms() - PRUNE_GRACE_MS
}

/// The `synced_before_ms` a listing's prunes pass: a row synced before it is
/// missing from the remote if the listing lacks it. Call it after the listing,
/// with the time the listing started.
///
/// The grace exists for one race (gotcha #35): a push lands while a listing
/// runs, so the listing lacks a note the remote has. What the cutoff must cover
/// depends on how stale a listing can be:
///
/// - **Ssh, LocalFs** read a directory as it is when they run, so the only row
///   they can wrongly lack is one synced after they started. The cutoff is the
///   listing's start. Before this, a note deleted on another device stayed on
///   this one for 10–20 min across any number of refreshes (2026-11-22, Tab S7:
///   two half-second SSH refreshes returned 7, then 0 notes and kept all 13).
/// - **Gmail** prunes folders from a label map up to `LABEL_MAP_TTL` (5 min)
///   old, and its index can lag an insert. **ICloud**'s change feed can be
///   hours stale (gotcha #22). **Microsoft**'s listing consistency is
///   unmeasured. They keep the full grace.
///
/// No wildcard arm: a new backend has to state how stale its listing can be.
pub fn prune_horizon_for(kind: crate::accounts::BackendKind, listing_started_ms: i64) -> i64 {
    use crate::accounts::BackendKind;
    match kind {
        BackendKind::Ssh | BackendKind::LocalFs => listing_started_ms,
        BackendKind::Gmail | BackendKind::ICloud | BackendKind::Microsoft => prune_horizon_ms(),
    }
}

impl Db {
    /// Drop a row entirely. Used when the user deletes locally AND we've
    /// successfully trashed the message on Gmail.
    pub fn delete(&self, uuid: &str, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM notes WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        // Tags are Jodd-local metadata keyed by (account_id, uuid); drop them
        // with the note so they don't linger as orphans.
        conn.execute(
            "DELETE FROM note_tags WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        // Properties and tasks are derived from the body just like tags.
        conn.execute(
            "DELETE FROM note_props WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        conn.execute(
            "DELETE FROM task_items WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        // Attachment BLOBs are keyed by (account_id, note_uuid); drop them too
        // so deleting a note reclaims its image bytes instead of leaking them.
        conn.execute(
            "DELETE FROM attachments WHERE note_uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        fts_delete_conn(&conn, uuid, account_id)?;
        conn.execute(
            "DELETE FROM edges WHERE account_id = ?1 AND src_uuid = ?2",
            params![account_id, uuid],
        )?;
        // Provenance goes with the note. A prune does NOT do this (spec 3.7):
        // a note a listing merely omitted can come back with its history.
        conn.execute(
            "DELETE FROM note_events WHERE account_id = ?1 AND uuid = ?2",
            params![account_id, uuid],
        )?;
        // The labels it was moved out of served the delete sweep; with the
        // note gone there is nothing left to look for (migration 35).
        conn.execute(
            "DELETE FROM note_label_trail WHERE account_id = ?1 AND uuid = ?2",
            params![account_id, uuid],
        )?;
        // A moved original that is gone has finished its move (migration 36).
        conn.execute(
            "DELETE FROM note_transfers WHERE source_account = ?1 AND source_uuid = ?2",
            params![account_id, uuid],
        )?;
        Ok(())
    }

    /// Move a note to the identity its backend assigned.
    ///
    /// Exchange assigns `internetMessageId` on create; Jodd cannot choose it
    /// the way it chooses Gmail's X-UUID header, but local-first means the
    /// row exists (and is visible in the UI) before the `POST` ever returns.
    /// It is inserted under a locally-minted placeholder uuid first. Without
    /// this rekey, the next pull returns the note keyed by the real
    /// `internetMessageId`, finds no row with that uuid, and inserts a
    /// SECOND row — then `prune_clean` deletes the placeholder, so the
    /// user's new note is silently replaced, losing its pins, tags and
    /// editor attachment. Task 6 calls this from `push_one_dirty` right
    /// after a successful create.
    ///
    /// `note_tags`, `tag_tombstones` and `attachments` are the same set of
    /// uuid-keyed tables `delete()` above cleans up, moved instead of
    /// dropped. They are relocated wholesale (`UPDATE ... SET uuid = new
    /// WHERE uuid = old`) rather than re-derived. `note_tags` IS a pure
    /// function of body_html (`reconcile_tags_from_body_conn` re-derives it
    /// on every body-touching write), so moving the rows here is really just
    /// avoiding one redundant re-derive — the very next body-touching write
    /// (`apply_local_edit_inner`) would reconstruct the same set from the
    /// body regardless of this function. `tag_tombstones` is history the
    /// reconciler never recomputes at all,
    /// and attachment BLOBs obviously cannot be reconstructed from the
    /// body — for both, moving is the only option, not a choice. Gotcha #4
    /// ("derive, don't migrate") governs *content* changes; here the
    /// content is untouched and only the identity key moves, so relocating
    /// the existing rows is the correct tool, not a workaround. `edges` as
    /// a SOURCE (`src_uuid`) is the same story and moves the same way. As a
    /// DESTINATION, `edges` is keyed by `dst_id` (an 8-hex-char uuid slug —
    /// see `parse_link_key`) or by `dst_title`, never by the full uuid, so
    /// no destination row can reference `old_uuid` in the first place —
    /// there is nothing to move there. (`attachments` in particular is
    /// dead weight for the only caller this function has today — Exchange
    /// refuses attachments outright — moved here for symmetry with the
    /// other uuid-keyed tables, not because it can matter yet.)
    ///
    /// FTS is the one piece this function re-derives rather than moves:
    /// `notes_fts` has no rename-friendly UPSERT (`fts_index_conn`'s own doc
    /// comment: "FTS5 has no UPSERT → delete-then-insert"), and reusing that
    /// existing delete-then-insert helper avoids hand-rolling a second FTS
    /// write path that could drift from the first.
    ///
    /// Every moved table is cleared at `new_uuid` before the move, not just
    /// moved from `old_uuid` — `notes` self-heals against a stale row at
    /// `new_uuid` for free (`UPDATE OR REPLACE`'s conflict resolution
    /// deletes it), and so does `notes_fts` (delete-then-insert), but
    /// `note_tags`/`tag_tombstones`/`edges`/`attachments` do not: an
    /// `UPDATE ... WHERE uuid = old_uuid` only ever touches rows that still
    /// exist under `old_uuid`, so a stale row already sitting at `new_uuid`
    /// with no `old_uuid` counterpart would otherwise survive the move
    /// untouched instead of being replaced by it. That collision is real,
    /// not hypothetical: Task 6 adds `new_uuid` to `state.pushing` before
    /// calling this, but the gap between the backend's `POST` returning
    /// (Exchange now knows the note under `internetMessageId`) and that
    /// bookkeeping landing is nonzero. A poll inside that gap reaches
    /// `upsert_from_remote`, which calls `reconcile_tags_from_body_conn` /
    /// `reconcile_edges_from_body_conn` under `new_uuid`. If a local edit
    /// then lands on `old_uuid` before this function runs — removing a tag
    /// or a `[[wikilink]]` — `apply_local_edit_inner` re-derives
    /// `old_uuid`'s rows to the smaller set, and without the explicit
    /// clear-first below, the stale poll-derived row at `new_uuid` would
    /// never be touched: the tag or link the user just deleted would
    /// silently reappear under the note's new identity.
    ///
    /// One transaction: a half-rekeyed row is a note the UI cannot find.
    pub fn rekey_note_uuid(&self, old_uuid: &str, new_uuid: &str, account_id: &str) -> SqlResult<()> {
        if old_uuid == new_uuid {
            return Ok(());
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // `OR REPLACE` is defensive, not expected: old_uuid is a placeholder
        // this account_id minted locally and new_uuid is an identity the
        // backend just assigned, so no `notes` row should already exist
        // under new_uuid. If one somehow does, replacing it is safer than a
        // panic on the UNIQUE constraint.
        tx.execute(
            "UPDATE OR REPLACE notes SET uuid = ?1 WHERE uuid = ?2 AND account_id = ?3",
            params![new_uuid, old_uuid, account_id],
        )?;

        // A finished background job names the note it made (gotcha #16: every
        // holder of the old uuid needs the forwarding address).
        tx.execute(
            "UPDATE ai_jobs SET result_uuid = ?1 WHERE result_uuid = ?2 AND account_id = ?3",
            params![new_uuid, old_uuid, account_id],
        )?;

        // Clear the destination in each of these FIRST: unlike `notes`
        // above, `UPDATE ... WHERE uuid = old_uuid` never touches a row
        // that's already sitting at new_uuid with no old_uuid counterpart
        // (the poll-vs-push race documented above), so without this the
        // move would merge onto stale data instead of replacing it.
        for (table, col) in [
            ("note_tags", "uuid"),
            ("note_props", "uuid"),
            ("task_items", "uuid"),
            ("tag_tombstones", "uuid"),
            ("attachments", "note_uuid"),
            ("note_events", "uuid"),
            ("note_label_trail", "uuid"),
            ("note_embeddings", "uuid"),
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE {col} = ?1 AND account_id = ?2"),
                params![new_uuid, account_id],
            )?;
            tx.execute(
                &format!("UPDATE {table} SET {col} = ?1 WHERE {col} = ?2 AND account_id = ?3"),
                params![new_uuid, old_uuid, account_id],
            )?;
        }
        tx.execute(
            "DELETE FROM edges WHERE src_uuid = ?1 AND account_id = ?2",
            params![new_uuid, account_id],
        )?;
        tx.execute(
            "UPDATE edges SET src_uuid = ?1 WHERE src_uuid = ?2 AND account_id = ?3",
            params![new_uuid, old_uuid, account_id],
        )?;

        // Re-index FTS under the new key through the shared helpers. If the
        // notes UPDATE above matched no row (old_uuid didn't exist under
        // this account — not expected, but not this function's job to
        // diagnose), there is nothing to re-index either.
        if let Some((title, body_html)) = tx
            .query_row(
                "SELECT title, body_html FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![new_uuid, account_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            fts_delete_conn(&tx, old_uuid, account_id)?;
            fts_index_conn(&tx, new_uuid, account_id, &title, &body_html)?;
        }

        // Leave a forwarding address, in the SAME transaction as the move —
        // a rekey whose alias didn't commit is exactly the silent
        // duplicate-minting state migration #18 exists to prevent.
        //
        // Two writes, not one:
        //
        //  1. Re-point aliases that already led to `old_uuid`. A note can be
        //     rekeyed twice (a create pushed, then rekeyed again by a later
        //     create), and without this an alias chain A→B, B→C would need
        //     recursive resolution — which is easy to get wrong and easy to
        //     make cyclic. Collapsing on write keeps `resolve_note_uuid` a
        //     single lookup that cannot loop.
        //  2. Record old→new itself.
        //
        // Order matters: step 1 must run BEFORE step 2, or the row just
        // inserted by step 2 (old→new) would be re-pointed by step 1's
        // `WHERE new_uuid = old_uuid` into the self-alias new→new.
        tx.execute(
            "UPDATE note_uuid_aliases SET new_uuid = ?1 WHERE new_uuid = ?2 AND account_id = ?3",
            params![new_uuid, old_uuid, account_id],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO note_uuid_aliases (account_id, old_uuid, new_uuid, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![account_id, old_uuid, new_uuid, now_ms()],
        )?;
        // A uuid that is now a LIVE key must not also be an alias pointing
        // elsewhere: `new_uuid` could have been the `old_uuid` of an earlier
        // rekey whose row was later re-created under that same identity.
        // Resolution prefers a live row, so this is belt-and-braces — but a
        // stale self-referential entry is confusing to read in a dump.
        tx.execute(
            "DELETE FROM note_uuid_aliases WHERE old_uuid = ?1 AND account_id = ?2",
            params![new_uuid, account_id],
        )?;

        tx.commit()
    }

    /// Follow `rekey_note_uuid`'s forwarding address: given a uuid a caller
    /// is holding, return the uuid that note lives under NOW.
    ///
    /// Returns `uuid` unchanged in the ordinary case — a live row exists
    /// under it, so there is nothing to forward. The alias table is only
    /// consulted when the lookup MISSES, which makes this cheap on the hot
    /// path and makes a live row always win over a stale alias.
    ///
    /// Also returns `uuid` unchanged when the alias target no longer exists
    /// (the note was deleted after being rekeyed). Forwarding to a dead row
    /// would be worse than not forwarding: `save_note` would insert its new
    /// row under the REMOTE identity of a note the user deleted, so the next
    /// poll would see a resurrected note rather than a new one. Falling back
    /// to the caller's own uuid keeps that case on the pre-existing path.
    ///
    /// Why this is not `Db::get`'s job: `get` is a plain read used by
    /// pollers, reconcilers and dumps, and silently answering a question
    /// about uuid A with the row for uuid B would make every one of those
    /// callers lie. Forwarding is a WRITE-path decision — "which row does
    /// this edit belong to" — so it stays an explicit call.
    pub fn resolve_note_uuid(&self, uuid: &str, account_id: &str) -> SqlResult<String> {
        let conn = self.conn.lock().unwrap();
        Self::resolve_note_uuid_conn(&conn, uuid, account_id)
    }

    // Mutation callers hold this connection through resolution and UPDATE,
    // so a worker rekey cannot slip between those two steps.
    pub(super) fn resolve_note_uuid_conn(conn: &rusqlite::Connection, uuid: &str, account_id: &str) -> SqlResult<String> {
        let live: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        if live.is_some() {
            return Ok(uuid.to_string());
        }

        let target: Option<String> = conn
            .query_row(
                "SELECT a.new_uuid FROM note_uuid_aliases a
                 JOIN notes n ON n.uuid = a.new_uuid AND n.account_id = a.account_id
                 WHERE a.old_uuid = ?1 AND a.account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(target.unwrap_or_else(|| uuid.to_string()))
    }

    /// Wipe every cached row for one account — both notes and folders.
    /// Called when an account is removed via the UI or its Keychain entry
    /// is gone (auth-loss recovery): the rows are useless without a token
    /// to reconcile against and shouldn't keep occupying disk or leaking
    /// note bodies after the user thought they "signed out".
    ///
    /// Returns (notes_deleted, folders_deleted) for logging. Best-effort:
    /// if one DELETE fails the other is still attempted, because partial
    /// cleanup beats no cleanup when the user's intent is "remove this".
    pub fn delete_account(&self, account_id: &str) -> SqlResult<(usize, usize)> {
        let conn = self.conn.lock().unwrap();
        // Moves INTO this account lose their copy with it: each original
        // comes back where it was. Moves OUT of it lose their original, so
        // their rows just go (spec 2026-11-13 §4.3). Before the notes go, so
        // a call-off still finds its source row.
        let into: Vec<NoteTransfer> = transfers_where_conn(&conn, "target_account = ?1", params![account_id])?;
        for t in &into {
            call_off_transfer_conn(&conn, t)?;
        }
        let _ = conn.execute("DELETE FROM note_transfers WHERE source_account = ?1", params![account_id]);
        let notes_deleted = conn
            .execute("DELETE FROM notes WHERE account_id = ?1", params![account_id])
            .unwrap_or(0);
        let folders_deleted = conn
            .execute("DELETE FROM folders WHERE account_id = ?1", params![account_id])
            .unwrap_or(0);
        // Tag tables aren't covered by the (notes, folders) return tuple so
        // failures here are silent — best-effort wipe so account removal
        // doesn't leave Jodd-local metadata behind on disk after the user
        // intended "remove this account". Without these, note_tags rows
        // also block future re-add: a re-imported note sharing the same
        // uuid would hit INSERT OR IGNORE in add_tag and the new tag would
        // silently no-op against the zombie row.
        let _ = conn.execute(
            "DELETE FROM note_tags WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM note_props WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM task_items WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM tag_tombstones WHERE account_id = ?1",
            params![account_id],
        );
        // Reclaim attachment BLOBs for the removed account (can be large).
        let _ = conn.execute(
            "DELETE FROM attachments WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM notes_fts WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM notes_fts_rowid WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM edges WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM note_embeddings WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM ai_jobs WHERE account_id = ?1",
            params![account_id],
        );
        // Forwarding addresses for rows that no longer exist point nowhere —
        // `resolve_note_uuid` already ignores them (it JOINs against `notes`),
        // so this is disk hygiene rather than correctness. Left in the same
        // best-effort block as the rest for the same reason: a re-added
        // account should start from a clean slate, not inherit the previous
        // one's identity history.
        let _ = conn.execute(
            "DELETE FROM note_uuid_aliases WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM note_events WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM divergent_copies WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM gmail_duplicate_ids WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM note_label_trail WHERE account_id = ?1",
            params![account_id],
        );
        // Backup/restore bookkeeping (migration 33). `restore_map` is keyed by
        // the account a restore WROTE into; rows naming this account only as
        // the source stay, they describe notes that still exist elsewhere.
        let _ = conn.execute(
            "DELETE FROM account_listing_marks WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM note_render_loss WHERE account_id = ?1",
            params![account_id],
        );
        let _ = conn.execute(
            "DELETE FROM restore_map WHERE target_account = ?1",
            params![account_id],
        );
        // Ask Jodd history scoped to this account (spec 2026-10-14 §5).
        // All-accounts conversations stay; resume's R2 makes them read-only.
        Self::ask_delete_for_account_conn(&conn, account_id);
        Ok((notes_deleted, folders_deleted))
    }

    /// Find all notes still pending a push. Background worker reads this
    /// and tries each one. Order by last_local_modified_at so the user's
    /// most-recent edits go first.
    ///
    /// **Excludes rows whose last push was refused permanently**
    /// (`push_blocked_reason IS NOT NULL`). This is the whole retry-stopping
    /// half of the 2026-08-17 fix: `TransportError::Permanent` means retrying
    /// unchanged can never succeed, so re-listing the row every 5 s only
    /// produces log noise and network traffic — 5,816 identical failures in
    /// one measured session. The row is NOT lost: it stays `dirty` (it really
    /// does hold unsent content), it is surfaced to the UI via
    /// `list_push_blocked`, and a local edit or `clear_push_blocks` puts it
    /// straight back in this listing.
    pub fn list_dirty(&self) -> SqlResult<Vec<CachedNote>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            LIST_DIRTY_SQL,
        )?;
        let rows = stmt.query_map([], row_to_note)?;
        rows.collect()
    }

    /// Batch label update — moves N notes to a new label in one transaction.
    /// Each touched row transitions through the same state machine as
    /// `apply_local_edit` (clean → dirty, pull_needed → conflict, etc.).
    /// Local_version bumps and last_local_modified_at refresh for every row.
    ///
    /// Returns the count of rows actually updated (silently skips uuids
    /// the cache doesn't know about, which keeps the call idempotent if
    /// the frontend optimistically passed a uuid that hasn't synced yet).
    pub fn move_notes_batch(
        &self,
        account_id: &str,
        uuids: &[String],
        new_label: &str,
        actor: &Actor,
    ) -> SqlResult<usize> {
        if uuids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let resolved = uuids.iter()
            .map(|u| Self::resolve_note_uuid_conn(&tx, u, account_id))
            .collect::<SqlResult<std::collections::HashSet<String>>>()?;
        let now = now_ms();
        let mut touched = 0usize;
        {
            let mut stmt = tx.prepare(
                "UPDATE notes
                 SET label = ?1,
                     local_version = local_version + 1,
                     sync_state = CASE sync_state
                         WHEN 'clean' THEN 'dirty'
                         WHEN 'pull_needed' THEN 'conflict'
                         WHEN 'conflict' THEN 'dirty'
                         ELSE sync_state
                     END,
                     -- A move changes the DESTINATION, which is the most
                     -- common thing a permanent refusal was about (a folder
                     -- with no reachable Exchange id — gotcha #12). Re-arm
                     -- rather than leaving the note blocked on a folder it is
                     -- no longer going to.
                     push_blocked_reason = NULL, push_blocked_by_remote = 0,
                     last_local_modified_at = ?2
                 WHERE uuid = ?3 AND account_id = ?4",
            )?;
            for uuid in &resolved {
                let prior_lv = local_version_conn(&tx, uuid, account_id)?;
                let prior_label: Option<String> = tx
                    .query_row(
                        "SELECT label FROM notes WHERE uuid = ?1 AND account_id = ?2",
                        params![uuid, account_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let n = stmt.execute(params![new_label, now, uuid, account_id])?;
                touched += n;
                if n > 0 {
                    // Remember BOTH ends of the move (migration 35): a copy can
                    // turn up in either, and a delete has to know where to
                    // look. The label it left, because Apple can append an edit
                    // there before it syncs the move; the label it went to,
                    // because that edit is newer, so the row stays on Apple's
                    // side (`reconcile::is_older_copy`) and Jodd's own
                    // moved copy is then the stray. Never dropped on a move
                    // back: a label read twice is only a redundant read.
                    if prior_label.as_deref().is_some_and(|l| l != new_label) {
                        for label in [prior_label.as_deref().unwrap_or_default(), new_label] {
                            tx.execute(
                                "INSERT OR IGNORE INTO note_label_trail (account_id, uuid, label) VALUES (?1, ?2, ?3)",
                                params![account_id, uuid, label],
                            )?;
                        }
                    }
                    let lv: i64 = tx.query_row(
                        "SELECT local_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
                        params![uuid, account_id],
                        |r| r.get(0),
                    )?;
                    record_event_conn(&tx, account_id, uuid, EventKind::Move, Some(actor), Some(lv), prior_lv)?;
                }
            }
        }
        tx.commit()?;
        Ok(touched)
    }

    /// Batch delete — marks N notes `deleted_pending` in one transaction.
    /// Same per-row semantics as `mark_deleted`: row stays in the cache
    /// (so the worker can retry the Gmail trash if offline) but the
    /// frontend treats it as gone via the deleted_pending filter in
    /// `list_notes`. Returns the count of rows actually updated.
    pub fn delete_notes_batch(
        &self,
        account_id: &str,
        uuids: &[String],
    ) -> SqlResult<usize> {
        if uuids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let resolved = uuids.iter()
            .map(|u| Self::resolve_note_uuid_conn(&tx, u, account_id))
            .collect::<SqlResult<std::collections::HashSet<String>>>()?;
        let now = now_ms();
        let mut touched = 0usize;
        {
            let mut stmt = tx.prepare(
                "UPDATE notes SET sync_state = 'deleted_pending',
                    last_local_modified_at = ?1
                 WHERE uuid = ?2 AND account_id = ?3",
            )?;
            for uuid in &resolved {
                touched += stmt.execute(params![now, uuid, account_id])?;
            }
        }
        {
            // Same as mark_deleted: drop each deleted note's Jodd-local tags so
            // the sidebar reflects the deletion immediately.
            let mut tstmt = tx.prepare(
                "DELETE FROM note_tags WHERE uuid = ?1 AND account_id = ?2",
            )?;
            let mut pstmt = tx.prepare(
                "DELETE FROM note_props WHERE uuid = ?1 AND account_id = ?2",
            )?;
            let mut kstmt = tx.prepare(
                "DELETE FROM task_items WHERE uuid = ?1 AND account_id = ?2",
            )?;
            for uuid in &resolved {
                tstmt.execute(params![uuid, account_id])?;
                pstmt.execute(params![uuid, account_id])?;
                kstmt.execute(params![uuid, account_id])?;
            }
        }
        tx.commit()?;
        Ok(touched)
    }

    /// Mark a note as in conflict. The original row's content is PRESERVED —
    /// conflict is just metadata; the user's local edits are not touched.
    /// The remote version lives separately as a duplicate row (see lib.rs'
    /// `handle_conflict_detection`) so the user can compare and choose.
    pub fn flag_conflict(&self, uuid: &str, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET sync_state = 'conflict' WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        Ok(())
    }

    /// Mark a note for deletion. Row stays in the cache (so we can retry
    /// the trash if the network is down), but the frontend should treat
    /// `deleted_pending` rows as gone. After the sync worker successfully
    /// trashes the message on Gmail, it calls `delete()` to remove the row.
    pub fn mark_deleted(&self, uuid: &str, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        let uuid = Self::resolve_note_uuid_conn(&conn, uuid, account_id)?;
        conn.execute(
            "UPDATE notes SET sync_state = 'deleted_pending', last_local_modified_at = ?1
             WHERE uuid = ?2 AND account_id = ?3",
            params![now_ms(), uuid, account_id],
        )?;
        // Drop the note's tags now so the sidebar tag counts update the moment
        // the user deletes — the row itself lingers as deleted_pending until the
        // worker trashes it on Gmail, but its tags are Jodd-local and gone.
        conn.execute(
            "DELETE FROM note_tags WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        conn.execute(
            "DELETE FROM note_props WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        conn.execute(
            "DELETE FROM task_items WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        Ok(())
    }

    /// Prune `clean` rows for an account+label whose uuid isn't in `keep_uuids`.
    /// Used after a scoped fetch (list_notes_in_folder) — the fetch is
    /// authoritative for ONE label only, so we prune within that label
    /// rather than across the whole account.
    ///
    /// `synced_before_ms` is `prune_clean`'s grace (gotcha #35): only rows
    /// last synced before it may go. A folder listing is a snapshot too, and
    /// it runs on every folder open — measured 2026-11-19, an Inbox listing
    /// fetched just before an Extract note's push removed that note 2–4 s
    /// after the push, in 2 of 4 live ingests.
    pub fn prune_clean_in_label(
        &self,
        account_id: &str,
        label: &str,
        keep_uuids: &[String],
        synced_before_ms: i64,
    ) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS _keep_uuids_label (uuid TEXT PRIMARY KEY);
             DELETE FROM _keep_uuids_label;",
        )?;
        {
            let mut ins = conn.prepare("INSERT OR IGNORE INTO _keep_uuids_label (uuid) VALUES (?1)")?;
            for u in keep_uuids {
                ins.execute(params![u])?;
            }
        }
        let deleted = conn.execute(
            "DELETE FROM notes
             WHERE account_id = ?1
               AND label = ?2
               AND sync_state = 'clean'
               AND COALESCE(last_synced_at, 0) < ?3
               AND uuid NOT IN (SELECT uuid FROM _keep_uuids_label)",
            params![account_id, label, synced_before_ms],
        )?;
        Ok(deleted)
    }

    /// Test hook: set a note's sync state and remote id directly, as a push
    /// or a pull would have left them.
    #[cfg(test)]
    pub(crate) fn set_sync_state_for_test(&self, uuid: &str, account_id: &str, state: SyncState, id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET sync_state = ?3, id = ?4 WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id, state.as_str(), id],
        )?;
        Ok(())
    }

    /// Test hook: pretend every row of `account_id` was last synced `ms_ago`
    /// milliseconds ago, so a prune test can step past `PRUNE_GRACE_MS`.
    #[cfg(test)]
    pub fn age_sync_for_test(&self, account_id: &str, ms_ago: i64) {
        let conn = self.conn.lock().unwrap();
        let at = now_ms() - ms_ago;
        conn.execute("UPDATE notes SET last_synced_at = ?1 WHERE account_id = ?2", params![at, account_id]).unwrap();
        conn.execute("UPDATE folders SET last_synced_at = ?1 WHERE account_id = ?2", params![at, account_id]).unwrap();
    }

    /// Prune `clean` rows for an account whose uuid isn't in `keep_uuids`.
    /// Used after a full list_notes sweep to drop entries that were deleted
    /// on the remote (Gmail / Apple Notes) while we weren't looking.
    ///
    /// Safety:
    ///   - Only touches `clean` rows. Dirty / DeletedPending / Conflict rows
    ///     have pending local intent and survive — they're the rows the user
    ///     has been editing or deleting locally and we haven't reconciled yet.
    ///   - The caller should only invoke this when the fetch is KNOWN
    ///     complete (a full list_notes scan), never on a scoped fetch.
    ///
    /// `synced_before_ms`: only rows last synced BEFORE this instant may be
    /// pruned. A full listing is a snapshot that can predate a push made
    /// while it ran — and Gmail's label map is cached for up to
    /// `LABEL_MAP_TTL` on top — so a row this device pushed moments ago is
    /// absent from it without being absent from the remote. Measured
    /// 2026-10-06: the agent-workspace skeleton (3 folders, 5 notes) was
    /// pushed during an index and pruned by that same index a minute later.
    /// Callers pass `now - PRUNE_GRACE_MS`; a row truly deleted remotely is
    /// pruned by the next full pull after the grace instead.
    pub fn prune_clean(&self, account_id: &str, keep_uuids: &[String], synced_before_ms: i64) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        // Build a temp table of uuids to keep — simpler than building a giant
        // IN (...) clause that could blow past sqlite's parameter limit.
        conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS _keep_uuids (uuid TEXT PRIMARY KEY);
             DELETE FROM _keep_uuids;",
        )?;
        {
            let mut ins = conn.prepare("INSERT OR IGNORE INTO _keep_uuids (uuid) VALUES (?1)")?;
            for u in keep_uuids {
                ins.execute(params![u])?;
            }
        }
        let deleted = conn.execute(
            "DELETE FROM notes
             WHERE account_id = ?1
               AND sync_state = 'clean'
               AND COALESCE(last_synced_at, 0) < ?2
               AND uuid NOT IN (SELECT uuid FROM _keep_uuids)",
            params![account_id, synced_before_ms],
        )?;
        // Cascade to derived tables. note_tags and edges are derived from
        // the note body and must not outlive the note row they came from —
        // and only that: a row the prune spared (dirty, or inside the grace
        // window) keeps its tags and edges.
        conn.execute(
            "DELETE FROM note_tags
             WHERE account_id = ?1
               AND uuid NOT IN (SELECT uuid FROM notes WHERE account_id = ?1)",
            params![account_id],
        )?;
        conn.execute(
            "DELETE FROM note_props
             WHERE account_id = ?1
               AND uuid NOT IN (SELECT uuid FROM notes WHERE account_id = ?1)",
            params![account_id],
        )?;
        conn.execute(
            "DELETE FROM task_items
             WHERE account_id = ?1
               AND uuid NOT IN (SELECT uuid FROM notes WHERE account_id = ?1)",
            params![account_id],
        )?;
        conn.execute(
            "DELETE FROM edges
             WHERE account_id = ?1
               AND src_uuid NOT IN (SELECT uuid FROM notes WHERE account_id = ?1)",
            params![account_id],
        )?;
        Ok(deleted)
    }

    /// UUIDs of notes marked `deleted_pending` for one account. Used by
    /// the Gmail-touching list paths (list_notes, list_notes_in_folder,
    /// refetch_note) to filter out messages whose local cache says they're
    /// logically gone — Gmail's eventual consistency can return them for
    /// a few seconds after our worker calls trash, and without this filter
    /// they'd reappear in the UI as ghost notes (D8). UUID-only (not full
    /// rows) keeps this cheap enough to run on every fetch.
    pub fn list_deleted_pending_uuids(&self, account_id: &str) -> SqlResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid FROM notes
             WHERE account_id = ?1 AND sync_state = 'deleted_pending'",
        )?;
        let rows = stmt.query_map(params![account_id], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    /// Notes pending trash on the remote. Worker picks these up alongside
    /// dirty rows.
    ///
    /// **Blocked rows are skipped, exactly as `list_dirty` skips them.** A
    /// deletion can fail permanently too — measured 2026-08-27 on iCloud,
    /// where deleting a password-protected note answers HTTP 400 forever:
    /// 491 identical requests over 3.5 hours, one every ~5 seconds, because
    /// this queue kept handing the same row back. That is gotcha #14's
    /// failure on the deletion path, which never got the rule the content
    /// path did.
    pub fn list_deleted_pending(&self) -> SqlResult<Vec<CachedNote>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            LIST_DELETED_PENDING_SQL,
        )?;
        let rows = stmt.query_map([], row_to_note)?;
        rows.collect()
    }

    /// Does this account still have anything the worker owes the backend?
    ///
    /// Covers all four outbound queues, because "Inactive" is a promise that
    /// nothing is pending — a queue missed here is a note that never leaves
    /// the device while the UI says everything is finished.
    ///
    /// **A permanently-blocked note does not count** (`push_blocked_reason IS
    /// NOT NULL`) — in the DELETE queue as well as the dirty one, added
    /// 2026-08-27 when the deletion path learned to block at all. Counting
    /// it would recreate gotcha #2's wedge exactly: the
    /// worker only leaves Draining once this returns false, `remove_account`
    /// refuses a Draining account, and a block the worker will never retry
    /// never clears — so one unsendable note would make the whole account
    /// permanently unremovable. A blocked pin (`pin_push_blocked_reason`) and
    /// a blocked folder row (`folders.push_blocked_reason`) are left out for
    /// the same reason (migration 23).
    ///
    /// The consequence must be surfaced, not hidden: "nothing is pending" is
    /// now genuinely true (the worker owes nothing) while unsent content
    /// still exists on the device. `PendingPushes::blocked` carries that
    /// number separately so the UI can say both things, and both come from
    /// the queue rather than from a sync-state guess.
    pub fn has_pending_pushes(&self, account_id: &str) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let n: i64 = conn.query_row(
            HAS_PENDING_SQL,
            params![account_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Per-queue breakdown for the "N left" display and the Stop-waiting
    /// confirmation. Read-only.
    pub fn count_pending_pushes(&self, account_id: &str) -> SqlResult<PendingPushes> {
        let conn = self.conn.lock().unwrap();
        let one = |sql: &str| -> SqlResult<usize> {
            let n: i64 = conn.query_row(sql, params![account_id], |r| r.get(0))?;
            Ok(n as usize)
        };
        Ok(PendingPushes {
            notes: one(PENDING_NOTES_SQL)?,
            blocked: one(PENDING_BLOCKED_SQL)?,
            deletes: one(PENDING_DELETES_SQL)?,
            pins: one(PENDING_PINS_SQL)?,
            folders: one(PENDING_FOLDERS_SQL)?,
        })
    }
}

#[cfg(test)]
mod tests_rekey {
    use crate::backend::Attachment;
    use crate::db::SyncState;
    use crate::test_support::{note, temp_db};
    use rusqlite::params;

    fn attachment(cid: &str) -> Attachment {
        Attachment {
            content_id: cid.to_string(),
            mime_type: "image/png".to_string(),
            filename: None,
            x_apple_part_url: None,
            data: vec![1, 2, 3],
        }
    }

    /// Gotcha #16: a finished background job names the note it made, so a
    /// rekey of that note forwards the job's `result_uuid` too.
    #[test]
    fn rekey_forwards_a_finished_jobs_result_uuid() {
        use crate::db::{JobRow, JobState};
        let db = temp_db();
        note("acct", "temp-uuid").title("T").body("b").insert(&db);
        let job = |id: &str, acct: &str, uuid: &str| JobRow {
            id: id.into(), request_id: "r".into(), account_id: acct.into(), kind: "extract".into(),
            state: JobState::Done, label: "l".into(), input_json: None, form_json: None,
            result_uuid: Some(uuid.into()), result_label: Some("Notes".into()), result_json: None,
            message: None, created_at: 1, finished_at: Some(2), suggest_links: false,
        };
        db.job_insert(&job("mine", "acct", "temp-uuid")).unwrap();
        db.job_insert(&job("other-account", "other", "temp-uuid")).unwrap();
        db.rekey_note_uuid("temp-uuid", "<real@exchange>", "acct").unwrap();
        assert_eq!(db.job_get("mine").unwrap().unwrap().result_uuid.as_deref(), Some("<real@exchange>"));
        assert_eq!(db.job_get("other-account").unwrap().unwrap().result_uuid.as_deref(), Some("temp-uuid"));
    }

    /// The core guarantee: everything keyed by the old uuid — the row
    /// itself, its derived tags, its outgoing links, its tag tombstones,
    /// its attachments, and its FTS entry — follows it to the new uuid,
    /// and nothing is left behind under the old one. This is what makes a
    /// Microsoft-vertical create converge onto the real `internetMessageId`
    /// instead of leaving a placeholder row for `prune_clean` to quietly
    /// delete out from under the user.
    ///
    /// Deliberately exercises all five uuid-keyed tables `rekey_note_uuid`
    /// touches (notes, note_tags, tag_tombstones, attachments, edges) plus
    /// FTS: dropping any one of the move statements from the implementation
    /// should fail this test, not just shrink its coverage silently.
    #[test]
    fn rekey_moves_the_row_and_rederives_everything_keyed_by_uuid() {
        let db = temp_db();
        // Explicit non-colliding body: the builder's own default filler text
        // ("body of {uuid}") would otherwise also match the FTS "body"
        // search below and make the hit-count assertion ambiguous.
        note("acct", "target-uuid").title("Target").body("nothing here").insert(&db);
        note("acct", "temp-uuid")
            .title("Title")
            .body("body #work [[Target]]")
            .insert(&db);
        db.upsert_attachment("acct", "temp-uuid", &attachment("cid-1")).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO tag_tombstones (account_id, uuid, tag, deleted_at) VALUES (?1, ?2, ?3, ?4)",
                params!["acct", "temp-uuid", "ghost", 12_345_i64],
            )
            .unwrap();
        }

        db.rekey_note_uuid("temp-uuid", "<real@exchange>", "acct").unwrap();

        assert!(db.get("temp-uuid", "acct").unwrap().is_none(), "old row must be gone");
        let moved = db.get("<real@exchange>", "acct").unwrap().expect("row under the new uuid");
        assert_eq!(moved.title, "Title");
        assert_eq!(moved.body_html, "<div>Title</div><div>body #work [[Target]]</div>");
        assert_eq!(moved.sync_state, SyncState::Clean);

        // Tags are derived from the body's #work hashtag on insert
        // (reconcile_tags_from_body_conn) — the move must carry that
        // derived state along, not orphan it under the old key.
        assert!(db.list_tags_for("acct", "temp-uuid").unwrap().is_empty(), "old tags must be gone");
        assert_eq!(db.list_tags_for("acct", "<real@exchange>").unwrap(), vec!["work".to_string()]);

        // edges: the [[Target]] wikilink is a `mentions` edge keyed by
        // src_uuid — it must resolve under the new uuid and not the old.
        assert!(
            db.outgoing_links("acct", "temp-uuid").unwrap().is_empty(),
            "old outgoing links must be gone"
        );
        let links = db.outgoing_links("acct", "<real@exchange>").unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].uuid, "target-uuid");

        // attachments: BLOBs, not derivable from the body — must move as
        // rows, not be re-created.
        assert!(
            db.list_attachments("acct", "temp-uuid").unwrap().is_empty(),
            "old attachments must be gone"
        );
        let atts = db.list_attachments("acct", "<real@exchange>").unwrap();
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].content_id, "cid-1");

        // tag_tombstones: history, not derivable from anything — must move
        // as rows too.
        let conn = db.conn.lock().unwrap();
        let old_tombstones: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tag_tombstones WHERE account_id = ?1 AND uuid = ?2",
                params!["acct", "temp-uuid"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_tombstones, 0, "old tombstones must be gone");
        let new_tombstones: Vec<String> = conn
            .prepare("SELECT tag FROM tag_tombstones WHERE account_id = ?1 AND uuid = ?2")
            .unwrap()
            .query_map(params!["acct", "<real@exchange>"], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(new_tombstones, vec!["ghost".to_string()]);
        drop(conn);

        // FTS must find it under the new uuid and not the old.
        let hits = db.search_notes(Some("acct"), None, "body", &[]).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].uuid, "<real@exchange>");
    }

    #[test]
    fn rekey_is_a_noop_when_the_uuid_is_unchanged() {
        let db = temp_db();
        note("acct", "same").title("T").insert(&db);
        db.rekey_note_uuid("same", "same", "acct").unwrap();
        assert!(db.get("same", "acct").unwrap().is_some(), "row must survive");
    }

    /// Fix-round finding: `note_tags`/`tag_tombstones`/`edges`/`attachments`
    /// move via `UPDATE ... WHERE uuid = old_uuid`, which never touches a
    /// row that's already sitting at `new_uuid` with no `old_uuid`
    /// counterpart. That collision is real, not contrived — see the "poll
    /// landing in the gap" paragraph on `rekey_note_uuid`'s doc comment: a
    /// poll inside the gap between the backend's create returning and this
    /// function being called reaches `upsert_from_remote`, which derives
    /// tags/edges directly under `new_uuid`. This test plants exactly that
    /// outcome — rows at `new_uuid` with nothing under `old_uuid` to have
    /// produced them — and asserts the rekey REPLACES them instead of
    /// merging alongside them. Before the destination-clear fix, every
    /// assertion below fails: the stale rows survive next to the real ones.
    #[test]
    fn rekey_clears_stale_rows_already_at_the_destination_instead_of_merging() {
        let db = temp_db();
        note("acct", "target-uuid").title("Target").insert(&db);
        note("acct", "stale-target-uuid").title("StaleTarget").insert(&db);
        note("acct", "temp-uuid")
            .title("Title")
            .body("body #work [[Target]]")
            .insert(&db);

        // Plant poll-derived leftovers at new_uuid with NO old_uuid row
        // behind them — exactly what a poll landing mid-race would leave.
        db.upsert_attachment("acct", "<real@exchange>", &attachment("stale-cid")).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO note_tags (account_id, uuid, tag) VALUES (?1, ?2, ?3)",
                params!["acct", "<real@exchange>", "stale-tag"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO tag_tombstones (account_id, uuid, tag, deleted_at) VALUES (?1, ?2, ?3, ?4)",
                params!["acct", "<real@exchange>", "stale-ghost", 99_999_i64],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO edges (account_id, src_uuid, dst_id, dst_title, rel)
                 VALUES (?1, ?2, '', ?3, 'mentions')",
                params!["acct", "<real@exchange>", "staletarget"],
            )
            .unwrap();
        }

        db.rekey_note_uuid("temp-uuid", "<real@exchange>", "acct").unwrap();

        assert_eq!(
            db.list_tags_for("acct", "<real@exchange>").unwrap(),
            vec!["work".to_string()],
            "stale-tag must be replaced, not merged alongside the real tag"
        );

        assert!(
            db.list_attachments("acct", "<real@exchange>").unwrap().is_empty(),
            "stale-cid must be cleared — temp-uuid never had an attachment to move"
        );

        let links = db.outgoing_links("acct", "<real@exchange>").unwrap();
        assert_eq!(
            links.len(),
            1,
            "the stale edge to StaleTarget must be cleared, not merged with the real Target link"
        );
        assert_eq!(links[0].uuid, "target-uuid");

        let conn = db.conn.lock().unwrap();
        let stale_tombstones: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tag_tombstones
                 WHERE account_id = ?1 AND uuid = ?2 AND tag = 'stale-ghost'",
                params!["acct", "<real@exchange>"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stale_tombstones, 0,
            "stale-ghost tombstone must be cleared — temp-uuid never had one to move"
        );
    }
}

#[cfg(test)]
mod drain_complete_tests {
    use super::*;
    use crate::test_support::{note, temp_db};

    const DATE: &str = "Thu, 4 Jun 2026 01:19:50 +0700";

    /// The predicate that decides when a Draining account is finished. If it
    /// misses a queue, an account goes silent with work still unsent — the
    /// exact failure this whole design exists to prevent.
    #[test]
    fn has_pending_pushes_sees_every_queue() {
        let db = temp_db();
        let acct = "a@example.com";

        assert!(!db.has_pending_pushes(acct).unwrap(), "empty db has nothing pending");

        note(acct, "u1").insert(&db);
        db.apply_local_edit("u1", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        assert!(db.has_pending_pushes(acct).unwrap(), "a dirty note is pending");

        db.mark_pushed("u1", acct, "mid-1", "mid-1", DATE, "<div>b</div>", 2).unwrap();
        assert!(!db.has_pending_pushes(acct).unwrap(), "pushed note is not pending");

        db.set_pin("u1", acct, true).unwrap();
        assert!(db.has_pending_pushes(acct).unwrap(), "a pin_dirty row is pending");
        db.mark_pin_pushed("u1", acct, Some("meta-1"), true, None).unwrap();
        assert!(!db.has_pending_pushes(acct).unwrap());

        db.mark_deleted("u1", acct).unwrap();
        assert!(db.has_pending_pushes(acct).unwrap(), "a deleted_pending row is pending");
    }

    /// Another account's queue must not keep this one draining forever.
    #[test]
    fn has_pending_pushes_is_scoped_to_one_account() {
        let db = temp_db();
        note("a@x", "u1").insert(&db);
        db.apply_local_edit("u1", "a@x", "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        assert!(db.has_pending_pushes("a@x").unwrap());
        assert!(!db.has_pending_pushes("b@x").unwrap());
    }

    /// The folders term, on its own, with no note-side queue involved.
    #[test]
    fn has_pending_pushes_sees_dirty_folders() {
        let db = temp_db();
        let acct = "a@example.com";
        assert!(!db.has_pending_pushes(acct).unwrap(), "empty db has nothing pending");

        db.insert_folder_local_new(&CachedFolder {
            account_id: acct.to_string(),
            path: "Notes/Test".to_string(),
            label_id: None,
            sync_state: FolderSyncState::DirtyNew,
            last_local_modified_at: now_ms(),
            last_synced_at: None,
            kind: "user".to_string(),
        })
        .unwrap();
        assert!(db.has_pending_pushes(acct).unwrap(), "a dirty_new folder is pending");

        db.mark_folder_created(acct, "Notes/Test", "label-1").unwrap();
        assert!(!db.has_pending_pushes(acct).unwrap(), "a clean folder is not pending");
    }

    // ─── Permanently-refused pushes (2026-08-17) ─────────────────────────

    /// The retry-stopping half. A note the backend refused permanently must
    /// leave the worker's queue — it was re-listed every 5 s for 80 minutes
    /// in the measured case — while still being, truthfully, dirty.
    #[test]
    fn a_blocked_note_leaves_the_worker_queue_but_stays_dirty() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.apply_local_edit("u1", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        assert_eq!(db.list_dirty().unwrap().len(), 1, "precondition: queued");

        db.mark_push_blocked("u1", acct, "permanent: no Exchange folder id").unwrap();

        assert!(db.list_dirty().unwrap().is_empty(), "the worker must stop retrying it");
        let row = db.get("u1", acct).unwrap().unwrap();
        assert_eq!(row.sync_state, SyncState::Dirty, "it still holds unsent content");
        assert_eq!(
            row.push_blocked_reason.as_deref(),
            Some("permanent: no Exchange folder id"),
            "and the reason is on the row, not only in a log line"
        );
    }

    /// Gotcha #2's wedge, closed. The worker only leaves Draining once
    /// `has_pending_pushes` is false, and `remove_account` refuses a Draining
    /// account — so a row the worker will never retry must not count, or one
    /// unsendable note makes the account permanently unremovable.
    #[test]
    fn a_blocked_note_cannot_wedge_an_account_into_draining_forever() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.apply_local_edit("u1", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        assert!(db.has_pending_pushes(acct).unwrap(), "precondition: pending");

        db.mark_push_blocked("u1", acct, "permanent: nope").unwrap();

        assert!(
            !db.has_pending_pushes(acct).unwrap(),
            "the worker owes nothing it can act on, so the drain must be allowed to finish"
        );
    }

    /// "Nothing pending" and "nothing unsent" are now different statements,
    /// and the UI has to be able to say both. A blocked note in the `notes`
    /// count would show an "N left" that never decrements.
    #[test]
    fn blocked_notes_are_counted_apart_from_queued_ones() {
        let db = temp_db();
        let acct = "a@example.com";
        for u in ["u1", "u2"] {
            note(acct, u).insert(&db);
            db.apply_local_edit(u, acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        }
        db.mark_push_blocked("u2", acct, "permanent: nope").unwrap();

        let c = db.count_pending_pushes(acct).unwrap();
        assert_eq!(c.notes, 1, "only u1 is still queued");
        assert_eq!(c.blocked, 1, "u2 is unsent but unqueued — its own number");
    }

    /// The user's own edit is one of the two re-arm paths (the other is the
    /// explicit retry). Without this, a note blocked once stays blocked even
    /// after the user changes exactly the thing that caused the refusal.
    #[test]
    fn editing_a_blocked_note_puts_it_back_in_the_queue() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: nope").unwrap();

        db.apply_local_edit("u1", acct, "t2", "<div>b2</div>", "Notes", &crate::provenance::Actor::test()).unwrap();

        assert!(db.get("u1", acct).unwrap().unwrap().push_blocked_reason.is_none());
        assert_eq!(db.list_dirty().unwrap().len(), 1, "back in the worker's queue");
    }

    /// A move changes the destination, which is what most permanent refusals
    /// on this backend are about (a folder with no reachable Exchange id).
    #[test]
    fn moving_a_blocked_note_puts_it_back_in_the_queue() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: no Exchange folder id").unwrap();

        db.move_notes_batch(acct, &["u1".to_string()], "Notes/Elsewhere", &crate::provenance::Actor::test()).unwrap();

        assert!(db.get("u1", acct).unwrap().unwrap().push_blocked_reason.is_none());
        assert_eq!(db.list_dirty().unwrap().len(), 1);
    }

    /// The explicit "Try again" path. Scoped to one account: another
    /// account's blocked notes are not the user's business here.
    #[test]
    fn clearing_blocks_re_arms_only_the_named_account() {
        let db = temp_db();
        note("a@example.com", "u1").insert(&db);
        note("b@example.com", "u2").insert(&db);
        db.mark_push_blocked("u1", "a@example.com", "permanent: nope").unwrap();
        db.mark_push_blocked("u2", "b@example.com", "permanent: nope").unwrap();

        assert_eq!(db.clear_push_blocks("a@example.com").unwrap(), 1);
        assert!(db.get("u1", "a@example.com").unwrap().unwrap().push_blocked_reason.is_none());
        assert!(db.get("u2", "b@example.com").unwrap().unwrap().push_blocked_reason.is_some());
        assert_eq!(db.clear_push_blocks("a@example.com").unwrap(), 0, "idempotent");
    }

    /// The editor's "Try again": one note, not the account. Another blocked
    /// note in the same account keeps its block and its reason.
    #[test]
    fn clearing_one_block_re_arms_only_that_note() {
        let db = temp_db();
        let acct = "a@example.com";
        for u in ["u1", "u2"] {
            note(acct, u).insert(&db);
            db.apply_local_edit(u, acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        }
        db.mark_push_blocked_by_remote("u1", acct, "permanent: x").unwrap();
        db.mark_push_blocked("u2", acct, "permanent: y").unwrap();

        assert!(db.clear_push_block("u1", acct).unwrap());

        let u1 = db.get("u1", acct).unwrap().unwrap();
        assert!(u1.push_blocked_reason.is_none() && !u1.push_blocked_by_remote);
        assert_eq!(db.get("u2", acct).unwrap().unwrap().push_blocked_reason.as_deref(), Some("permanent: y"));
        assert_eq!(db.list_dirty().unwrap().len(), 1, "only u1 is back in the queue");
        assert!(!db.clear_push_block("u1", acct).unwrap(), "idempotent");
    }

    /// The editor may still hold the uuid a create rekeyed away (gotcha #16).
    #[test]
    fn clearing_one_block_follows_a_rekeyed_uuid() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "tmp-uuid").insert(&db);
        db.rekey_note_uuid("tmp-uuid", "real-uuid", acct).unwrap();
        db.mark_push_blocked("real-uuid", acct, "permanent: y").unwrap();

        assert!(db.clear_push_block("tmp-uuid", acct).unwrap());
        assert!(db.get("real-uuid", acct).unwrap().unwrap().push_blocked_reason.is_none());
    }

    // ─── Blocked by the remote's own document (2026-09-30) ───────────────

    /// The editor locks on this flag, so it must be set only by the refusal
    /// that no local edit can get past, and read back from the row.
    #[test]
    fn a_block_by_the_remote_document_is_recorded_apart_from_an_ordinary_block() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        note(acct, "u2").insert(&db);

        db.mark_push_blocked_by_remote("u1", acct, "permanent: open it in Apple Notes").unwrap();
        db.mark_push_blocked("u2", acct, "permanent: no Exchange folder id").unwrap();

        let u1 = db.get("u1", acct).unwrap().unwrap();
        assert_eq!(u1.push_blocked_reason.as_deref(), Some("permanent: open it in Apple Notes"));
        assert!(u1.push_blocked_by_remote, "only a remote change can clear this one");
        let u2 = db.get("u2", acct).unwrap().unwrap();
        assert!(u2.push_blocked_reason.is_some());
        assert!(!u2.push_blocked_by_remote, "an edit or a move may fix this one");
        // Re-blocked by an ordinary refusal: the flag must not outlive its reason.
        db.mark_push_blocked("u1", acct, "permanent: other").unwrap();
        assert!(!db.get("u1", acct).unwrap().unwrap().push_blocked_by_remote);
    }

    /// Every path that re-arms a block must drop the flag with the reason, or
    /// the editor stays locked on a note that is syncing again.
    #[test]
    fn every_re_arm_path_clears_the_remote_block_flag() {
        let db = temp_db();
        let acct = "a@example.com";
        let blocked = |u: &str| {
            note(acct, u).insert(&db);
            db.mark_push_blocked_by_remote(u, acct, "permanent: x").unwrap();
        };
        blocked("edit");
        db.apply_local_edit("edit", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        blocked("move");
        db.move_notes_batch(acct, &["move".to_string()], "Notes/Elsewhere", &crate::provenance::Actor::test()).unwrap();
        blocked("retry");
        db.clear_push_blocks(acct).unwrap();
        for u in ["edit", "move", "retry"] {
            let row = db.get(u, acct).unwrap().unwrap();
            assert!(row.push_blocked_reason.is_none(), "{u}: reason");
            assert!(!row.push_blocked_by_remote, "{u}: flag");
        }
    }

    /// Keep-both: the primary takes the remote's content and goes clean. The
    /// refusal was about the document that was just replaced, so the block is
    /// stale — and with the editor locking on it, a stale block would lock the
    /// note forever. Before this, `upsert_from_remote` left it on the row.
    #[test]
    fn accepting_remote_content_clears_a_stale_block() {
        let db = temp_db();
        let acct = "a@example.com";
        let n = note(acct, "u1");
        n.insert(&db);
        db.apply_local_edit("u1", acct, "t", "<div>local</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        db.mark_push_blocked_by_remote("u1", acct, "permanent: x").unwrap();

        let mut remote = db.get("u1", acct).unwrap().unwrap();
        remote.body_html = "<div>fixed in Apple Notes</div>".into();
        remote.remote_version = Some("v2".into());
        remote.sync_state = SyncState::Clean;
        db.upsert_from_remote(&remote, RemotePin::RemoteWins).unwrap();

        let row = db.get("u1", acct).unwrap().unwrap();
        assert_eq!(row.sync_state, SyncState::Clean);
        assert!(row.push_blocked_reason.is_none(), "the refusal was about the replaced document");
        assert!(!row.push_blocked_by_remote);
    }

    /// The read side the UI depends on, and the one filter it needs: a note
    /// the user has since deleted is not something to nag them about.
    #[test]
    fn listing_blocked_notes_skips_ones_the_user_has_deleted() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        note(acct, "u2").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: nope").unwrap();
        db.mark_push_blocked("u2", acct, "permanent: nope").unwrap();
        db.mark_deleted("u2", acct).unwrap();

        let blocked = db.list_push_blocked(acct).unwrap();
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].uuid, "u1");
    }

    /// The reason has to survive the hop to the frontend, or the editor can
    /// only say "something went wrong" — which is barely better than "Saved".
    #[test]
    fn the_block_reason_reaches_the_frontend_note() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: attachments are impossible").unwrap();

        let n = db.get("u1", acct).unwrap().unwrap().to_frontend_note();
        assert_eq!(
            n.push_blocked_reason.as_deref(),
            Some("permanent: attachments are impossible")
        );
    }

    /// The numbers behind "finishing sync — 3 left". A wrong count is worse
    /// than none: it tells the user work is finished when it is not.
    #[test]
    fn count_pending_pushes_separates_the_four_kinds() {
        let db = temp_db();
        let acct = "a@example.com";

        for u in ["u1", "u2", "u3"] {
            note(acct, u).insert(&db);
        }
        db.apply_local_edit("u1", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        db.apply_local_edit("u2", acct, "t", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        db.mark_deleted("u3", acct).unwrap();
        db.mark_pushed("u1", acct, "mid-1", "mid-1", DATE, "<div>b</div>", 2).unwrap();
        db.set_pin("u1", acct, true).unwrap();

        let c = db.count_pending_pushes(acct).unwrap();
        assert_eq!(c.notes, 1, "u2 is still dirty");
        assert_eq!(c.deletes, 1, "u3 is deleted_pending");
        assert_eq!(c.pins, 1, "u1 is pin_dirty");
        assert_eq!(c.folders, 0, "no folder rows were touched");
    }

    /// The asymmetry that made this field necessary: has_pending_pushes counts
    /// folders, so a count that did not would report "0 left" on an account the
    /// worker is still, correctly, refusing to silence.
    #[test]
    fn count_and_has_pending_agree_when_only_a_folder_is_dirty() {
        let db = temp_db();
        let acct = "a@example.com";
        db.insert_folder_local_new(&CachedFolder {
            account_id: acct.to_string(),
            path: "Notes/NewFolder".to_string(),
            label_id: None,
            sync_state: FolderSyncState::DirtyNew,
            last_local_modified_at: now_ms(),
            last_synced_at: None,
            kind: "user".to_string(),
        })
        .unwrap();

        assert!(db.has_pending_pushes(acct).unwrap());
        let c = db.count_pending_pushes(acct).unwrap();
        assert_eq!(c.folders, 1);
        assert!(
            c.notes + c.deletes + c.pins + c.folders > 0,
            "the figure the UI shows must not be 0 while the account still drains"
        );
    }
}


/// The full-pull prune spares rows synced inside `PRUNE_GRACE_MS`, and its
/// cascade removes derived rows only of notes it actually deleted.
#[cfg(test)]
mod prune_grace_tests {
    use super::*;

    fn note(uuid: &str, state: SyncState, body: &str) -> CachedNote {
        CachedNote {
            uuid: uuid.into(), account_id: "a".into(), id: format!("m-{uuid}"), title: uuid.into(),
            body_html: body.into(), date: "Thu, 4 Jun 2026 01:19:50 +0700".into(), x_mail_created_date: None,
            label: "Notes".into(), local_version: 1, remote_version: None, sync_state: state,
            last_synced_at: Some(now_ms()), last_local_modified_at: 0, last_remote_modified_at: None, pinned: false,
            meta_msg_id: None, pin_dirty: false, push_blocked_reason: None, push_blocked_by_remote: false,
        }
    }

    #[test]
    fn a_note_synced_inside_the_grace_survives_a_listing_that_lacks_it() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("PUSHED", SyncState::Clean, "<div>x</div>"), &crate::provenance::Actor::test()).unwrap();
        assert_eq!(db.prune_clean("a", &[], prune_horizon_ms()).unwrap(), 0);
        assert!(db.get("PUSHED", "a").unwrap().is_some());

        db.age_sync_for_test("a", PRUNE_GRACE_MS + 1_000);
        assert_eq!(db.prune_clean("a", &[], prune_horizon_ms()).unwrap(), 1);
        assert!(db.get("PUSHED", "a").unwrap().is_none());
    }

    /// The folder prune runs on every folder open, so it races the push more
    /// often than the full pull does. Live pass 2026-11-19: a note made by
    /// Extract was pushed, then removed 2–4 s later by an Inbox listing fetched
    /// just before the push (2 of 4 ingests).
    #[test]
    fn a_note_synced_inside_the_grace_survives_a_folder_listing_that_lacks_it() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("PUSHED", SyncState::Clean, "<div>x</div>"), &crate::provenance::Actor::test()).unwrap();
        assert_eq!(db.prune_clean_in_label("a", "Notes", &[], prune_horizon_ms()).unwrap(), 0);
        assert!(db.get("PUSHED", "a").unwrap().is_some());

        db.age_sync_for_test("a", PRUNE_GRACE_MS + 1_000);
        assert_eq!(db.prune_clean_in_label("a", "Notes", &[], prune_horizon_ms()).unwrap(), 1);
        assert!(db.get("PUSHED", "a").unwrap().is_none());
    }

    #[test]
    fn a_spared_notes_tags_survive_the_cascade() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("DIRTY", SyncState::Dirty, ""), &crate::provenance::Actor::test()).unwrap();
        let n = db.get("DIRTY", "a").unwrap().unwrap();
        db.apply_local_edit_versioned("DIRTY", "a", &n.title, "<div>#alpha</div>", &n.label, n.local_version, &crate::provenance::Actor::test()).unwrap();
        assert_eq!(db.list_tags_for("a", "DIRTY").unwrap(), ["alpha"]);
        db.age_sync_for_test("a", PRUNE_GRACE_MS + 1_000);
        db.prune_clean("a", &[], prune_horizon_ms()).unwrap();
        // Dirty rows are never pruned — and before this fix their tags were,
        // because the cascade deleted by "not in the listing" instead of
        // "no longer a note".
        assert_eq!(db.list_tags_for("a", "DIRTY").unwrap(), ["alpha"]);
    }

    #[test]
    fn a_folder_pushed_inside_the_grace_survives() {
        let db = crate::test_support::temp_db();
        db.create_folder_local_new("a", "Notes/__Agent__").unwrap();
        db.mark_folder_created("a", "Notes/__Agent__", "Label_1").unwrap();
        assert_eq!(db.prune_clean_folders("a", &[], prune_horizon_ms()).unwrap(), 0);
        db.age_sync_for_test("a", PRUNE_GRACE_MS + 1_000);
        assert_eq!(db.prune_clean_folders("a", &[], prune_horizon_ms()).unwrap(), 1);
    }

    use crate::accounts::BackendKind;

    /// A directory listing reads what exists when it runs, so the only row it
    /// can wrongly lack is one synced after it started.
    #[test]
    fn a_directory_backend_cuts_off_at_the_listing_start() {
        let started = now_ms() - 1_000;
        for kind in [BackendKind::Ssh, BackendKind::LocalFs] {
            assert_eq!(prune_horizon_for(kind, started), started, "{kind:?}");
        }
    }

    /// Gmail's folder prune reads a label map up to 5 min old and its index
    /// can lag an insert; iCloud's change feed can be hours stale (gotcha
    /// #22); Graph's consistency is unmeasured. They keep the full grace.
    #[test]
    fn a_lagging_backend_keeps_the_full_grace() {
        let started = now_ms() - 1_000;
        for kind in [BackendKind::Gmail, BackendKind::ICloud, BackendKind::Microsoft] {
            assert!(prune_horizon_for(kind, started) <= prune_horizon_ms(), "{kind:?}");
        }
    }

    /// 2026-11-22, Tab S7: the Mac deleted 13 SSH notes 1–4 min after the S7
    /// synced them. Two S7 refreshes got 7, then 0 notes from the server and
    /// kept all 13 rows, because every row was inside the 10-minute grace.
    #[test]
    fn an_ssh_listing_prunes_a_note_deleted_seconds_after_it_synced() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("GONE", SyncState::Clean, "<div>x</div>"), &crate::provenance::Actor::test()).unwrap();
        db.age_sync_for_test("a", 3_000);
        let started = now_ms() - 1_000;
        assert_eq!(db.prune_clean("a", &[], prune_horizon_for(BackendKind::Ssh, started)).unwrap(), 1);
        assert!(db.get("GONE", "a").unwrap().is_none());
    }

    /// The race gotcha #35 exists for still holds: a note pushed while the
    /// listing ran is missing from it without being missing from the server.
    #[test]
    fn an_ssh_listing_spares_a_note_pushed_while_it_ran() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("PUSHED", SyncState::Clean, "<div>x</div>"), &crate::provenance::Actor::test()).unwrap();
        db.age_sync_for_test("a", 1_000);
        let started = now_ms() - 2_000;
        let horizon = prune_horizon_for(BackendKind::Ssh, started);
        assert_eq!(db.prune_clean("a", &[], horizon).unwrap(), 0);
        assert_eq!(db.prune_clean_in_label("a", "Notes", &[], horizon).unwrap(), 0);
        assert!(db.get("PUSHED", "a").unwrap().is_some());
    }

    #[test]
    fn a_gmail_listing_still_spares_a_note_synced_seconds_ago() {
        let db = crate::test_support::temp_db();
        db.insert_local_new(&note("RECENT", SyncState::Clean, "<div>x</div>"), &crate::provenance::Actor::test()).unwrap();
        db.age_sync_for_test("a", 3_000);
        let started = now_ms() - 1_000;
        assert_eq!(db.prune_clean("a", &[], prune_horizon_for(BackendKind::Gmail, started)).unwrap(), 0);
    }

    #[test]
    fn an_ssh_listing_prunes_a_folder_deleted_seconds_after_it_synced() {
        let db = crate::test_support::temp_db();
        db.create_folder_local_new("a", "Notes/sub1").unwrap();
        db.mark_folder_created("a", "Notes/sub1", "Notes/sub1").unwrap();
        db.age_sync_for_test("a", 3_000);
        let started = now_ms() - 1_000;
        assert_eq!(db.prune_clean_folders("a", &[], prune_horizon_for(BackendKind::Ssh, started)).unwrap(), 1);
    }
}

#[cfg(test)]
mod note_events_lifecycle_tests {
    use super::*;
    use crate::provenance::{Actor, EventKind, record_event_conn, events_for_conn};
    use crate::test_support::{note, temp_db};

    fn count(db: &Db, uuid: &str) -> usize {
        let c = db.conn.lock().unwrap();
        events_for_conn(&c, "acct", &[uuid.to_string()]).unwrap().get(uuid).map_or(0, |v| v.len())
    }
    fn seed(db: &Db, uuid: &str) {
        let c = db.conn.lock().unwrap();
        record_event_conn(&c, "acct", uuid, EventKind::Create, Some(&Actor::test()), Some(1), None).unwrap();
    }

    #[test]
    fn a_fresh_install_runs_every_migration() {
        // migration 19 iterates ACCOUNT_ID_TABLES; note_events must not be in it.
        let _db = temp_db();
        assert!(!ACCOUNT_ID_TABLES.contains(&"note_events"));
    }

    #[test]
    fn rekey_moves_events_and_drops_race_rows_at_the_destination() {
        let db = temp_db();
        seed(&db, "OLD");
        seed(&db, "NEW"); // poll-vs-push race artifact
        db.rekey_note_uuid("OLD", "NEW", "acct").unwrap();
        assert_eq!(count(&db, "OLD"), 0);
        assert_eq!(count(&db, "NEW"), 1);
    }

    #[test]
    fn delete_and_account_removal_drop_events_but_prune_keeps_them() {
        let db = temp_db();
        seed(&db, "A");
        db.delete("A", "acct").unwrap();
        assert_eq!(count(&db, "A"), 0);
        seed(&db, "B");
        db.delete_account("acct").unwrap();
        assert_eq!(count(&db, "B"), 0);

        // A prune that deletes nothing proves nothing: seed a real clean row,
        // make sure the prune removes it, and only then look at its events.
        note("acct", "C").insert(&db);
        assert!(db.get("C", "acct").unwrap().is_some(), "fixture row exists");
        seed(&db, "C");
        db.age_sync_for_test("acct", PRUNE_GRACE_MS + 1_000);
        let pruned = db.prune_clean_in_label("acct", "Notes", &[], prune_horizon_ms()).unwrap();
        assert_eq!(pruned, 1, "the prune really deleted the clean row");
        assert!(db.get("C", "acct").unwrap().is_none());
        assert_eq!(count(&db, "C"), 1, "a prune is not a deletion (spec section 3.7)");

        // Same through the full-account prune.
        note("acct", "D").insert(&db);
        seed(&db, "D");
        db.age_sync_for_test("acct", PRUNE_GRACE_MS + 1_000);
        assert_eq!(db.prune_clean("acct", &[], prune_horizon_ms()).unwrap(), 1);
        assert!(db.get("D", "acct").unwrap().is_none());
        assert_eq!(count(&db, "D"), 1);
    }
}

/// The labels a note was moved between (migration 35): what the delete sweep
/// reads to find a copy left behind in either of them (T4, 2026-11-13).
#[cfg(test)]
mod label_trail_tests {
    use super::*;
    use crate::provenance::Actor;

    const ACC: &str = "gmail:a@b.c";
    const HOME: &str = "Notes/_test_";
    const LEFT: &str = "Notes/BBMedia/new-dest-totest-move";
    const THIRD: &str = "Notes/Inbox";

    fn seeded(db: &Db, uuid: &str, label: &str) {
        let n = crate::test_support::note(ACC, uuid).label(label).build();
        db.upsert_from_remote(&n, RemotePin::LocalWins).unwrap();
    }

    fn mv(db: &Db, uuid: &str, to: &str) {
        db.move_notes_batch(ACC, &[uuid.to_string()], to, &Actor::Human).unwrap();
    }

    #[test]
    fn a_move_remembers_both_labels_it_went_between() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        assert!(db.label_trail(ACC, "u1").unwrap().is_empty(), "a note that never moved has no trail");

        mv(&db, "u1", LEFT);

        assert_eq!(db.label_trail(ACC, "u1").unwrap(), vec![HOME.to_string(), LEFT.to_string()]);
    }

    #[test]
    fn every_hop_adds_its_labels_and_a_move_back_keeps_them() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        mv(&db, "u1", LEFT);
        mv(&db, "u1", THIRD);
        let all = vec![HOME.to_string(), LEFT.to_string(), THIRD.to_string()];
        assert_eq!(db.label_trail(ACC, "u1").unwrap(), all);

        mv(&db, "u1", HOME);

        assert_eq!(db.label_trail(ACC, "u1").unwrap(), all, "a label read twice is a redundant read, never a miss");
    }

    /// The flow that made the first version of the trail miss. A Jodd move
    /// puts the note in LEFT; Apple's newer edit in HOME is then pulled and the
    /// row ends up on HOME (and a stale LEFT listing no longer drags it back).
    /// Jodd's own moved copy is still live in LEFT — a label the row is no
    /// longer in and did not "leave" by a move. The delete must still find it.
    #[test]
    fn the_trail_still_names_the_label_a_newer_edit_pulled_the_row_away_from() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        mv(&db, "u1", LEFT);

        // Apple's newer revision in HOME is pulled: the row is on HOME again.
        let apple = crate::test_support::note(ACC, "u1").id("apple-edit").label(HOME).build();
        db.upsert_from_remote(&apple, RemotePin::LocalWins).unwrap();
        assert_eq!(db.get("u1", ACC).unwrap().unwrap().label, HOME, "precondition");

        let trail = db.label_trail(ACC, "u1").unwrap();
        assert!(trail.contains(&LEFT.to_string()), "Jodd's moved copy lives there: {trail:?}");
    }

    #[test]
    fn a_move_to_the_label_it_is_already_in_leaves_no_entry() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        mv(&db, "u1", HOME);
        assert!(db.label_trail(ACC, "u1").unwrap().is_empty());
    }

    #[test]
    fn the_trail_belongs_to_one_note_in_one_account() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        seeded(&db, "u2", HOME);
        mv(&db, "u1", LEFT);
        assert!(db.label_trail(ACC, "u2").unwrap().is_empty());
        assert!(db.label_trail("gmail:other@b.c", "u1").unwrap().is_empty());
    }

    #[test]
    fn deleting_the_note_drops_its_trail() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        mv(&db, "u1", LEFT);
        db.delete("u1", ACC).unwrap();
        assert!(db.label_trail(ACC, "u1").unwrap().is_empty());
    }

    #[test]
    fn a_rekey_carries_the_trail_to_the_new_identity() {
        let db = crate::test_support::temp_db();
        seeded(&db, "tmp-1", HOME);
        mv(&db, "tmp-1", LEFT);

        db.rekey_note_uuid("tmp-1", "assigned", ACC).unwrap();

        assert_eq!(db.label_trail(ACC, "assigned").unwrap(), vec![HOME.to_string(), LEFT.to_string()]);
        assert!(db.label_trail(ACC, "tmp-1").unwrap().is_empty());
    }

    #[test]
    fn removing_the_account_clears_every_trail() {
        let db = crate::test_support::temp_db();
        seeded(&db, "u1", HOME);
        mv(&db, "u1", LEFT);
        db.delete_account(ACC).unwrap();
        assert!(db.label_trail(ACC, "u1").unwrap().is_empty());
    }
}
