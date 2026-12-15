//! Body-derived reconcilers (edges, citations, tags, props/tasks) and body rewriters.
//! Split out of `db.rs`.

use super::*;

/// Reconcile a note's outgoing `mentions` edges to exactly the [[wikilinks]] in
/// its body (full replace). Each link is stored as a slug-id (unambiguous) or a
/// plain title (manual link); both resolve at query time. Caller-held conn.
/// `tags` is `tags_for_account(account_id, body_html)`, derived once by the
/// caller and shared with `note_tags` (see
/// `reconcile_derived_from_body_conn`).
pub(super) fn reconcile_edges_from_body_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    label: &str,
    body_html: &str,
    tags: &[String],
) -> SqlResult<()> {
    // Full-replace this note's derived edges across all three rels.
    conn.execute(
        "DELETE FROM edges WHERE account_id = ?1 AND src_uuid = ?2
           AND rel IN ('mentions', 'child_of', 'tagged')",
        params![account_id, uuid],
    )?;
    // mentions — [[wikilinks]] in the body (note → note).
    for link in extract_wikilinks(&link_text(body_html)) {
        let (dst_id, dst_title) = parse_link_key(&link);
        if dst_id.is_empty() && dst_title.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO edges (account_id, src_uuid, dst_id, dst_title, rel)
             VALUES (?1, ?2, ?3, ?4, 'mentions')",
            params![account_id, uuid, dst_id, dst_title],
        )?;
    }
    // child_of — note → its folder (dst_title = label path).
    let folder = label.trim();
    if !folder.is_empty() {
        conn.execute(
            "INSERT OR IGNORE INTO edges (account_id, src_uuid, dst_id, dst_title, rel)
             VALUES (?1, ?2, '', ?3, 'child_of')",
            params![account_id, uuid, folder],
        )?;
    }
    // tagged — note → each tag the body carries (dst_title = tag).
    for tag in tags {
        conn.execute(
            "INSERT OR IGNORE INTO edges (account_id, src_uuid, dst_id, dst_title, rel)
             VALUES (?1, ?2, '', ?3, 'tagged')",
            params![account_id, uuid, tag],
        )?;
    }
    Ok(())
}

/// Reconcile a note's `cites` edges to exactly the URLs found in its body
/// (full replace, mirroring `reconcile_tags_from_body_conn`). Runs on every
/// write so any URL typed or pasted anywhere becomes a citation, not just
/// ones arriving through Extract. Caller-held connection.
pub(super) fn reconcile_citations_from_body_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    body_html: &str,
) -> SqlResult<()> {
    conn.execute(
        "DELETE FROM edges WHERE account_id = ?1 AND src_uuid = ?2 AND rel = 'cites'",
        params![account_id, uuid],
    )?;
    for url in extract_urls(&link_text(body_html)) {
        conn.execute(
            "INSERT OR IGNORE INTO edges (account_id, src_uuid, dst_id, dst_title, rel)
             VALUES (?1, ?2, ?3, '', 'cites')",
            params![account_id, uuid, url],
        )?;
    }
    Ok(())
}

/// Rename (`new = Some`) or un-tag (`new = None`, the `#` goes and the word
/// stays) an inline hashtag inside a note's body HTML, touching only TEXT content — never inside `<tags>` or
/// attributes (so `#fff` in a style or `#section` in an href is left alone).
/// Word-boundary + case-insensitive match so `#work` doesn't also hit
/// `#working` or `#Work`. Returns the rewritten HTML (== input if not present).
pub(super) fn rewrite_hashtag_in_body(body_html: &str, old: &str, new: Option<&str>) -> String {
    let chars: Vec<char> = body_html.chars().collect();
    let old_lower = old.to_lowercase();
    let mut out = String::with_capacity(body_html.len());
    let mut in_tag = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            in_tag = true;
        } else if c == '>' {
            in_tag = false;
        } else if !in_tag
            && c == '#'
            && (i == 0 || !is_tag_word_char(chars[i - 1]))
        {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && is_tag_word_char(chars[j]) {
                j += 1;
            }
            let word: String = chars[start..j].iter().collect();
            if word.to_lowercase() == old_lower {
                match new {
                    Some(t) => {
                        out.push('#');
                        out.push_str(t);
                    }
                    // None → drop only the '#': the word stays in the
                    // sentence, as Apple's own Delete Tag keeps its text.
                    None => out.push_str(&word),
                }
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Rewrite every slug-form wikilink that targets `uuid8` to use `new_slug`.
/// A slug link is `[[<title-slug>-<uuid8>]]` (or titleless `[[<uuid8>]]`), where
/// uuid8 is the 8 hex chars immediately before `]]` (after the final `-`).
/// Only links whose trailing 8-hex token equals `uuid8` (case-insensitive) are
/// rewritten — links to other notes and plain `[[Title]]` (no `-uuid8` suffix)
/// are left untouched. Returns the body (== input if nothing matched).
pub(super) fn rewrite_wikilink_slug_in_body(body_html: &str, uuid8: &str, new_slug: &str) -> String {
    let want = uuid8.to_lowercase();
    let bytes = body_html.as_bytes();
    let mut out = String::with_capacity(body_html.len());
    let mut i = 0;
    while i < body_html.len() {
        // Look for the start of a wikilink `[[`.
        if bytes[i] == b'[' && i + 1 < body_html.len() && bytes[i + 1] == b'[' {
            // Find the closing `]]`.
            if let Some(rel_end) = body_html[i + 2..].find("]]") {
                let inner = &body_html[i + 2..i + 2 + rel_end];
                // Trailing token after the last '-' (or the whole inner if none):
                // that's the uuid8 for a slug link.
                let tail = inner.rsplit('-').next().unwrap_or(inner);
                if tail.len() == 8
                    && tail.bytes().all(|b| b.is_ascii_hexdigit())
                    && tail.eq_ignore_ascii_case(&want)
                {
                    out.push_str("[[");
                    out.push_str(new_slug);
                    out.push_str("]]");
                    i = i + 2 + rel_end + 2; // past the closing ]]
                    continue;
                }
            }
        }
        // Default: copy this char (advance by full UTF-8 width).
        let ch_len = body_html[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&body_html[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// A note's `local_version` as it stands now, read inside the caller's
/// transaction BEFORE its write: the pre-write version provenance needs to
/// pin an unrecorded gap (spec §3.6 rule 2b, ruling R11). `None` = no row.
pub(super) fn local_version_conn(conn: &rusqlite::Connection, uuid: &str, account_id: &str) -> SqlResult<Option<i64>> {
    conn.query_row(
        "SELECT local_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
        params![uuid, account_id],
        |r| r.get(0),
    )
    .optional()
}

/// After a note's title (hence slug) changes, rewrite slug-form `[[*-uuid8]]`
/// links to it in every carrying note's body so the displayed link text stays
/// fresh. Carriers are found via the edges index (rel='mentions', dst_id=uuid8 —
/// uses `idx_edges_dst_id`), so no full scan. Each rewritten carrier: body
/// updated, local_version bumped, clean→dirty (so the worker re-syncs it),
/// tags/edges/fts re-derived. Self-links (carrier == target) are included —
/// their text should update too. Caller-held connection (non-reentrant Mutex):
/// called from within `apply_local_edit_inner`, which already holds the lock and
/// its transaction (a `Transaction` derefs to `&Connection`), so the rewrite, its
/// provenance events (`actor` is the RENAMER — the carriers were rewritten by
/// the rename, not by a human edit) and the rename itself commit or roll back
/// together; no nested transaction. Returns the number of carriers rewritten.
pub(super) fn rewrite_links_to_renamed_note_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    target_uuid: &str,
    new_slug: &str,
    actor: &Actor,
) -> SqlResult<usize> {
    // The note's own short id, then that of every uuid it was rekeyed from:
    // a link written before its create push carries the placeholder's id
    // (`alias_short_id_matches`), and the rename moves it to the new slug.
    let mut ids = vec![uuid_short(target_uuid)];
    {
        let mut s = conn.prepare("SELECT old_uuid FROM note_uuid_aliases WHERE account_id = ?1 AND new_uuid = ?2")?;
        for old in s.query_map(params![account_id, target_uuid], |r| r.get::<_, String>(0))? {
            let id = uuid_short(&old?);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    for id in &ids {
        let mut s = conn.prepare(
            "SELECT DISTINCT n.uuid, n.title, n.label, n.body_html FROM notes n
             JOIN edges e ON e.account_id = n.account_id AND e.src_uuid = n.uuid
             WHERE n.account_id = ?1 AND e.rel = 'mentions' AND e.dst_id = ?2
               AND n.sync_state != 'deleted_pending'",
        )?;
        let it = s.query_map(params![account_id, id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        for row in it.filter_map(|x| x.ok()) {
            if !rows.iter().any(|(u, ..)| u == &row.0) {
                rows.push(row);
            }
        }
    }
    let mut count = 0usize;
    for (uuid, title, label, body_html) in &rows {
        let new_body = ids
            .iter()
            .fold(body_html.clone(), |body, id| rewrite_wikilink_slug_in_body(&body, id, new_slug));
        if &new_body == body_html {
            continue;
        }
        let prior_lv = local_version_conn(conn, uuid, account_id)?;
        conn.execute(
            "UPDATE notes SET body_html = ?1,
                 local_version = local_version + 1,
                 sync_state = CASE sync_state WHEN 'clean' THEN 'dirty' ELSE sync_state END,
                 last_local_modified_at = ?2
             WHERE uuid = ?3 AND account_id = ?4",
            params![new_body, now_ms(), uuid, account_id],
        )?;
        reconcile_derived_from_body_conn(conn, account_id, uuid, label, &new_body)?;
        reconcile_citations_from_body_conn(conn, account_id, uuid, &new_body)?;
        fts_index_conn(conn, uuid, account_id, title, &new_body)?;
        let lv: i64 = conn.query_row(
            "SELECT local_version FROM notes WHERE uuid = ?1 AND account_id = ?2",
            params![uuid, account_id],
            |r| r.get(0),
        )?;
        record_event_conn(conn, account_id, uuid, EventKind::Edit, Some(actor), Some(lv), prior_lv)?;
        count += 1;
    }
    Ok(count)
}

/// Reconcile a note's note_tags rows to EXACTLY its body-derived hashtags
/// (full replace). The body is the single source of truth for tags now, so this
/// runs on every note write — an Apple-added or in-editor #hashtag becomes a
/// tag, and removing the #hashtag removes the tag. Caller-held connection
/// (non-reentrant Mutex). NOTE: the one-time `migrate_tags_to_body` pass must
/// have run first so legacy sidecar-only tags are present in the body before
/// this can prune them.
///
/// `tags` is the body's derivation (`tags_for_account`), passed in so one write
/// parses the body once; rows are inserted in that order, which is what
/// `Db::note_tags_in_body_order` reads back. Writers call
/// `reconcile_derived_from_body_conn`, not this.
fn reconcile_tags_from_body_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    tags: &[String],
) -> SqlResult<()> {
    conn.execute(
        "DELETE FROM note_tags WHERE account_id = ?1 AND uuid = ?2",
        params![account_id, uuid],
    )?;
    for tag in tags {
        conn.execute(
            "INSERT OR IGNORE INTO note_tags (account_id, uuid, tag) VALUES (?1, ?2, ?3)",
            params![account_id, uuid, tag],
        )?;
    }
    Ok(())
}

/// Reconcile everything derived from a note's body: its `note_tags` rows and
/// derived edges (`mentions`, `child_of`, `tagged`), its properties
/// (`note_props`) and its checklist rows (`task_items`). The tag list is
/// derived ONCE — on iCloud that is a full `parse_editor_html` (gotcha #38),
/// so the two tag writers share it rather than each parsing the body.
/// Every note write calls this; it reads the body and never rewrites it.
pub(super) fn reconcile_derived_from_body_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    label: &str,
    body_html: &str,
) -> SqlResult<()> {
    reconcile_tags_and_edges_conn(conn, account_id, uuid, label, body_html)?;
    reconcile_props_and_tasks_conn(conn, account_id, uuid, body_html)
}

/// The tag and edge half of [`reconcile_derived_from_body_conn`], on its own
/// for migration 25, which runs before migration 39 creates `note_props`.
fn reconcile_tags_and_edges_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    label: &str,
    body_html: &str,
) -> SqlResult<()> {
    let tags = tags_for_account(account_id, body_html);
    reconcile_tags_from_body_conn(conn, account_id, uuid, &tags)?;
    reconcile_edges_from_body_conn(conn, account_id, uuid, label, body_html, &tags)
}

/// How many leading lines of a backend's CACHED body are the title.
///
/// Zero on every backend, measured by `property_block_starts_after_title_per_backend`
/// against each decoder: the cache holds editor-view bodies (gotcha #27,
/// `SavedNote.body_html`) — Gmail and LocalFs cut the title with
/// `mime822::strip_leading_title`, Microsoft with `strip_leading_title_ms`,
/// iCloud with `icloud::doc::strip_leading_title` (gotcha #21: the title is
/// the text's first line, and the pull cuts it by position), Ssh with
/// `file::split_title` (`.md`) or keeps it in front matter (`.html`).
///
/// No wildcard arm: a sixth backend must decide (the gotcha #18 rule).
fn title_lines_in_cached_body(kind: crate::accounts::BackendKind) -> usize {
    use crate::accounts::BackendKind::*;
    match kind {
        Gmail | LocalFs | Microsoft | ICloud | Ssh => 0,
    }
}

/// The text lines of a cached body that come after the note's title — the
/// lines a property block is read from (spec §5.1). A legacy bare account id
/// predates every backend but Gmail.
fn body_lines_after_title(account_id: &str, body_html: &str) -> Vec<String> {
    let kind = crate::accounts::backend_kind_of(account_id).unwrap_or(crate::accounts::BackendKind::Gmail);
    let mut lines = crate::agent_memory::text::html_to_lines(body_html);
    lines.drain(..title_lines_in_cached_body(kind).min(lines.len()));
    lines
}

/// The property block `body_html` holds, read the way the derivation choke
/// point reads it — so an editor preview and the saved view agree.
pub(crate) fn props_from_body(account_id: &str, body_html: &str) -> Vec<crate::props::Prop> {
    let lines = body_lines_after_title(account_id, body_html);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    crate::props::parse_property_block(&lines)
}

/// Replace a note's `note_props` and `task_items` rows with what its body
/// holds now (delete, then insert). Read-only on the body.
fn reconcile_props_and_tasks_conn(
    conn: &rusqlite::Connection,
    account_id: &str,
    uuid: &str,
    body_html: &str,
) -> SqlResult<()> {
    conn.execute(
        "DELETE FROM note_props WHERE account_id = ?1 AND uuid = ?2",
        params![account_id, uuid],
    )?;
    let lines = body_lines_after_title(account_id, body_html);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let props = crate::props::parse_property_block(&lines);
    if !props.is_empty() {
        let mut insert = conn.prepare_cached(
            "INSERT INTO note_props (account_id, uuid, pos, key, key_display, value, value_date)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for p in &props {
            insert.execute(params![
                account_id,
                uuid,
                p.pos as i64,
                p.key,
                p.key_display,
                p.value,
                p.value_date.map(|d| d.to_string()),
            ])?;
        }
    }

    conn.execute(
        "DELETE FROM task_items WHERE account_id = ?1 AND uuid = ?2",
        params![account_id, uuid],
    )?;
    // Every task row is an `<input type="checkbox">`; a body without the word
    // skips the second HTML parse (this runs under the one DB lock).
    if !contains_ignore_ascii_case(body_html, "checkbox") {
        return Ok(());
    }
    let mut insert = conn.prepare_cached(
        "INSERT INTO task_items (account_id, uuid, idx, text, done, due, depth)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for t in crate::tasks::parse_tasks(body_html) {
        insert.execute(params![
            account_id,
            uuid,
            t.index as i64,
            t.text,
            t.checked as i64,
            t.due.map(|d| d.to_string()),
            t.level as i64,
        ])?;
    }
    Ok(())
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Migration 39 (spec §5.2, §6.3, §9): create `note_props` and `task_items`,
/// then fill them from every cached note through the same helper the write
/// paths use. Derived rows only — bodies, versions and sync state are
/// untouched, so nothing is pushed.
pub(super) fn migrate_props_and_tasks(conn: &rusqlite::Connection) -> SqlResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS note_props (
             account_id TEXT NOT NULL,
             uuid TEXT NOT NULL,
             pos INTEGER NOT NULL,
             key TEXT NOT NULL,
             key_display TEXT NOT NULL,
             value TEXT NOT NULL,
             value_date TEXT,
             PRIMARY KEY (account_id, uuid, pos)
         );
         CREATE INDEX IF NOT EXISTS idx_note_props_key_value ON note_props (account_id, key, value);
         CREATE INDEX IF NOT EXISTS idx_note_props_key_date ON note_props (account_id, key, value_date);
         CREATE TABLE IF NOT EXISTS task_items (
             account_id TEXT NOT NULL,
             uuid TEXT NOT NULL,
             idx INTEGER NOT NULL,
             text TEXT NOT NULL,
             done INTEGER NOT NULL,
             due TEXT,
             depth INTEGER NOT NULL,
             PRIMARY KEY (account_id, uuid, idx)
         );
         CREATE INDEX IF NOT EXISTS idx_task_items_done_due ON task_items (account_id, done, due);",
    )?;
    let rows: Vec<(String, String, String)> = {
        let mut stmt = conn.prepare("SELECT account_id, uuid, body_html FROM notes")?;
        let it = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        it.collect::<SqlResult<Vec<_>>>()?
    };
    let tx = conn.unchecked_transaction()?;
    for (account_id, uuid, body_html) in &rows {
        reconcile_props_and_tasks_conn(&tx, account_id, uuid, body_html)?;
    }
    tx.commit()
}

/// Migration 25: re-derive `note_tags` and the derived edges of every note on
/// an `InlineObjects` account from its body. Derived rows only — the body,
/// versions and sync state are untouched, so nothing is pushed.
pub(super) fn migrate_rederive_inline_object_tags(conn: &rusqlite::Connection) -> SqlResult<()> {
    let rows: Vec<(String, String, String, String)> = {
        let mut stmt = conn.prepare("SELECT account_id, uuid, label, body_html FROM notes")?;
        let it = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        it.collect::<SqlResult<Vec<_>>>()?
    };
    let tx = conn.unchecked_transaction()?;
    for (account_id, uuid, label, body_html) in &rows {
        if tag_model_for_account(account_id) != crate::backend::TagModel::InlineObjects {
            continue;
        }
        reconcile_tags_and_edges_conn(&tx, account_id, uuid, label, body_html)?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests_slug_rewrite {
    use super::*;
    use tempfile::tempdir;

    fn temp_db() -> Db {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir); // keep the temp path alive for the test
        Db::open_unencrypted(&path).expect("open temp db")
    }

    /// Build a minimal clean local note (sync metadata zeroed, no pin/tags).
    fn mk_note(account_id: &str, uuid: &str, title: &str, body_html: &str) -> CachedNote {
        CachedNote {
            uuid: uuid.to_string(),
            account_id: account_id.to_string(),
            id: String::new(),
            title: title.to_string(),
            body_html: body_html.to_string(),
            date: "Thu, 4 Jun 2026 01:19:50 +0700".to_string(),
            x_mail_created_date: None,
            label: "Notes".to_string(),
            local_version: 0,
            remote_version: None,
            sync_state: SyncState::Clean,
            last_synced_at: None,
            last_local_modified_at: 0,
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
        push_blocked_reason: None,
        push_blocked_by_remote: false,
        }
    }

    /// Renaming note B (via apply_local_edit) rewrites the DISPLAYED slug text of
    /// the `[[*-uuid8B]]` link in carrier note A, flips A clean→dirty, and leaves
    /// B's own row otherwise as the edit made it. The link still resolves to B
    /// (edge dst_id == uuid8B unchanged).
    #[test]
    fn rename_rewrites_inbound_slug_link_text() {
        let db = temp_db();
        let acct = "test@example.com";
        let b_uuid = "AAAAAAAA-1111-2222-3333-444444444444"; // uuid8 = "aaaaaaaa"
        let uuid8 = uuid_short(b_uuid);
        assert_eq!(uuid8, "aaaaaaaa");

        // B exists with its original title.
        db.insert_local_new(&mk_note(acct, b_uuid, "Old Title B", "<div>body of B</div>"), &crate::provenance::Actor::test())
            .unwrap();
        // A links to B by the slug-form wikilink (so edges has A -> dst_id=uuid8).
        let a_uuid = "BBBBBBBB-9999-8888-7777-666666666666";
        db.insert_local_new(&mk_note(
            acct,
            a_uuid,
            "Note A",
            "<div>see [[old-title-b-aaaaaaaa]] here</div>",
        ), &crate::provenance::Actor::test())
        .unwrap();

        // Sanity: the edge resolves to B's uuid8 before the rename.
        let dst_before: String = {
            let conn = db.conn.lock().unwrap();
            conn.query_row(
                "SELECT dst_id FROM edges WHERE account_id=?1 AND src_uuid=?2 AND rel='mentions'",
                params![acct, a_uuid],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(dst_before, "aaaaaaaa");

        // Rename B: new title -> new slug. This is the trigger.
        db.apply_local_edit(b_uuid, acct, "New Title B", "<div>body of B</div>", "Notes", &crate::provenance::Actor::test())
            .unwrap();

        // A's body now shows the fresh slug; B's uuid8 (hence resolution) is unchanged.
        let (a_body, a_state): (String, String) = {
            let conn = db.conn.lock().unwrap();
            conn.query_row(
                "SELECT body_html, sync_state FROM notes WHERE account_id=?1 AND uuid=?2",
                params![acct, a_uuid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert!(
            a_body.contains("[[new-title-b-aaaaaaaa]]"),
            "A's link text should be rewritten to the new slug, got: {a_body}"
        );
        assert!(
            !a_body.contains("old-title-b"),
            "stale slug text must be gone, got: {a_body}"
        );
        assert_eq!(a_state, "dirty", "carrier A must be marked dirty for re-sync");

        // Edge still resolves to B by uuid8 (navigation never broke).
        let dst_after: String = {
            let conn = db.conn.lock().unwrap();
            conn.query_row(
                "SELECT dst_id FROM edges WHERE account_id=?1 AND src_uuid=?2 AND rel='mentions'",
                params![acct, a_uuid],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(dst_after, "aaaaaaaa", "link still resolves to B");
    }

    /// A title edit that does NOT change the slug (e.g. trailing whitespace) must
    /// NOT touch carriers — no spurious clean->dirty churn.
    #[test]
    fn no_slug_change_leaves_carriers_clean() {
        let db = temp_db();
        let acct = "test@example.com";
        let b_uuid = "CCCCCCCC-1111-2222-3333-444444444444"; // uuid8 = "cccccccc"
        db.insert_local_new(&mk_note(acct, b_uuid, "Title B", "<div>b</div>"), &crate::provenance::Actor::test()).unwrap();
        let a_uuid = "DDDDDDDD-9999-8888-7777-666666666666";
        db.insert_local_new(&mk_note(
            acct,
            a_uuid,
            "Note A",
            "<div>[[title-b-cccccccc]]</div>",
        ), &crate::provenance::Actor::test())
        .unwrap();

        // Re-save B with a title whose slug is identical ("Title B " slugifies the same).
        db.apply_local_edit(b_uuid, acct, "Title B ", "<div>b</div>", "Notes", &crate::provenance::Actor::test()).unwrap();

        let a_state: String = {
            let conn = db.conn.lock().unwrap();
            conn.query_row(
                "SELECT sync_state FROM notes WHERE account_id=?1 AND uuid=?2",
                params![acct, a_uuid],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(a_state, "clean", "carrier must stay clean when slug is unchanged");
    }
}
