//! Folder pins (spec 2026-12-10-folder-pins-design): the local value, its
//! push queue, and applying a backend's listing. The columns live on the
//! `folders` row (migration 41), so a rename — which updates `path` in place
//! — carries the pin with it; the rename also re-dirties it, because on
//! Local Folder and SSH the backend record names the folder by path.
//!
//! The rules are the note pin's (`pins.rs`), applied to folders: the remote
//! never sets `pin_dirty`, a local change inside the prune horizon outranks a
//! listing (gotcha #35/#43), and a listing that could not be read prunes
//! nothing — the caller simply does not call `apply_remote_folder_pins`.

use super::*;
use crate::backend::FolderPinKey;

/// A folder whose pin is waiting to be pushed.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderPinRow {
    pub account_id: String,
    pub path: String,
    pub label_id: Option<String>,
    pub sync_state: FolderSyncState,
    pub pinned: bool,
    pub pin_remote_id: Option<String>,
}

fn key_column(key: FolderPinKey) -> &'static str {
    match key {
        FolderPinKey::LabelId => "label_id",
        FolderPinKey::Path => "path",
    }
}

impl Db {
    /// Pin or unpin one folder. Local-first: the value lands now, and
    /// `pin_dirty` queues the push. Returns rows touched — 0 means there is
    /// no such folder row (the caller reports it).
    pub fn set_folder_pin(&self, account_id: &str, path: &str, pinned: bool) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE folders SET pinned = ?1, pin_dirty = 1, pin_changed_at = ?2
             WHERE account_id = ?3 AND path = ?4",
            params![pinned as i64, now_ms(), account_id, path],
        )
    }

    /// Paths of this account's pinned folders, in path order. A folder
    /// waiting to be deleted is not listed, as in `list_folders`.
    pub fn list_pinned_folders(&self, account_id: &str) -> SqlResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT path FROM folders
             WHERE account_id = ?1 AND pinned = 1
               AND (sync_state != 'deleted_pending' OR push_blocked_reason IS NOT NULL)
             ORDER BY path",
        )?;
        let rows = stmt.query_map(params![account_id], |r| r.get(0))?;
        rows.collect()
    }

    /// Every folder whose pin waits to be pushed, across accounts.
    pub fn list_folder_pin_dirty(&self) -> SqlResult<Vec<FolderPinRow>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT account_id, path, label_id, sync_state, pinned, pin_remote_id
             FROM folders WHERE pin_dirty = 1
             ORDER BY account_id, path",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FolderPinRow {
                account_id: r.get(0)?,
                path: r.get(1)?,
                label_id: r.get(2)?,
                sync_state: FolderSyncState::from_str(&r.get::<_, String>(3)?),
                pinned: r.get::<_, i64>(4)? != 0,
                pin_remote_id: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// After a push: record the backend record now standing for the pin
    /// (`None` after an unpin, or when the pin stays on this device), and
    /// clear `pin_dirty` — but only if the row still holds the value that
    /// was pushed. A toggle made while the push was in flight leaves the row
    /// dirty, and the next tick pushes it, replacing the record named here.
    pub fn mark_folder_pin_pushed(
        &self,
        account_id: &str,
        path: &str,
        pushed_pinned: bool,
        new_remote_id: Option<&str>,
    ) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE folders
             SET pin_remote_id = ?1,
                 pin_dirty = CASE WHEN pinned = ?2 THEN 0 ELSE pin_dirty END
             WHERE account_id = ?3 AND path = ?4",
            params![new_remote_id, pushed_pinned as i64, account_id, path],
        )
    }

    /// The backend record standing for this folder's pin, if any — read by
    /// the folder delete push, which removes it before dropping the row.
    pub fn folder_pin_remote_id(&self, account_id: &str, path: &str) -> SqlResult<Option<String>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT pin_remote_id FROM folders WHERE account_id = ?1 AND path = ?2",
                params![account_id, path],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .filter(|s| !s.is_empty()))
    }

    /// Apply a COMPLETE listing of this account's folder pins, each a
    /// `(key, record id)` pair matched against `key`'s column. Pins every
    /// clean row the listing names and unpins every clean pinned row it does
    /// not — neither when this device changed the pin after `horizon_ms`,
    /// because the listing may predate the push that carried that change.
    /// A record naming no row here is left alone (the folder may not have
    /// been pulled yet). Returns how many rows changed value.
    pub fn apply_remote_folder_pins(
        &self,
        account_id: &str,
        key: FolderPinKey,
        records: &[(String, String)],
        horizon_ms: i64,
    ) -> SqlResult<usize> {
        let col = key_column(key);
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut changed = 0usize;
        {
            let mut pin = tx.prepare(&format!(
                "UPDATE folders SET pinned = 1, pin_remote_id = ?1
                 WHERE account_id = ?2 AND {col} = ?3 AND pin_dirty = 0
                   AND sync_state != 'deleted_pending'
                   AND (pinned = 1 OR pin_changed_at IS NULL OR pin_changed_at < ?4)"
            ))?;
            let mut was_pinned = tx.prepare(&format!(
                "SELECT COUNT(*) FROM folders
                 WHERE account_id = ?1 AND {col} = ?2 AND pinned = 0 AND pin_dirty = 0
                   AND sync_state != 'deleted_pending'
                   AND (pin_changed_at IS NULL OR pin_changed_at < ?3)"
            ))?;
            for (k, id) in records {
                if k.is_empty() {
                    continue;
                }
                let newly: i64 = was_pinned.query_row(params![account_id, k, horizon_ms], |r| r.get(0))?;
                pin.execute(params![id, account_id, k, horizon_ms])?;
                changed += newly as usize;
            }
        }
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS _keep_folder_pins (key TEXT PRIMARY KEY);
             DELETE FROM _keep_folder_pins;",
        )?;
        {
            let mut ins = tx.prepare("INSERT OR IGNORE INTO _keep_folder_pins (key) VALUES (?1)")?;
            for (k, _) in records {
                ins.execute(params![k])?;
            }
        }
        changed += tx.execute(
            &format!(
                "UPDATE folders SET pinned = 0, pin_remote_id = NULL
                 WHERE account_id = ?1 AND pinned = 1 AND pin_dirty = 0
                   AND (pin_changed_at IS NULL OR pin_changed_at < ?2)
                   AND COALESCE({col}, '') NOT IN (SELECT key FROM _keep_folder_pins)"
            ),
            params![account_id, horizon_ms],
        )?;
        tx.commit()?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with(rows: &[(&str, &str)]) -> Db {
        let db = crate::test_support::temp_db();
        for (path, label_id) in rows {
            db.upsert_folder_from_remote("a", path, label_id).unwrap();
        }
        db
    }

    fn pinned(db: &Db) -> Vec<String> {
        db.list_pinned_folders("a").unwrap()
    }

    #[test]
    fn a_pin_lands_locally_and_queues_its_push() {
        let db = db_with(&[("Notes/Work", "L1")]);
        assert_eq!(db.set_folder_pin("a", "Notes/Work", true).unwrap(), 1);
        assert_eq!(pinned(&db), vec!["Notes/Work"]);
        let dirty = db.list_folder_pin_dirty().unwrap();
        assert_eq!(dirty.len(), 1);
        assert!(dirty[0].pinned);
        assert_eq!(dirty[0].label_id.as_deref(), Some("L1"));
    }

    #[test]
    fn pinning_a_missing_folder_touches_nothing() {
        let db = db_with(&[]);
        assert_eq!(db.set_folder_pin("a", "Notes/Nope", true).unwrap(), 0);
        assert!(db.list_folder_pin_dirty().unwrap().is_empty());
    }

    #[test]
    fn a_push_clears_the_queue_only_for_the_value_it_pushed() {
        let db = db_with(&[("Notes/Work", "L1")]);
        db.set_folder_pin("a", "Notes/Work", true).unwrap();
        // Unpinned while the pin was in flight: the push of `true` must not
        // settle the row.
        db.set_folder_pin("a", "Notes/Work", false).unwrap();
        db.mark_folder_pin_pushed("a", "Notes/Work", true, Some("m1")).unwrap();
        let dirty = db.list_folder_pin_dirty().unwrap();
        assert_eq!(dirty.len(), 1, "still owes the unpin");
        assert_eq!(dirty[0].pin_remote_id.as_deref(), Some("m1"), "and knows which record to remove");
        db.mark_folder_pin_pushed("a", "Notes/Work", false, None).unwrap();
        assert!(db.list_folder_pin_dirty().unwrap().is_empty());
    }

    #[test]
    fn a_rename_carries_the_pin_and_queues_it_again() {
        let db = db_with(&[("Notes/A", "L1"), ("Notes/A/B", "L2")]);
        db.set_folder_pin("a", "Notes/A/B", true).unwrap();
        db.mark_folder_pin_pushed("a", "Notes/A/B", true, Some("m1")).unwrap();
        db.rename_subtree("a", "Notes/A", "Notes/Z").unwrap();
        assert_eq!(pinned(&db), vec!["Notes/Z/B"]);
        let dirty = db.list_folder_pin_dirty().unwrap();
        assert_eq!(dirty.len(), 1);
        assert_eq!(dirty[0].path, "Notes/Z/B");
        assert_eq!(dirty[0].pin_remote_id.as_deref(), Some("m1"), "the old record is replaced, not left behind");

        db.rename_folder("a", "Notes/Z/B", "Notes/Z/C").unwrap();
        assert_eq!(pinned(&db), vec!["Notes/Z/C"]);
    }

    #[test]
    fn a_rename_leaves_an_unpinned_folder_out_of_the_queue() {
        let db = db_with(&[("Notes/A", "L1")]);
        db.rename_folder("a", "Notes/A", "Notes/B").unwrap();
        assert!(db.list_folder_pin_dirty().unwrap().is_empty());
    }

    #[test]
    fn a_listing_pins_by_label_id_whatever_the_folder_is_called_now() {
        let db = db_with(&[("Notes/Renamed by Apple", "L1"), ("Notes/Other", "L2")]);
        let n = db
            .apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L1".into(), "m1".into())], i64::MAX)
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(pinned(&db), vec!["Notes/Renamed by Apple"]);
        assert_eq!(db.folder_pin_remote_id("a", "Notes/Renamed by Apple").unwrap().as_deref(), Some("m1"));
        assert!(db.list_folder_pin_dirty().unwrap().is_empty(), "the remote never queues a push");
    }

    #[test]
    fn a_listing_pins_by_path() {
        let db = db_with(&[("Notes/A", "dir:A"), ("Notes/B", "dir:B")]);
        db.apply_remote_folder_pins("a", FolderPinKey::Path, &[("Notes/B".into(), ".meta/x.folderpin".into())], i64::MAX)
            .unwrap();
        assert_eq!(pinned(&db), vec!["Notes/B"]);
    }

    #[test]
    fn a_listing_unpins_what_it_no_longer_names() {
        let db = db_with(&[("Notes/A", "L1")]);
        db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L1".into(), "m1".into())], i64::MAX).unwrap();
        let n = db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[], i64::MAX).unwrap();
        assert_eq!(n, 1);
        assert!(pinned(&db).is_empty());
        assert_eq!(db.folder_pin_remote_id("a", "Notes/A").unwrap(), None);
    }

    #[test]
    fn a_recent_local_change_outranks_a_listing_that_may_predate_its_push() {
        let db = db_with(&[("Notes/A", "L1"), ("Notes/B", "L2")]);
        // Setup: B arrives pinned from another device.
        db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L2".into(), "m2".into())], i64::MAX).unwrap();
        // Pinned here and pushed — a listing read before that push lacks it.
        db.set_folder_pin("a", "Notes/A", true).unwrap();
        db.mark_folder_pin_pushed("a", "Notes/A", true, Some("m1")).unwrap();
        // Unpinned here and pushed — a listing read before that push still has it.
        db.set_folder_pin("a", "Notes/B", false).unwrap();
        db.mark_folder_pin_pushed("a", "Notes/B", false, None).unwrap();

        let horizon = now_ms() - 600_000;
        db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L2".into(), "m2".into())], horizon).unwrap();
        assert_eq!(pinned(&db), vec!["Notes/A"], "both local changes stand");

        // Past the horizon the listing is the truth again.
        db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L2".into(), "m2".into())], i64::MAX).unwrap();
        assert_eq!(pinned(&db), vec!["Notes/B"]);
    }

    #[test]
    fn a_listing_never_touches_a_pin_waiting_to_be_pushed() {
        let db = db_with(&[("Notes/A", "L1")]);
        db.set_folder_pin("a", "Notes/A", true).unwrap();
        db.apply_remote_folder_pins("a", FolderPinKey::LabelId, &[], i64::MAX).unwrap();
        assert_eq!(pinned(&db), vec!["Notes/A"]);
    }

    #[test]
    fn a_record_for_a_folder_this_device_has_not_pulled_is_ignored() {
        let db = db_with(&[("Notes/A", "L1")]);
        let n = db
            .apply_remote_folder_pins("a", FolderPinKey::LabelId, &[("L9".into(), "m9".into())], i64::MAX)
            .unwrap();
        assert_eq!(n, 0);
        assert!(pinned(&db).is_empty());
    }

    #[test]
    fn listings_stay_inside_their_account() {
        let db = db_with(&[("Notes/A", "L1")]);
        db.upsert_folder_from_remote("b", "Notes/A", "L1").unwrap();
        db.apply_remote_folder_pins("b", FolderPinKey::LabelId, &[("L1".into(), "m1".into())], i64::MAX).unwrap();
        assert!(pinned(&db).is_empty());
        assert_eq!(db.list_pinned_folders("b").unwrap(), vec!["Notes/A"]);
    }
}
