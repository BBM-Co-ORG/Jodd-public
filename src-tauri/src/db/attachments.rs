//! Attachment storage and pruning over the `attachments` table.
//! Split out of `db.rs`.

use super::*;

/// An attachment row without its bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachmentMeta {
    pub content_id: String,
    pub mime_type: String,
    pub filename: Option<String>,
    pub x_apple_part_url: Option<String>,
}

pub(super) fn upsert_attachment_conn(
    conn: &Connection,
    account_id: &str,
    note_uuid: &str,
    att: &crate::backend::gmail::wire::Attachment,
) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO attachments
            (account_id, note_uuid, content_id, mime_type, filename, x_apple_part_url, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(account_id, note_uuid, content_id) DO UPDATE SET
            mime_type = excluded.mime_type,
            filename = excluded.filename,
            x_apple_part_url = excluded.x_apple_part_url,
            data = excluded.data",
        params![
            account_id,
            note_uuid,
            att.content_id,
            att.mime_type,
            att.filename,
            att.x_apple_part_url,
            att.data,
        ],
    )?;
    Ok(())
}

pub(super) fn prune_unreferenced_attachments_conn(
    conn: &Connection,
    account_id: &str,
    note_uuid: &str,
    keep_cids: &[String],
) -> SqlResult<()> {
    let mut stmt = conn.prepare(
        "SELECT content_id FROM attachments WHERE account_id = ?1 AND note_uuid = ?2",
    )?;
    let existing: Vec<String> = stmt
        .query_map(params![account_id, note_uuid], |r| r.get(0))?
        .collect::<SqlResult<Vec<_>>>()?;
    for cid in existing {
        if !keep_cids.iter().any(|k| k == &cid) {
            conn.execute(
                "DELETE FROM attachments WHERE account_id = ?1 AND note_uuid = ?2 AND content_id = ?3",
                params![account_id, note_uuid, cid],
            )?;
        }
    }
    Ok(())
}

impl Db {
    /// Persist one inline attachment for a note. Upsert (insert-or-replace by
    /// content_id) — additive: a read never DELETES attachments, because Gmail's
    /// eventual consistency could transiently omit a part and we must not drop
    /// the cached bytes. Orphan rows (cid no longer referenced by any body) are
    /// harmless and pruned separately if needed.
    pub fn upsert_attachment(
        &self,
        account_id: &str,
        note_uuid: &str,
        att: &crate::backend::gmail::wire::Attachment,
    ) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        upsert_attachment_conn(&conn, account_id, note_uuid, att)
    }

    /// Load every stored attachment for a note (used by the save path to
    /// re-emit them, and later by the editor to render them).
    pub fn list_attachments(
        &self,
        account_id: &str,
        note_uuid: &str,
    ) -> SqlResult<Vec<crate::backend::gmail::wire::Attachment>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT content_id, mime_type, filename, x_apple_part_url, data
             FROM attachments WHERE account_id = ?1 AND note_uuid = ?2
             ORDER BY content_id",
        )?;
        let rows = stmt.query_map(params![account_id, note_uuid], |r| {
            Ok(crate::backend::gmail::wire::Attachment {
                content_id: r.get(0)?,
                mime_type: r.get(1)?,
                filename: r.get(2)?,
                x_apple_part_url: r.get(3)?,
                data: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// One attachment's bytes, under its own short lock. `None` when the row
    /// is gone (the note was edited or deleted since a snapshot listed it).
    pub fn attachment_bytes(&self, account_id: &str, uuid: &str, content_id: &str) -> SqlResult<Option<Vec<u8>>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT data FROM attachments WHERE account_id = ?1 AND note_uuid = ?2 AND content_id = ?3",
            params![account_id, uuid, content_id],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn attachment_by_cid(&self, account_id: &str, uuid: &str, content_id: &str) -> SqlResult<Option<crate::backend::gmail::wire::Attachment>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT content_id, mime_type, filename, x_apple_part_url, data FROM attachments
             WHERE account_id = ?1 AND note_uuid = ?2 AND content_id = ?3",
            params![account_id, uuid, content_id],
            |r| {
                Ok(crate::backend::gmail::wire::Attachment {
                    content_id: r.get(0)?,
                    mime_type: r.get(1)?,
                    filename: r.get(2)?,
                    x_apple_part_url: r.get(3)?,
                    data: r.get(4)?,
                })
            },
        )
        .optional()
    }
}
