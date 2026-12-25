// SQLite local working replica for Jodd notes.
//
// Architecture note: this database is a LOCAL REPLICA, not a master. The
// source of truth is the model + sync rules across all replicas (this DB,
// Gmail, Apple Notes, iOS). When a write reaches Gmail successfully, that
// becomes the version other replicas eventually observe. A local write that
// hasn't synced yet is *also* a valid state for this replica — we just
// track that it's `dirty` until it's pushed.
//
// The state machine for each note:
//
//   clean        local matches remote (no pending push or pull)
//   dirty        local was edited; not yet pushed to Gmail
//   pull_needed  remote changed; not yet applied locally
//   conflict     local AND remote both changed since last sync — keep both
//
// remote_version is the last-known value of the vertical's opaque change
// token (`backend::Note::version` — Gmail: message id; Microsoft:
// lastModifiedDateTime; LocalFs: Date header), NOT necessarily a message id.
// Gmail's insert-then-trash pattern happens to make its id a sufficient
// version token, which is why this column carried "the id" for so long, but
// that is a Gmail property, not a property of remote_version itself — see
// `backend::Note::version` and `reconcile_one`'s `remote_changed` helper.
//
// `mark_pushed` stamps this column from `SavedNote::version` (a distinct
// value from the `id` it also writes) for exactly this reason: the push side
// has to agree with the pull side (`CachedNote::from_remote`, above) about
// what "the version" is, or the very next reconcile compares two different
// kinds of value and reads a no-op push as a remote change. See
// `SavedNote::version` and `Db::mark_pushed`.
//
// local_version is a monotonic local-edit counter. Compared against
// last_synced_at to determine `dirty` (any local edit after last sync).

use crate::provenance::{record_event_conn, Actor, EventKind};
use rusqlite::functions::FunctionFlags;
use rusqlite::{params, Connection, OptionalExtension, Result as SqlResult};
use serde::{Deserialize, Serialize};
use crate::provenance::{Tier, Trust};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

// `impl Db` is split across these child modules by area; each holds its own
// `impl Db { .. }` and reaches this file's types and helpers via `use super::*`.
mod ask_history;
mod attachments;
mod backup;
mod body;
mod curate;
mod derive;
mod folders;
mod jobs;
pub use jobs::{JobDone, JobRow, JobState, FROM_ENDED, FROM_PREVIEW, FROM_RUN};
mod fts;
mod migrate;
mod notes;
mod notes_lifecycle;
mod notes_sync;
mod pins;
mod folder_pins;
pub use folder_pins::FolderPinRow;
mod props;
mod push_blocks;
pub(crate) mod search;
mod tags;
mod transfers;
mod trust;
#[cfg(test)]
mod query_plans;
pub use attachments::AttachmentMeta;
use attachments::{prune_unreferenced_attachments_conn, upsert_attachment_conn};
pub use backup::{BackupRead, RestoreMapRow};
pub use body::{
    extract_hashtags, extract_wikilinks, normalize_tag, note_slug, remote_base_fp_for,
    tag_model_for_account, tags_for_account, tags_from_body_for,
};
pub(crate) use body::{
    decode_html_entities, extract_urls, extract_urls_decoded, is_tag_word_char, link_text,
    strip_html_to_text, uuid_short,
};
use body::{normalize_title, parse_link_key, slugify};
#[cfg(test)]
use body::{fnv1a32, tag_derivations};
pub(crate) use derive::props_from_body;
use derive::{
    local_version_conn, migrate_props_and_tasks, migrate_rederive_inline_object_tags,
    reconcile_citations_from_body_conn, reconcile_derived_from_body_conn,
    reconcile_edges_from_body_conn, rewrite_hashtag_in_body, rewrite_links_to_renamed_note_conn,
};
pub(crate) use fts::fts_phrase;
#[cfg(test)]
use fts::{fts_set_folder_sql, FTS_DELETE_SQL};
use fts::{
    folder_text_sql, fts_delete_conn, fts_index_conn, fts_index_title_body_conn,
    migrate_fts_folder_column, migrate_fts_rowid_map,
};
pub(crate) use notes::row_to_note;
use notes::NewNoteHistory;
pub use notes_lifecycle::{prune_horizon_for, prune_horizon_ms, PRUNE_GRACE_MS};
pub use notes_sync::{remote_pin_policy, RemotePin};
use transfers::{call_off_transfer_conn, transfers_where_conn};
pub use transfers::{
    NoteTransfer, TransferCallOff, TransferSettlement, TRANSFER_AWAITING_TARGET,
    TRANSFER_TARGET_SAFE,
};
pub use folders::{CachedFolder, FolderSyncState};
use folders::row_to_folder;
pub use search::PaletteNoteHit;
use migrate::classify_migrate_error;

/// Result of `Db::verify_note`: recorded, or refused because unseen
/// non-human content arrived after the chip the user was looking at.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "trust", rename_all = "snake_case")]
pub enum VerifyOutcome { Verified(Trust), Stale(Trust) }

/// One row in the local notes cache. Mirrors gmail::Note plus sync metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedNote {
    pub uuid: String,
    pub account_id: String,
    pub id: String, // remote Gmail message id (most recently known)
    pub title: String,
    pub body_html: String,
    pub date: String,                       // RFC 2822 Date header (last-modified)
    pub x_mail_created_date: Option<String>,
    pub label: String,

    // ─── Sync metadata ────────────────────────────────────────────────────
    pub local_version: i64,                 // monotonic counter, ticks on every local edit
    pub remote_version: Option<String>,     // vertical's Note::version at last known sync point (see module doc)
    pub sync_state: SyncState,
    pub last_synced_at: Option<i64>,        // ms since epoch
    pub last_local_modified_at: i64,        // ms since epoch
    pub last_remote_modified_at: Option<i64>, // ms since epoch — Date header parsed

    // ─── Jodd-managed pin state (synced via meta-label sidecar) ───────────
    //
    // Pin lives in the SQLite replica AND in a small Jodd-managed sidecar
    // message under the account's meta_label (see accounts::Account). The
    // sidecar exists so multiple Jodd instances signed into the same Gmail
    // account see the same pins; Apple Notes ignores the meta_label
    // entirely (it isn't under "Notes/").
    //
    // pinned          — canonical local value, drives sort and UI indicator.
    // meta_msg_id     — Gmail message id of the current sidecar, None when
    //                   no sidecar exists yet (never pinned, or unpinned
    //                   and the sidecar was trashed).
    // pin_dirty       — true when `pinned` has changed locally but the
    //                   sidecar hasn't been updated yet. Drained by the
    //                   sync worker via `list_pin_dirty`. Orthogonal to
    //                   `sync_state` (see SyncState type comment).
    pub pinned: bool,
    pub meta_msg_id: Option<String>,
    pub pin_dirty: bool,

    /// Why the last push of this note was refused **permanently** — i.e. why
    /// retrying it unchanged can never succeed. `None` for every note that is
    /// syncing normally, which is nearly all of them.
    ///
    /// Only meaningful alongside `sync_state = Dirty`: the row still holds
    /// unsent local content (that is what makes it dirty), it just has no
    /// route to the remote. Set by `push_one_dirty` (lib.rs) off
    /// `TransportError::Permanent`, cleared by any subsequent local edit and
    /// by the explicit `retry_blocked_push` command (one note). See migration #17 for
    /// why this is a column rather than a sixth `SyncState`.
    pub push_blocked_reason: Option<String>,
    /// The block above is the remote document's refusal, which no local edit
    /// can get past — the editor locks on it. Migration #20.
    pub push_blocked_by_remote: bool,

    // Tags have no equivalent sidecar state here — they live purely in the
    // `note_tags` join table, re-derived from the note body's inline
    // #hashtags on every write/pull (see `tags_from_body` /
    // `reconcile_tags_from_body_conn`). The `tags_meta_msg_id`/`tags_dirty`
    // columns from the old tag-sidecar mechanism still exist in the SQLite
    // schema (migrations #7/#8) but are no longer read or written by any
    // Rust code — left in place rather than dropped, since this codebase
    // has no DROP COLUMN precedent.
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Clean,
    Dirty,
    PullNeeded,
    Conflict,
    /// Locally deleted; waiting for the sync worker to trash on Gmail.
    /// After successful trash, the row is removed from the cache entirely.
    /// We don't immediately DROP because the user might be offline — the
    /// delete intent needs to survive until it can be propagated.
    DeletedPending,
}

// Pin dirtiness is tracked OUTSIDE of `sync_state` because the two are
// orthogonal: a row can be content-dirty AND pin-dirty at the same time
// (user edits the body, then toggles the pin, before the worker drains
// either). A single sync_state column couldn't express that without a
// combinatorial explosion. See the `pin_dirty` column added in migration
// #4 — true means "the sidecar for this note doesn't match SQLite's
// `pinned` column; worker must push." The push path is `labels.modify`
// equivalent (write/trash a sidecar message), independent of any content
// push the worker does for the same uuid in the same tick.

impl SyncState {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            SyncState::Clean => "clean",
            SyncState::Dirty => "dirty",
            SyncState::PullNeeded => "pull_needed",
            SyncState::Conflict => "conflict",
            SyncState::DeletedPending => "deleted_pending",
        }
    }
    fn from_str(s: &str) -> Self {
        match s {
            "dirty" => SyncState::Dirty,
            "pull_needed" => SyncState::PullNeeded,
            "conflict" => SyncState::Conflict,
            "deleted_pending" => SyncState::DeletedPending,
            _ => SyncState::Clean,
        }
    }
}

/// One edit `Db::write_ingest` applies to an existing source note.
#[derive(Debug, Clone)]
pub struct SourceUpdate {
    pub uuid: String,
    pub account_id: String,
    pub title: String,
    pub body_html: String,
    pub label: String,
    /// The row's `local_version` when the ingest looked it up: the update is
    /// a compare-and-swap against it (I5).
    pub expected_local_version: i64,
}

// The queries the sync worker runs every tick and the sidebar polls every
// few seconds, named so `db::query_plans` can EXPLAIN the exact text. Each
// holds the one database lock while it runs, and a full scan of `notes`
// reads every note body (they sit before the columns these filter on), so
// on a large cache a scan here is time the UI waits (2026-11-18: 2.3 s of a
// 45 s typing sample spent waiting on this lock).
pub(crate) const LIST_DIRTY_SQL: &str = "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                    label, local_version, remote_version, sync_state,
                    last_synced_at, last_local_modified_at, last_remote_modified_at,
                    pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
             FROM notes WHERE sync_state = 'dirty' AND push_blocked_reason IS NULL
             ORDER BY last_local_modified_at DESC";
pub(crate) const LIST_DELETED_PENDING_SQL: &str = "SELECT uuid, account_id, id, title, body_html, date, x_mail_created_date,
                    label, local_version, remote_version, sync_state,
                    last_synced_at, last_local_modified_at, last_remote_modified_at,
                    pinned, meta_msg_id, pin_dirty, push_blocked_reason, push_blocked_by_remote
             FROM notes n WHERE sync_state = 'deleted_pending'
               AND push_blocked_reason IS NULL
               AND NOT EXISTS (SELECT 1 FROM note_transfers t
                                WHERE t.source_account = n.account_id AND t.source_uuid = n.uuid
                                  AND t.state = 'awaiting_target')";
pub(crate) const PENDING_NOTES_SQL: &str = "SELECT COUNT(*) FROM notes WHERE account_id = ?1 AND sync_state = 'dirty'
                   AND push_blocked_reason IS NULL";
// A note blocked for its content, plus one blocked only for its pin: two
// disjoint counts rather than one OR, so each is read from an index.
pub(crate) const PENDING_BLOCKED_SQL: &str = "SELECT (SELECT COUNT(*) FROM notes WHERE account_id = ?1
                          AND push_blocked_reason IS NOT NULL)
                      + (SELECT COUNT(*) FROM notes WHERE account_id = ?1
                          AND pin_dirty = 1 AND pin_push_blocked_reason IS NOT NULL
                          AND push_blocked_reason IS NULL)
                      + (SELECT COUNT(*) FROM folders WHERE account_id = ?1
                          AND sync_state != 'clean' AND push_blocked_reason IS NOT NULL)";
pub(crate) const PENDING_DELETES_SQL: &str = "SELECT COUNT(*) FROM notes WHERE account_id = ?1 AND sync_state = 'deleted_pending'
                   AND push_blocked_reason IS NULL";
pub(crate) const PENDING_PINS_SQL: &str = "SELECT COUNT(*) FROM notes WHERE account_id = ?1 AND pin_dirty = 1
                   AND pin_push_blocked_reason IS NULL";
pub(crate) const PENDING_FOLDERS_SQL: &str = "SELECT COUNT(*) FROM folders WHERE account_id = ?1 AND sync_state != 'clean'
                   AND push_blocked_reason IS NULL";
pub(crate) const HAS_PENDING_SQL: &str = "SELECT
               (SELECT COUNT(*) FROM notes
                 WHERE account_id = ?1 AND sync_state = 'dirty'
                   AND push_blocked_reason IS NULL)
             + (SELECT COUNT(*) FROM notes
                 WHERE account_id = ?1 AND sync_state = 'deleted_pending'
                   AND push_blocked_reason IS NULL)
             + (SELECT COUNT(*) FROM notes WHERE account_id = ?1 AND pin_dirty = 1
                   AND pin_push_blocked_reason IS NULL)
             + (SELECT COUNT(*) FROM folders
                 WHERE account_id = ?1 AND sync_state != 'clean'
                   AND push_blocked_reason IS NULL)";

/// `n.label`'s last segment is `__Views__`: the note is a view (spec
/// 2026-11-19-properties-tasks-views §8.1), whose block is a query, not data
/// about the note. [`NOT_A_VIEW_SQL`] is its exact negation; keep them paired.
pub(crate) const IS_A_VIEW_SQL: &str =
    "(n.label = '__Views__' OR n.label LIKE '%/\\_\\_Views\\_\\_' ESCAPE '\\')";
pub(crate) const NOT_A_VIEW_SQL: &str =
    "n.label != '__Views__' AND n.label NOT LIKE '%/\\_\\_Views\\_\\_' ESCAPE '\\'";

/// `n.label`'s last segment is `__Templates__` (spec 2026-11-30 IA Blueprint §6.1).
/// [`NOT_A_TEMPLATE_SQL`] is its exact negation; keep them paired.
#[allow(dead_code)]
pub(crate) const IS_A_TEMPLATE_SQL: &str =
    "(n.label = '__Templates__' OR n.label LIKE '%/\\_\\_Templates\\_\\_' ESCAPE '\\')";
pub(crate) const NOT_A_TEMPLATE_SQL: &str =
    "n.label != '__Templates__' AND n.label NOT LIKE '%/\\_\\_Templates\\_\\_' ESCAPE '\\'";

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    /// The connection, under the one lock, for a read module that lives
    /// outside `db` (the view engine, `views::run`). Read-only by convention:
    /// writes belong in `db`, where the derived-table rules are kept.
    pub(crate) fn with_conn<R>(&self, f: impl FnOnce(&Connection) -> R) -> R {
        f(&self.conn.lock().unwrap())
    }
}

/// A pin sidecar push the backend refused permanently.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PinBlock {
    pub uuid: String,
    pub reason: String,
}

/// A folder push the backend refused permanently.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FolderBlock {
    pub path: String,
    pub reason: String,
}

/// Blocked pushes that have no field on the note the frontend holds
/// (`push_blocked_reason` does): pins and folders, migration 23.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SyncBlocks {
    pub pins: Vec<PinBlock>,
    pub folders: Vec<FolderBlock>,
}

/// Outstanding work the worker still owes the backend for one account.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PendingPushes {
    pub notes: usize,
    pub deletes: usize,
    pub pins: usize,
    /// Folder creates, renames and deletes. Present because
    /// `has_pending_pushes` counts them: without it an account whose only
    /// outstanding work is a renamed folder reports "0 left" while the worker
    /// correctly keeps it draining, and the number the user reads is a lie.
    pub folders: usize,
    /// Notes holding unsent local content that the worker has **stopped**
    /// trying to send, because the backend refused permanently.
    ///
    /// Deliberately NOT part of `notes`, and deliberately not counted by
    /// `has_pending_pushes`: these are not queued work the worker will get to,
    /// so folding them into "N left" would show a number that never goes down
    /// — the exact "finishing sync — 0 left" trap gotcha #6 records, inverted.
    /// They are still the user's unsynced data, so they need their own number
    /// rather than silence.
    ///
    /// Also counts a blocked pin (`pin_push_blocked_reason`, a note counted
    /// once however many of its pushes are blocked) and a blocked folder row
    /// (`folders.push_blocked_reason`) — the same kind of unsent change,
    /// excluded from `pins` / `folders` for the same reason.
    pub blocked: usize,
}

/// `AND n.account_id NOT IN (?k, ?k+1, …)`, or an empty string when there is
/// nothing to exclude.
///
/// Empty means empty: with every account active the SQL is byte-identical to
/// the pre-feature query, no extra clause and no extra binding. `search_notes`
/// runs on every navigation and CLAUDE.md edge #8 records that path being
/// deliberately left alone once already.
fn exclude_clause(exclude: &[String], first_param: usize) -> String {
    if exclude.is_empty() {
        return String::new();
    }
    let ph: Vec<String> = (0..exclude.len())
        .map(|i| format!("?{}", first_param + i))
        .collect();
    format!(" AND n.account_id NOT IN ({})", ph.join(", "))
}

/// One migration's body.
///
/// `Sql` is every migration through #18. `Rust` exists because migration #19
/// must read `accounts.json` to learn each account's backend kind, and that
/// lives outside the database entirely — it cannot be expressed as a SQL
/// string. A separate migration system running outside `migrate()` was
/// rejected: the `migrations` table would stop being the whole answer to
/// "what has been applied".
enum Step {
    Sql(&'static str),
    Rust(fn(&rusqlite::Connection) -> SqlResult<()>),
}

/// Every table whose PRIMARY KEY contains `account_id`.
///
/// `notes_fts` is deliberately absent even though it is an EIGHTH carrier
/// (`account_id UNINDEXED`, migration #10): its content is *derived* from
/// `notes`, so migration #19 re-derives it rather than UPDATEing it
/// (gotcha #4). A rewrite that stopped at these seven would leave every
/// search result pointing at an account id that no longer exists.
const ACCOUNT_ID_TABLES: &[&str] = &[
    "notes",
    "folders",
    "note_tags",
    "tag_tombstones",
    "attachments",
    "edges",
    "note_uuid_aliases",
];

/// Prefix on migration #19's fail-closed abort message.
///
/// `Step::Rust` can only fail as a `rusqlite::Error`, and every one of those
/// reaches `Db::open` as `DbOpenError::Sqlite` — which `.setup()` handles by
/// opening a fresh temp-dir cache, so a refusal to migrate would present to
/// the user as "all your notes are gone", once per launch, with one line in
/// the log. This marker is what lets [`classify_migrate_error`] hand the
/// caller a distinguishable error instead.
const ACCOUNT_ID_MIGRATION_ABORT: &str = "migration 19 aborted";

impl Db {
    /// Test-only / temp-dir path: identical to what `open()` did before
    /// at-rest encryption — plain, unencrypted SQLite, no keychain access.
    /// Test fixtures in this crate and in `jodd-mcp` call this explicitly
    /// instead of `open()` so test runs never touch the real OS keychain
    /// or pay migration cost. See docs/superpowers/specs/2026-08-13-at-rest-encryption-design.md
    /// (Open questions #1: "Test/temp-dir DBs don't need real key management").
    pub fn open_unencrypted(app_data_dir: &PathBuf) -> SqlResult<Self> {
        std::fs::create_dir_all(app_data_dir).ok();
        let db_path = app_data_dir.join("jodd.sqlite3");
        let conn = Connection::open(&db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 5000;",
        )?;
        install_sql_functions(&conn)?;
        let db = Db { conn: Mutex::new(conn) };
        db.migrate()?;
        db.fts_backfill_if_empty()?;
        db.migrate_tags_to_body()?;
        db.edges_backfill_if_empty()?;
        Ok(db)
    }

    /// Open (or create) the cache database, encrypted at rest via SQLCipher.
    /// `app_data_dir` is the Tauri app's user-data directory — `~/Library/
    /// Application Support/jodd` on macOS, `%APPDATA%/jodd` on Windows.
    ///
    /// On a fresh install, generates a new key and creates a fresh encrypted
    /// database. On an existing plaintext install, runs the one-time
    /// migration first. On an existing encrypted install, opens normally —
    /// a stored key that doesn't decrypt the file surfaces as
    /// `DbOpenError::KeyMismatchOrCorrupt`, which the caller (see
    /// `lib.rs`'s `.setup()`) must offer account re-indexing for, not treat
    /// as a generic fatal error.
    pub fn open(app_data_dir: &PathBuf) -> Result<Self, crate::db_crypto::DbOpenError> {
        use crate::db_crypto::{self, DbOpenError};

        std::fs::create_dir_all(app_data_dir).ok();
        let db_path = app_data_dir.join("jodd.sqlite3");
        let backup_path = app_data_dir.join("jodd.sqlite3.plaintext-backup");
        let tmp_path = app_data_dir.join("jodd.sqlite3.encrypting");

        // Resume an interrupted migration BEFORE anything else. Migration
        // renames original→backup then tmp→original; if the process dies
        // between those two renames there is no `jodd.sqlite3` at all, and
        // the naive reading is "fresh install" — which silently creates an
        // empty DB while every note sits in `.plaintext-backup` with nothing
        // pointing at it. A backup with no canonical DB can only mean an
        // interrupted migration, so put it back and let migration re-run
        // (which now also clears any stale `.encrypting` tmp file).
        if !db_path.exists() && backup_path.exists() {
            let _ = std::fs::remove_file(&tmp_path);
            std::fs::rename(&backup_path, &db_path).map_err(|e| {
                DbOpenError::Migration(format!("resume interrupted migration: {e}"))
            })?;
        }

        // A file that exists, is non-empty, and is NOT plaintext SQLite is an
        // already-encrypted database.
        let existing_encrypted_db = db_path
            .metadata()
            .map(|m| m.len() > 0)
            .unwrap_or(false)
            && !db_crypto::is_plaintext_sqlite(&db_path);

        let key_hex = match db_crypto::load_key_hex() {
            Ok(Some(existing)) => existing,
            // A failed keychain READ must never fall through to minting a new
            // key: that would overwrite a good entry and leave the existing
            // encrypted DB permanently undecryptable.
            Err(e) => return Err(DbOpenError::Keychain(e)),
            Ok(None) => {
                if existing_encrypted_db {
                    // Contradiction: an encrypted DB exists but the keychain
                    // says no key was ever stored. Minting a fresh key here
                    // would guarantee the file can never be decrypted again.
                    return Err(DbOpenError::Keychain(format!(
                        "{} exists and appears encrypted, but no DB key could be read \
                         from the keychain — refusing to mint a fresh key over it. \
                         Restore the keychain entry, or move the file aside to start \
                         over with an empty cache.",
                        db_path.display()
                    )));
                }
                let fresh = db_crypto::generate_key_hex();
                db_crypto::save_key_hex(&fresh).map_err(DbOpenError::Keychain)?;
                fresh
            }
        };

        let mut migrated = false;
        if db_path.exists() && db_crypto::is_plaintext_sqlite(&db_path) {
            db_crypto::migrate_plaintext_to_encrypted(&db_path, &key_hex)
                .map_err(DbOpenError::Migration)?;
            migrated = true;
        }

        let conn = db_crypto::open_encrypted(&db_path, &key_hex)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 5000;",
        )?;
        install_sql_functions(&conn)?;
        let db = Db { conn: Mutex::new(conn) };
        // `classify_migrate_error`, not `?`: migration #19's fail-closed abort
        // must not reach `.setup()` as a generic `Sqlite` error, whose handler
        // opens an empty temp-dir cache and leaves the user's real one
        // unreachable with no way to tell why.
        db.migrate().map_err(classify_migrate_error)?;
        db.fts_backfill_if_empty()?;
        db.migrate_tags_to_body()?;
        db.edges_backfill_if_empty()?;

        // Retention policy for the plaintext backup (finding #4): keeping a
        // full plaintext copy of every note on disk forever would undo the
        // point of encrypting at rest. Delete it — but only HERE, once the
        // freshly-encrypted DB has proven it opens, decrypts, and survives
        // every app-level migration/backfill above. Deleting right after the
        // sqlcipher_export step instead would throw away the only recoverable
        // copy if the export produced a subtly corrupt database. Best-effort:
        // a failed unlink is a warning, never a failed launch.
        if migrated {
            if let Err(e) = std::fs::remove_file(&backup_path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    crate::log!(
                        "[db] could not delete plaintext backup {}: {e} — it still \
                         contains unencrypted notes and should be removed manually",
                        backup_path.display()
                    );
                }
            }
        }
        Ok(db)
    }

}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests_open_encryption {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn open_generates_a_key_and_encrypts_a_fresh_install() {
        crate::secrets::init().expect("credential store must initialize");
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();

        let _db = Db::open(&path).expect("fresh install must open cleanly");
        let db_file = path.join("jodd.sqlite3");
        assert!(!crate::db_crypto::is_plaintext_sqlite(&db_file), "fresh DB must be encrypted");
        assert!(
            crate::db_crypto::load_key_hex().expect("key read must not error").is_some(),
            "a key must have been persisted"
        );
        crate::db_crypto::delete_test_key();
    }

    #[test]
    fn open_migrates_an_existing_plaintext_db() {
        crate::secrets::init().expect("credential store must initialize");
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let db_file = path.join("jodd.sqlite3");
        // Create a plaintext DB the old way, bypassing Db::open entirely.
        Connection::open(&db_file).unwrap().execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        assert!(crate::db_crypto::is_plaintext_sqlite(&db_file));

        let _db = Db::open(&path).expect("migration must succeed");
        assert!(!crate::db_crypto::is_plaintext_sqlite(&db_file), "must be encrypted after open()");
        // The plaintext backup is deleted once the encrypted DB has proven it
        // opens and passes its own migrations — keeping it would leave a full
        // unencrypted copy of every note on disk forever.
        assert!(
            !path.join("jodd.sqlite3.plaintext-backup").exists(),
            "plaintext backup must not survive a fully successful migration"
        );
        crate::db_crypto::delete_test_key();
    }

    /// Finding #1: a keychain read that FAILS (as opposed to "no entry") must
    /// never lead to minting a fresh key over an existing encrypted DB.
    #[test]
    fn open_refuses_to_mint_a_fresh_key_over_an_existing_encrypted_db() {
        crate::secrets::init().expect("credential store must initialize");
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let db_file = path.join("jodd.sqlite3");

        // An encrypted DB written with a key that is NOT in the keychain,
        // standing in for "the key could not be read".
        let orphan_key = crate::db_crypto::generate_key_hex();
        {
            let conn = Connection::open(&db_file).unwrap();
            conn.execute_batch(&format!(
                "PRAGMA key = \"x'{orphan_key}'\"; CREATE TABLE t (x INTEGER);"
            ))
            .unwrap();
        }
        crate::db_crypto::delete_test_key();

        match Db::open(&path) {
            Err(crate::db_crypto::DbOpenError::Keychain(msg)) => {
                assert!(msg.contains("appears encrypted"), "unexpected message: {msg}");
            }
            Err(other) => panic!("expected DbOpenError::Keychain, got {other}"),
            Ok(_) => panic!("expected DbOpenError::Keychain, but open() succeeded"),
        }
        // And the file is untouched — no fresh key was written over it.
        assert!(crate::db_crypto::open_encrypted(&db_file, &orphan_key).is_ok());
    }

    /// Finding #5: dying between migration's two renames leaves only a
    /// `.plaintext-backup`. That must be resumed, not read as a fresh install.
    #[test]
    fn open_resumes_a_migration_interrupted_between_the_two_renames() {
        crate::secrets::init().expect("credential store must initialize");
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let backup = path.join("jodd.sqlite3.plaintext-backup");
        {
            let conn = Connection::open(&backup).unwrap();
            conn.execute_batch("CREATE TABLE marker (x INTEGER); INSERT INTO marker VALUES (5);")
                .unwrap();
        }
        // A stale partial tmp file from the crashed attempt, too (finding #6).
        {
            let conn = Connection::open(path.join("jodd.sqlite3.encrypting")).unwrap();
            conn.execute_batch("CREATE TABLE marker (x INTEGER);").unwrap();
        }

        let db = Db::open(&path).expect("interrupted migration must resume");
        let value: i64 = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT x FROM marker", [], |r| r.get(0))
            .expect("the user's data must survive, not be replaced by an empty DB");
        assert_eq!(value, 5);
        crate::db_crypto::delete_test_key();
    }

    #[test]
    fn open_unencrypted_never_touches_the_keychain_or_encrypts() {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let _db = Db::open_unencrypted(&path).expect("must open cleanly");
        let db_file = path.join("jodd.sqlite3");
        assert!(crate::db_crypto::is_plaintext_sqlite(&db_file), "open_unencrypted must stay plaintext");
    }
}

/// Register the SQL functions the queries depend on. Called on every
/// connection `Db` opens (both constructors).
///
/// `jodd_uuid_short(text)` is `uuid_short` itself, so a `[[slug-<8hex>]]` link
/// resolves identically in Rust and in SQL. The SQL it replaced,
/// `substr(lower(replace(uuid,'-','')),1,8)`, only agrees for a plain UUID: a
/// Microsoft uuid is an internetMessageId (`<AM0PR…@…>`), which `uuid_short`
/// hashes whole and that expression cut to its first characters.
fn install_sql_functions(conn: &Connection) -> SqlResult<()> {
    conn.create_scalar_function(
        "jodd_uuid_short",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let uuid: Option<String> = ctx.get(0)?;
            Ok(uuid.map(|u| uuid_short(&u)).unwrap_or_default())
        },
    )
}

/// SQL: note `n` also answers for the short id of every uuid it was rekeyed
/// from. A link written before a note's create push carries the
/// placeholder's short id, and the push rekeys the row (gotcha #16) — on
/// Microsoft to an internetMessageId whose short id is a hash, so the old
/// link matches nothing unless the forwarding address is consulted. Chains
/// are collapsed on write (`rekey_note_uuid`), so one hop is every hop.
/// `id` is the SQL expression holding the short id being matched.
fn alias_short_id_matches(id: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM note_uuid_aliases a
                 WHERE a.account_id = n.account_id AND a.new_uuid = n.uuid
                   AND jodd_uuid_short(a.old_uuid) = {id})"
    )
}

#[cfg(test)]
mod tests_sqlcipher_backend {
    use rusqlite::Connection;

    #[test]
    fn sqlite_backend_supports_sqlcipher_pragmas() {
        let conn = Connection::open_in_memory().unwrap();
        let version: String = conn
            .query_row("PRAGMA cipher_version;", [], |r| r.get(0))
            .expect("PRAGMA cipher_version must return a value on a SQLCipher-enabled build");
        assert!(!version.is_empty(), "cipher_version was empty");
    }
}

#[cfg(test)]
mod actor_recording_tests {
    /// Every statement that advances local_version lives in an enclosing fn that
    /// either records an event or is listed as covered by rule 2b (spec §3.3).
    /// The scan covers the WHOLE file — production code continues after test
    /// modules — and skips only fns directly marked `#[test]` / `#[cfg(test)]`.
    #[test]
    fn every_local_version_bump_is_accounted_for() {
        const RECORDS: &[&str] = &["apply_local_edit_tx", "move_notes_batch", "rewrite_tag_in_bodies", "rewrite_links_to_renamed_note_conn", "apply_remote_append_merge"];
        const RULE_2B: &[&str] = &["bump_local_version", "migrate_tags_to_body"];
        // Every file `impl Db` lives in — a child module left out here is a
        // bump this guard cannot see.
        let src = [
            include_str!("db.rs"),
            include_str!("db/ask_history.rs"),
            include_str!("db/attachments.rs"),
            include_str!("db/backup.rs"),
            include_str!("db/body.rs"),
            include_str!("db/curate.rs"),
            include_str!("db/derive.rs"),
            include_str!("db/folder_pins.rs"),
            include_str!("db/folders.rs"),
            include_str!("db/fts.rs"),
            include_str!("db/migrate.rs"),
            include_str!("db/notes.rs"),
            include_str!("db/notes_lifecycle.rs"),
            include_str!("db/notes_sync.rs"),
            include_str!("db/pins.rs"),
            include_str!("db/props.rs"),
            include_str!("db/push_blocks.rs"),
            include_str!("db/search.rs"),
            include_str!("db/tags.rs"),
            include_str!("db/transfers.rs"),
            include_str!("db/trust.rs"),
        ]
        .join("\n");
        let lines: Vec<&str> = src.lines().collect();
        let fn_name = |l: &str| -> Option<String> {
            let t = l.trim_start();
            let at = ["fn ", "pub fn ", "pub(crate) fn ", "pub(super) fn ", "async fn ", "pub async fn "]
                .iter()
                .find_map(|p| t.strip_prefix(p))?;
            Some(at.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect())
        };
        let mut seen = std::collections::HashSet::new();
        let mut unlisted = vec![];
        for (i, line) in lines.iter().enumerate() {
            if !line.contains("local_version = local_version + 1") {
                continue;
            }
            let fn_line = (0..=i).rev().find(|&j| fn_name(lines[j]).is_some()).expect("a bump outside any fn");
            let name = fn_name(lines[fn_line]).unwrap();
            let is_test = lines[fn_line.saturating_sub(3)..fn_line]
                .iter()
                .any(|l| l.trim() == "#[test]" || l.trim() == "#[cfg(test)]");
            if is_test {
                continue;
            }
            seen.insert(name.clone());
            if !RECORDS.contains(&name.as_str()) && !RULE_2B.contains(&name.as_str()) {
                unlisted.push(name);
            }
        }
        assert!(unlisted.is_empty(), "local_version advanced in {unlisted:?} without an event or a rule-2b listing (spec §3.3)");
        for n in RECORDS.iter().chain(RULE_2B) {
            assert!(seen.contains(*n), "{n} no longer bumps local_version (renamed?) — the guard would pass vacuously");
        }
    }

    /// A note's props and tasks are derived from its body exactly as its tags
    /// are, so every function that deletes `note_tags` rows must clear
    /// `note_props` and `task_items` too (spec §5.3) — or a deleted note's
    /// "due" row keeps showing in a view. Same scan as the version-bump guard
    /// above: the WHOLE source, skipping `#[test]` fns.
    #[test]
    fn every_note_tags_delete_also_clears_props_and_tasks() {
        // Fns that delete note_tags rows WITHOUT meaning "the note's derived
        // data is gone", each with its reason.
        const EXEMPT: &[(&str, &str)] = &[
            // Removes one tag, not the note's derivations.
            ("remove_tag", "single tag"),
            // The tags half of a full-replace derivation; the props half is
            // `reconcile_props_and_tasks_conn`, and migration 25 calls this
            // alone because it runs before `note_props` exists.
            ("reconcile_tags_from_body_conn", "replace, not delete"),
        ];
        let src = [
            include_str!("db.rs"),
            include_str!("db/ask_history.rs"),
            include_str!("db/attachments.rs"),
            include_str!("db/backup.rs"),
            include_str!("db/body.rs"),
            include_str!("db/curate.rs"),
            include_str!("db/derive.rs"),
            include_str!("db/folder_pins.rs"),
            include_str!("db/folders.rs"),
            include_str!("db/fts.rs"),
            include_str!("db/migrate.rs"),
            include_str!("db/notes.rs"),
            include_str!("db/notes_lifecycle.rs"),
            include_str!("db/notes_sync.rs"),
            include_str!("db/pins.rs"),
            include_str!("db/props.rs"),
            include_str!("db/push_blocks.rs"),
            include_str!("db/search.rs"),
            include_str!("db/tags.rs"),
            include_str!("db/transfers.rs"),
            include_str!("db/trust.rs"),
        ]
        .join("\n");
        let lines: Vec<&str> = src.lines().collect();
        let fn_name = |l: &str| -> Option<String> {
            let t = l.trim_start();
            let at = ["fn ", "pub fn ", "pub(crate) fn ", "pub(super) fn ", "async fn ", "pub async fn "]
                .iter()
                .find_map(|p| t.strip_prefix(p))?;
            Some(at.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect())
        };
        // A fn's body runs from its signature to the next fn signature at the
        // same or lower indent (nested closures never start with `fn `).
        let body_of = |fn_line: usize| -> String {
            let indent = |l: &str| l.len() - l.trim_start().len();
            let base = indent(lines[fn_line]);
            let end = (fn_line + 1..lines.len())
                .find(|&j| fn_name(lines[j]).is_some() && indent(lines[j]) <= base)
                .unwrap_or(lines.len());
            lines[fn_line..end].join("\n")
        };
        let mut seen_exempt = std::collections::HashSet::new();
        let mut checked = 0;
        let mut missing = vec![];
        for (i, line) in lines.iter().enumerate() {
            if !line.contains("DELETE FROM note_tags") {
                continue;
            }
            let fn_line = (0..=i).rev().find(|&j| fn_name(lines[j]).is_some()).expect("a delete outside any fn");
            let name = fn_name(lines[fn_line]).unwrap();
            let is_test = lines[fn_line.saturating_sub(3)..fn_line]
                .iter()
                .any(|l| l.trim() == "#[test]" || l.trim() == "#[cfg(test)]");
            if is_test {
                continue;
            }
            if EXEMPT.iter().any(|(n, _)| *n == name) {
                seen_exempt.insert(name);
                continue;
            }
            checked += 1;
            let body = body_of(fn_line);
            for table in ["note_props", "task_items"] {
                if !body.contains(&format!("DELETE FROM {table}")) {
                    missing.push(format!("{name} (no DELETE FROM {table})"));
                }
            }
        }
        assert!(missing.is_empty(), "deletes note_tags without clearing its derived rows (spec §5.3): {missing:?}");
        assert!(checked >= 6, "the scan found only {checked} note_tags deletes — the guard would pass vacuously");
        for (n, _) in EXEMPT {
            assert!(seen_exempt.contains(*n), "{n} no longer deletes note_tags (renamed?) — drop it from EXEMPT");
        }
    }
}

