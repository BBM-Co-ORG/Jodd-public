//! Backup snapshot reads, restore-map bookkeeping, and duplicate/listing metadata.
//! Split out of `db.rs`.

use super::*;

/// One consistent snapshot of an account for backup (`Db::backup_read`).
/// Every map is keyed by note uuid and holds only live (not
/// `deleted_pending`) notes. `folders` is exactly what `Db::list_folders`
/// returns, so a `deleted_pending` folder whose delete the backend refused
/// is included.
#[derive(Debug, Clone)]
pub struct BackupRead {
    pub notes: Vec<CachedNote>,
    pub folders: Vec<CachedFolder>,
    /// Metadata only: the bytes are fetched one at a time with
    /// `Db::attachment_bytes` so a snapshot never holds every attachment.
    pub attachments: std::collections::HashMap<String, Vec<AttachmentMeta>>,
    pub citations: std::collections::HashMap<String, Vec<String>>,
    pub tags: std::collections::HashMap<String, Vec<String>>,
    pub events: std::collections::HashMap<String, Vec<crate::provenance::Event>>,
    pub render_loss: std::collections::HashMap<String, String>,
}

/// One row of `restore_map` (migration 33): the note a restore created in
/// `target_account` from `source_uuid` of `source_account`.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoreMapRow {
    pub source_account: String,
    pub source_uuid: String,
    pub target_account: String,
    pub target_uuid: String,
    pub content_sha256: String,
    pub backup_id: String,
    pub restored_at: i64,
}

fn upsert_restore_map_conn(conn: &Connection, m: &RestoreMapRow) -> SqlResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO restore_map (source_account, source_uuid, target_account,
            target_uuid, content_sha256, backup_id, restored_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![m.source_account, m.source_uuid, m.target_account, m.target_uuid,
            m.content_sha256, m.backup_id, m.restored_at],
    )?;
    Ok(())
}

impl Db {
    /// Remember the duplicate messages a listing dropped (migration 31).
    /// `replace` is for a COMPLETE full listing, which saw every duplicate the
    /// account has, so the set becomes exactly `ids` — a duplicate trashed
    /// since drops out. Any other listing only adds: it saw part of the account.
    pub fn record_duplicate_ids(&self, account_id: &str, ids: &[String], replace: bool) -> SqlResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if replace {
            tx.execute("DELETE FROM gmail_duplicate_ids WHERE account_id = ?1", params![account_id])?;
        }
        {
            let mut ins = tx.prepare("INSERT OR IGNORE INTO gmail_duplicate_ids (account_id, remote_id) VALUES (?1, ?2)")?;
            for id in ids {
                ins.execute(params![account_id, id])?;
            }
        }
        tx.commit()
    }

    /// Mark that `account_id` has completed a full listing (migration 33).
    /// Set once: a later call never overwrites the earlier mark.
    pub fn record_full_listing(&self, account_id: &str) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO account_listing_marks (account_id, first_full_listing_at) VALUES (?1, ?2)",
            params![account_id, now_ms()],
        )?;
        Ok(())
    }

    /// When `account_id` first completed a full listing, if it ever has.
    pub fn full_listing_at(&self, account_id: &str) -> SqlResult<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT first_full_listing_at FROM account_listing_marks WHERE account_id = ?1",
            params![account_id],
            |r| r.get(0),
        )
        .optional()
    }

    /// Flag a note whose body cannot round-trip through a backup, or clear the
    /// flag with `None`.
    pub fn set_render_loss(&self, account_id: &str, uuid: &str, reason: Option<&str>) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        match reason {
            Some(r) => conn.execute(
                "INSERT INTO note_render_loss (account_id, uuid, reason) VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id, uuid) DO UPDATE SET reason = excluded.reason",
                params![account_id, uuid, r],
            )?,
            None => conn.execute(
                "DELETE FROM note_render_loss WHERE account_id = ?1 AND uuid = ?2",
                params![account_id, uuid],
            )?,
        };
        Ok(())
    }

    /// The render-loss reason recorded for a note, if any.
    pub fn render_loss(&self, account_id: &str, uuid: &str) -> SqlResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT reason FROM note_render_loss WHERE account_id = ?1 AND uuid = ?2",
            params![account_id, uuid],
            |r| r.get(0),
        )
        .optional()
    }

    /// What a previous restore created for this source note in `target_account`.
    pub fn restore_lookup(
        &self,
        source_account: &str,
        source_uuid: &str,
        target_account: &str,
    ) -> SqlResult<Option<RestoreMapRow>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT source_account, source_uuid, target_account, target_uuid,
                    content_sha256, backup_id, restored_at
             FROM restore_map
             WHERE source_account = ?1 AND source_uuid = ?2 AND target_account = ?3",
            params![source_account, source_uuid, target_account],
            |r| {
                Ok(RestoreMapRow {
                    source_account: r.get(0)?,
                    source_uuid: r.get(1)?,
                    target_account: r.get(2)?,
                    target_uuid: r.get(3)?,
                    content_sha256: r.get(4)?,
                    backup_id: r.get(5)?,
                    restored_at: r.get(6)?,
                })
            },
        )
        .optional()
    }

    /// The duplicate message ids recorded for `account_id` (migration 31).
    pub fn known_duplicate_ids(&self, account_id: &str) -> SqlResult<std::collections::HashSet<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT remote_id FROM gmail_duplicate_ids WHERE account_id = ?1")?;
        let rows = stmt.query_map(params![account_id], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    /// Everything a backup of `account_id` needs, read in ONE transaction under
    /// ONE lock so the notes, their attachments, tags, citations, history and
    /// render-loss flags describe the same moment (the sync worker cannot land
    /// a write between two of the reads). `deleted_pending` notes are excluded,
    /// and so are their satellite rows; folders are exactly `list_folders`'s
    /// (a push-blocked `deleted_pending` folder is still listed). Does not call the public
    /// `Db` readers: each of them re-locks.
    pub fn backup_read(&self, account_id: &str) -> SqlResult<BackupRead> {
        use std::collections::{HashMap, HashSet};
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let notes: Vec<CachedNote> = tx
            .prepare(
                "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                        label, local_version, remote_version, sync_state,
                        last_synced_at, last_local_modified_at, last_remote_modified_at,
                        pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
                 FROM notes WHERE account_id = ?1 AND sync_state != 'deleted_pending'",
            )?
            .query_map(params![account_id], row_to_note)?
            .collect::<SqlResult<_>>()?;
        let folders: Vec<CachedFolder> = tx
            .prepare(
                "SELECT account_id, path, label_id, sync_state,
                        last_local_modified_at, last_synced_at, kind
                 FROM folders
                 WHERE account_id = ?1
                   AND (sync_state != 'deleted_pending' OR push_blocked_reason IS NOT NULL)
                 ORDER BY path",
            )?
            .query_map(params![account_id], row_to_folder)?
            .collect::<SqlResult<_>>()?;
        let live: HashSet<&str> = notes.iter().map(|n| n.uuid.as_str()).collect();

        let mut attachments: HashMap<String, Vec<AttachmentMeta>> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT note_uuid, content_id, mime_type, filename, x_apple_part_url
                 FROM attachments WHERE account_id = ?1 ORDER BY note_uuid, content_id",
            )?;
            for row in stmt.query_map(params![account_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    AttachmentMeta {
                        content_id: r.get(1)?,
                        mime_type: r.get(2)?,
                        filename: r.get(3)?,
                        x_apple_part_url: r.get(4)?,
                    },
                ))
            })? {
                let (u, a) = row?;
                if live.contains(u.as_str()) {
                    attachments.entry(u).or_default().push(a);
                }
            }
        }

        // Two-column (uuid, value) reads folded into a map, live notes only.
        let pairs = |sql: &str| -> SqlResult<HashMap<String, Vec<String>>> {
            let mut out: HashMap<String, Vec<String>> = HashMap::new();
            let mut stmt = tx.prepare(sql)?;
            for row in stmt.query_map(params![account_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (u, v) = row?;
                if live.contains(u.as_str()) {
                    out.entry(u).or_default().push(v);
                }
            }
            Ok(out)
        };
        let citations = pairs(
            "SELECT src_uuid, dst_id FROM edges WHERE account_id = ?1 AND rel = 'cites' ORDER BY src_uuid, dst_id",
        )?;
        let tags = pairs("SELECT uuid, tag FROM note_tags WHERE account_id = ?1 ORDER BY uuid, tag")?;
        let render_loss: HashMap<String, String> = pairs("SELECT uuid, reason FROM note_render_loss WHERE account_id = ?1")?
            .into_iter()
            .filter_map(|(u, mut v)| v.pop().map(|r| (u, r)))
            .collect();

        let uuids: Vec<String> = notes.iter().map(|n| n.uuid.clone()).collect();
        let events = crate::provenance::events_for_conn(&tx, account_id, &uuids)?;
        tx.commit()?;
        Ok(BackupRead { notes, folders, attachments, citations, tags, events, render_loss })
    }

    /// Insert a note a restore created, in ONE transaction with its
    /// `restore_map` row, so a crash cannot leave one without the other.
    /// `history` is the backed-up history, appended verbatim with NULL
    /// versions; `origin`, when given (a bundle that carries no history), adds
    /// one `create` by it. No other event: any non-human content event of the
    /// restore's own would flip a human-written note's tier (spec §6.3).
    pub fn insert_restored(
        &self,
        n: &CachedNote,
        history: &[crate::backup::HistoryEvent],
        origin: Option<&Actor>,
        map: &RestoreMapRow,
    ) -> SqlResult<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::insert_local_new_tx(&tx, n, NewNoteHistory::Restored { history, origin })?;
        upsert_restore_map_conn(&tx, map)?;
        tx.commit()
    }

    /// Remember what a restore wrote outside `insert_restored` (a Replace,
    /// which goes through the ordinary edit path).
    pub fn record_restore(&self, map: &RestoreMapRow) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        upsert_restore_map_conn(&conn, map)
    }

    /// The live note in `account_id` titled `title` (or a Keep-both copy of
    /// it, `<title> (restored YYYY-MM-DD)`) whose body hashes to one of
    /// `content_sha256s`. Catches a restore re-run where `restore_map` has no
    /// row (another device, a reinstall). `deleted_pending` rows are gone.
    pub fn find_content_match(
        &self,
        account_id: &str,
        title: &str,
        content_sha256s: &[&str],
    ) -> SqlResult<Option<String>> {
        let copy_prefix = format!("{title} (restored ");
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT uuid, title, body_html FROM notes
             WHERE account_id = ?1 AND sync_state != 'deleted_pending'
               AND (title = ?2 OR substr(title, 1, length(?3)) = ?3)
             ORDER BY uuid",
        )?;
        let rows = stmt.query_map(params![account_id, title, copy_prefix], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in rows {
            let (uuid, t, body) = row?;
            let titled = t == title
                || t.strip_prefix(&copy_prefix).and_then(|rest| rest.strip_suffix(')')).is_some_and(|d| {
                    d.len() == 10 && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()
                });
            if titled && content_sha256s.contains(&crate::backup::body::content_sha256(&body).as_str()) {
                return Ok(Some(uuid));
            }
        }
        Ok(None)
    }

    /// Test hook: forget every restore, as a second device would not know them.
    #[cfg(test)]
    pub(crate) fn clear_restore_map_for_test(&self) {
        self.conn.lock().unwrap().execute("DELETE FROM restore_map", []).unwrap();
    }
}

/// Backup/restore bookkeeping (migration 33): the first-complete-listing mark,
/// per-note render-loss flags, and the restore identity map.
#[cfg(test)]
mod backup_tables_tests {
    use super::*;

    #[test]
    fn full_listing_mark_is_set_once_and_kept() {
        let db = crate::test_support::temp_db();
        assert_eq!(db.full_listing_at("gmail:a@x").unwrap(), None);
        db.record_full_listing("gmail:a@x").unwrap();
        let first = db.full_listing_at("gmail:a@x").unwrap().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.record_full_listing("gmail:a@x").unwrap();
        assert_eq!(db.full_listing_at("gmail:a@x").unwrap(), Some(first));
    }

    #[test]
    fn render_loss_set_and_cleared() {
        let db = crate::test_support::temp_db();
        db.set_render_loss("icloud:a@x", "u1", Some("inline_objects")).unwrap();
        assert_eq!(db.render_loss("icloud:a@x", "u1").unwrap().as_deref(), Some("inline_objects"));
        db.set_render_loss("icloud:a@x", "u1", None).unwrap();
        assert_eq!(db.render_loss("icloud:a@x", "u1").unwrap(), None);
    }

    #[test]
    fn delete_account_clears_backup_tables() {
        let db = crate::test_support::temp_db();
        db.record_full_listing("gmail:a@x").unwrap();
        db.set_render_loss("gmail:a@x", "u1", Some("format")).unwrap();
        db.delete_account("gmail:a@x").unwrap();
        assert_eq!(db.full_listing_at("gmail:a@x").unwrap(), None);
        assert_eq!(db.render_loss("gmail:a@x", "u1").unwrap(), None);
    }

    #[test]
    fn restore_lookup_by_target_and_delete_account_scopes_to_target() {
        let db = crate::test_support::temp_db();
        {
            let conn = db.conn.lock().unwrap();
            for target in ["gmail:b@x", "gmail:c@x"] {
                conn.execute(
                    "INSERT INTO restore_map VALUES ('gmail:a@x','s1',?1,'t1','abc','bk1',42)",
                    params![target],
                )
                .unwrap();
            }
        }
        let row = db.restore_lookup("gmail:a@x", "s1", "gmail:b@x").unwrap().unwrap();
        assert_eq!(
            row,
            RestoreMapRow {
                source_account: "gmail:a@x".into(),
                source_uuid: "s1".into(),
                target_account: "gmail:b@x".into(),
                target_uuid: "t1".into(),
                content_sha256: "abc".into(),
                backup_id: "bk1".into(),
                restored_at: 42,
            }
        );
        assert!(db.restore_lookup("gmail:a@x", "s2", "gmail:b@x").unwrap().is_none());
        // Removing the target forgets what was restored into it; removing the
        // source leaves the other target's row alone.
        db.delete_account("gmail:b@x").unwrap();
        assert!(db.restore_lookup("gmail:a@x", "s1", "gmail:b@x").unwrap().is_none());
        db.delete_account("gmail:a@x").unwrap();
        assert!(db.restore_lookup("gmail:a@x", "s1", "gmail:c@x").unwrap().is_some());
    }

    fn map_row(target_uuid: &str) -> RestoreMapRow {
        RestoreMapRow {
            source_account: "gmail:a@x".into(),
            source_uuid: "s1".into(),
            target_account: "gmail:b@x".into(),
            target_uuid: target_uuid.into(),
            content_sha256: "abc".into(),
            backup_id: "bk1".into(),
            restored_at: 42,
        }
    }

    #[test]
    fn insert_restored_writes_note_history_and_map_together() {
        let db = crate::test_support::temp_db();
        let n = crate::test_support::note("gmail:b@x", "t1").build();
        let history = vec![
            crate::backup::HistoryEvent { kind: "create".into(), by: Some("human:owner".into()), at: "2025-10-23T06:13:20Z".into() },
            crate::backup::HistoryEvent { kind: "verify".into(), by: Some("human:owner".into()), at: "bad date".into() },
        ];
        db.insert_restored(&n, &history, None, &map_row("t1")).unwrap();
        let events = db.events_for_test("gmail:b@x", "t1");
        let got: Vec<_> = events.iter().map(|e| (e.kind.as_str(), e.actor.as_deref(), e.at, e.local_version)).collect();
        assert_eq!(got, vec![("create", Some("human:owner"), 1_761_200_000_000, None), ("verify", Some("human:owner"), 0, None)]);
        assert_eq!(db.restore_lookup("gmail:a@x", "s1", "gmail:b@x").unwrap(), Some(map_row("t1")));

        // A failed note insert (same primary key) leaves the map untouched.
        assert!(db.insert_restored(&n, &[], None, &map_row("other")).is_err());
        assert_eq!(db.restore_lookup("gmail:a@x", "s1", "gmail:b@x").unwrap().unwrap().target_uuid, "t1");

        // No history: one create by the origin.
        let m = crate::test_support::note("gmail:b@x", "t2").build();
        db.insert_restored(&m, &[], Some(&Actor::Process("restore")), &map_row("t2")).unwrap();
        let events = db.events_for_test("gmail:b@x", "t2");
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].kind.as_str(), events[0].actor.as_deref()), ("create", Some("process:jodd-restore")));
    }

    #[test]
    fn find_content_match_by_title_or_restored_copy_title() {
        let db = crate::test_support::temp_db();
        let a = crate::test_support::note("gmail:b@x", "t1").title("Plan").build();
        let sha = crate::backup::body::content_sha256(&a.body_html);
        db.upsert_from_remote(&a, RemotePin::RemoteWins).unwrap();
        assert_eq!(db.find_content_match("gmail:b@x", "Plan", &["zzz", &sha]).unwrap(), Some("t1".into()));
        assert_eq!(db.find_content_match("gmail:b@x", "Plan", &["zzz"]).unwrap(), None);
        assert_eq!(db.find_content_match("gmail:b@x", "Other", &[&sha]).unwrap(), None);
        assert_eq!(db.find_content_match("gmail:c@x", "Plan", &[&sha]).unwrap(), None);

        let mut copy = crate::test_support::note("gmail:b@x", "t2").title("Memo (restored 2026-10-24)").build();
        copy.body_html = "<div>memo</div>".into();
        db.upsert_from_remote(&copy, RemotePin::RemoteWins).unwrap();
        let memo = crate::backup::body::content_sha256("<div>memo</div>");
        assert_eq!(db.find_content_match("gmail:b@x", "Memo", &[&memo]).unwrap(), Some("t2".into()));
        let mut odd = copy.clone();
        odd.uuid = "t3".into();
        odd.title = "Memo (restored yesterday)".into();
        db.upsert_from_remote(&odd, RemotePin::RemoteWins).unwrap();
        db.mark_deleted("t2", "gmail:b@x").unwrap();
        assert_eq!(db.find_content_match("gmail:b@x", "Memo", &[&memo]).unwrap(), None);
    }
}

#[cfg(test)]
mod backup_read_tests {
    use super::*;

    const A: &str = "gmail:a@x";
    const B: &str = "gmail:b@x";

    fn seed(db: &Db) {
        // `#work` derives a tag and the URL derives a `cites` edge on upsert.
        let mut n = crate::test_support::note(A, "u1")
            .body("see https://example.com/page #work")
            .build();
        n.pinned = true;
        db.upsert_from_remote(&n, RemotePin::RemoteWins).unwrap();
        db.upsert_attachment(
            A,
            "u1",
            &crate::backend::gmail::wire::Attachment {
                content_id: "cid1".into(),
                mime_type: "image/png".into(),
                filename: Some("a.png".into()),
                x_apple_part_url: None,
                data: vec![1, 2, 3],
            },
        )
        .unwrap();
        db.set_render_loss(A, "u1", Some("inline_objects")).unwrap();
        db.upsert_folder_from_remote(A, "Notes/Work", "Label_1").unwrap();

        let other = crate::test_support::note(B, "u2").body("https://other.example #other").build();
        db.upsert_from_remote(&other, RemotePin::RemoteWins).unwrap();
        db.upsert_attachment(
            B,
            "u2",
            &crate::backend::gmail::wire::Attachment {
                content_id: "cid2".into(),
                mime_type: "image/png".into(),
                filename: None,
                x_apple_part_url: None,
                data: vec![9],
            },
        )
        .unwrap();
        db.set_render_loss(B, "u2", Some("format")).unwrap();
        db.upsert_folder_from_remote(B, "Notes/Other", "Label_2").unwrap();
    }

    #[test]
    fn backup_read_returns_everything_for_one_account() {
        let db = crate::test_support::temp_db();
        seed(&db);
        let r = db.backup_read(A).unwrap();

        assert_eq!(r.notes.len(), 1);
        assert_eq!(r.notes[0].uuid, "u1");
        assert!(r.notes[0].pinned);
        assert!(r.folders.iter().any(|f| f.path == "Notes/Work"));
        assert!(r.folders.iter().all(|f| f.account_id == A));

        assert_eq!(r.attachments.keys().collect::<Vec<_>>(), vec!["u1"]);
        assert_eq!(r.attachments["u1"].len(), 1);
        // Metadata only: the snapshot carries no bytes.
        assert_eq!(
            r.attachments["u1"][0],
            AttachmentMeta {
                content_id: "cid1".into(),
                mime_type: "image/png".into(),
                filename: Some("a.png".into()),
                x_apple_part_url: None,
            }
        );
        assert_eq!(db.attachment_bytes(A, "u1", "cid1").unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(db.attachment_bytes(A, "u1", "nope").unwrap(), None);
        assert_eq!(db.attachment_bytes(B, "u1", "cid1").unwrap(), None);
        assert_eq!(r.citations.keys().collect::<Vec<_>>(), vec!["u1"]);
        assert_eq!(r.citations["u1"], vec!["https://example.com/page".to_string()]);
        assert_eq!(r.tags.keys().collect::<Vec<_>>(), vec!["u1"]);
        assert_eq!(r.tags["u1"], vec!["work".to_string()]);
        assert!(r.events.keys().all(|k| k == "u1"));
        assert_eq!(r.render_loss.len(), 1);
        assert_eq!(r.render_loss["u1"], "inline_objects");

        let other = db.backup_read(B).unwrap();
        assert_eq!(other.notes.len(), 1);
        assert_eq!(other.notes[0].uuid, "u2");
        assert_eq!(other.render_loss["u2"], "format");
        assert!(!other.tags.contains_key("u1") && !other.attachments.contains_key("u1"));
    }

    #[test]
    fn backup_read_skips_deleted_pending() {
        let db = crate::test_support::temp_db();
        seed(&db);
        let mut gone = crate::test_support::note(A, "u3").body("https://gone.example #gone").build();
        gone.sync_state = SyncState::DeletedPending;
        db.upsert_from_remote(&gone, RemotePin::RemoteWins).unwrap();
        db.set_render_loss(A, "u3", Some("format")).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute("UPDATE notes SET sync_state = 'deleted_pending' WHERE uuid = 'u3'", []).unwrap();
            conn.execute(
                "UPDATE folders SET sync_state = 'deleted_pending' WHERE account_id = ?1 AND path = 'Notes/Work'",
                params![A],
            )
            .unwrap();
        }
        db.upsert_folder_from_remote(A, "Notes/Stuck", "Label_3").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE folders SET sync_state = 'deleted_pending', push_blocked_reason = 'refused'
                 WHERE account_id = ?1 AND path = 'Notes/Stuck'",
                params![A],
            )
            .unwrap();
        }
        let r = db.backup_read(A).unwrap();
        assert_eq!(r.notes.iter().map(|n| n.uuid.as_str()).collect::<Vec<_>>(), vec!["u1"]);
        assert!(r.folders.iter().all(|f| f.path != "Notes/Work"), "an unblocked pending delete is hidden");
        assert!(
            r.folders.iter().any(|f| f.path == "Notes/Stuck"),
            "a delete the backend refused is still listed in Jodd, so it is backed up"
        );
        assert_eq!(r.folders, db.list_folders(A).unwrap(), "folders are exactly what the owner sees");
        for m in [r.tags.keys().collect::<Vec<_>>(), r.citations.keys().collect(), r.render_loss.keys().collect()] {
            assert!(!m.contains(&&"u3".to_string()), "a deleted note's satellite rows are not part of the snapshot");
        }
    }

    #[test]
    fn backup_read_is_one_transaction() {
        // `extract_fn_body` stops at a column-0 `}`, which an `impl` method never has,
        // so slice to the method's own closing brace (four-space indent) instead.
        let src = include_str!("backup.rs");
        let start = src.find("pub fn backup_read(").expect("backup_read exists");
        let body = &src[start..start + src[start..].find("\n    }\n").expect("method body is closed")];
        assert!(body.contains(".transaction"));
        assert_eq!(body.matches("self.conn.lock()").count(), 1);
    }
}
