//! FTS5 search indexing, folder-text triggers, and rowid-map repair.
//! Split out of `db.rs`.

use super::*;

/// Index (or re-index) one note in the FTS table using a caller-held connection
/// (avoids re-locking the Mutex, which is non-reentrant). Body is HTML-stripped
/// first. FTS5 has no UPSERT → delete-then-insert, both by rowid through
/// `notes_fts_rowid` (migration 38): finding the row by `uuid` reads the
/// whole index, and this runs on every save.
///
/// `folder` is read from the note's own row rather than passed in, so no
/// caller can hand it a stale label. If the `notes` row is written after this
/// call instead, the `notes_fts_folder_ai` trigger fills it in — either order
/// ends correct.
pub(super) fn fts_index_conn(
    conn: &rusqlite::Connection,
    uuid: &str,
    account_id: &str,
    title: &str,
    body_html: &str,
) -> SqlResult<()> {
    let body = strip_html_to_text(body_html);
    fts_delete_conn(conn, uuid, account_id)?;
    conn.execute(
        &format!(
            "INSERT INTO notes_fts (uuid, account_id, title, body, folder)
             VALUES (?1, ?2, ?3, ?4, COALESCE(
                 (SELECT {} FROM notes WHERE uuid = ?1 AND account_id = ?2), ''))",
            folder_text_sql("label")
        ),
        params![uuid, account_id, title, body],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO notes_fts_rowid (account_id, uuid, fts_rowid) VALUES (?1, ?2, ?3)",
        params![account_id, uuid, conn.last_insert_rowid()],
    )?;
    Ok(())
}

/// `fts_index_conn` without the `folder` column, for migration 19 only: it
/// runs against the migration-10 shape of `notes_fts`. Never call it anywhere
/// else — a row it writes has no folder text until migration 24's rebuild.
pub(super) fn fts_index_title_body_conn(
    conn: &rusqlite::Connection,
    uuid: &str,
    account_id: &str,
    title: &str,
    body_html: &str,
) -> SqlResult<()> {
    let body = strip_html_to_text(body_html);
    conn.execute(
        "DELETE FROM notes_fts WHERE uuid = ?1 AND account_id = ?2",
        params![uuid, account_id],
    )?;
    conn.execute(
        "INSERT INTO notes_fts (uuid, account_id, title, body) VALUES (?1, ?2, ?3, ?4)",
        params![uuid, account_id, title, body],
    )?;
    Ok(())
}

/// An FTS5 phrase for `q`: quoted (a trigram phrase is a substring match),
/// with embedded double quotes doubled.
pub(crate) fn fts_phrase(q: &str) -> String {
    format!("\"{}\"", q.replace('"', "\"\""))
}

/// The text `notes_fts.folder` holds for a note: its folder path minus the
/// first segment, so `Notes/Work/Clients` indexes `Work/Clients` and a
/// root-level note indexes `''`. Every backend roots at one segment —
/// `Notes`, or Gmail's configured `notes_label` (gotcha #9) — and indexing it
/// would make `notes` match the whole vault, so it is stripped structurally,
/// never by comparing against a name.
///
/// The ONE definition of that rule: the two triggers, `fts_index_conn` and
/// the short-query LIKE fallback in `search_notes` are all built from it.
pub(super) fn folder_text_sql(col: &str) -> String {
    format!("CASE WHEN instr({col}, '/') > 0 THEN substr({col}, instr({col}, '/') + 1) ELSE '' END")
}

/// Migration 24: recreate `notes_fts` with a `folder` column and install the
/// triggers that keep it fresh.
///
/// Triggers rather than re-indexing from Rust (the body/title rule): `label`
/// changes on many paths that never touch the FTS row — a move, a subtree
/// rename, a remote relocation — and a path that forgot would leave the old
/// folder searchable with nothing to notice it. Folder text needs no HTML
/// stripping, so SQL can derive it, which is what kept FTS out of triggers.
///
/// `WHEN OLD.label IS NOT NEW.label` is load-bearing: the pull upsert SETs
/// `label` on every row every pull, and `UPDATE OF` fires on any SET of the
/// column, changed or not — each firing is a scan of `notes_fts`, whose
/// `uuid`/`account_id` are UNINDEXED.
pub(super) fn migrate_fts_folder_column(conn: &rusqlite::Connection) -> SqlResult<()> {
    let set_folder = format!(
        "UPDATE notes_fts SET folder = {}
         WHERE uuid = NEW.uuid AND account_id = NEW.account_id;",
        folder_text_sql("NEW.label")
    );
    conn.execute_batch(&format!(
        "DROP TABLE notes_fts;
         CREATE VIRTUAL TABLE notes_fts USING fts5(
             uuid UNINDEXED,
             account_id UNINDEXED,
             title,
             body,
             folder,
             tokenize = 'trigram'
         );
         CREATE TRIGGER notes_fts_folder_ai AFTER INSERT ON notes
         BEGIN {set_folder} END;
         CREATE TRIGGER notes_fts_folder_au AFTER UPDATE OF label ON notes
         WHEN OLD.label IS NOT NEW.label
         BEGIN {set_folder} END;"
    ))
}

/// One note's search row, found by rowid. `notes_fts`'s `uuid` and
/// `account_id` are UNINDEXED, so `WHERE uuid = ?` reads the whole index:
/// 50–110 ms on a 67 MB encrypted index against 0.7 ms by rowid (debug
/// build, 2026-11-18), held under the one lock the UI waits on. Pinned by
/// `db::query_plans`.
pub(crate) const FTS_DELETE_SQL: &str = "DELETE FROM notes_fts WHERE rowid =
    (SELECT fts_rowid FROM notes_fts_rowid WHERE account_id = ?2 AND uuid = ?1)";

pub(super) fn fts_delete_conn(conn: &rusqlite::Connection, uuid: &str, account_id: &str) -> SqlResult<()> {
    conn.execute(FTS_DELETE_SQL, params![uuid, account_id])?;
    conn.execute(
        "DELETE FROM notes_fts_rowid WHERE account_id = ?2 AND uuid = ?1",
        params![uuid, account_id],
    )?;
    Ok(())
}

/// The statement the folder triggers run: set one note's folder text, its
/// search row found by rowid. The arguments are SQL expressions (`NEW.uuid`
/// in a trigger, `?2` in `db::query_plans`).
pub(crate) fn fts_set_folder_sql(account_id: &str, uuid: &str, label: &str) -> String {
    format!(
        "UPDATE notes_fts SET folder = {}
         WHERE rowid = (SELECT fts_rowid FROM notes_fts_rowid
                        WHERE account_id = {account_id} AND uuid = {uuid})",
        folder_text_sql(label)
    )
}

impl Db {
    /// `notes_fts_rowid` must name exactly the index's rows (migration 38).
    /// A binary from before it — most likely an installed jodd-mcp not yet
    /// rebuilt — still writes the index by `uuid` and leaves the map stale,
    /// so its row would outlive the next save as a second search hit. Checked
    /// at every open and rebuilt when it disagrees: one count of the index,
    /// one of the map, and one rowid lookup per note.
    pub(crate) fn fts_repair_rowid_map(&self) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let count = |sql: &str| -> SqlResult<i64> { conn.query_row(sql, [], |r| r.get(0)) };
        let rows = count("SELECT COUNT(*) FROM notes_fts")?;
        let mapped = count("SELECT COUNT(*) FROM notes_fts_rowid")?;
        let right = count(
            "SELECT COUNT(*) FROM notes_fts_rowid m JOIN notes_fts f ON f.rowid = m.fts_rowid
             WHERE f.uuid = m.uuid AND f.account_id = m.account_id",
        )?;
        if rows == mapped && mapped == right {
            return Ok(false);
        }
        crate::log!("db: search index map stale (rows {rows}, mapped {mapped}, right {right}); rebuilding");
        migrate_fts_rowid_map(&conn)?;
        Ok(true)
    }

    /// `fts_repair_rowid_map` once per launch, after the window is up
    /// (`.setup()`, on the blocking pool), never in `Db::open`: the check
    /// reads the whole search index, and opening is launch time. A failure
    /// only logs: search still works with a stale map, it only leaves an
    /// extra row behind.
    pub(crate) fn fts_repair_rowid_map_logged(&self) {
        if let Err(e) = self.fts_repair_rowid_map() {
            crate::log!("db: search index map check failed: {e}");
        }
    }
}

/// Migration 38: `notes_fts_rowid`, one row per note naming its search row,
/// so saving a note and moving one stop reading the whole index (see
/// `FTS_DELETE_SQL`). Built from the index as it stands, keeping only the
/// newest row of a note that has more than one; the folder triggers are
/// recreated to find their row through it. Idempotent, so an interrupted
/// run simply runs again.
///
/// Not in `ACCOUNT_ID_TABLES`: like `notes_fts`, it is derived.
pub(super) fn migrate_fts_rowid_map(conn: &rusqlite::Connection) -> SqlResult<()> {
    let set_folder = fts_set_folder_sql("NEW.account_id", "NEW.uuid", "NEW.label");
    conn.execute_batch(&format!(
        "DELETE FROM notes_fts WHERE rowid NOT IN
             (SELECT max(rowid) FROM notes_fts GROUP BY account_id, uuid);
         CREATE TABLE IF NOT EXISTS notes_fts_rowid (
             account_id TEXT NOT NULL,
             uuid TEXT NOT NULL,
             fts_rowid INTEGER NOT NULL,
             PRIMARY KEY (account_id, uuid)
         ) WITHOUT ROWID;
         DELETE FROM notes_fts_rowid;
         INSERT INTO notes_fts_rowid (account_id, uuid, fts_rowid)
             SELECT account_id, uuid, rowid FROM notes_fts;
         DROP TRIGGER IF EXISTS notes_fts_folder_ai;
         DROP TRIGGER IF EXISTS notes_fts_folder_au;
         CREATE TRIGGER notes_fts_folder_ai AFTER INSERT ON notes
         BEGIN {set_folder}; END;
         CREATE TRIGGER notes_fts_folder_au AFTER UPDATE OF label ON notes
         WHEN OLD.label IS NOT NEW.label
         BEGIN {set_folder}; END;"
    ))
}

/// Entity decoding, observed through the FTS index rather than through
/// `strip_html_to_text` directly — the layer the user actually experiences.
///
/// Apple Notes emits `&nbsp;` routinely for consecutive spaces, so before the
/// deriver decoded references the index carried the markup verbatim: searching
/// `nbsp` matched notes containing no such word, and a phrase spanning the
/// entity silently fell through to the OR-of-terms fallback and matched for
/// the wrong reason.
#[cfg(test)]
mod tests_entity_decoding_through_fts {
    use super::*;
    use tempfile::tempdir;

    fn temp_db() -> Db {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        Db::open_unencrypted(&path).expect("open temp db")
    }

    const ACCT: &str = "probe@example.com";

    fn mk(uuid: &str, title: &str, body_html: &str) -> CachedNote {
        CachedNote {
            uuid: uuid.to_string(),
            account_id: ACCT.to_string(),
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
            last_local_modified_at: 1,
            last_remote_modified_at: Some(1_780_251_590_000),
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
        push_blocked_reason: None,
        push_blocked_by_remote: false,
        }
    }

    fn hits(db: &Db, q: &str) -> Vec<String> {
        db.search_notes(Some(ACCT), None, q, &[])
            .unwrap()
            .into_iter()
            .map(|n| n.uuid)
            .collect()
    }

    #[test]
    fn entity_markup_is_not_searchable_as_content() {
        let db = temp_db();
        db.insert_local_new(&mk(
            "AAAAAAAA-1111-2222-3333-444444444444",
            "probe",
            "<div>2be-throwaway in&nbsp; JODD-PROBE-B and R&amp;D budget</div>",
        ), &crate::provenance::Actor::test())
        .unwrap();

        // The defect: these matched, because the index held the raw entities.
        assert!(hits(&db, "nbsp").is_empty(), "entity name must not be indexed as content");
        assert!(hits(&db, "amp").is_empty(), "entity name must not be indexed as content");

        // ...while the real words remain findable, so decoding didn't break indexing.
        assert_eq!(hits(&db, "throwaway").len(), 1);
        assert_eq!(hits(&db, "budget").len(), 1);
    }

    #[test]
    fn a_phrase_spanning_an_nbsp_matches_as_a_phrase_not_via_the_or_fallback() {
        let db = temp_db();
        let spanning = "AAAAAAAA-1111-2222-3333-444444444444";
        let decoy = "BBBBBBBB-1111-2222-3333-444444444444";
        // The phrase "alpha beta" only exists in `spanning`, and only once the
        // &nbsp; between the words is decoded.
        db.insert_local_new(&mk(spanning, "spanning", "<div>alpha&nbsp;beta gamma</div>"), &crate::provenance::Actor::test()).unwrap();
        // Holds BOTH tokens but never the phrase. If the strict phrase match
        // misses and the multi-word OR-of-terms fallback fires instead, this
        // note comes back too — which is exactly what happened before the fix,
        // making the search look like it worked when it hadn't.
        db.insert_local_new(&mk(decoy, "decoy", "<div>beta something alpha</div>"), &crate::provenance::Actor::test()).unwrap();

        assert_eq!(
            hits(&db, "alpha beta"),
            vec![spanning.to_string()],
            "phrase must match only the note that truly contains it"
        );
    }

    #[test]
    fn upsert_from_remote_reindexes_fts_so_a_deriver_change_self_heals() {
        // Pins the rollout claim: rows indexed by an older deriver need no
        // migration, because a full-sweep poll re-upserts every clean note and
        // upsert_from_remote re-derives the FTS row unconditionally.
        let db = temp_db();
        let uuid = "AAAAAAAA-1111-2222-3333-444444444444";
        let n = mk(uuid, "probe", "<div>quarterly budget</div>");
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();
        assert_eq!(hits(&db, "budget").len(), 1);

        // Stand in for a row derived by the old code: drop it from the index.
        db.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM notes_fts WHERE account_id = ?1", params![ACCT])
            .unwrap();
        assert!(hits(&db, "budget").is_empty(), "index row must really be gone");

        // A poll re-upserting the SAME, unchanged note rebuilds it.
        db.upsert_from_remote(&n, RemotePin::LocalWins).unwrap();
        assert_eq!(hits(&db, "budget").len(), 1, "upsert_from_remote must re-derive the index");
    }
}

/// `notes_fts_rowid` (migration 38) is how one note's search row is found
/// without reading the whole index. It must name exactly the one row each
/// note has, through every path that writes the index.
#[cfg(test)]
mod fts_rowid_map_tests {
    use super::*;
    use crate::provenance::Actor;
    use crate::test_support::{note, temp_db};

    const A: &str = "gmail:a@b.com";
    const B: &str = "gmail:c@d.com";

    /// Every note has one search row, the map names it, and nothing else is
    /// in either table.
    fn assert_consistent(db: &Db) {
        let conn = db.conn.lock().unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let notes = count("SELECT COUNT(*) FROM notes");
        assert_eq!(count("SELECT COUNT(*) FROM notes_fts"), notes, "one search row per note");
        assert_eq!(count("SELECT COUNT(*) FROM notes_fts_rowid"), notes, "one map row per note");
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM notes n
                 JOIN notes_fts_rowid m ON m.account_id = n.account_id AND m.uuid = n.uuid
                 JOIN notes_fts f ON f.rowid = m.fts_rowid
                 WHERE f.uuid = n.uuid AND f.account_id = n.account_id"
            ),
            notes,
            "each map row points at its own note's search row"
        );
    }

    fn indexed_body(db: &Db, uuid: &str, account_id: &str) -> String {
        db.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT f.body FROM notes_fts_rowid m JOIN notes_fts f ON f.rowid = m.fts_rowid
                 WHERE m.account_id = ?1 AND m.uuid = ?2",
                params![account_id, uuid],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn every_write_path_keeps_one_search_row_per_note() {
        let db = temp_db();
        note(A, "u1").body("<div>first</div><div>apple</div>").insert(&db);
        note(A, "u2").body("<div>second</div>").insert(&db);
        note(B, "u9").body("<div>other account</div>").insert(&db);
        assert_consistent(&db);

        db.apply_local_edit("u1", A, "first", "<div>first</div><div>zebra</div>", "Notes", &Actor::test()).unwrap();
        assert_consistent(&db);
        let body = indexed_body(&db, "u1", A);
        assert!(body.contains("zebra") && !body.contains("apple"), "re-indexed in place: {body}");

        db.rekey_note_uuid("u2", "u3", A).unwrap();
        assert_consistent(&db);
        assert!(indexed_body(&db, "u3", A).contains("second"));

        db.delete("u1", A).unwrap();
        assert_consistent(&db);

        db.delete_account(A).unwrap();
        assert_consistent(&db);
        assert!(indexed_body(&db, "u9", B).contains("other account"), "the other account keeps its index");
    }

    #[test]
    fn a_move_updates_the_folder_text_through_the_map() {
        let db = temp_db();
        note(A, "u1").label("Notes/Work").body("<div>t</div>").insert(&db);
        db.apply_local_edit("u1", A, "t", "<div>t</div>", "Notes/Home", &Actor::test()).unwrap();
        let folder: String = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT folder FROM notes_fts WHERE uuid = 'u1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(folder, "Home");
    }

    /// A jodd-mcp or app binary from before migration 38 still writes the
    /// index by `uuid` and never touches the map. Every launch checks the map
    /// (after the window is up) and rebuilds it if any row is missing or points at the wrong note.
    #[test]
    fn a_write_by_an_older_binary_is_repaired_at_the_next_launch() {
        let db = temp_db();
        note(A, "u1").body("<div>old</div>").insert(&db);
        note(A, "u2").body("<div>two</div>").insert(&db);
        // An older binary saving u1, then removing account B's rows.
        db.conn
            .lock()
            .unwrap()
            .execute_batch(
                "DELETE FROM notes_fts WHERE uuid = 'u1' AND account_id = 'gmail:a@b.com';
                 INSERT INTO notes_fts (uuid, account_id, title, body, folder)
                     VALUES ('u1', 'gmail:a@b.com', 't', 'from an older binary', '');",
            )
            .unwrap();

        db.fts_repair_rowid_map().unwrap();

        assert_consistent(&db);
        assert_eq!(indexed_body(&db, "u1", A), "from an older binary");
        // A later save goes by rowid again and leaves one row.
        db.apply_local_edit("u1", A, "t", "<div>t</div><div>newer</div>", "Notes", &Actor::test()).unwrap();
        assert_consistent(&db);
    }

    #[test]
    fn an_account_removed_by_an_older_binary_leaves_no_map_rows_after_launch() {
        let db = temp_db();
        note(A, "u1").insert(&db);
        note(B, "u9").insert(&db);
        db.conn
            .lock()
            .unwrap()
            .execute_batch(
                "DELETE FROM notes WHERE account_id = 'gmail:c@d.com';
                 DELETE FROM notes_fts WHERE account_id = 'gmail:c@d.com';",
            )
            .unwrap();

        db.fts_repair_rowid_map().unwrap();

        assert_consistent(&db);
    }

    /// An install that predates the map: build it from the index, and keep
    /// only the newest row of a note that somehow has two.
    #[test]
    fn migration_38_maps_every_row_and_keeps_one_per_note() {
        let db = temp_db();
        note(A, "u1").body("<div>old</div>").insert(&db);
        note(A, "u2").body("<div>two</div>").insert(&db);
        {
            let conn = db.conn.lock().unwrap();
            conn.execute_batch(
                "DROP TRIGGER notes_fts_folder_ai; DROP TRIGGER notes_fts_folder_au;
                 DROP TABLE notes_fts_rowid;
                 INSERT INTO notes_fts (uuid, account_id, title, body, folder)
                     VALUES ('u1', 'gmail:a@b.com', 't', 'newest', '');",
            )
            .unwrap();
            migrate_fts_rowid_map(&conn).unwrap();
        }
        assert_consistent(&db);
        assert_eq!(indexed_body(&db, "u1", A), "newest");
        // The triggers are back and use the map.
        db.apply_local_edit("u2", A, "two", "<div>two</div>", "Notes/Moved", &Actor::test()).unwrap();
        let folder: String = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT folder FROM notes_fts WHERE uuid = 'u2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(folder, "Moved");
    }
}
