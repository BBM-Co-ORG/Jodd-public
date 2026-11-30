//! Remote-sync state transitions: remote upserts, pin policy, and push/reconcile updates.
//! Split out of `db.rs`.

use super::*;

/// Whether a pull may overwrite the cached pin.
///
/// **A per-backend decision that used to be a hardcoded assumption.** The old
/// comment here read "pin is Jodd-local metadata that Gmail/Apple don't
/// carry, so a remote pull must preserve whatever the local replica has" —
/// correct for every backend that existed when it was written, and wrong for
/// the one that came next. On Gmail, Microsoft and LocalFs the pin is a Jodd
/// sidecar with `pin_dirty` behind it, and accepting a remote value would
/// destroy a pin the user set. On iCloud the pin is Apple's own, carried on a
/// `Note_UserSpecific` record, and refusing it means the pin never arrives.
///
/// Spelled as a required argument rather than a default so a new backend
/// cannot inherit either answer by accident — the same reason
/// `canonical_uuid_for` has no wildcard arm (gotcha #18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemotePin {
    /// The remote knows nothing about pins. Keep the local value.
    LocalWins,
    /// The remote carries the real pin. Accept it.
    RemoteWins,
}

/// The shared head of the upsert. The two variants differ only in whether
/// `pinned` is in the SET clause, so they are spelled once and diverge in one
/// line — a copy would be two places to update the next time a column moves.
macro_rules! upsert_from_remote_sql {
    ($extra:expr) => {
        concat!(
            "INSERT INTO notes (uuid, account_id, id, title, body_html, date,
                x_mail_created_date, label, local_version, remote_version,
                sync_state, last_synced_at, last_local_modified_at,
                last_remote_modified_at, pinned, meta_msg_id, pin_dirty,
                remote_label)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?8)
             ON CONFLICT(uuid, account_id) DO UPDATE SET
                id = excluded.id,
                title = excluded.title,
                body_html = excluded.body_html,
                date = excluded.date,
                x_mail_created_date = excluded.x_mail_created_date,
                label = excluded.label,
                remote_label = excluded.label,
                remote_version = excluded.remote_version,
                sync_state = excluded.sync_state,
                last_synced_at = excluded.last_synced_at,
                last_remote_modified_at = excluded.last_remote_modified_at,
                -- The row's content is now the remote's, so any refusal of
                -- the push it held is stale: on keep-both the refused edit
                -- lives on in the conflict copy, and a block left here would
                -- keep the editor locked on a note that is in sync.
                push_blocked_reason = NULL,
                push_blocked_by_remote = 0",
            $extra
        )
    };
}

/// The pin policy for a backend. **No wildcard arm** — a fifth backend must
/// state its answer rather than inherit one.
pub fn remote_pin_policy(kind: crate::accounts::BackendKind) -> RemotePin {
    use crate::accounts::BackendKind::*;
    match kind {
        // The pin is a Jodd sidecar on these; the remote carries nothing, and
        // accepting a false from it would silently unpin the user's notes.
        // SSH carries the pin in the file's frontmatter, but it arrives
        // through `list_sidecars` like Microsoft's property, so the row
        // itself stays local-wins.
        Gmail | Microsoft | LocalFs | Ssh => RemotePin::LocalWins,
        // Apple's own pin, on a `Note_UserSpecific` record.
        ICloud => RemotePin::RemoteWins,
    }
}

impl RemotePin {
    fn upsert_sql(self) -> &'static str {
        match self {
            RemotePin::LocalWins => upsert_from_remote_sql!(""),
            RemotePin::RemoteWins => upsert_from_remote_sql!(",\n                pinned = excluded.pinned"),
        }
    }
}

impl Db {
    /// Upsert a fresh-from-Gmail note. Caller's responsibility: only call
    /// this with notes that came from a server fetch, NOT for local edits
    /// (local edits go through `apply_local_edit` so the dirty flag is set).
    /// Marks the row clean — the server state is what we just stored.
    pub fn upsert_from_remote(&self, n: &CachedNote, pin: RemotePin) -> SqlResult<()> {
        let mut conn = self.conn.lock().unwrap();
        // IMMEDIATE: this tx now reads the previous row before writing; a deferred
        // read-then-write tx cannot wait out busy_timeout on upgrade.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let prev: Option<(String, String, i64, Option<String>)> = tx.query_row(
            "SELECT title, body_html, local_version, remote_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
            params![n.uuid, n.account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        tx.execute(
            pin.upsert_sql(),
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
        tx.execute(
            "UPDATE notes SET remote_base_fp = ?3, remote_base_body = ?4 WHERE uuid = ?1 AND account_id = ?2",
            params![n.uuid, n.account_id, remote_base_fp_for(&n.account_id, &n.title, &n.body_html, &n.label), n.body_html],
        )?;
        // Tombstone restoration: if this uuid had tags wiped by a past
        // prune_clean and is now reappearing, bring those tags back. INSERT
        // OR IGNORE so a tag that ALSO survived as a live note_tags row
        // (shouldn't happen, but defensive) doesn't double-insert. The
        // DELETE empties the tombstones for this uuid either way — either
        // the tags are now live again, or they were already live.
        tx.execute(
            "INSERT OR IGNORE INTO note_tags (account_id, uuid, tag)
             SELECT account_id, uuid, tag FROM tag_tombstones
             WHERE account_id = ?1 AND uuid = ?2",
            params![n.account_id, n.uuid],
        )?;
        tx.execute(
            "DELETE FROM tag_tombstones WHERE account_id = ?1 AND uuid = ?2",
            params![n.account_id, n.uuid],
        )?;
        fts_index_conn(&tx, &n.uuid, &n.account_id, &n.title, &n.body_html)?;
        reconcile_derived_from_body_conn(&tx, &n.account_id, &n.uuid, &n.label, &n.body_html)?;
        reconcile_citations_from_body_conn(&tx, &n.account_id, &n.uuid, &n.body_html)?;
        // Spec §3.5: bytes first (a full pull re-upserts every note), text only when they differ.
        // R13: and only if the backend's own change token moved (or either side
        // has none) — a decoder change re-reads every note with new text but the
        // same `remote_version`, and that is not a change anyone made.
        if let Some((t, b, lv, rv)) = prev {
            let version_moved = rv.is_none() || n.remote_version.is_none() || rv != n.remote_version;
            let changed = version_moved
                && !(t == n.title && b == n.body_html)
                && !crate::provenance::same_content(&t, &b, &n.title, &n.body_html);
            if changed {
                record_event_conn(&tx, &n.account_id, &n.uuid, EventKind::Remote, None, Some(lv), Some(lv))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// After a successful push to Gmail, record the new remote id, the exact
    /// date/body we sent, and mark clean.
    ///
    /// Why date/body here: the pushed message becomes Gmail's current state for
    /// this UUID. Future pulls compare cached `date` against fresh remote Date
    /// headers — leaving date stale (Apple's original) made dedupe pick wrong
    /// versions and broke "Last updated" in the UI. Same for body_html: the
    /// cache-aware fan-out reuses cached body when an id is in the listing, so
    /// stale body bytes would survive every pull. Now both reflect what we just
    /// put on Gmail.
    ///
    /// Applies a completed push, but only if the row's `local_version` still
    /// matches what the caller read before pushing. If a second writer (the
    /// MCP server, or this same worker on a later tick) edited the note in
    /// between, `local_version` has moved past `expected_local_version` and
    /// this UPDATE is a no-op — the row stays `dirty` with the newer edit
    /// intact, and the next push cycle picks it up. Without this guard a
    /// stale push would stamp `sync_state = 'clean'` over unsent local
    /// changes, silently dropping them.
    ///
    /// `id` and `remote_version` are stamped from two DIFFERENT caller-supplied
    /// values — `new_remote_id` and `new_version` — because they answer two
    /// different questions (`id` addresses the remote object; `remote_version`
    /// is the change-detection token `reconcile_one` compares against the next
    /// fetch's `Note::version`, see that field's doc comment). They happen to
    /// be equal for Gmail (its `id` IS its `version`) but are NOT equal for
    /// LocalFs (`id` = file path, `version` = Date header) or, once Task 6
    /// lands, for Microsoft (`id` = Graph id, `version` =
    /// `lastModifiedDateTime`). Every caller gets both from the same
    /// `SavedNote` the push just produced — see `SavedNote::version`.
    pub fn mark_pushed(
        &self,
        uuid: &str,
        account_id: &str,
        new_remote_id: &str,
        new_version: &str,
        pushed_date: &str,
        pushed_body_html: &str,
        expected_local_version: i64,
    ) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        let now = now_ms();
        // The title and label the push carried are the row's at the version it
        // was built from — the same guard the UPDATE below applies, so a row
        // edited since yields no fingerprint here and no update there.
        let pushed: Option<(String, String)> = conn
            .query_row(
                "SELECT title, label FROM notes WHERE uuid = ?1 AND account_id = ?2 AND local_version = ?3",
                params![uuid, account_id, expected_local_version],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let fp = pushed.and_then(|(title, label)| remote_base_fp_for(account_id, &title, pushed_body_html, &label));
        conn.execute(
            "UPDATE notes
             SET id = ?1, remote_version = ?8,
                 date = ?5,
                 body_html = ?6,
                 sync_state = 'clean',
                 last_synced_at = ?2,
                 last_remote_modified_at = ?2,
                 remote_label = label,
                 remote_base_fp = ?9,
                 remote_base_body = ?6
             WHERE uuid = ?3 AND account_id = ?4 AND local_version = ?7",
            params![new_remote_id, now, uuid, account_id, pushed_date, pushed_body_html,
                    expected_local_version, new_version, fp],
        )?;
        Ok(())
    }

    /// The body the remote held at `remote_version` (migration 30). `None`
    /// covers "no row" and "not known".
    pub fn remote_base_body(&self, uuid: &str, account_id: &str) -> SqlResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<Option<String>> = conn
            .query_row(
                "SELECT remote_base_body FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(row.flatten())
    }

    /// A push landed but `mark_pushed`'s guard missed (an edit arrived
    /// mid-flight): the remote now holds `body` at `version`, and the row's
    /// newer edit was made on top of it. Records that as the row's base.
    /// Dirty rows only — a row the guard did apply to is already clean.
    pub fn adopt_pushed_base(&self, uuid: &str, account_id: &str, version: &str, body: &str) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET remote_version = ?3, remote_base_body = ?4
             WHERE uuid = ?1 AND account_id = ?2 AND sync_state = 'dirty'",
            params![uuid, account_id, version, body],
        )
    }

    /// Apply a merge of another device's append into a pending edit
    /// (`merge::merge_remote_appends`), in ONE transaction: the merged body,
    /// and the remote revision it now sits on (`fetched`: id, version, date,
    /// and its body as the new base). The row stays dirty — the merge is to
    /// be pushed — and `local_version` moves, like keep-both, so an open
    /// editor's save based on the pre-merge text is refused instead of landing
    /// over it. Compare-and-swap on `expected_local_version`: a write that
    /// raced in is not merged blindly (returns `false`, nothing changed).
    ///
    /// One transaction because half of it is a trap: a merged body whose base
    /// did not move would merge the same append a second time on the next
    /// pull.
    pub fn apply_remote_append_merge(
        &self,
        fetched: &CachedNote,
        merged_body: &str,
        expected_local_version: i64,
    ) -> SqlResult<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE notes
             SET body_html = ?3, id = ?4, remote_version = ?5, date = ?6,
                 remote_label = label,
                 remote_base_body = ?7, remote_base_fp = ?8,
                 local_version = local_version + 1,
                 last_local_modified_at = ?9, last_synced_at = ?9,
                 -- A refusal recorded against the remote's old document is
                 -- stale on the new one (gotcha #14): re-arm the push, as
                 -- upsert_from_remote does for keep-both.
                 push_blocked_reason = NULL, push_blocked_by_remote = 0
             WHERE uuid = ?1 AND account_id = ?2 AND local_version = ?10 AND sync_state = 'dirty'",
            params![
                fetched.uuid, fetched.account_id, merged_body, fetched.id, fetched.remote_version,
                fetched.date, fetched.body_html,
                remote_base_fp_for(&fetched.account_id, &fetched.title, &fetched.body_html, &fetched.label),
                now_ms(), expected_local_version,
            ],
        )?;
        if changed == 0 {
            return Ok(false);
        }
        let (title, label): (String, String) = tx.query_row(
            "SELECT title, label FROM notes WHERE uuid = ?1 AND account_id = ?2",
            params![fetched.uuid, fetched.account_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        fts_index_conn(&tx, &fetched.uuid, &fetched.account_id, &title, merged_body)?;
        reconcile_derived_from_body_conn(&tx, &fetched.account_id, &fetched.uuid, &label, merged_body)?;
        reconcile_citations_from_body_conn(&tx, &fetched.account_id, &fetched.uuid, merged_body)?;
        let lv = expected_local_version + 1;
        record_event_conn(&tx, &fetched.account_id, &fetched.uuid, EventKind::Remote, None, Some(lv), Some(lv))?;
        tx.commit()?;
        Ok(true)
    }

    /// The content fingerprint of what the remote held at `remote_version`
    /// (migration 26). `None` covers "no row" and "not known".
    pub fn remote_base_fp(&self, uuid: &str, account_id: &str) -> SqlResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<Option<String>> = conn
            .query_row(
                "SELECT remote_base_fp FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(row.flatten())
    }

    /// `uuid → remote_version` for every row of the account, deletion-pending
    /// included — the cheap side of the worker's walk catch-up, which only
    /// reconciles the notes whose version SQLite has not seen.
    pub fn remote_versions(&self, account_id: &str) -> SqlResult<HashMap<String, Option<String>>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT uuid, remote_version FROM notes WHERE account_id = ?1")?;
        let rows = stmt.query_map(params![account_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// Move a DIRTY row's `remote_version` to a version whose content is the
    /// one its pending edit was based on — `reconcile_one`'s answer to a tag
    /// that moved by itself. Content, sync state and `remote_base_fp` stay as
    /// they are: the edit is still to be pushed, and the base it applies to is
    /// unchanged. A row no longer dirty is left alone (returns 0).
    pub fn adopt_remote_version(&self, uuid: &str, account_id: &str, version: &str) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET remote_version = ?3
             WHERE uuid = ?1 AND account_id = ?2 AND sync_state = 'dirty'",
            params![uuid, account_id, version],
        )
    }

    /// The label Jodd last CONFIRMED the remote holds for this note — see
    /// migration #16's comment for why this differs from `label` and how it
    /// stays current. `None` covers both "no row" and "row exists but the
    /// column is NULL" (never yet confirmed) — callers must treat both the
    /// same way: unknown, so assume no move is needed. Reads a single column
    /// directly rather than going through the much larger `CachedNote`
    /// (whose every construction site would otherwise need updating for a
    /// value only `push_one_dirty`'s move-dispatch check reads).
    pub fn get_remote_label(&self, uuid: &str, account_id: &str) -> SqlResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<Option<String>> = conn
            .query_row(
                "SELECT remote_label FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(row.flatten())
    }

    /// Stamp `id` alone, with NO `local_version` guard — unlike `mark_pushed`.
    ///
    /// Exists for exactly one caller: `push_one_dirty_db` (sync_worker.rs),
    /// right after a successful CREATE — or any push that returned a new
    /// remote id — before its own call to the (guarded) `mark_pushed`.
    /// A remote object now genuinely exists at `remote_id` regardless of
    /// whether a concurrent local edit landed mid-push and made
    /// `mark_pushed`'s optimistic lock miss — that guard decides whether the
    /// row's CONTENT (body/date/sync_state/remote_version) is safe to mark
    /// clean, not whether Jodd remembers that a remote object exists at all.
    /// Conflating the two was the bug: on a guard miss `id` used to stay
    /// however it was before the push (empty, for a brand-new note), so the
    /// next tick's `existing_remote_id` read `None` again and
    /// `save_note_full` took the CREATE branch a second time. On the
    /// Microsoft backend that produces a second, genuinely distinct
    /// `internetMessageId` — a visible duplicate note Apple's own dedupe
    /// can't collapse (`find_ids_for_uuid` is still unimplemented,
    /// `DedupSummary` is always empty for this backend) — and the poll that
    /// later sees the orphaned first note can also mint a spurious conflict
    /// copy on top, if it lands while the row is still dirty under that
    /// uuid. Gmail has the same guard-miss shape on every UPDATE, and does
    /// NOT survive it: each push inserts a new message and trashes `n.id`, so
    /// a stale `id` sends the next push's trash-old at an already-trashed
    /// message and leaves the live one in the label for good. Pull-side
    /// dedupe hides it from the list but never trashes it — measured
    /// 2026-09-26, three such orphans in Gmail for one note. Hence the
    /// caller stamps whenever the returned id differs, not only on CREATE.
    pub fn set_remote_id(&self, uuid: &str, account_id: &str, remote_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET id = ?1, create_attempted_at = NULL WHERE uuid = ?2 AND account_id = ?3",
            params![remote_id, uuid, account_id],
        )?;
        Ok(())
    }

    /// Record, before the request goes out, that a CREATE push for this row
    /// is being sent — see migration 27. Only a row with no id yet: one that
    /// has an id is not a create.
    pub fn mark_create_attempted(&self, uuid: &str, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET create_attempted_at = ?3 WHERE uuid = ?1 AND account_id = ?2 AND id = ''",
            params![uuid, account_id, now_ms()],
        )?;
        Ok(())
    }

    /// Whether a CREATE for this row was sent without Jodd learning its id —
    /// so the remote may already hold the note. `false` for a missing row.
    pub fn create_attempted(&self, uuid: &str, account_id: &str) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let at: Option<Option<i64>> = conn
            .query_row(
                "SELECT create_attempted_at FROM notes WHERE uuid = ?1 AND account_id = ?2",
                params![uuid, account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(at.flatten().is_some())
    }

    /// A pull met the message a lost CREATE left (gotcha #39): record it as
    /// this row's remote copy so the pending edit pushes over it, instead of
    /// the pull reading it as another device's edit and forking a conflict
    /// copy. Only a dirty row still marked and still without an id — the one
    /// state in which a remote message under this uuid can only be Jodd's own.
    /// Keeps a creation date the row already has. Returns rows changed.
    pub fn adopt_landed_create(
        &self,
        uuid: &str,
        account_id: &str,
        remote_id: &str,
        version: &str,
        x_mail_created_date: Option<&str>,
    ) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes
             SET id = ?3, remote_version = ?4,
                 x_mail_created_date = COALESCE(NULLIF(x_mail_created_date, ''), ?5),
                 create_attempted_at = NULL
             WHERE uuid = ?1 AND account_id = ?2 AND id = '' AND sync_state = 'dirty'
               AND create_attempted_at IS NOT NULL",
            params![uuid, account_id, remote_id, version, x_mail_created_date],
        )
    }

    /// Give a row the creation date its note already has remotely, when it has
    /// none of its own — so the pushes that follow carry it instead of minting
    /// "now" (`compose_note`).
    pub fn keep_created_date(&self, uuid: &str, account_id: &str, x_mail_created_date: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE notes SET x_mail_created_date = ?3
             WHERE uuid = ?1 AND account_id = ?2 AND COALESCE(x_mail_created_date, '') = ''",
            params![uuid, account_id, x_mail_created_date],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod cross_process_safety_tests {
    use super::*;

    /// `test_support::note()` always inserts `sync_state = Clean`, with no
    /// setter to start a row already `dirty` at a known `local_version` —
    /// exactly the state needed to simulate "the worker already read this
    /// row and is mid-push" before a second writer touches it. Built
    /// directly rather than extending the shared builder for one test.
    fn test_note(uuid: &str, account_id: &str, title: &str, body_html: &str, label: &str) -> CachedNote {
        CachedNote {
            uuid: uuid.to_string(),
            account_id: account_id.to_string(),
            id: String::new(),
            title: title.to_string(),
            body_html: body_html.to_string(),
            date: "Thu, 4 Jun 2026 01:19:50 +0700".to_string(),
            x_mail_created_date: None,
            label: label.to_string(),
            local_version: 1,
            remote_version: None,
            sync_state: SyncState::Dirty,
            last_synced_at: None,
            last_local_modified_at: now_ms(),
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
        push_blocked_reason: None,
        push_blocked_by_remote: false,
        }
    }

    /// Reproduces the race a second writer (the MCP server, or a worker
    /// retry) makes real: the worker reads a dirty row at `local_version`
    /// N, starts pushing it, and — before the push completes — someone
    /// else edits the same row, bumping it to N+1 and still dirty. When the
    /// worker's push finishes and calls `mark_pushed` with the version it
    /// read (N), the UPDATE must be a no-op: the newer edit must survive,
    /// not get silently overwritten by `sync_state = 'clean'` and the
    /// stale pushed body.
    #[test]
    fn mark_pushed_with_stale_version_is_a_noop() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u1", "acc", "Title", "<p>v1</p>", "Notes");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        // Worker reads the note (local_version = 1) and starts pushing.
        // Meanwhile a second process appends: local_version -> 2, still dirty.
        db.apply_local_edit("u1", "acc", "Title", "<p>v1</p><p>appended</p>", "Notes", &crate::provenance::Actor::test()).unwrap();

        // Worker's push completes and calls mark_pushed with the local_version
        // it READ (unrelated to the new_version arg below, which is the
        // vertical's Note::version — Gmail-style tests use the same value as
        // the id since Gmail's id IS its version).
        db.mark_pushed("u1", "acc", "msg-1", "msg-1", "Mon, 11 Aug 2026 10:00:00 +0700", "<p>v1</p>", 1).unwrap();

        let row = db.get("u1", "acc").unwrap().unwrap();
        assert_eq!(row.sync_state, SyncState::Dirty, "stale mark_pushed must not clean the row");
        assert_eq!(row.body_html, "<p>v1</p><p>appended</p>", "stale mark_pushed must not revert the body");

        // With the CURRENT local_version it applies normally.
        db.mark_pushed("u1", "acc", "msg-2", "msg-2", "Mon, 11 Aug 2026 10:00:05 +0700", "<p>v1</p><p>appended</p>", row.local_version).unwrap();
        let row = db.get("u1", "acc").unwrap().unwrap();
        assert_eq!(row.sync_state, SyncState::Clean);
        assert_eq!(row.id, "msg-2");
    }

    /// `set_remote_id` exists precisely because `mark_pushed`'s guard above
    /// must NOT be the only way `id` gets stamped — see its doc comment for
    /// the duplicate-create bug that gap caused on the Microsoft backend.
    /// Same stale-local_version setup as `mark_pushed_with_stale_version_is_
    /// a_noop`, but this asserts the opposite: `id` moves anyway.
    #[test]
    fn set_remote_id_ignores_the_local_version_guard() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u4", "acc", "Title", "<p>v1</p>", "Notes");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        // A concurrent edit lands mid-push, bumping local_version past what
        // the in-flight push read (still 1).
        db.apply_local_edit("u4", "acc", "Title", "<p>v1</p><p>appended</p>", "Notes", &crate::provenance::Actor::test()).unwrap();

        db.set_remote_id("u4", "acc", "GRAPH-ID").unwrap();
        let row = db.get("u4", "acc").unwrap().unwrap();
        assert_eq!(row.id, "GRAPH-ID", "id must be stamped regardless of local_version");
        // Nothing else moved: content/sync_state are mark_pushed's job, not this one's.
        assert_eq!(row.sync_state, SyncState::Dirty, "set_remote_id must not touch sync_state");
        assert_eq!(row.body_html, "<p>v1</p><p>appended</p>", "set_remote_id must not touch body_html");
    }

    /// `rekey_note_uuid` changes a note's PRIMARY KEY. Every caller still
    /// holding the old one — the open editor, above all — needs a way back
    /// to the row, or its next write looks like a brand-new note. That is
    /// the duplicate-on-edit defect (gotcha #16).
    #[test]
    fn a_rekey_leaves_a_forwarding_address_from_the_old_uuid() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&test_note("local-uuid", "acc", "T", "<p>a</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();

        db.rekey_note_uuid("local-uuid", "<msg1@exchange>", "acc").unwrap();

        assert_eq!(db.resolve_note_uuid("local-uuid", "acc").unwrap(), "<msg1@exchange>");
    }

    /// Resolution is scoped per account, like every other cache read: the
    /// same uuid can legitimately exist in two mailboxes (the PK is
    /// `(uuid, account_id)`), so a forwarding address from one account must
    /// never redirect the other's edit.
    #[test]
    fn a_forwarding_address_never_crosses_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&test_note("shared-uuid", "acc-a", "T", "<p>a</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();
        db.insert_local_new(&test_note("shared-uuid", "acc-b", "T", "<p>b</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();

        db.rekey_note_uuid("shared-uuid", "<msg1@exchange>", "acc-a").unwrap();

        assert_eq!(db.resolve_note_uuid("shared-uuid", "acc-a").unwrap(), "<msg1@exchange>");
        assert_eq!(db.resolve_note_uuid("shared-uuid", "acc-b").unwrap(), "shared-uuid",
            "account B's row is untouched and must resolve to itself");
    }

    /// A live row always wins over an alias. Without this ordering a uuid
    /// that was rekeyed away and later re-created (an Apple-side note
    /// arriving under the same identity) would have its edits silently
    /// redirected onto the OTHER note.
    #[test]
    fn a_live_row_wins_over_a_stale_forwarding_address() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&test_note("u", "acc", "T", "<p>a</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();
        db.rekey_note_uuid("u", "<msg1@exchange>", "acc").unwrap();

        // Something re-creates a row under the old uuid.
        db.insert_local_new(&test_note("u", "acc", "Other", "<p>other</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();

        assert_eq!(db.resolve_note_uuid("u", "acc").unwrap(), "u",
            "the alias must be ignored while a real row exists under the uuid as asked for");
    }

    /// Collapse-on-write: A→B then B→C must leave A pointing straight at C.
    /// Resolution stays a single lookup that cannot recurse or cycle.
    #[test]
    fn repeated_rekeys_collapse_the_chain_rather_than_nesting_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&test_note("A", "acc", "T", "<p>a</p>", "Notes"), &crate::provenance::Actor::test()).unwrap();

        db.rekey_note_uuid("A", "B", "acc").unwrap();
        db.rekey_note_uuid("B", "C", "acc").unwrap();

        assert_eq!(db.resolve_note_uuid("A", "acc").unwrap(), "C");
        assert_eq!(db.resolve_note_uuid("B", "acc").unwrap(), "C");
    }

    /// An unknown uuid with no alias is returned unchanged — that is the
    /// brand-new-note path, and forwarding must not invent a target for it.
    #[test]
    fn an_unknown_uuid_resolves_to_itself() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        assert_eq!(db.resolve_note_uuid("never-seen", "acc").unwrap(), "never-seen");
    }

    /// A move is a write, so it follows forwarding addresses too. An editor
    /// (or a folder-suggestion chip) still holding the pre-rekey uuid calls
    /// `move_notes_batch` with it; without resolution the UPDATE matches no
    /// row, returns 0, the frontend reports success and SQLite is unchanged
    /// (gotcha #16).
    #[test]
    fn a_move_by_the_pre_rekey_uuid_moves_the_live_row() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.insert_local_new(&test_note("local-uuid", "acc", "T", "<p>a</p>", "Notes/Inbox"), &crate::provenance::Actor::test()).unwrap();
        db.rekey_note_uuid("local-uuid", "<msg1@exchange>", "acc").unwrap();

        let moved = db
            .move_notes_batch("acc", &["local-uuid".to_string()], "Notes/Trading", &crate::provenance::Actor::test())
            .unwrap();

        assert_eq!(moved, 1, "the old uuid must reach the live row");
        assert_eq!(db.get("<msg1@exchange>", "acc").unwrap().unwrap().label, "Notes/Trading");
    }

    /// `mark_pushed`'s two id-shaped parameters answer different questions
    /// (`id` addresses the remote object, `remote_version` is the
    /// change-detection token `remote_changed` compares — see the function's
    /// doc comment) and are bound to two DIFFERENT SQL placeholders (`?1` and
    /// `?8`). Every real call site today happens to pass equal strings for
    /// both (Gmail: `id IS its version`; the other tests above reuse
    /// "msg-1"/"msg-1" etc.), so nothing at THIS layer would fail if `?8`
    /// silently reverted to reusing `?1` — only the end-to-end LocalFs
    /// regression test in `lib.rs` (`localfs_push_reconcile_tests`) would
    /// eventually catch it, several layers away from the SQL that's actually
    /// wrong. Pin the binding here too, with values that would collide if the
    /// two columns aliased each other.
    #[test]
    fn mark_pushed_stamps_id_and_remote_version_from_distinct_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u3", "acc", "Title", "<p>v1</p>", "Notes");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        db.mark_pushed(
            "u3", "acc",
            "msg-2",  // new_remote_id -> id, binds ?1
            "ver-2",  // new_version -> remote_version, binds ?8
            "Mon, 11 Aug 2026 10:00:00 +0700",
            "<p>v1</p>",
            n.local_version,
        )
        .unwrap();

        let row = db.get("u3", "acc").unwrap().unwrap();
        assert_eq!(row.id, "msg-2", "id must come from new_remote_id (?1)");
        assert_eq!(
            row.remote_version,
            Some("ver-2".to_string()),
            "remote_version must come from new_version (?8), not be aliased to new_remote_id"
        );
    }

    /// Microsoft M2 fix 2: `mark_pushed` must stamp `remote_label` from the
    /// row's own CURRENT `label` so `push_one_dirty`'s next move-dispatch
    /// check compares against ground truth. A brand-new row has never been
    /// confirmed on the remote, so `get_remote_label` starts `None` — not
    /// `Some("Notes")`, which would let a note filed straight into a
    /// non-default label look like "already confirmed there" without ever
    /// having been pushed.
    #[test]
    fn mark_pushed_stamps_remote_label_from_the_rows_own_label() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u5", "acc", "Title", "<p>v1</p>", "Notes/Ideas");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();
        assert_eq!(db.get_remote_label("u5", "acc").unwrap(), None, "never pushed — nothing confirmed yet");

        db.mark_pushed("u5", "acc", "msg-1", "ver-1", "Mon, 11 Aug 2026 10:00:00 +0700", "<p>v1</p>", n.local_version).unwrap();
        assert_eq!(
            db.get_remote_label("u5", "acc").unwrap(),
            Some("Notes/Ideas".to_string()),
            "a successful push confirms the remote now holds the row's current label"
        );
    }

    /// A `mark_pushed` call whose optimistic lock misses (the row moved on
    /// since the caller read it — see `mark_pushed_with_stale_version_is_a_
    /// noop` above) must not stamp `remote_label` either: the UPDATE is a
    /// complete no-op on a guard miss, and `remote_label` is one more column
    /// in that same guarded UPDATE, not a separate write.
    #[test]
    fn a_guard_miss_leaves_remote_label_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u6", "acc", "Title", "<p>v1</p>", "Notes");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();
        db.mark_pushed("u6", "acc", "msg-1", "ver-1", "Mon, 11 Aug 2026 10:00:00 +0700", "<p>v1</p>", n.local_version).unwrap();
        assert_eq!(db.get_remote_label("u6", "acc").unwrap(), Some("Notes".to_string()));

        // A concurrent local move lands, bumping local_version past what a
        // second, stale push attempt would supply.
        db.apply_local_edit("u6", "acc", "Title", "<p>v1</p>", "Notes/Moved", &crate::provenance::Actor::test()).unwrap();
        db.mark_pushed("u6", "acc", "msg-2", "ver-2", "Mon, 11 Aug 2026 10:00:05 +0700", "<p>v1</p>", n.local_version).unwrap();

        assert_eq!(
            db.get_remote_label("u6", "acc").unwrap(),
            Some("Notes".to_string()),
            "a guard-missed push must not claim the remote confirmed a label it never actually moved to"
        );
    }

    /// The pull-side half of Microsoft M2 fix 2: a poll is ground truth for
    /// where the remote actually has the note filed, so `upsert_from_remote`
    /// must stamp `remote_label` too — both on the initial insert and on a
    /// later pull that reports the note under a DIFFERENT label (e.g. an
    /// Apple-side move `push_one_dirty`'s own move-dispatch never saw).
    /// A deletion refused permanently must leave every queue that hands the
    /// worker work, and every count that gates account removal.
    ///
    /// The measurement behind this: deleting a password-protected iCloud
    /// note answers HTTP 400 forever, and before 2026-08-27 this queue kept
    /// serving the same row — 491 identical requests in 3.5 hours. The
    /// content path has had gotcha #14's rule since 2026-08-17; the deletion
    /// path had none of it.
    #[test]
    fn a_permanently_blocked_deletion_leaves_the_worker_queue_and_the_pending_counts() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let acct = "icloud:a@b.com";
        let mut n = test_note("locked-1", acct, "Locked", "<p>b</p>", "Notes");
        n.sync_state = SyncState::Clean;
        db.upsert_from_remote(&n, RemotePin::LocalWins).unwrap();
        db.mark_deleted("locked-1", acct).unwrap();

        // Before the block: the worker is handed the row and the account
        // still owes the backend something.
        assert_eq!(db.list_deleted_pending().unwrap().len(), 1);
        assert!(db.has_pending_pushes(acct).unwrap());
        assert_eq!(db.count_pending_pushes(acct).unwrap().deletes, 1);

        db.mark_push_blocked("locked-1", acct, "permanent: password-protected").unwrap();

        // After: the loop stops, and Draining can finish (gotcha #2's wedge).
        assert!(
            db.list_deleted_pending().unwrap().is_empty(),
            "a blocked deletion must not be handed back — this is the 491-retry storm"
        );
        assert!(
            !db.has_pending_pushes(acct).unwrap(),
            "a deletion the worker will never retry must not keep an account Draining forever"
        );
        let counts = db.count_pending_pushes(acct).unwrap();
        assert_eq!(counts.deletes, 0, "the queue count must match what the worker will attempt");
        assert_eq!(counts.blocked, 1, "and the number must still be visible, just separately");

        // The row itself is untouched: the note IS still on the server.
        let row = db.get("locked-1", acct).unwrap().expect("the row must not be dropped");
        assert_eq!(row.sync_state, SyncState::DeletedPending);
        assert!(row.push_blocked_reason.is_some());
    }

    #[test]
    fn a_remote_pin_is_accepted_only_where_the_remote_actually_carries_one() {
        // The two halves of RemotePin, against the same cached row. Getting
        // either backwards is silent: LocalWins on iCloud means the pin never
        // arrives, RemoteWins on Gmail means a pull unpins notes the user
        // pinned by hand and nothing reports it.
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let acct = "icloud:a@b.com";
        let mut n = test_note("u1", acct, "T", "<p>b</p>", "Notes");
        n.sync_state = SyncState::Clean;
        n.pinned = false;
        db.upsert_from_remote(&n, RemotePin::LocalWins).unwrap();

        // Pin it locally, the way a user would on a backend that allows it.
        db.set_pin("u1", acct, true).unwrap();
        assert!(db.get("u1", acct).unwrap().unwrap().pinned);

        // A pull carrying pinned=false must NOT unpin under LocalWins.
        let mut unpinned = n.clone();
        unpinned.pinned = false;
        db.upsert_from_remote(&unpinned, RemotePin::LocalWins).unwrap();
        assert!(
            db.get("u1", acct).unwrap().unwrap().pinned,
            "LocalWins must not let a remote that knows nothing about pins clear one"
        );

        // Under RemoteWins the same pull is authoritative.
        db.upsert_from_remote(&unpinned, RemotePin::RemoteWins).unwrap();
        assert!(
            !db.get("u1", acct).unwrap().unwrap().pinned,
            "RemoteWins must accept the remote's answer, including false"
        );

        // And it can set one, which is the case that was broken: the row
        // already exists, so the INSERT branch never runs.
        let mut pinned = n.clone();
        pinned.pinned = true;
        db.upsert_from_remote(&pinned, RemotePin::RemoteWins).unwrap();
        assert!(
            db.get("u1", acct).unwrap().unwrap().pinned,
            "an existing row takes the ON CONFLICT path — the whole bug"
        );
    }

    #[test]
    fn from_remote_carries_the_pin_so_remote_wins_has_something_to_write() {
        // The layer that made RemoteWins look broken: the pin was zeroed on
        // the way in, so the ON CONFLICT clause faithfully wrote a false that
        // had already been destroyed. Visible as a pin that showed in a
        // freshly-fetched folder and vanished everywhere the list came from
        // the cache.
        let mut wire = crate::backend::Note {
            id: "r1".into(),
            uuid: "u1".into(),
            title: "T".into(),
            body_html: "<p>b</p>".into(),
            date: "2026-08-23T00:00:00Z".into(),
            version: "v1".into(),
            label: "Notes".into(),
            x_mail_created_date: None,
            account_id: None,
            pinned: true,
            local_version: 0,
            push_blocked_reason: None,
            push_blocked_by_remote: false,
            render_loss: None,
            attachments: Vec::new(),
        };
        assert!(
            CachedNote::from_remote("icloud:a@b.com", &wire).pinned,
            "a backend that carries a real pin must reach the upsert with it"
        );

        wire.pinned = false;
        assert!(
            !CachedNote::from_remote("gmail:a@b.com", &wire).pinned,
            "and a wire-parsed note from a sidecar backend is unpinned, as before"
        );
    }

    #[test]
    fn every_backend_states_its_pin_policy() {
        use crate::accounts::BackendKind::*;
        // Pin is a Jodd sidecar on the email backends; Apple's own on iCloud.
        assert_eq!(remote_pin_policy(Gmail), RemotePin::LocalWins);
        assert_eq!(remote_pin_policy(Microsoft), RemotePin::LocalWins);
        assert_eq!(remote_pin_policy(LocalFs), RemotePin::LocalWins);
        assert_eq!(remote_pin_policy(ICloud), RemotePin::RemoteWins);
    }

    #[test]
    fn upsert_from_remote_stamps_remote_label_from_the_incoming_label() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let mut n = test_note("u7", "acc", "Title", "<p>v1</p>", "Notes/Ideas");
        n.sync_state = SyncState::Clean;
        db.upsert_from_remote(&n, RemotePin::LocalWins).unwrap();
        assert_eq!(
            db.get_remote_label("u7", "acc").unwrap(),
            Some("Notes/Ideas".to_string()),
            "a pull is ground truth for what the remote currently holds"
        );

        let mut moved = n.clone();
        moved.label = "Notes/Elsewhere".to_string();
        db.upsert_from_remote(&moved, RemotePin::LocalWins).unwrap();
        assert_eq!(
            db.get_remote_label("u7", "acc").unwrap(),
            Some("Notes/Elsewhere".to_string()),
            "a later pull reporting a different label must update remote_label too, not just label"
        );
    }

    /// The sibling race `apply_local_edit` itself is exposed to: two local
    /// writers (the App's own editor, `jodd-mcp`, Extract's re-ingest, or
    /// auto-link's appends) can both read the same row, then both write.
    /// Plain `apply_local_edit` has no guard at all — whichever commits
    /// second silently discards the first. `apply_local_edit_versioned`
    /// must refuse (no-op) when the row moved since the caller's read,
    /// exactly like `mark_pushed` already does.
    #[test]
    fn apply_local_edit_versioned_refuses_stale_write() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n = test_note("u2", "acc", "Title", "<p>base</p>", "Notes");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        // Writer A reads the row at local_version = 1.
        let read_by_a = db.get("u2", "acc").unwrap().unwrap();
        assert_eq!(read_by_a.local_version, 1);

        // Writer B (a second process) commits first, bumping local_version to 2.
        db.apply_local_edit("u2", "acc", "Title", "<p>base</p><p>B's edit</p>", "Notes", &crate::provenance::Actor::test()).unwrap();

        // Writer A's write now lands with the STALE version it read (1) — must
        // be refused, not silently applied over B's edit.
        let applied = db
            .apply_local_edit_versioned("u2", "acc", "Title", "<p>base</p><p>A's edit</p>", "Notes", read_by_a.local_version, &crate::provenance::Actor::test())
            .unwrap();
        assert!(!applied, "a write against a stale local_version must be refused");

        let row = db.get("u2", "acc").unwrap().unwrap();
        assert_eq!(row.body_html, "<p>base</p><p>B's edit</p>", "B's edit must survive untouched");

        // With the CURRENT version, A's (recomputed) write applies normally.
        let applied2 = db
            .apply_local_edit_versioned("u2", "acc", "Title", "<p>base</p><p>B's edit</p><p>A's edit</p>", "Notes", row.local_version, &crate::provenance::Actor::test())
            .unwrap();
        assert!(applied2, "a write against the current local_version must succeed");
        assert_eq!(db.get("u2", "acc").unwrap().unwrap().body_html, "<p>base</p><p>B's edit</p><p>A's edit</p>");
    }
}

#[cfg(test)]
mod remote_event_tests {
    use super::*;
    use crate::provenance::{events_for_conn, Actor, TEXT_COMPARISONS};
    use crate::test_support::temp_db;

    fn n(body: &str) -> CachedNote { crate::test_support::note("acct", "U").title("T").body(body).build() }
    fn remote_count(db: &Db) -> usize {
        let c = db.conn.lock().unwrap();
        events_for_conn(&c, "acct", &["U".into()]).unwrap().get("U").map_or(0, |v| v.iter().filter(|e| e.kind == "remote").count())
    }

    #[test]
    fn first_insert_unchanged_and_markup_only_record_nothing_text_change_records_one() {
        let db = temp_db();
        db.upsert_from_remote(&n("<div>a</div>"), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 0, "first sight of a note is not a change");
        let before = TEXT_COMPARISONS.with(|c| c.get());
        db.upsert_from_remote(&n("<div>a</div>"), RemotePin::LocalWins).unwrap();
        assert_eq!(TEXT_COMPARISONS.with(|c| c.get()), before, "byte-identical must take the fast path");
        db.upsert_from_remote(&n("<p>a</p>"), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 0, "markup-only difference is an echo, not a change");
        db.upsert_from_remote(&n("<div>b</div>"), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 1);
    }

    // I3 / R13: a decoder change re-reads every note with new text but the same
    // backend version; only a new version (or an unknown one) is a remote change.
    #[test]
    fn a_text_change_with_the_same_remote_version_is_not_a_remote_event() {
        let db = temp_db();
        let with = |body: &str, rv: Option<&str>| { let mut x = n(body); x.remote_version = rv.map(Into::into); x };
        db.upsert_from_remote(&with("<div>a</div>", Some("v1")), RemotePin::LocalWins).unwrap();
        db.upsert_from_remote(&with("<div>a, decoded by a newer build</div>", Some("v1")), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 0, "same remote_version: the backend did not change the note");
        db.upsert_from_remote(&with("<div>edited on the iPhone</div>", Some("v2")), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 1);
        db.upsert_from_remote(&with("<div>no version known</div>", None), RemotePin::LocalWins).unwrap();
        assert_eq!(remote_count(&db), 2, "a NULL version on either side cannot prove sameness");
    }

    #[test]
    fn a_remote_change_after_a_human_write_reads_unreviewed() {
        let db = temp_db();
        db.insert_local_new(&n("<div>a</div>"), &Actor::Human).unwrap();
        db.upsert_from_remote(&n("<div>changed on the iPhone</div>"), RemotePin::LocalWins).unwrap();
        let c = db.conn.lock().unwrap();
        let ev = events_for_conn(&c, "acct", &["U".into()]).unwrap().remove("U").unwrap();
        assert_eq!(crate::provenance::derive(&ev, 0).tier, crate::provenance::Tier::Unreviewed);
    }
}
