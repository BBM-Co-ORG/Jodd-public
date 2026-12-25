//! Core note reads, local edits/creates/ingests/copies, and `CachedNote` conversions.
//! Split out of `db.rs`.

use super::*;

/// The history a newly inserted note row starts with
/// (`Db::insert_local_new_tx`).
pub(super) enum NewNoteHistory<'a> {
    /// Created here: one `create` by `actor`.
    Created(&'a Actor),
    /// A Duplicate of `source` (ruling R12): its history, then the copy's own event.
    /// `source_account` is the note's own account for a Duplicate, and another
    /// one for a Copy to (spec 2026-11-13-cross-account-move-copy §2.2).
    DuplicateOf { actor: &'a Actor, source_account: &'a str, source: &'a str },
    /// Restored from a backup: `history` verbatim with NULL versions, plus one
    /// `create` by `origin` when given.
    Restored { history: &'a [crate::backup::HistoryEvent], origin: Option<&'a Actor> },
}

impl Db {
    /// Build exclusions from a positive AI account allowlist; orphaned cache
    /// rows must never become eligible just because accounts.json lost an entry.
    pub fn ai_excluded_accounts(&self, allowed: &[String]) -> SqlResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT DISTINCT account_id FROM notes")?;
        let ids = stmt.query_map([], |row| row.get::<_, String>(0))?
            .collect::<SqlResult<Vec<_>>>()?;
        Ok(ids.into_iter().filter(|id| !allowed.contains(id)).collect())
    }

    /// `(uuid, title, label)` of every live note in an account, without
    /// reading a body: the knowledge base's own vocabulary (spec 2026-11-05
    /// §17) is built from titles, folder names and tags.
    pub fn note_titles(&self, account_id: &str) -> SqlResult<Vec<(String, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid, title, label FROM notes WHERE account_id = ?1 AND sync_state != 'deleted_pending'",
        )?;
        let rows = stmt.query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    }

    /// `(uuid, tag)` for every tag in an account.
    pub fn note_tag_pairs(&self, account_id: &str) -> SqlResult<Vec<(String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT uuid, tag FROM note_tags WHERE account_id = ?1")?;
        let rows = stmt.query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// A pair that moves whenever a write commits: this connection's
    /// `total_changes()`, and `data_version`, which moves when ANOTHER
    /// connection (jodd-mcp) commits. Reads no table, so it is cheap to poll
    /// (the Claude Code bridge's live sync, spec 2026-11-05 §10 Phase 3).
    pub fn change_counter(&self) -> SqlResult<(i64, i64)> {
        let conn = self.conn.lock().unwrap();
        let total: i64 = conn.query_row("SELECT total_changes()", [], |r| r.get(0))?;
        let version: i64 = conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        Ok((total, version))
    }

    /// Every label a Jodd move put `uuid` between (migration 35): both the one
    /// it left and the one it went to, oldest first. The delete sweep reads
    /// these besides the note's own label, because a copy of a moved note can
    /// be in either.
    pub fn label_trail(&self, account_id: &str, uuid: &str) -> SqlResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT label FROM note_label_trail WHERE account_id = ?1 AND uuid = ?2 ORDER BY rowid",
        )?;
        let rows = stmt.query_map(params![account_id, uuid], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    /// Read cached notes for one account, EXCLUDING those pending deletion.
    /// The frontend should never see `deleted_pending` rows — they're
    /// logically gone, just waiting for the worker to propagate the delete.
    pub fn list_notes(&self, account_id: &str) -> SqlResult<Vec<CachedNote>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                    label, local_version, remote_version, sync_state,
                    last_synced_at, last_local_modified_at, last_remote_modified_at,
                    pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
             FROM notes WHERE account_id = ?1 AND sync_state != 'deleted_pending'",
        )?;
        let rows = stmt.query_map(params![account_id], row_to_note)?;
        rows.collect()
    }

    /// Cache-first read scoped to one label. Used by the navigation path so
    /// clicking a folder paints from SQLite instantly — no token refresh,
    /// no label_map lookup, no Gmail round-trip. The sweep tick handles
    /// the eventual reconciliation against Gmail via the separate
    /// `list_notes_in_folder` command.
    pub fn list_notes_by_label(&self, account_id: &str, label: &str) -> SqlResult<Vec<CachedNote>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                    label, local_version, remote_version, sync_state,
                    last_synced_at, last_local_modified_at, last_remote_modified_at,
                    pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
             FROM notes WHERE account_id = ?1 AND label = ?2 AND sync_state != 'deleted_pending'",
        )?;
        let rows = stmt.query_map(params![account_id, label], row_to_note)?;
        rows.collect()
    }

    /// ORDER BY expression for every "newest first" note list.
    ///
    /// `notes.date` is the raw RFC822 `Date` header string
    /// ("Wed, 9 Sep 2020 14:23:15 +0700"), so `ORDER BY date DESC` sorts
    /// LEXICALLY — by weekday name first — and puts a 2020 note above a 2026
    /// one. The bug is near-invisible on a small account and grossly wrong on a
    /// large one (found at 6,655 notes). Never order by `date`.
    ///
    /// `last_remote_modified_at` is epoch-ms and is the real sort key: both
    /// verticals populate it via `CachedNote::from_remote` (RFC2822 parse of
    /// the Date header) and `mark_pushed` refreshes it on every push. It is
    /// NULL only for a note created locally and not yet pushed
    /// (`insert_local_new`, e.g. the Extract workflow), so fall back to
    /// `last_local_modified_at`, which the schema declares NOT NULL — that
    /// keeps a brand-new note at the TOP of the list rather than the bottom.
    ///
    /// Requires the `notes` table to be aliased `n` (see `NOTE_COLS`).
    pub(crate) const NEWEST_FIRST: &'static str =
        "COALESCE(n.last_remote_modified_at, n.last_local_modified_at) DESC";

    /// The 17 `notes` columns, in the exact order `row_to_note` reads them.
    ///
    /// ONE definition for every query that yields a `CachedNote`, including
    /// `search_notes` and its OR-of-terms fallback, which each held their own
    /// verbatim copy until this was hoisted: adding a column to one copy and
    /// not the other silently mis-maps every field after it, with no compile
    /// error — `row_to_note` reads by index.
    ///
    /// Requires the `notes` table to be aliased `n`.
    pub(crate) const NOTE_COLS: &'static str = "n.uuid, n.account_id, n.id, n.title, n.body_html, \
        n.date, n.x_mail_created_date, n.label, n.local_version, n.remote_version, \
        n.sync_state, n.last_synced_at, n.last_local_modified_at, n.last_remote_modified_at, \
        n.pinned, n.meta_msg_id, n.pin_dirty, n.push_blocked_reason, n.push_blocked_by_remote";

    /// Look up one note by (uuid, account_id).
    pub fn get(&self, uuid: &str, account_id: &str) -> SqlResult<Option<CachedNote>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                    label, local_version, remote_version, sync_state,
                    last_synced_at, last_local_modified_at, last_remote_modified_at,
                    pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
             FROM notes WHERE uuid = ?1 AND account_id = ?2",
        )?;
        stmt.query_row(params![uuid, account_id], row_to_note).optional()
    }

    /// Apply a local edit (from the user typing). Bumps local_version,
    /// transitions sync_state per the rules. last_local_modified_at = now.
    ///
    /// State transitions:
    ///   clean        → dirty           (normal edit)
    ///   pull_needed  → conflict        (remote already changed; editing makes it a conflict)
    ///   conflict     → dirty           (user is resolving the conflict by editing; push intent)
    ///   dirty        → dirty           (no change, keep pushing)
    ///   deleted_pending → deleted_pending (don't resurrect via edit)
    fn apply_local_edit_inner(
        &self,
        uuid: &str,
        account_id: &str,
        title: &str,
        body_html: &str,
        label: &str,
        expected_local_version: Option<i64>,
        reviewed: Option<&CachedNote>,
        actor: &Actor,
        done: Option<&JobDone<'_>>,
    ) -> SqlResult<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;  // IMMEDIATE: a deferred tx that reads first cannot wait out busy_timeout on upgrade
        if !Self::apply_local_edit_tx(&tx, uuid, account_id, title, body_html, label, expected_local_version, reviewed, actor)? {
            // `tx` drops here → rollback; nothing changed anyway.
            return Ok(false);
        }
        jobs::finish_in_tx(&tx, done)?;
        tx.commit()?;
        Ok(true)
    }

    /// The body of `apply_local_edit_inner`, inside a caller's transaction
    /// (`write_ingest` runs several in one). `Ok(false)` = refused, nothing
    /// written; the caller decides whether to roll back.
    #[allow(clippy::too_many_arguments)]
    fn apply_local_edit_tx(
        tx: &rusqlite::Transaction<'_>,
        uuid: &str,
        account_id: &str,
        title: &str,
        body_html: &str,
        label: &str,
        expected_local_version: Option<i64>,
        reviewed: Option<&CachedNote>,
        actor: &Actor,
    ) -> SqlResult<bool> {
        // Capture the note's previous title AND body before the UPDATE: the title
        // to detect a title-slug change and rewrite inbound slug-links (see
        // below), the pair to tell a content edit from a label-only move for the
        // provenance event. A missing row (brand-new uuid) means no prior title
        // and no inbound links yet.
        let prev: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT title, body_html, local_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let rows_changed = match expected_local_version {
            None => tx.execute(
                "UPDATE notes
                 SET title = ?1, body_html = ?2, label = ?3,
                     local_version = local_version + 1,
                     sync_state = CASE sync_state
                         WHEN 'clean' THEN 'dirty'
                         WHEN 'pull_needed' THEN 'conflict'
                         WHEN 'conflict' THEN 'dirty'
                         ELSE sync_state
                     END,
                     push_blocked_reason = NULL, push_blocked_by_remote = 0,
                     last_local_modified_at = ?4
                 WHERE uuid = ?5 AND account_id = ?6",
                params![title, body_html, label, now_ms(), uuid, account_id],
            )?,
            // Same UPDATE, plus a compare-and-swap on local_version — the same
            // shape mark_pushed already uses to refuse a stale write instead of
            // silently overwriting a concurrent writer's edit.
            Some(expected) => tx.execute(
                "UPDATE notes
                 SET title = ?1, body_html = ?2, label = ?3,
                     local_version = local_version + 1,
                     sync_state = CASE sync_state
                         WHEN 'clean' THEN 'dirty'
                         WHEN 'pull_needed' THEN 'conflict'
                         WHEN 'conflict' THEN 'dirty'
                         ELSE sync_state
                     END,
                     push_blocked_reason = NULL, push_blocked_by_remote = 0,
                     last_local_modified_at = ?4
                 WHERE uuid = ?5 AND account_id = ?6 AND local_version = ?7
                   AND (?8 IS NULL OR (body_html = ?8 AND title = ?9 AND label = ?10 AND sync_state != 'deleted_pending'))",
                params![title, body_html, label, now_ms(), uuid, account_id, expected,
                    reviewed.map(|n| n.body_html.as_str()), reviewed.map(|n| n.title.as_str()), reviewed.map(|n| n.label.as_str())],
            )?,
        };
        if rows_changed == 0 {
            return Ok(false);
        }
        fts_index_conn(&tx, uuid, account_id, title, body_html)?;
        reconcile_derived_from_body_conn(&tx, account_id, uuid, label, body_html)?;
        reconcile_citations_from_body_conn(&tx, account_id, uuid, body_html)?;
        prune_unreferenced_attachments_conn(
            &tx,
            account_id,
            uuid,
            &crate::mime822::referenced_cids(body_html),
        )?;
        // Provenance: byte inequality is the right test for a LOCAL write (the
        // caller's exact HTML); the text projection is only for remote echoes.
        let new_lv: i64 = tx.query_row(
            "SELECT local_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
            |r| r.get(0),
        )?;
        let content_changed = prev
            .as_ref()
            .map_or(true, |(t, b, _)| t != title || b != body_html);
        let kind = if content_changed { EventKind::Edit } else { EventKind::Move };
        let prior_lv = prev.as_ref().map(|(_, _, v)| *v);
        record_event_conn(&tx, account_id, uuid, kind, Some(actor), Some(new_lv), prior_lv)?;
        // If the title-slug actually changed, refresh the DISPLAYED text of every
        // slug-form `[[*-uuid8]]` link pointing at this note in OTHER notes'
        // bodies (resolution is by uuid8 and never broke; only the text was
        // stale). Synchronous-to-disk with the edit (local-first doctrine); the
        // carriers go clean→dirty so the worker re-syncs them.
        if let Some((prev_title, _, _)) = &prev {
            if slugify(prev_title) != slugify(title) {
                rewrite_links_to_renamed_note_conn(
                    &tx,
                    account_id,
                    uuid,
                    &note_slug(title, uuid),
                    actor,
                )?;
            }
        }
        Ok(true)
    }

    pub fn apply_local_edit(
        &self,
        uuid: &str,
        account_id: &str,
        title: &str,
        body_html: &str,
        label: &str,
        actor: &Actor,
    ) -> SqlResult<()> {
        self.apply_local_edit_inner(uuid, account_id, title, body_html, label, None, None, actor, None)
            .map(|_| ())
    }

    /// Same as `apply_local_edit`, but refuses (returns `Ok(false)`, row
    /// untouched) if `expected_local_version` no longer matches the row's
    /// current `local_version` — a concurrent writer (the App's own editor,
    /// `jodd-mcp`, Extract, auto-link) landed an edit first. Same
    /// compare-and-swap shape as `mark_pushed`
    /// ([db.rs:1367](../../../src-tauri/src/db.rs#L1367)). Callers that can
    /// safely recompute their write should re-read the row and retry; the
    /// one caller that can't (a full-body editor replace) should surface the
    /// conflict instead of retrying blindly. See `cross_process_safety_tests`.
    pub fn apply_local_edit_versioned(
        &self,
        uuid: &str,
        account_id: &str,
        title: &str,
        body_html: &str,
        label: &str,
        expected_local_version: i64,
        actor: &Actor,
    ) -> SqlResult<bool> {
        self.apply_local_edit_versioned_for_job(uuid, account_id, title, body_html, label, expected_local_version, actor, None)
    }

    /// `apply_local_edit_versioned` that also marks a background AI job done in
    /// the same transaction (spec 6.1): the edit and the job's `done` state
    /// land together or not at all. A refused edit (`Ok(false)`) leaves the job
    /// as it was.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_local_edit_versioned_for_job(
        &self,
        uuid: &str,
        account_id: &str,
        title: &str,
        body_html: &str,
        label: &str,
        expected_local_version: i64,
        actor: &Actor,
        done: Option<&JobDone<'_>>,
    ) -> SqlResult<bool> {
        self.apply_local_edit_inner(uuid, account_id, title, body_html, label, Some(expected_local_version), None, actor, done)
    }

    /// Review/apply requires the exact snapshot, including remote edits that
    /// keep local_version unchanged. Compare in the UPDATE, across processes.
    pub fn append_reviewed_snapshot(&self, uuid: &str, account_id: &str, reviewed: &CachedNote, body: &str, actor: &Actor) -> SqlResult<bool> {
        self.apply_local_edit_inner(uuid, account_id, &reviewed.title, body, &reviewed.label,
            Some(reviewed.local_version), Some(reviewed), actor, None)
    }

    /// Advance `local_version` without touching content or sync state, so a
    /// versioned save still carrying the previous version is refused
    /// (`apply_local_edit_versioned` → `Ok(false)`). For a row whose content
    /// was replaced underneath an open editor by something other than a
    /// local edit — the keep-both branch of `reconcile::reconcile_one_db`, and
    /// `sync_worker::reconcile_after_conflict_db` for SSH's conflict refetch.
    pub fn bump_local_version(&self, uuid: &str, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET local_version = local_version + 1 WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
        )?;
        Ok(())
    }

    /// Insert a brand-new local note. UUID supplied by the caller (real
    /// Apple-format UUID generated frontend or backend). Starts dirty —
    /// will be pushed on first sync.
    pub fn insert_local_new(&self, n: &CachedNote, actor: &Actor) -> SqlResult<()> {
        self.insert_local_new_inner(n, actor, None, None)
    }

    /// `insert_local_new` that also marks a background AI job done in the same
    /// transaction (spec 6.1): the note and the job's `done` state land
    /// together or not at all.
    pub fn insert_local_new_for_job(&self, n: &CachedNote, actor: &Actor, done: Option<&JobDone<'_>>) -> SqlResult<()> {
        self.insert_local_new_inner(n, actor, None, done)
    }

    /// An ingest's whole write — new source notes, edits to existing source
    /// notes, and the derived note — in ONE transaction, so a failure part-way
    /// (a duplicate uuid on the last insert) leaves none of it behind rather
    /// than a source with no derived note. New rows are recorded as `create`
    /// by `actor`, updates as `edit`.
    ///
    /// An update follows a rekey alias (gotcha #16) and is a compare-and-swap
    /// on the `local_version` the ingest looked up (I5): a row that vanished,
    /// was deleted (`deleted_pending`) or changed while the run fetched and
    /// summarised is SKIPPED, not written and not an error — the derived note
    /// and the rest still land. Returns the indices into `updates` skipped.
    pub fn write_ingest(&self, new_notes: &[CachedNote], updates: &[SourceUpdate], derived: &CachedNote, actor: &Actor) -> SqlResult<Vec<usize>> {
        self.write_ingest_for_job(new_notes, updates, derived, actor, None)
    }

    /// `write_ingest` that also marks a background AI job done in the same
    /// transaction (spec 6.1).
    pub fn write_ingest_for_job(&self, new_notes: &[CachedNote], updates: &[SourceUpdate], derived: &CachedNote, actor: &Actor, done: Option<&JobDone<'_>>) -> SqlResult<Vec<usize>> {
        self.write_ingest_for_job_with(new_notes, updates, derived, actor, done, None)
    }

    /// `write_ingest_for_job` whose job `result_json` is made from the indices
    /// into `updates` this transaction skipped (I5): the per-link notices it
    /// records must say `not_updated` for those (ruling R25), and only the
    /// transaction knows which they are.
    pub fn write_ingest_for_job_with(
        &self,
        new_notes: &[CachedNote],
        updates: &[SourceUpdate],
        derived: &CachedNote,
        actor: &Actor,
        done: Option<&JobDone<'_>>,
        result_for: Option<&dyn Fn(&[usize]) -> String>,
    ) -> SqlResult<Vec<usize>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for n in new_notes {
            Self::insert_local_new_tx(&tx, n, NewNoteHistory::Created(actor))?;
        }
        let mut skipped = Vec::new();
        for (i, u) in updates.iter().enumerate() {
            let uuid = Self::resolve_note_uuid_conn(&tx, &u.uuid, &u.account_id)?;
            let live = tx
                .query_row(
                    "SELECT 1 FROM notes WHERE uuid = ?1 AND account_id = ?2 AND sync_state != 'deleted_pending'",
                    params![uuid, u.account_id],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !live
                || !Self::apply_local_edit_tx(&tx, &uuid, &u.account_id, &u.title, &u.body_html, &u.label, Some(u.expected_local_version), None, actor)?
            {
                skipped.push(i);
            }
        }
        Self::insert_local_new_tx(&tx, derived, NewNoteHistory::Created(actor))?;
        let result_json = result_for.map(|f| f(&skipped));
        let done = done.map(|d| JobDone { job_id: d.job_id, result_uuid: d.result_uuid, result_label: d.result_label, result_json: result_json.as_deref().or(d.result_json), from: d.from });
        jobs::finish_in_tx(&tx, done.as_ref())?;
        tx.commit()?;
        Ok(skipped)
    }

    /// `insert_local_new` for a Duplicate (spec §3.7, ruling R12), in ONE
    /// transaction: resolve `source_uuid` through its rekey alias (gotcha #16),
    /// copy the source's history onto the new row, then record the copy's own
    /// event — `create` only if the source's origin is recorded. A source with
    /// no `create` (pre-existing, or rule 5) yields an `edit`, so the copy stays
    /// `not_recorded` like its source instead of minting a human origin. A
    /// source with an unpinned rule-2b gap gives the copy an `unrecorded`
    /// marker first, since the copied rows' NULL versions cannot show it.
    pub fn insert_duplicate(&self, n: &CachedNote, actor: &Actor, source_uuid: &str) -> SqlResult<()> {
        self.insert_local_new_inner(n, actor, Some(source_uuid), None)
    }

    /// Insert `n` as the copy that preserves Gmail message `remote_id`, unless
    /// that message was preserved before — then nothing, and `false`. One
    /// transaction, so a copy never exists without its record or the reverse:
    /// a copy minted twice would be a duplicate of the duplicate.
    pub fn insert_divergent_copy(&self, n: &CachedNote, remote_id: &str, actor: &Actor) -> SqlResult<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let recorded = tx.execute(
            "INSERT OR IGNORE INTO divergent_copies (account_id, remote_id, copy_uuid, preserved_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![n.account_id, remote_id, n.uuid, now_ms()],
        )?;
        if recorded == 0 {
            return Ok(false);
        }
        Self::insert_local_new_tx(&tx, n, NewNoteHistory::Created(actor))?;
        tx.commit()?;
        Ok(true)
    }

    fn insert_local_new_inner(&self, n: &CachedNote, actor: &Actor, duplicate_of: Option<&str>, done: Option<&JobDone<'_>>) -> SqlResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;  // IMMEDIATE: a deferred tx that reads first cannot wait out busy_timeout on upgrade
        let history = match duplicate_of {
            None => NewNoteHistory::Created(actor),
            Some(source) => NewNoteHistory::DuplicateOf { actor, source_account: &n.account_id, source },
        };
        Self::insert_local_new_tx(&tx, n, history)?;
        jobs::finish_in_tx(&tx, done)?;
        tx.commit()
    }

    /// Write a Copy to / Move to another account (spec
    /// 2026-11-13-cross-account-move-copy §2, §4.1) in ONE transaction: the
    /// copy's attachments, the copy itself with the source's history (a
    /// Duplicate's rule, R12), and for a move, the original hidden as
    /// `deleted_pending` with its `note_transfers` row. A crash leaves all of
    /// it or none. Fails, writing nothing, if a move's original is no longer
    /// live: it changed under the plan.
    pub fn insert_note_copy(
        &self,
        n: &CachedNote,
        attachments: &[crate::backend::Attachment],
        actor: &Actor,
        source_account: &str,
        source_uuid: &str,
        transfer: Option<&NoteTransfer>,
    ) -> SqlResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for a in attachments {
            upsert_attachment_conn(&tx, &n.account_id, &n.uuid, a)?;
        }
        Self::insert_local_new_tx(
            &tx,
            n,
            NewNoteHistory::DuplicateOf { actor, source_account, source: source_uuid },
        )?;
        if let Some(t) = transfer {
            let hidden = tx.execute(
                "UPDATE notes SET sync_state = 'deleted_pending', last_local_modified_at = ?3
                 WHERE account_id = ?1 AND uuid = ?2 AND sync_state = ?4",
                params![t.source_account, t.source_uuid, now_ms(), t.source_prev_state],
            )?;
            if hidden != 1 {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            tx.execute(
                "INSERT INTO note_transfers (source_account, source_uuid, target_account, target_uuid,
                    source_sha, source_prev_state, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![t.source_account, t.source_uuid, t.target_account, t.target_uuid,
                    t.source_sha, t.source_prev_state, t.state, t.created_at],
            )?;
        }
        tx.commit()
    }

    pub(super) fn insert_local_new_tx(tx: &rusqlite::Transaction<'_>, n: &CachedNote, history: NewNoteHistory<'_>) -> SqlResult<()> {
        tx.execute(
            "INSERT INTO notes (uuid, account_id, id, title, body_html, date,
                x_mail_created_date, label, local_version, remote_version,
                sync_state, last_synced_at, last_local_modified_at,
                last_remote_modified_at, pinned, meta_msg_id, pin_dirty)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                n.uuid,
                n.account_id,
                n.id,
                n.title,
                n.body_html,
                n.date,
                n.x_mail_created_date,
                n.label,
                n.local_version,
                n.remote_version,
                n.sync_state.as_str(),
                n.last_synced_at,
                n.last_local_modified_at,
                n.last_remote_modified_at,
                n.pinned as i64,
                n.meta_msg_id,
                n.pin_dirty as i64,
            ],
        )?;
        fts_index_conn(&tx, &n.uuid, &n.account_id, &n.title, &n.body_html)?;
        reconcile_derived_from_body_conn(&tx, &n.account_id, &n.uuid, &n.label, &n.body_html)?;
        reconcile_citations_from_body_conn(&tx, &n.account_id, &n.uuid, &n.body_html)?;
        match history {
            NewNoteHistory::Created(actor) => record_event_conn(&tx, &n.account_id, &n.uuid, EventKind::Create, Some(actor), Some(n.local_version), None)?,
            NewNoteHistory::Restored { history, origin } => {
                for e in history {
                    let at = chrono::DateTime::parse_from_rfc3339(&e.at).map_or(0, |d| d.timestamp_millis());
                    crate::provenance::append_event_conn(&tx, &n.account_id, &n.uuid, &e.kind, e.by.as_deref(), None, at)?;
                }
                if let Some(origin) = origin {
                    crate::provenance::append_event_conn(&tx, &n.account_id, &n.uuid, EventKind::Create.as_str(),
                        Some(&origin.as_okf()), Some(n.local_version), now_ms())?;
                }
            }
            NewNoteHistory::DuplicateOf { actor, source_account, source: src } => {
                let src = Self::resolve_note_uuid_conn(&tx, src, source_account)?;
                crate::provenance::copy_events_across_conn(&tx, source_account, &src, &n.account_id, &n.uuid)?;
                // The copy loses the versions rule 2b measures, so an unpinned
                // gap on the source would vanish: pin it on the copy (R11),
                // version NULL like the rows it follows.
                let src_events = crate::provenance::events_for_conn(&tx, source_account, &[src.clone()])?
                    .remove(&src).unwrap_or_default();
                if let Some(src_lv) = local_version_conn(&tx, &src, source_account)? {
                    if crate::provenance::unrecorded_gap(&src_events, src_lv) {
                        crate::provenance::append_event_conn(&tx, &n.account_id, &n.uuid,
                            crate::provenance::UNRECORDED_KIND, None, None, now_ms())?;
                    }
                }
                let has_origin: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM note_events WHERE account_id = ?1 AND uuid = ?2 AND kind = 'create')",
                    params![source_account, src], |r| r.get(0))?;
                let kind = if has_origin { EventKind::Create } else { EventKind::Edit };
                // Appended, never coalesced: folding into a copied row would
                // rewrite the source's history.
                crate::provenance::append_event_conn(&tx, &n.account_id, &n.uuid, kind.as_str(),
                    Some(&actor.as_okf()), Some(n.local_version), now_ms())?;
            }
        }
        Ok(())
    }
}

impl CachedNote {
    /// Project a cached row into the frontend-facing `gmail::Note` shape.
    /// The sync metadata stays in Rust — UI doesn't need it directly.
    pub fn to_frontend_note(&self) -> crate::backend::gmail::wire::Note {
        crate::backend::gmail::wire::Note {
            id: self.id.clone(),
            uuid: self.uuid.clone(),
            title: self.title.clone(),
            body_html: self.body_html.clone(),
            date: self.date.clone(),
            // The `Note` this produces feeds `cache_by_msg_id` (lib.rs), which
            // every vertical's `list_all_notes`/`list_notes_in_folder` receives
            // as a fan-out optimization: an id already in the cache can skip
            // its own remote fetch and reuse the cached fields, `version`
            // included. That is safe today only because Gmail is the sole
            // vertical that actually reads the map, and Gmail's `id` IS its
            // `version` (see `SavedNote::version`'s doc comment), so recycling
            // `remote_version` here can never disagree with a fresh fetch's
            // `Note::version`. Microsoft does NOT read `cache_by_id` today
            // (`_cache_by_id` in `backend/microsoft/mod.rs` is unused — a Graph
            // list response already carries the body, so there is no per-
            // message GET to skip) — but the moment a later task makes it do
            // so, a cache-hit note would report `version = remote_version`
            // unconditionally, `remote_changed` would read `false` by
            // construction regardless of what actually changed on Graph, and
            // the exact silent-overwrite bug this task exists to eliminate
            // would return with no test failing. Same trap, same shape as the
            // one flagged on Microsoft's `save_note_full` stub for Task 6.
            version: self.remote_version.clone().unwrap_or_default(),
            x_mail_created_date: self.x_mail_created_date.clone(),
            label: self.label.clone(),
            account_id: Some(self.account_id.clone()),
            pinned: self.pinned,
            local_version: self.local_version,
            // Jodd-local, cache-only, and the reason this field exists at all:
            // the frontend cannot otherwise distinguish a note that synced
            // from one the worker has given up on. Same shape as `pinned` —
            // never on the wire, populated here from SQLite.
            push_blocked_reason: self.push_blocked_reason.clone(),
            push_blocked_by_remote: self.push_blocked_by_remote,
            render_loss: None,
            // Attachments live in their own table and aren't serialized to the
            // UI yet; the editor doesn't consume them. Empty here is correct.
            attachments: Vec::new(),
        }
    }

    /// Build a CachedNote from a server fetch result. Stamps `clean` with
    /// remote_version = the vertical's `Note::version` (Gmail: message id;
    /// Microsoft: lastModifiedDateTime; LocalFs: Date header) — NOT always
    /// the message id, see that field's doc comment — last_synced_at = now,
    /// last_remote_modified_at parsed from the Date header. local_version
    /// stays at 0 (caller hasn't edited locally).
    pub fn from_remote(account_id: &str, n: &crate::backend::gmail::wire::Note) -> Self {
        let now = now_ms();
        let last_remote = chrono::DateTime::parse_from_rfc2822(&n.date)
            .ok()
            .map(|d| d.timestamp_millis());
        CachedNote {
            uuid: n.uuid.clone(),
            account_id: account_id.to_string(),
            id: n.id.clone(),
            title: n.title.clone(),
            body_html: n.body_html.clone(),
            date: n.date.clone(),
            x_mail_created_date: n.x_mail_created_date.clone(),
            label: n.label.clone(),
            local_version: 0,
            // Was `n.id`. See `backend::Note::version` — the id is only a
            // change signal on backends that re-mint it, which is not all of them.
            remote_version: Some(n.version.clone()),
            sync_state: SyncState::Clean,
            last_synced_at: Some(now),
            last_local_modified_at: now,
            last_remote_modified_at: last_remote,
            // Carried through rather than zeroed. Whether it is allowed to
            // OVERWRITE a cached pin is `RemotePin`'s decision, made per
            // backend at the call site — this only stops the value being
            // thrown away before that decision can be made.
            //
            // It used to be a hardcoded `false`, on the same reasoning as
            // upsert_from_remote's ON CONFLICT clause: the pin is a Jodd
            // sidecar and no remote carries one. On the sidecar backends
            // nothing changes — a wire-parsed Note is unpinned there anyway,
            // so `n.pinned` IS false and LocalWins protects the cached value
            // on every update. On iCloud the pin is Apple's own, and zeroing
            // it here made `RemotePin::RemoteWins` faithfully write a false
            // it had already destroyed: the third and last layer this pin had
            // to survive, after the wrong record type and the ON CONFLICT
            // clause. The symptom was a pin visible in a freshly-fetched
            // folder and absent everywhere the list came from the cache.
            //
            // Sidecar pin reconciliation (apply_remote_pin /
            // clear_pins_not_in) is unchanged and still owns the pin on the
            // backends that keep one in a sidecar.
            pinned: n.pinned,
            meta_msg_id: None,
            pin_dirty: false,
            push_blocked_reason: None,
            push_blocked_by_remote: false,
        }
    }
}

pub(crate) fn row_to_note(r: &rusqlite::Row) -> SqlResult<CachedNote> {
    Ok(CachedNote {
        uuid: r.get(0)?,
        account_id: r.get(1)?,
        id: r.get(2)?,
        title: r.get(3)?,
        body_html: r.get(4)?,
        date: r.get(5)?,
        x_mail_created_date: r.get(6)?,
        label: r.get(7)?,
        local_version: r.get(8)?,
        remote_version: r.get(9)?,
        sync_state: SyncState::from_str(&r.get::<_, String>(10)?),
        last_synced_at: r.get(11)?,
        last_local_modified_at: r.get(12)?,
        last_remote_modified_at: r.get(13)?,
        pinned: r.get::<_, i64>(14)? != 0,
        meta_msg_id: r.get(15)?,
        pin_dirty: r.get::<_, i64>(16)? != 0,
        push_blocked_reason: r.get(17)?,
        push_blocked_by_remote: r.get::<_, i64>(18)? != 0,
    })
}

#[cfg(test)]
mod actor_recording_tests {
    use super::*;
    use crate::provenance::{events_for_conn, Actor};
    use crate::test_support::temp_db;

    fn note(uuid: &str, title: &str, body: &str) -> CachedNote {
        crate::test_support::note("acct", uuid).title(title).body(body).build()
    }
    fn kinds(db: &Db, uuid: &str) -> Vec<(String, Option<String>, Option<i64>)> {
        let c = db.conn.lock().unwrap();
        events_for_conn(&c, "acct", &[uuid.to_string()]).unwrap().remove(uuid).unwrap_or_default()
            .into_iter().map(|e| (e.kind, e.actor, e.local_version)).collect()
    }
    fn lv(db: &Db, uuid: &str) -> i64 { db.note_by_uuid("acct", uuid).unwrap().unwrap().local_version }

    #[test]
    fn create_edit_and_move_record_kind_actor_and_version() {
        let db = temp_db();
        let agent = Actor::agent("cc", "1");
        db.insert_local_new(&note("U", "T", "<div>a</div>"), &agent).unwrap();
        db.apply_local_edit("U", "acct", "T", "<div>b</div>", "Notes", &Actor::Human).unwrap();
        db.apply_local_edit("U", "acct", "T", "<div>b</div>", "Notes/Other", &Actor::Human).unwrap(); // label only
        let k = kinds(&db, "U");
        assert_eq!(k[0].0, "create"); assert_eq!(k[0].1.as_deref(), Some("cc/1"));
        assert_eq!(k[1].0, "edit");   assert_eq!(k[1].1.as_deref(), Some("human:owner"));
        assert_eq!(k[2].0, "move",    "a label-only edit is a move, not content");
        assert_eq!(k[2].2, Some(lv(&db, "U")), "every event carries the version after the write");
    }

    #[test]
    fn move_batch_and_tag_rename_record_events() {
        let db = temp_db();
        db.insert_local_new(&note("U", "T", "<div>#old x</div>"), &Actor::Human).unwrap();
        db.move_notes_batch("acct", &["U".into()], "Notes/X", &Actor::Human).unwrap();
        db.rename_tag("acct", "old", "new", &Actor::Human).unwrap();
        let k: Vec<String> = kinds(&db, "U").into_iter().map(|e| e.0).collect();
        assert_eq!(k, vec!["create", "move", "edit"]);
        assert_eq!(kinds(&db, "U").last().unwrap().2, Some(lv(&db, "U")));
    }

    #[test]
    fn a_rename_records_the_link_rewrite_in_other_notes_with_the_renamer() {
        let db = temp_db();
        db.insert_local_new(&note("AAAAAAAA-0000-0000-0000-000000000000", "Target", "<div>t</div>"), &Actor::Human).unwrap();
        let link = format!("<div>[[{}]]</div>", note_slug("Target", "AAAAAAAA-0000-0000-0000-000000000000"));
        db.insert_local_new(&note("B", "Carrier", &link), &Actor::Human).unwrap();
        let agent = Actor::agent("cc", "1");
        db.apply_local_edit("AAAAAAAA-0000-0000-0000-000000000000", "acct", "Renamed", "<div>t</div>", "Notes", &agent).unwrap();
        let b = kinds(&db, "B");
        assert_eq!(b.last().unwrap().0, "edit");
        assert_eq!(b.last().unwrap().1.as_deref(), Some("cc/1"), "the agent's rename rewrote B — it is not a human edit");
    }

    /// A write made while another connection (the other process: app worker /
    /// jodd-mcp) holds the write lock must WAIT (busy_timeout), not fail with
    /// SQLITE_BUSY — a deferred tx that reads first cannot wait on upgrade.
    #[test]
    fn writes_wait_for_another_writer_instead_of_failing_busy() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&note("U", "T", "<div>a</div>"), &Actor::Human).unwrap();
        let path = dir.path().join("jodd.sqlite3");

        let hold = |sql_after: &str| {
            let b = rusqlite::Connection::open(&path).unwrap();
            b.execute_batch("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE;").unwrap();
            b.execute_batch(sql_after).unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                b.execute_batch("COMMIT").unwrap();
            })
        };

        let h = hold("UPDATE notes SET pinned = pinned WHERE uuid = 'U'");
        db.apply_local_edit("U", "acct", "T", "<div>b</div>", "Notes", &Actor::Human)
            .expect("apply_local_edit waits for the other writer");
        h.join().unwrap();

        let h = hold("UPDATE notes SET pinned = pinned WHERE uuid = 'U'");
        db.insert_local_new(&note("V", "T2", "<div>c</div>"), &Actor::Human)
            .expect("insert_local_new waits for the other writer");
        h.join().unwrap();
        assert_eq!(lv(&db, "U"), 2);
        assert!(db.note_by_uuid("acct", "V").unwrap().is_some());
    }
}

#[cfg(test)]
mod write_ingest_tests {
    use super::*;
    use crate::test_support::{note, temp_db};

    const ACCT: &str = "gmail:test@example.com";

    fn actor() -> Actor {
        Actor::test()
    }

    #[test]
    fn writes_new_notes_an_update_and_the_derived_note_all_dirty() {
        let db = temp_db();
        note(ACCT, "existing").title("Source — old").label("Notes/__Sources__").insert(&db);
        let dirty = |u: &str| {
            let mut n = note(ACCT, u).build();
            n.sync_state = SyncState::Dirty;
            n
        };
        let (a, b, derived) = (dirty("new-a"), dirty("new-b"), dirty("derived"));
        let upd = SourceUpdate {
            uuid: "existing".into(), account_id: ACCT.into(), title: "Source — fresh".into(),
            body_html: "<div>Source — fresh</div><div>newer</div>".into(), label: "Notes/__Sources__".into(),
            expected_local_version: db.get("existing", ACCT).unwrap().unwrap().local_version,
        };
        assert_eq!(db.write_ingest(&[a, b], &[upd], &derived, &actor()).unwrap(), Vec::<usize>::new(), "nothing skipped");
        for u in ["new-a", "new-b", "existing", "derived"] {
            let n = db.get(u, ACCT).unwrap().unwrap_or_else(|| panic!("{u} missing"));
            assert_eq!(n.sync_state, SyncState::Dirty, "{u}");
        }
        assert_eq!(db.get("existing", ACCT).unwrap().unwrap().title, "Source — fresh");
    }

    #[test]
    fn a_failing_derived_insert_leaves_nothing_behind() {
        let db = temp_db();
        note(ACCT, "existing").title("Source — old").insert(&db);
        let before = db.get("existing", ACCT).unwrap().unwrap();
        let a = note(ACCT, "new-a").build();
        let derived = note(ACCT, "new-a").build(); // same uuid → PK conflict
        let upd = SourceUpdate {
            uuid: "existing".into(), account_id: ACCT.into(), title: "Source — fresh".into(),
            body_html: "<div>changed</div>".into(), label: "Notes".into(),
            expected_local_version: before.local_version,
        };
        assert!(db.write_ingest(&[a], &[upd], &derived, &actor()).is_err());
        assert!(db.get("new-a", ACCT).unwrap().is_none());
        let after = db.get("existing", ACCT).unwrap().unwrap();
        assert_eq!(after.title, before.title);
        assert_eq!(after.body_html, before.body_html);
        assert_eq!(after.local_version, before.local_version);
    }

    fn update_of(db: &Db, uuid: &str) -> SourceUpdate {
        let n = db.get(uuid, ACCT).unwrap().unwrap();
        SourceUpdate {
            uuid: uuid.into(), account_id: ACCT.into(), title: n.title.clone(),
            body_html: "<div>refetched</div>".into(), label: n.label.clone(), expected_local_version: n.local_version,
        }
    }

    /// I5: the worker rekeyed the source note during a long run (Microsoft,
    /// gotcha #16) — the update follows the alias instead of failing the run.
    #[test]
    fn an_update_follows_a_rekey_made_during_the_run() {
        let db = temp_db();
        note(ACCT, "placeholder").title("Source — x").insert(&db);
        let upd = update_of(&db, "placeholder");
        db.rekey_note_uuid("placeholder", "server-id", ACCT).unwrap();
        let skipped = db.write_ingest(&[], &[upd], &note(ACCT, "derived").build(), &actor()).unwrap();
        assert!(skipped.is_empty());
        assert_eq!(db.get("server-id", ACCT).unwrap().unwrap().body_html, "<div>refetched</div>");
        assert!(db.get("derived", ACCT).unwrap().is_some());
    }

    /// I5: a source note deleted, or edited, while the run fetched and
    /// summarised is left alone; the derived note and the rest still land.
    #[test]
    fn a_deleted_or_changed_source_note_is_skipped_and_the_rest_is_written() {
        let db = temp_db();
        note(ACCT, "deleted").title("Source — d").insert(&db);
        note(ACCT, "edited").title("Source — e").insert(&db);
        note(ACCT, "vanished").title("Source — v").insert(&db);
        note(ACCT, "fine").title("Source — f").insert(&db);
        let upds = ["deleted", "edited", "vanished", "fine"].map(|u| update_of(&db, u));
        db.mark_deleted("deleted", ACCT).unwrap();
        db.apply_local_edit("edited", ACCT, "Source — e", "<div>the user's edit</div>", "Notes", &actor()).unwrap();
        db.conn.lock().unwrap().execute("DELETE FROM notes WHERE uuid = 'vanished'", []).unwrap();
        let deleted_before = db.get("deleted", ACCT).unwrap().unwrap();

        let skipped = db.write_ingest(&[note(ACCT, "new-src").build()], &upds, &note(ACCT, "derived").build(), &actor()).unwrap();
        assert_eq!(skipped, vec![0, 1, 2]);
        let deleted_after = db.get("deleted", ACCT).unwrap().unwrap();
        assert_eq!((deleted_after.sync_state, deleted_after.local_version), (SyncState::DeletedPending, deleted_before.local_version), "a deleted_pending row is not updated");
        assert_eq!(db.get("edited", ACCT).unwrap().unwrap().body_html, "<div>the user's edit</div>");
        assert_eq!(db.get("fine", ACCT).unwrap().unwrap().body_html, "<div>refetched</div>");
        assert!(db.get("derived", ACCT).unwrap().is_some() && db.get("new-src", ACCT).unwrap().is_some());
    }
}
