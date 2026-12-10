//! Extracted behavior; transport and transaction contracts are unchanged.
use super::*;

// ─── Background sync worker ──────────────────────────────────────────────────
//
// Scans the SQLite replica for rows that need to be propagated to Gmail
// (sync_state IN ('dirty', 'deleted_pending')) and tries each one. Loops
// forever with a small interval. Designed to be resilient:
//   - If the network is down, push fails → row stays dirty → retried next cycle
//   - If a token has expired, ensure_token refreshes via the keychain RT
//   - If save_note fails for a permanent reason (e.g. invalid label),
//     we log and move on — the row stays dirty so the user has a chance
//     to fix it. We DON'T silently lose data by marking clean on failure.
//
// Future hardening:
//   - Exponential backoff per uuid on repeated failures
//   - Emit "sync-status" events for the UI to show "1 unsynced" etc.
//   - Coalesce rapid edits to the same uuid (push only the latest version)

/// Milliseconds a content-dirty note must be quiet (no local edit) before the
/// worker pushes it — debounces autosave churn. See
/// docs/superpowers/specs/2026-07-21-debounce-note-push-design.md.
pub(super) const PUSH_SETTLE_MS: i64 = 5_000;

/// Upper bound on how long an already-synced note may keep deferring while it
/// is edited nonstop; past this it is force-pushed once so other devices/Apple
/// don't go stale. Never-synced notes are exempt (SQLite is the source of
/// truth and survives restart), so they push only via the settle branch.
pub(super) const MAX_DEFER_MS: i64 = 60_000;

/// Should this content-dirty note be pushed to Gmail on the current tick?
/// `settled` = the user has paused editing for at least `settle_ms`.
/// `overdue` = it has been at least `max_defer_ms` since the last successful
/// push (only meaningful once the note has been synced at all).
pub(super) fn note_push_due(
    now_ms: i64,
    last_local_modified_at: i64,
    last_synced_at: Option<i64>,
    settle_ms: i64,
    max_defer_ms: i64,
) -> bool {
    let settled = now_ms - last_local_modified_at >= settle_ms;
    let overdue = matches!(last_synced_at, Some(s) if now_ms - s >= max_defer_ms);
    settled || overdue
}

pub(super) const SYNC_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// RAII guard for one `(account_id, uuid)` entry in `AppState.pushing`.
///
/// `push_one_dirty` needs to extend the in-flight-push marker to a note's
/// NEW uuid partway through the function, when a create on the Microsoft
/// backend rekeys the row — see the call site below. Two fallible steps
/// (`rekey_note_uuid`, `mark_pushed`) sit between that insert and the point
/// where the entry would naturally come out, and an early `?` on either one
/// would return past a bare `.remove(...)` call, leaking the entry forever.
/// A leaked entry makes `reconcile_one` treat every future remote change to
/// that uuid as "our own in-flight push" and silently ignore it — the
/// self-induced false-conflict race fixed in a693d11, reopened by a partial
/// insert with no matching remove. Tying the removal to `Drop` instead makes
/// every exit path — a normal return, an early `?`, even a panic — release
/// the entry, with no second call site to keep in sync with the first.
pub(super) struct PushingGuard<'a> {
    pushing: &'a Mutex<std::collections::HashSet<(String, String)>>,
    key: (String, String),
}

impl<'a> PushingGuard<'a> {
    fn new(pushing: &'a Mutex<std::collections::HashSet<(String, String)>>, key: (String, String)) -> Self {
        pushing.lock().unwrap().insert(key.clone());
        Self { pushing, key }
    }
}

impl Drop for PushingGuard<'_> {
    fn drop(&mut self) {
        self.pushing.lock().unwrap().remove(&self.key);
    }
}

#[cfg(test)]
mod pushing_guard_tests {
    use super::*;

    #[test]
    fn releases_on_normal_drop() {
        let pushing: Mutex<std::collections::HashSet<(String, String)>> = Mutex::new(Default::default());
        let key = ("acct".to_string(), "new-uuid".to_string());
        {
            let _guard = PushingGuard::new(&pushing, key.clone());
            assert!(pushing.lock().unwrap().contains(&key), "insert must happen on construction");
        }
        assert!(!pushing.lock().unwrap().contains(&key), "drop must release the entry");
    }

    /// The exact shape of the leak this guard exists to prevent: a fallible
    /// step between insert and the natural removal point returns early via
    /// `?`. Without RAII, that `?` skips a bare `.remove(...)` call and the
    /// entry survives forever — reopening a693d11.
    #[test]
    fn releases_on_early_return_via_question_mark() {
        let pushing: Mutex<std::collections::HashSet<(String, String)>> = Mutex::new(Default::default());
        let key = ("acct".to_string(), "new-uuid".to_string());

        fn fallible_step(
            pushing: &Mutex<std::collections::HashSet<(String, String)>>,
            key: (String, String),
        ) -> Result<(), String> {
            let _guard = PushingGuard::new(pushing, key);
            Err("simulated rekey_note_uuid/mark_pushed failure".to_string())?;
            Ok(())
        }

        let res = fallible_step(&pushing, key.clone());
        assert!(res.is_err(), "the simulated failure must actually propagate");
        assert!(
            !pushing.lock().unwrap().contains(&key),
            "an early ? return must not leak the pushing entry"
        );
    }
}

/// Whether a `TransportError::NotFound` from a content push means "the
/// remote object is genuinely gone" rather than a transient hiccup worth
/// retrying.
///
/// Gated on `SaveSemantics::InPlaceUpdateNeedsExplicitMove`, not just
/// `was_create` — a backend with `RelocatesOnContentPush` semantics (Gmail
/// today) can and does reach a `NotFound` on a content push: Gmail's
/// `classify_str` (`backend/gmail/transport.rs`) substring-matches any HTTP
/// 404 embedded in `save_note_full`'s error string, regardless of why the
/// 404 happened. There, `NotFound` is not evidence the note is gone (the
/// insert failed — the old message is untouched), so dropping the row would
/// destroy an unpushed edit for no reason. On an `InPlaceUpdateNeedsExplicit
/// Move` backend (Microsoft) it IS that evidence, because `save_note_full`
/// PATCHes an existing id in place; a 404 there really is "this id no longer
/// exists." Within that gate, only true for an UPDATE (`was_create ==
/// false`, i.e. there was an existing remote id the PATCH 404'd against) — a
/// CREATE 404ing means the destination FOLDER vanished, a different and much
/// rarer failure this fix does not attempt to characterise.
///
/// Takes `Option<SaveSemantics>` rather than `Option<BackendKind>` — reading
/// this decision straight off `Capabilities` (via `push_one_dirty`'s
/// `save_semantics` local) rather than re-deriving it from a raw
/// `backend_kind == Microsoft` check is the fix itself: a future backend
/// declares its semantics once, in `Capabilities::for_backend`, instead of
/// this function (and the move-dispatch gate below it) each needing their
/// own `== Microsoft` updated by hand. See `push_one_dirty`'s call site for
/// the full reasoning (Microsoft fix 3, whole-branch review 2026-08-15;
/// Gmail gate, pre-merge review 2026-08-15; `Capabilities` routing, altitude
/// fix 8).
pub(super) fn not_found_means_deleted_remotely(save_semantics: Option<backend::SaveSemantics>, was_create: bool) -> bool {
    use backend::SaveSemantics::*;
    // An exhaustive match with no wildcard arm, so a fifth backend's semantics
    // cannot inherit an answer by default. The failure is silent in both
    // directions: answering `true` for a REPLACE-shaped save destroys an
    // unpushed edit over an unrelated 404, and answering `false` for a
    // PATCH-shaped one retries a note the user deleted on another device until
    // the account can never be drained (gotcha #2).
    !was_create
        && match save_semantics {
            Some(InPlaceUpdateNeedsExplicitMove) | Some(InPlaceUpdateIncludingMove) => true,
            Some(RelocatesOnContentPush) | None => false,
        }
}

/// Whether this backend's content push leaves the note's FOLDER to a separate
/// `Transport::move_note` call at all.
///
/// The companion to [`not_found_means_deleted_remotely`], and split out for
/// the same reason: `push_one_dirty` needs a live `tauri::State` and cannot be
/// unit-tested, so the decision lives where a test can reach it. Exhaustive,
/// with no wildcard arm — a fifth backend must say which shape its save is,
/// and both wrong answers are silent. Dispatching a move a backend does not
/// need is a second write against a version token the first write just bumped;
/// NOT dispatching one a backend does need leaves the remote note in its old
/// folder forever while the cache believes it moved.
pub(super) fn push_needs_explicit_move_dispatch(
    save_semantics: Option<backend::SaveSemantics>,
    was_create: bool,
) -> bool {
    use backend::SaveSemantics::*;
    // A CREATE already lands in the right folder on every backend — there is
    // nothing to move.
    !was_create
        && match save_semantics {
            Some(InPlaceUpdateNeedsExplicitMove) => true,
            Some(RelocatesOnContentPush) | Some(InPlaceUpdateIncludingMove) | None => false,
        }
}

/// Whether `push_one_dirty` must issue an explicit `Transport::move_note`
/// after a content push, given the label Jodd last confirmed the remote
/// holds (`remote_label`, `None` meaning "never confirmed") and the label
/// the row currently wants (`current_label`). `None` safely defaults to "no
/// move" rather than firing spuriously — see `push_one_dirty`'s call site
/// for why that gap is bounded and self-healing (Microsoft fix 2,
/// whole-branch review 2026-08-15).
pub(super) fn note_needs_explicit_move(remote_label: Option<&str>, current_label: &str) -> bool {
    remote_label.is_some_and(|prev| prev != current_label)
}

/// What `push_one_dirty` should do with a dirty row, given what this backend
/// can write and whether the row is a CREATE.
///
/// **iCloud is why this exists.** Every other backend's `writes.notes` covers
/// content edit AND move/delete/restore in one bit, so `push_one_dirty`
/// always attempted a content push and it was always right to. iCloud's live
/// pass (2026-08-24) proved the two are independent there: move/trash/
/// restore never send `TextDataEncrypted` and are measured safe;
/// `save_note_full` refuses almost every note (`WRITABLE: 0/776`, per-
/// character CRDT identity). A dirty row can only reach here on such a
/// backend via `move_notes_batch` — the editor itself is read-only when
/// `writes.notes` is false (`canWriteAccount`, notes.ts) — so every such row
/// is, by construction, a label-only change with nothing new to send.
///
/// `MoveOnly` is refused for a CREATE: relocating an object that does not
/// exist yet is meaningless, and a backend that cannot write content cannot
/// originate a note at all.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DirtyPushKind { Content, MoveOnly, Unsupported }

pub(super) fn dirty_push_kind(writes: backend::Writes, was_create: bool) -> DirtyPushKind {
    if writes.notes {
        DirtyPushKind::Content
    } else if !was_create && writes.relocate {
        DirtyPushKind::MoveOnly
    } else {
        DirtyPushKind::Unsupported
    }
}

/// What the sync worker tells the frontend after it puts a note's content on
/// the remote.
///
/// Carries the body rather than only an id, deliberately diverging from
/// `remote-changed`'s "an id, never content" rule. That rule exists so a
/// change NOTIFICATION cannot drift into being a second, weaker copy of the
/// read path. This is not a notification to go and read — it is a receipt
/// naming exactly which bytes the remote accepted, and the frontend has no
/// other way to learn that: re-reading the cache would hand back whatever
/// the row holds NOW, which a local edit landing mid-push has already moved
/// past.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PushConfirmation {
    pub(super) account_id: String,
    pub(super) uuid: String,
    pub(super) body_html: String,
}

/// Whether a completed push put NEW CONTENT on the remote — i.e. whether the
/// frontend's `lastPushedBody` may advance to the body that just went out.
///
/// Only a `Content` push does. A `MoveOnly` push (gotcha #24's iCloud path)
/// deliberately never sends `TextDataEncrypted`, so the remote still holds
/// whatever body it held before; telling the editor otherwise would anchor
/// `isEcho` to a body the remote has NOT got, which is the exact defect this
/// confirmation channel exists to close. `Unsupported` pushed nothing at all.
pub(super) fn push_confirms_content(kind: DirtyPushKind) -> bool {
    match kind {
        DirtyPushKind::Content => true,
        DirtyPushKind::MoveOnly | DirtyPushKind::Unsupported => false,
    }
}

#[cfg(test)]
mod push_confirms_content_tests {
    use super::*;

    #[test]
    fn a_content_push_confirms_the_body_it_sent() {
        assert!(push_confirms_content(DirtyPushKind::Content));
    }

    /// A move never sends the body, so the remote's content is unchanged —
    /// advancing `lastPushedBody` here would point it at a body the remote
    /// does not hold, re-opening the false-banner bug from the other side.
    #[test]
    fn a_move_only_push_confirms_no_content() {
        assert!(!push_confirms_content(DirtyPushKind::MoveOnly));
    }

    #[test]
    fn an_unsupported_push_confirms_nothing() {
        assert!(!push_confirms_content(DirtyPushKind::Unsupported));
    }
}

#[cfg(test)]
mod dirty_push_kind_tests {
    use super::*;

    fn writes(notes: bool, relocate: bool) -> backend::Writes {
        backend::Writes { notes, relocate, folders: false, sidecars: false, attachments: false }
    }

    #[test]
    fn a_backend_that_writes_content_always_takes_the_content_path() {
        // Even with relocate also true — Content covers everything a
        // content-writing backend's move/delete already do as part of the
        // save itself (Gmail) or a follow-up dispatch (Microsoft).
        assert_eq!(dirty_push_kind(writes(true, true), false), DirtyPushKind::Content);
        assert_eq!(dirty_push_kind(writes(true, false), true), DirtyPushKind::Content);
    }

    #[test]
    fn an_update_on_a_relocate_only_backend_is_move_only() {
        assert_eq!(dirty_push_kind(writes(false, true), false), DirtyPushKind::MoveOnly);
    }

    #[test]
    fn a_create_on_a_relocate_only_backend_is_unsupported_not_move_only() {
        // Nothing to relocate — there is no remote object yet, and this
        // backend cannot send the content that would create one.
        assert_eq!(dirty_push_kind(writes(false, true), true), DirtyPushKind::Unsupported);
    }

    #[test]
    fn a_backend_with_neither_bit_is_unsupported_either_way() {
        assert_eq!(dirty_push_kind(writes(false, false), false), DirtyPushKind::Unsupported);
        assert_eq!(dirty_push_kind(writes(false, false), true), DirtyPushKind::Unsupported);
    }
}

/// Applies an explicit move's `RemoteNoteVersion`, if any, onto the
/// already-pushed `SavedNote` before `push_one_dirty_db`/`mark_pushed` reads
/// it. Isolated as its own function for the same reason
/// `not_found_means_deleted_remotely`/`note_needs_explicit_move` are:
/// `push_one_dirty` needs a live `tauri::State` and cannot be unit-tested
/// directly, so the actual decision this fix depends on — a move's response,
/// when present, must WIN over the earlier content push's version, not be
/// discarded — is pulled out where a test can exercise it directly.
///
/// `None` (Gmail/LocalFs, always) is a no-op: `saved` already carries the
/// content push's version, which is correct on backends where a move never
/// touches the note's own remote object — see `Transport::move_note`'s doc
/// comment.
pub(super) fn apply_move_version(saved: &mut backend::SavedNote, moved: Option<backend::RemoteNoteVersion>) {
    if let Some(v) = moved {
        saved.version = v.version;
        saved.date = v.date;
    }
}

#[cfg(test)]
mod push_dispatch_decision_tests {
    use super::*;

    #[test]
    fn a_not_found_on_an_in_place_update_backend_update_means_deleted_remotely() {
        assert!(
            not_found_means_deleted_remotely(
                Some(backend::SaveSemantics::InPlaceUpdateNeedsExplicitMove), false
            ),
            "existing_remote_id was Some — an UPDATE, on the semantics where PATCH-404 is trustworthy"
        );
    }

    #[test]
    fn a_not_found_on_an_in_place_update_backend_create_is_not_treated_as_a_remote_deletion() {
        assert!(
            !not_found_means_deleted_remotely(
                Some(backend::SaveSemantics::InPlaceUpdateNeedsExplicitMove), true
            ),
            "no existing_remote_id — the FOLDER 404'd, not the note"
        );
    }

    /// The critical regression this gate exists to prevent: Gmail's
    /// `classify_str` substring-matches any HTTP 404 onto `NotFound`
    /// regardless of cause, so an UPDATE-shaped 404 on a `RelocatesOnContent
    /// Push` backend (Gmail) must NOT be read as "the note is gone" — that
    /// would drop a dirty row (and its tags/attachments/FTS/edges) for what
    /// is, on Gmail, a harmless retry. This is the test that fails if the
    /// `save_semantics` guard is removed or a future backend is wired to
    /// the wrong variant.
    #[test]
    fn a_not_found_on_a_relocates_on_content_push_update_is_never_treated_as_a_remote_deletion() {
        assert!(
            !not_found_means_deleted_remotely(
                Some(backend::SaveSemantics::RelocatesOnContentPush), false
            ),
            "Gmail's classify_str reaches NotFound via substring match on any 404 — \
             it is never trustworthy evidence the note is gone"
        );
    }

    #[test]
    fn a_not_found_with_no_known_save_semantics_is_not_treated_as_a_remote_deletion() {
        assert!(
            !not_found_means_deleted_remotely(None, false),
            "an unresolved account (no save_semantics) must fail closed, not drop the row"
        );
    }

    /// Confirms the routing this fix depends on: `Capabilities::for_backend`
    /// is the single place a `BackendKind` becomes a `SaveSemantics`, so
    /// `not_found_means_deleted_remotely`/the move-dispatch gate in
    /// `push_one_dirty` never need to know about `BackendKind` at all.
    #[test]
    fn capabilities_routes_each_backend_to_the_matching_save_semantics() {
        use backend::{Capabilities, SaveSemantics};
        assert_eq!(
            Capabilities::for_backend(accounts::BackendKind::Gmail).save_semantics,
            SaveSemantics::RelocatesOnContentPush
        );
        assert_eq!(
            Capabilities::for_backend(accounts::BackendKind::LocalFs).save_semantics,
            SaveSemantics::RelocatesOnContentPush
        );
        assert_eq!(
            Capabilities::for_backend(accounts::BackendKind::Microsoft).save_semantics,
            SaveSemantics::InPlaceUpdateNeedsExplicitMove
        );
        assert_eq!(
            Capabilities::for_backend(accounts::BackendKind::ICloud).save_semantics,
            SaveSemantics::InPlaceUpdateIncludingMove
        );
    }

    /// The two halves of `SaveSemantics` travel together, and iCloud is the
    /// first backend that needs one of each: its content push carries the
    /// folder (so no explicit move), and its `NotFound` on an update is still
    /// trustworthy (so a note deleted on the iPhone stops retrying).
    #[test]
    fn a_push_that_carries_the_folder_issues_no_move_but_still_believes_a_not_found() {
        use backend::SaveSemantics::*;
        assert!(
            !push_needs_explicit_move_dispatch(Some(InPlaceUpdateIncludingMove), false),
            "the folder went out with the content — a second write would CONFLICT on a \
             tag the first one just bumped"
        );
        assert!(
            not_found_means_deleted_remotely(Some(InPlaceUpdateIncludingMove), false),
            "the write targets an existing recordName, so a NotFound means what it says"
        );
        assert!(
            !not_found_means_deleted_remotely(Some(InPlaceUpdateIncludingMove), true),
            "a CREATE that 404s means the destination folder vanished, not the note"
        );
    }

    #[test]
    fn no_move_is_issued_when_the_label_has_not_changed() {
        assert!(!note_needs_explicit_move(Some("Notes"), "Notes"), "must not move on an ordinary content-only save");
    }

    #[test]
    fn a_move_is_issued_when_the_label_changed() {
        assert!(note_needs_explicit_move(Some("Notes"), "Notes/Ideas"));
    }

    #[test]
    fn an_unconfirmed_remote_label_defaults_to_no_move() {
        // Never yet confirmed (pre-migration row, or a row that has never
        // been pushed or pulled) — the safe default is NOT to move, rather
        // than firing spuriously on every edit. Self-heals via the very
        // next upsert_from_remote or mark_pushed.
        assert!(!note_needs_explicit_move(None, "Notes/Ideas"));
    }

    fn saved_note(version: &str, date: &str) -> backend::SavedNote {
        backend::SavedNote {
            id: "MSG-ID".into(),
            version: version.into(),
            uuid: "note-uuid".into(),
            date: date.into(),
            created_date: None,
            body_html: "<div>b</div>".into(),
            local_version: 0,
        }
    }

    /// The regression this guards: before this fix, a move's response was
    /// discarded and the content push's (now stale) version/date were
    /// persisted regardless — silently desyncing `notes.remote_version` and
    /// risking a spurious conflict copy on the next poll.
    #[test]
    fn a_move_response_overrides_the_content_pushs_version() {
        let mut saved = saved_note("2026-08-16T10:00:00Z", "Sun, 16 Aug 2026 10:00:00 +0000");
        let moved = Some(backend::RemoteNoteVersion {
            version: "2026-08-16T10:05:00Z".into(),
            date: "Sun, 16 Aug 2026 10:05:00 +0000".into(),
        });

        apply_move_version(&mut saved, moved);

        assert_eq!(saved.version, "2026-08-16T10:05:00Z", "the move's version must win");
        assert_eq!(saved.date, "Sun, 16 Aug 2026 10:05:00 +0000", "the move's date must win");
    }

    /// Gmail/LocalFs always return `None` from `move_note` — must be a
    /// pure no-op, leaving the content push's version/date exactly as they
    /// were (those backends' move never touches the note's own object).
    #[test]
    fn no_move_response_leaves_the_content_pushs_version_untouched() {
        let mut saved = saved_note("2026-08-16T10:00:00Z", "Sun, 16 Aug 2026 10:00:00 +0000");
        let original = saved.clone();

        apply_move_version(&mut saved, None);

        assert_eq!(saved.version, original.version);
        assert_eq!(saved.date, original.date);
    }
}

/// Does a `Conflict` from a content push need the worker to fetch the
/// remote note and reconcile it right there?
///
/// Everywhere else a conflict resolves on the next pull, which the worker or
/// the UI runs anyway. SSH has no incremental pull (`incremental_pull_supported`)
/// and the UI only lists the folder in view, so a conflicted note in an
/// unviewed folder — or on a Draining account nobody is looking at — would
/// retry every tick forever and hold the account in Draining (gotcha #2).
/// Exhaustive so a new backend has to decide; everything but SSH keeps the
/// behaviour it had.
pub(super) fn refetch_on_conflict(kind: accounts::BackendKind) -> bool {
    match kind {
        accounts::BackendKind::Ssh => true,
        accounts::BackendKind::Gmail
        | accounts::BackendKind::Microsoft
        | accounts::BackendKind::LocalFs
        | accounts::BackendKind::ICloud => false,
    }
}

#[cfg(test)]
mod refetch_on_conflict_tests {
    use super::*;

    /// NEW #1(a): the worker changed the DB on its own, so the caller must
    /// emit `remote-changed` — for the conflict itself, and once more when
    /// the copy's own push lands (it is not in any listing before that).
    #[test]
    fn a_reconciled_conflict_and_its_copys_push_request_remote_changed() {
        let reconciled = PushFailure { message: "conflict".into(), remote_changed: true };
        assert!(reconciled.remote_changed);
        let plain: PushFailure = "boom".to_string().into();
        assert!(!plain.remote_changed);
        assert_eq!(plain.to_string(), "boom");

        let key = ("ssh:t".to_string(), "c0ffee00-0000-4000-8000-00000000abcd".to_string());
        await_conflict_copy_push(&key.0, &key.1);
        assert!(conflict_copy_pushed(&key.0, &key.1), "the copy's push asks for a refresh");
        assert!(!conflict_copy_pushed(&key.0, &key.1), "once");
    }

    #[test]
    fn only_ssh_refetches_on_conflict() {
        use accounts::BackendKind::*;
        assert!(refetch_on_conflict(Ssh));
        for k in [Gmail, Microsoft, LocalFs, ICloud] {
            assert!(!refetch_on_conflict(k), "{k:?}");
        }
    }
}

/// The push-side base check (`check_push_base`). Measured 2026-10-21 on
/// `gmail:alex@example.com`, note 80D6C8E1: a phone's Share-to-Jodd append
/// at 00:40 was pushed on top of the 20 Oct 03:51 revision, not the 18:05 one
/// another append had already made. Gmail took the insert, the 03:51 message
/// (already trashed) was trashed again, and two live messages carried the
/// uuid; the listing kept the newer and the 18:05 link vanished from Jodd.
#[cfg(test)]
mod push_base_tests {
    use super::*;
    use crate::provenance::Actor;
    use crate::test_support::{note, temp_db};
    use std::sync::Mutex;

    const GMAIL: &str = "gmail:alex@example.com";
    const MS: &str = "microsoft:alex.h@outlook.example";
    const UUID: &str = "80D6C8E1-C49F-42F6-9859-540845D6359C";
    const LABEL: &str = "Notes/Personal/Creator/Charactor ref";
    // The 03:51 revision the phone's cache still held, and the 18:05 one
    // another device had already put in its place.
    const BASE: &str = "1a155eec0c820bca";
    const HEAD: &str = "1a158fccdb4a2561";

    /// What the check can ask the remote, with every read counted.
    #[derive(Default)]
    struct FakeRemote {
        current: Option<String>,
        copies: Vec<String>,
        notes: Vec<gmail::Note>,
        fail: bool,
        reads: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl PushBaseProbe for FakeRemote {
        async fn current_version(&self, remote_id: &str) -> Result<Option<String>, String> {
            self.reads.lock().unwrap().push(format!("version {remote_id}"));
            if self.fail {
                return Err("remote unreachable".into());
            }
            Ok(self.current.clone())
        }
        async fn live_copies(&self, _db: &db::Db, n: &db::CachedNote) -> Result<Vec<String>, String> {
            self.reads.lock().unwrap().push(format!("copies {}", n.label));
            Ok(self.copies.clone())
        }
        async fn fetch(&self, remote_id: &str) -> Result<gmail::Note, String> {
            self.reads.lock().unwrap().push(format!("fetch {remote_id}"));
            self.notes.iter().find(|n| n.id == remote_id).cloned().ok_or_else(|| "gone".to_string())
        }
    }

    impl FakeRemote {
        fn reads(&self) -> Vec<String> {
            self.reads.lock().unwrap().clone()
        }
    }

    fn remote(account: &str, id: &str, version: &str, body: &str) -> gmail::Note {
        serde_json::from_value(serde_json::json!({
            "id": id, "uuid": UUID, "title": "จีนสั้น character references", "body_html": body,
            "date": "Tue, 20 Oct 2026 18:05:25 +0700", "version": version, "label": LABEL,
            "account_id": account,
        }))
        .unwrap()
    }

    /// A row synced at `version` (remote id `id`) that the user then edited.
    fn edited(db: &db::Db, account: &str, id: &str, version: &str) -> db::CachedNote {
        let mut row = note(account, UUID).id(id).label(LABEL).title("จีนสั้น character references")
            .body("https://www.youtube.com/watch?v=jXZvDtXg5co").build();
        row.remote_version = Some(version.to_string());
        db.insert_local_new(&row, &Actor::test()).unwrap();
        db.apply_local_edit(
            UUID, account, "จีนสั้น character references",
            "<div>https://www.youtube.com/watch?v=jXZvDtXg5co</div><div>mine</div>", LABEL, &Actor::Human,
        )
        .unwrap();
        db.get(UUID, account).unwrap().unwrap()
    }

    fn copies_of(db: &db::Db, account: &str) -> Vec<db::CachedNote> {
        db.list_notes(account).unwrap().into_iter().filter(|n| n.uuid != UUID).collect()
    }

    #[test]
    fn every_backend_says_how_its_write_protects_its_base() {
        use accounts::BackendKind::*;
        assert_eq!(push_base_check(Gmail), PushBaseCheck::Replaced);
        assert_eq!(push_base_check(Microsoft), PushBaseCheck::InPlace);
        assert_eq!(push_base_check(LocalFs), PushBaseCheck::InPlace);
        // CloudKit refuses a stale `recordChangeTag`, and SSH compares the
        // file's sha itself (`ssh::write`) — the server already says no.
        assert_eq!(push_base_check(ICloud), PushBaseCheck::ServerSide);
        assert_eq!(push_base_check(Ssh), PushBaseCheck::ServerSide);
    }

    /// The 2026-10-21 sequence: the message this push would replace is in the
    /// trash, another device's revision is live in the label. Writing would
    /// leave two live copies and lose one; the push must keep both instead.
    #[tokio::test]
    async fn a_gmail_push_over_a_replaced_message_keeps_both_and_writes_nothing() {
        let db = temp_db();
        let n = edited(&db, GMAIL, BASE, BASE);
        let theirs = "<div>https://www.youtube.com/watch?v=jXZvDtXg5co</div><div>— 2026-10-20 18:05 —</div>";
        let probe = FakeRemote {
            current: None,
            copies: vec![HEAD.into()],
            notes: vec![remote(GMAIL, HEAD, HEAD, theirs)],
            ..Default::default()
        };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Gmail, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Reconciled(ref r) if r.copy_uuid.is_some()), "{plan:?}");
        let primary = db.get(UUID, GMAIL).unwrap().unwrap();
        assert!(primary.body_html.contains("18:05"), "the primary converges to the live revision");
        assert_eq!(primary.remote_version.as_deref(), Some(HEAD));
        assert_ne!(primary.sync_state, db::SyncState::Dirty, "nothing left to push over it");
        let copies = copies_of(&db, GMAIL);
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert!(copies[0].body_html.contains("mine"), "the local edit survives in the copy");
        assert_eq!(copies[0].sync_state, db::SyncState::Dirty, "the copy is pushed as its own note");
    }

    #[tokio::test]
    async fn a_gmail_push_over_its_live_base_proceeds_after_one_read() {
        let db = temp_db();
        let n = edited(&db, GMAIL, BASE, BASE);
        let probe = FakeRemote { current: Some(BASE.into()), ..Default::default() };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Gmail, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Proceed), "{plan:?}");
        assert_eq!(probe.reads(), vec![format!("version {BASE}")]);
        assert!(copies_of(&db, GMAIL).is_empty());
    }

    /// Replaced, and nothing live carries the uuid in its label: deleted on
    /// another device, or moved out of reach. The push goes ahead as it always
    /// did — no other revision exists here to lose.
    #[tokio::test]
    async fn a_gmail_base_with_no_live_copy_in_its_label_proceeds() {
        let db = temp_db();
        let n = edited(&db, GMAIL, BASE, BASE);
        let probe = FakeRemote { current: None, ..Default::default() };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Gmail, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Proceed), "{plan:?}");
        assert_eq!(probe.reads(), vec![format!("version {BASE}"), format!("copies {LABEL}")]);
        assert_eq!(db.get(UUID, GMAIL).unwrap().unwrap().sync_state, db::SyncState::Dirty);
    }

    /// Exchange `PATCH`es in place: a push based on an old
    /// `lastModifiedDateTime` would overwrite an Apple-side edit with nothing
    /// left behind to recover it from.
    #[tokio::test]
    async fn an_in_place_push_whose_remote_moved_keeps_both() {
        let db = temp_db();
        let n = edited(&db, MS, "MSG-ID", "2026-10-21T01:07:00Z");
        let probe = FakeRemote {
            current: Some("2026-10-21T07:32:11Z".into()),
            notes: vec![remote(MS, "MSG-ID", "2026-10-21T07:32:11Z", "<div>theirs</div>")],
            ..Default::default()
        };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Microsoft, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Reconciled(_)), "{plan:?}");
        assert_eq!(probe.reads(), vec!["version MSG-ID".to_string(), "fetch MSG-ID".to_string()]);
        assert!(db.get(UUID, MS).unwrap().unwrap().body_html.contains("theirs"));
        assert!(copies_of(&db, MS).iter().any(|c| c.body_html.contains("mine")));
    }

    #[tokio::test]
    async fn an_in_place_push_whose_remote_did_not_move_proceeds() {
        let db = temp_db();
        let n = edited(&db, MS, "MSG-ID", "2026-10-21T01:07:00Z");
        let probe = FakeRemote { current: Some("2026-10-21T01:07:00Z".into()), ..Default::default() };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Microsoft, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Proceed), "{plan:?}");
        assert_eq!(probe.reads().len(), 1);
    }

    /// Gone remotely: the push's own `NotFound` handling decides, as before.
    #[tokio::test]
    async fn an_in_place_push_whose_remote_is_gone_proceeds() {
        let db = temp_db();
        let n = edited(&db, MS, "MSG-ID", "2026-10-21T01:07:00Z");
        let probe = FakeRemote { current: None, ..Default::default() };

        let plan = check_push_base(&db, &n, accounts::BackendKind::Microsoft, &probe).await.unwrap();

        assert!(matches!(plan, BasePlan::Proceed), "{plan:?}");
    }

    /// "Could not look" is not "nothing changed" (gotcha #39's rule): the push
    /// fails and retries, and SQLite is untouched.
    #[tokio::test]
    async fn a_failed_base_read_fails_the_push_and_changes_nothing() {
        let db = temp_db();
        let n = edited(&db, GMAIL, BASE, BASE);
        let probe = FakeRemote { fail: true, ..Default::default() };

        assert!(check_push_base(&db, &n, accounts::BackendKind::Gmail, &probe).await.is_err());

        let row = db.get(UUID, GMAIL).unwrap().unwrap();
        assert_eq!(row.sync_state, db::SyncState::Dirty);
        assert!(row.body_html.contains("mine"));
        assert!(copies_of(&db, GMAIL).is_empty());
    }

    /// A create has no base, and a backend whose server checks for itself
    /// costs nothing extra.
    #[tokio::test]
    async fn creates_and_server_side_backends_are_not_probed() {
        let db = temp_db();
        let mut create = edited(&db, GMAIL, BASE, BASE);
        create.id.clear();
        let probe = FakeRemote::default();
        assert!(matches!(check_push_base(&db, &create, accounts::BackendKind::Gmail, &probe).await, Ok(BasePlan::Proceed)));

        let n = edited(&db, "icloud:someone@me.com", "rec", "eyv");
        assert!(matches!(check_push_base(&db, &n, accounts::BackendKind::ICloud, &probe).await, Ok(BasePlan::Proceed)));
        assert!(probe.reads().is_empty(), "{:?}", probe.reads());
    }

    /// An in-place row with no recorded base cannot be compared; reading it as
    /// "moved" would fork a copy on every push of every such row.
    #[tokio::test]
    async fn an_in_place_row_with_no_recorded_base_proceeds_unprobed() {
        let db = temp_db();
        let mut n = edited(&db, MS, "MSG-ID", "2026-10-21T01:07:00Z");
        n.remote_version = None;
        let probe = FakeRemote::default();

        assert!(matches!(check_push_base(&db, &n, accounts::BackendKind::Microsoft, &probe).await, Ok(BasePlan::Proceed)));
        assert!(probe.reads().is_empty());
    }

    /// Review finding (2026-10-21): typing while a push is in flight makes
    /// `mark_pushed`'s guard miss, so the row stays dirty — and on an in-place
    /// backend nothing moved `remote_version` to the version that push wrote.
    /// The next push then read Jodd's own write as another device's and forked
    /// the user's newest text into a copy. The pushed version is the base the
    /// newer edit sits on, so it is recorded whether or not the guard applies.
    #[tokio::test]
    async fn a_push_whose_receipt_missed_its_guard_still_moves_the_base() {
        let db = temp_db();
        let pushed = edited(&db, MS, "MSG-ID", "2026-10-21T01:07:00Z");
        // The user keeps typing while that push is out.
        db.apply_local_edit(UUID, MS, "จีนสั้น character references", "<div>mine, and more</div>", LABEL, &Actor::Human).unwrap();
        let saved = backend::SavedNote {
            id: "MSG-ID".into(),
            version: "2026-10-21T15:33:40Z".into(),
            uuid: UUID.into(),
            date: "Wed, 21 Oct 2026 15:33:40 +0700".into(),
            created_date: None,
            body_html: pushed.body_html.clone(),
            local_version: 0,
        };

        push_one_dirty_db(&db, &pushed, &saved, UUID, false, false).unwrap();

        let row = db.get(UUID, MS).unwrap().unwrap();
        assert_eq!(row.sync_state, db::SyncState::Dirty, "the newer edit is still to be pushed");
        assert!(row.body_html.contains("and more"));
        assert_eq!(row.remote_version.as_deref(), Some("2026-10-21T15:33:40Z"), "its base is what the push wrote");
        assert_eq!(db.remote_base_body(UUID, MS).unwrap().as_deref(), Some(pushed.body_html.as_str()), "base body too (P1)");
        let probe = FakeRemote { current: Some("2026-10-21T15:33:40Z".into()), ..Default::default() };
        let plan = check_push_base(&db, &row, accounts::BackendKind::Microsoft, &probe).await.unwrap();
        assert!(matches!(plan, BasePlan::Proceed), "Jodd's own write is not a conflict: {plan:?}");
        assert!(copies_of(&db, MS).is_empty());
    }

    /// The order is the fix: a check that ran after the write would find the
    /// overwrite already done.
    #[test]
    fn push_one_dirty_checks_the_base_before_it_writes() {
        let src = include_str!("sync_worker.rs");
        // Split with `concat!` so the signature never appears whole in this
        // file's text above the definition: `extract_fn_body` takes the first
        // match, and other tests here search for the same signature.
        let body = crate::test_support::extract_fn_body(src, concat!("pub(super) async fn ", "push_one_dirty(\n"));
        let check = body.find("check_push_base(").expect("push_one_dirty must call check_push_base");
        let write = body.find(".save_note_full(").expect("push_one_dirty writes through save_note_full");
        assert!(check < write, "the base check must come before the write");
    }
}

#[cfg(test)]
mod walk_catch_up_tests {
    use super::*;
    use crate::provenance::Actor;

    const ICLOUD: &str = "icloud:someone@me.com";
    const UUID: &str = "abb404cf-136c-4e80-b430-9f558e76d87b";

    fn temp_db() -> db::Db {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        db::Db::open_unencrypted(&path).expect("open temp db")
    }

    fn walked(uuid: &str, title: &str, body: &str, tag: &str) -> gmail::Note {
        serde_json::from_value(serde_json::json!({
            "id": uuid, "uuid": uuid, "title": title, "body_html": body,
            "date": "Mon, 12 Oct 2026 00:44:11 +0700", "version": tag, "label": "Notes/Jodd.M3.test",
        }))
        .unwrap()
    }

    /// A clean row on `tag` with no content fingerprint — so the tests below
    /// measure the catch-up on its own, not the fingerprint rule behind it.
    fn synced(db: &db::Db, uuid: &str, body: &str, tag: &str, state: db::SyncState) {
        let mut row = db::CachedNote::from_remote(ICLOUD, &walked(uuid, "T", body, tag));
        row.sync_state = state;
        db.insert_local_new(&row, &Actor::test()).unwrap();
        assert_eq!(db.remote_base_fp(uuid, ICLOUD).unwrap(), None, "precondition");
    }

    fn catch_up(db: &db::Db, walk: &[gmail::Note]) -> usize {
        catch_up_with_walk_db(db, ICLOUD, accounts::BackendKind::ICloud, walk)
    }

    /// The 2026-10-12 sequence with the lag closed: the walk that cached
    /// Apple's bump is brought into SQLite while the row is still clean, so
    /// the edit that follows is based on `eyw` and the folder listing that
    /// reconciles the same walk finds nothing to argue about.
    #[test]
    fn a_walk_reconciled_before_the_edit_leaves_the_edit_nothing_to_conflict_with() {
        let db = temp_db();
        synced(&db, UUID, "<div>base</div>", "eyv", db::SyncState::Clean);
        let walk = [walked(UUID, "T", "<div>base</div>", "eyw")];

        assert_eq!(catch_up(&db, &walk), 1, "the bumped tag reached SQLite");
        assert_eq!(db.get(UUID, ICLOUD).unwrap().unwrap().remote_version.as_deref(), Some("eyw"));

        db.apply_local_edit(UUID, ICLOUD, "T", "<div>base, mine</div>", "Notes/Jodd.M3.test", &Actor::test()).unwrap();
        crate::reconcile::reconcile_one_db(&db, ICLOUD, &walk[0], db::RemotePin::RemoteWins, "copy-1");

        assert!(db.get("copy-1", ICLOUD).unwrap().is_none(), "no conflict copy");
        assert_eq!(db.get(UUID, ICLOUD).unwrap().unwrap().sync_state, db::SyncState::Dirty);
    }

    /// Only notes whose tag SQLite has not seen are reconciled, and a second
    /// pass over the same walk changes nothing — so its "changed" count, the
    /// trigger for `remote-changed`, cannot drive a refresh loop.
    #[test]
    fn only_moved_tags_are_reconciled_and_a_repeat_changes_nothing() {
        let db = temp_db();
        synced(&db, UUID, "<div>a</div>", "t1", db::SyncState::Clean);
        let other = "11111111-2222-4333-8444-555555555555";
        synced(&db, other, "<div>b</div>", "t1", db::SyncState::Clean);
        let walk = [walked(UUID, "T", "<div>a2</div>", "t2"), walked(other, "T", "<div>b</div>", "t1")];

        assert_eq!(catch_up(&db, &walk), 1);
        assert!(db.get(UUID, ICLOUD).unwrap().unwrap().body_html.contains("a2"));
        assert_eq!(catch_up(&db, &walk), 0, "nothing left to reconcile");
    }

    /// A row reconcile deliberately leaves alone keeps its old tag, and must
    /// not be reported as changed on every walk.
    #[test]
    fn a_row_reconcile_leaves_alone_is_not_counted() {
        let db = temp_db();
        synced(&db, UUID, "<div>a</div>", "t1", db::SyncState::Conflict);
        assert_eq!(catch_up(&db, &[walked(UUID, "T", "<div>theirs</div>", "t2")]), 0);
    }

    #[test]
    fn a_note_new_to_sqlite_is_inserted() {
        let db = temp_db();
        assert_eq!(catch_up(&db, &[walked(UUID, "T", "<div>new</div>", "t1")]), 1);
        assert_eq!(db.get(UUID, ICLOUD).unwrap().unwrap().sync_state, db::SyncState::Clean);
    }

    /// Why the catch-up runs BEFORE the round's pushes: an iCloud update is
    /// built against the cached walk's document, so a real edit from another
    /// device sitting in that walk would be written over with no CONFLICT. The
    /// catch-up gets there first and keeps both.
    #[test]
    fn another_devices_edit_in_the_walk_keeps_both_before_any_push() {
        let db = temp_db();
        synced(&db, UUID, "<div>base</div>", "t1", db::SyncState::Clean);
        db.apply_local_edit(UUID, ICLOUD, "T", "<div>base, mine</div>", "Notes/Jodd.M3.test", &Actor::test()).unwrap();

        assert_eq!(catch_up(&db, &[walked(UUID, "T", "<div>base, theirs</div>", "t2")]), 1);

        let primary = db.get(UUID, ICLOUD).unwrap().unwrap();
        assert_eq!(primary.sync_state, db::SyncState::Clean, "nothing left for the push to write over");
        assert!(primary.body_html.contains("theirs"));
        assert!(db.list_notes(ICLOUD).unwrap().iter().any(|r| r.body_html.contains("mine")), "the local edit kept as a copy");
    }
}

/// Brings SQLite up to a completed zone walk: every note whose tag SQLite has
/// not seen goes through the same `reconcile_one_db` the listings run, with
/// the same per-backend pin policy and conflict uuid. Returns how many rows
/// that changed — the trigger for `remote-changed`, so a row reconcile leaves
/// alone (Conflict, DeletedPending) is not counted, or every walk would
/// re-announce it.
///
/// Called directly rather than through `reconcile_one`: the caller holds the
/// account's round lease, so no push for this account is in flight and the
/// pushing guard has nothing to guard.
pub(super) fn catch_up_with_walk_db(db: &db::Db, account_id: &str, kind: accounts::BackendKind, walk: &[gmail::Note]) -> usize {
    let known = match db.remote_versions(account_id) {
        Ok(k) => k,
        Err(e) => {
            log!("walk catch-up: remote_versions({account_id}) failed: {e}");
            return 0;
        }
    };
    let mut changed = 0;
    for n in walk {
        if known.get(&n.uuid).is_some_and(|v| v.as_deref() == Some(n.version.as_str())) {
            continue;
        }
        let before = db.get(&n.uuid, account_id).ok().flatten();
        crate::reconcile::reconcile_one_db(db, account_id, n, db::remote_pin_policy(kind), &crate::backend::mint_uuid_for(kind));
        if db.get(&n.uuid, account_id).ok().flatten() != before {
            changed += 1;
        }
    }
    changed
}

/// What the conflict refetch did to the DB.
#[derive(Debug)]
pub(super) struct ConflictReconcile {
    /// The primary row changed (or a copy appeared): the frontend must hear
    /// it, because nothing else re-reads this note (gotcha #6).
    pub(super) changed: bool,
    /// The keep-both copy, when one was made. It is local-only until its own
    /// push lands, so no listing shows it before then.
    pub(super) copy_uuid: Option<String>,
}

/// The DB half of the conflict refetch: the same `reconcile_one_db` the list
/// path runs (keep-both), with the same per-backend pin policy and conflict
/// uuid `reconcile_one` would choose. Called directly rather than through
/// `reconcile_one` because the pushing guard for this very uuid is held
/// while `push_one_dirty` runs, and `reconcile_one` skips guarded uuids.
///
/// When the reconcile replaced the primary's content, `local_version` is
/// bumped as well: `upsert_from_remote` leaves it alone, so an open editor
/// still holding the pre-conflict version could otherwise save its local
/// text straight over the server's. Only here — ordinary pulls are
/// untouched.
pub(super) fn reconcile_after_conflict_db(db: &db::Db, account_id: &str, kind: accounts::BackendKind, fetched: &gmail::Note) -> ConflictReconcile {
    let snapshot = |r: Option<db::CachedNote>| r.map(|r| (r.sync_state, r.remote_version, r.body_html, r.title, r.label));
    let before = snapshot(db.get(&fetched.uuid, account_id).ok().flatten());
    let conflict_uuid = crate::backend::mint_uuid_for(kind);
    crate::reconcile::reconcile_one_db(db, account_id, fetched, db::remote_pin_policy(kind), &conflict_uuid);
    let after = snapshot(db.get(&fetched.uuid, account_id).ok().flatten());
    let copy_uuid = db.get(&conflict_uuid, account_id).ok().flatten().map(|c| c.uuid);
    let replaced_dirty = matches!(&before, Some((db::SyncState::Dirty, ..)))
        && !matches!(&after, Some((db::SyncState::Dirty, ..)));
    if replaced_dirty {
        if let Err(e) = db.bump_local_version(&fetched.uuid, account_id) {
            log!("push_one_dirty: uuid={} could not bump local_version after conflict: {}", fetched.uuid, e);
        }
    }
    ConflictReconcile { changed: before != after || copy_uuid.is_some(), copy_uuid }
}

/// Resolve the note's current remote file by uuid and reconcile it. Best
/// effort: on any failure the push error stands, nothing changed, and the
/// next tick retries.
async fn refetch_after_conflict(db: &db::Db, v: &dyn Vertical, n: &db::CachedNote, kind: accounts::BackendKind) -> Option<ConflictReconcile> {
    let first = match v.find_ids_for_uuid(&n.uuid).await {
        Ok(ids) => ids.into_iter().next(),
        Err(e) => {
            log!("push_one_dirty: uuid={} conflict refetch: lookup failed: {}", n.uuid, e);
            return None;
        }
    };
    let Some(id) = first else {
        log!("push_one_dirty: uuid={} conflict refetch: no remote file carries this uuid", n.uuid);
        return None;
    };
    match v.fetch_note(&id).await {
        Ok(fetched) => Some(reconcile_after_conflict_db(db, &n.account_id, kind, &fetched)),
        Err(e) => {
            log!("push_one_dirty: uuid={} conflict refetch of {} failed: {}", n.uuid, id, e);
            None
        }
    }
}

// ─── Push-side base check ────────────────────────────────────────────────────

/// How a backend's content write protects the version the edit was based on.
///
/// A push carries a whole note, so a push based on a stale copy overwrites
/// whatever another device wrote since — silently, unless something checks.
/// Measured 2026-10-21 on Gmail (note 80D6C8E1): a phone's append was pushed
/// on top of a revision another device had already replaced, Gmail ended up
/// with two live copies of the note, and the listing kept one and dropped the
/// other's link. Exhaustive so a new backend has to say which it is.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PushBaseCheck {
    /// The server refuses a write against a stale version itself: CloudKit's
    /// `recordChangeTag`, SSH's sha compare in `ssh::write`. Nothing to add.
    ServerSide,
    /// A write updates the same object in place (Exchange `PATCH`, a LocalFs
    /// file): it is stale when that object's version moved.
    InPlace,
    /// A write inserts a new object and trashes the old (Gmail): it is stale
    /// when the object it would trash is no longer the live one.
    Replaced,
}

pub(super) fn push_base_check(kind: accounts::BackendKind) -> PushBaseCheck {
    use accounts::BackendKind::*;
    match kind {
        ICloud | Ssh => PushBaseCheck::ServerSide,
        Microsoft | LocalFs => PushBaseCheck::InPlace,
        Gmail => PushBaseCheck::Replaced,
    }
}

/// The remote reads `check_push_base` makes, behind a trait so its decisions
/// are testable without HTTP.
#[async_trait::async_trait]
pub(super) trait PushBaseProbe: Send + Sync {
    /// The version `remote_id` holds now, or `None` when it is no longer the
    /// live object (gone, or on Gmail in the trash). See
    /// `Transport::current_version`.
    async fn current_version(&self, remote_id: &str) -> Result<Option<String>, String>;
    /// Live messages in the note's label carrying its uuid, other than its
    /// own id — where a replaced Gmail message's successor is.
    async fn live_copies(&self, db: &db::Db, n: &db::CachedNote) -> Result<Vec<String>, String>;
    /// One remote note, to reconcile against.
    async fn fetch(&self, remote_id: &str) -> Result<gmail::Note, String>;
}

/// `PushBaseProbe` over the account's vertical. `labels` is the Gmail lookup
/// (`copies_in_label`), present only where a replaced message's successor
/// has to be found (`PushBaseCheck::Replaced`).
struct VerticalBaseProbe<'a, 'r> {
    v: &'a dyn Vertical,
    labels: Option<GmailLabelCopies<'r>>,
}

#[async_trait::async_trait]
impl PushBaseProbe for VerticalBaseProbe<'_, '_> {
    async fn current_version(&self, remote_id: &str) -> Result<Option<String>, String> {
        self.v.current_version(remote_id).await.map_err(|e| e.to_string())
    }
    async fn live_copies(&self, db: &db::Db, n: &db::CachedNote) -> Result<Vec<String>, String> {
        match &self.labels {
            Some(lookup) => copies_in_label(db, &n.account_id, &n.uuid, &n.label, &n.id, lookup).await,
            None => Ok(Vec::new()),
        }
    }
    async fn fetch(&self, remote_id: &str) -> Result<gmail::Note, String> {
        self.v.fetch_note(remote_id).await.map_err(|e| e.to_string())
    }
}

/// `stale_push_base` over the account's vertical, for a backend whose check
/// needs no Gmail label lookup — every backend but Gmail. Used by
/// `push_localfs_now`, which writes outside the worker.
pub(super) async fn stale_push_base_via(
    db: &db::Db,
    n: &db::CachedNote,
    kind: accounts::BackendKind,
    v: &dyn Vertical,
) -> Result<Option<String>, String> {
    debug_assert!(push_base_check(kind) != PushBaseCheck::Replaced, "Gmail's check needs its label lookup");
    stale_push_base(db, n, kind, &VerticalBaseProbe { v, labels: None }).await
}

/// What a push does after the base check.
#[derive(Debug)]
pub(super) enum BasePlan {
    /// The base is current, or there is nothing to compare: write.
    Proceed,
    /// The base moved: the row was reconciled against the remote's revision
    /// (keep-both today) and must not be written this tick.
    Reconciled(ConflictReconcile),
}

/// Before a content UPDATE goes out: is the remote still at the revision this
/// edit was based on? If not, reconcile against the remote's revision now —
/// the same `reconcile_one_db` a pull would run — instead of writing over it.
///
/// Uses `reconcile::remote_changed`, the pull's own rule, so the push never
/// calls something a conflict that the next pull would not. A read that fails
/// fails the push: "could not look" is not "nothing changed" (gotcha #39).
pub(super) async fn check_push_base(
    db: &db::Db,
    n: &db::CachedNote,
    kind: accounts::BackendKind,
    probe: &dyn PushBaseProbe,
) -> Result<BasePlan, String> {
    let Some(head) = stale_push_base(db, n, kind, probe).await? else {
        return Ok(BasePlan::Proceed);
    };
    let fetched = probe.fetch(&head).await?;
    log!(
        "push_one_dirty: uuid={} base {} is stale (remote is at {}) — reconciling instead of writing over it",
        n.uuid,
        n.remote_version.as_deref().unwrap_or(&n.id),
        fetched.version
    );
    Ok(BasePlan::Reconciled(reconcile_after_conflict_db(db, &n.account_id, kind, &fetched)))
}

/// The read-only half of `check_push_base`: the remote id holding a revision
/// this edit was NOT based on, or `None` when writing is safe. Changes
/// nothing, so a caller that cannot reconcile on the spot (`save_note`'s
/// LocalFs write, `push_localfs_now`) can leave the row to the worker, whose
/// push runs the whole check.
pub(super) async fn stale_push_base(
    db: &db::Db,
    n: &db::CachedNote,
    kind: accounts::BackendKind,
    probe: &dyn PushBaseProbe,
) -> Result<Option<String>, String> {
    if n.id.is_empty() {
        return Ok(None); // a create has no base
    }
    let head = match push_base_check(kind) {
        PushBaseCheck::ServerSide => return Ok(None),
        PushBaseCheck::InPlace => {
            // A row that never recorded its base cannot be compared, and
            // reading it as "moved" would fork a copy on every such push.
            let Some(base) = n.remote_version.as_deref().filter(|b| !b.is_empty()) else {
                return Ok(None);
            };
            match probe.current_version(&n.id).await? {
                // Gone: the push's own NotFound handling decides, as before.
                None => return Ok(None),
                Some(current) if !crate::reconcile::remote_changed(Some(base), &current) => {
                    return Ok(None);
                }
                Some(_) => n.id.clone(),
            }
        }
        PushBaseCheck::Replaced => {
            if probe.current_version(&n.id).await?.is_some() {
                return Ok(None);
            }
            match probe.live_copies(db, n).await?.into_iter().next() {
                Some(id) => id,
                None => {
                    // Deleted on another device, or moved out of this label:
                    // no other revision here to lose, so write as before.
                    log!(
                        "push_one_dirty: uuid={} base {} was replaced, but no live copy is in '{}' — \
                         pushing as before",
                        n.uuid, n.id, n.label
                    );
                    return Ok(None);
                }
            }
        }
    };
    Ok(Some(head))
}

/// A failed `push_one_dirty`, plus whether it changed the DB on its own on
/// the way — which only the caller, holding the `AppHandle`, can announce.
pub(super) struct PushFailure {
    pub(super) message: String,
    pub(super) remote_changed: bool,
}

impl From<String> for PushFailure {
    fn from(message: String) -> Self {
        PushFailure { message, remote_changed: false }
    }
}

impl std::fmt::Display for PushFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Conflict copies made by the refetch, waiting for their own CREATE push.
/// `list_notes` returns what the remote holds (plus blocked rows), so a copy
/// that exists only in SQLite is in no listing until that push lands — the
/// worker nudges the frontend again at that moment. Process-local: a copy
/// whose push outlives a restart is shown by the startup list anyway.
static CONFLICT_COPIES_AWAITING_PUSH: std::sync::OnceLock<Mutex<std::collections::HashSet<(String, String)>>> = std::sync::OnceLock::new();

fn conflict_copies() -> &'static Mutex<std::collections::HashSet<(String, String)>> {
    CONFLICT_COPIES_AWAITING_PUSH.get_or_init(Default::default)
}

pub(super) fn await_conflict_copy_push(account_id: &str, uuid: &str) {
    conflict_copies().lock().unwrap().insert((account_id.to_string(), uuid.to_string()));
}

/// True once, when the pushed note was a copy the refetch made.
pub(super) fn conflict_copy_pushed(account_id: &str, uuid: &str) -> bool {
    conflict_copies().lock().unwrap().remove(&(account_id.to_string(), uuid.to_string()))
}

/// Reason prefix of a note blocked only because its folder's rename or
/// delete was refused. `Db::clear_folder_wait_blocks` re-arms exactly these
/// once the folder is no longer blocked, however that happened.
pub(super) const FOLDER_WAIT_PREFIX: &str = "Not sent: folder '";

/// A note push waits while its folder or an ancestor has a rename or delete
/// still to push. `rename_subtree` relabels notes without dirtying them, so a
/// note edited after a rename carries the NEW name, which the remote does not
/// hold yet. Pushed by name it would either create that label — and the
/// folder's own rename then collides with it and retries every tick, so a
/// Draining account can never be removed (gotcha #2) — or be filed into
/// whichever OTHER label already holds the name (on Gmail, exactly what a
/// refused rename means). The folder push runs first in the round, so while
/// it is merely pending this is a plain retry. Once the backend has refused
/// it (the row is blocked), the note is blocked too, naming the folder, so it
/// leaves the pending queue (gotcha #14) until `clear_folder_wait_blocks`
/// sees the folder's block gone. The same holds for a new folder whose create
/// was refused — a pull that adopts it is then one of the ways the block goes.
fn label_wait_for_folder_push(db: &db::Db, n: &db::CachedNote) -> Result<(), String> {
    use db::FolderSyncState::*;
    match db.pending_folder_change_over(&n.account_id, &n.label).map_err(|e| e.to_string())? {
        None => Ok(()),
        Some((folder, _, None)) => Err(format!(
            "push_one_dirty: uuid={} waits for folder '{}' to push before pushing to '{}'",
            n.uuid, folder, n.label
        )),
        Some((folder, state, Some(why))) => {
            let why = why.strip_prefix("permanent: ").unwrap_or(&why);
            // Only a blocked create or rename holds a note (a refused delete
            // does not — see `pending_folder_change_over`).
            let (what, remedy) = if state == DirtyNew {
                ("created", ". Rename that folder or press Try again on it")
            } else {
                (
                    "renamed",
                    ", which kept its old name. Rename that folder (back to its old name works) or \
                     press Try again on it",
                )
            };
            let reason = format!(
                "{FOLDER_WAIT_PREFIX}{folder}' could not be {what} on the server ({why}){remedy}, \
                 or move this note to another folder."
            );
            db.mark_push_blocked(&n.uuid, &n.account_id, &reason).map_err(|e| e.to_string())?;
            Err(format!("push_one_dirty: uuid={} blocked — {reason}", n.uuid))
        }
    }
}

#[cfg(test)]
mod label_wait_for_folder_push_tests {
    use super::*;
    use crate::test_support::{note, temp_db};

    /// Filing (`llm::filing`) and the note push decide "blocked" separately:
    /// the push looks at the NEAREST folder that holds notes
    /// (`pending_folder_change_over`), filing at ANY blocked one at or above
    /// (`folders_blocking_notes`). They share one SQL clause, but nothing
    /// else pins them together. Across every state of a parent and a child:
    ///   1. where the push would BLOCK a note, filing never files one;
    ///   2. where filing refuses to file, the push holds the note too (waits
    ///      or blocks) — filing never shuns a folder the push lets through,
    ///      as it once did for a refused delete (#162).
    #[test]
    fn filing_and_the_note_push_agree_on_every_folder_state() {
        use crate::db::FolderSyncState::{self, *};
        const ACCT: &str = "a@example.com";
        let states: [(FolderSyncState, bool); 7] = [
            (Clean, false),
            (DirtyNew, false),
            (DirtyNew, true),
            (DirtyRenamed, false),
            (DirtyRenamed, true),
            (DeletedPending, false),
            (DeletedPending, true),
        ];
        let labels = ["Notes/P", "Notes/P/C", "Notes/P/C/x", "Notes/Px", "Notes"];
        let (mut checked, mut blocks, mut waits, mut through_refused_delete) = (0, 0, 0, 0);
        for parent in states {
            for child in states {
                let db = temp_db();
                for (path, (state, blocked)) in [("Notes/P", parent), ("Notes/P/C", child)] {
                    db.upsert_folder_from_remote(ACCT, path, &format!("L-{path}")).unwrap();
                    db.force_folder_sync_state(ACCT, path, state);
                    if blocked {
                        db.mark_folder_push_blocked(ACCT, path, state, "permanent: refused").unwrap();
                    }
                }
                let blocking = db.folders_blocking_notes(ACCT).unwrap();
                for (i, label) in labels.iter().enumerate() {
                    let n = note(ACCT, &format!("u{i}")).label(label).build();
                    let push = label_wait_for_folder_push(&db, &n);
                    let push_blocks = matches!(&push, Err(e) if e.contains(" blocked — "));
                    let push_holds = push.is_err();
                    let filing_shuns = crate::llm::filing::blocked_at_or_above(&blocking, label);
                    let case = format!("parent={parent:?} child={child:?} label={label} push={push:?}");
                    assert!(!push_blocks || filing_shuns, "push blocks but filing would file here: {case}");
                    assert!(!filing_shuns || push_holds, "filing shuns a folder the push lets through: {case}");
                    checked += 1;
                    blocks += usize::from(push_blocks);
                    waits += usize::from(push_holds && !push_blocks);
                    through_refused_delete += usize::from(parent == (DeletedPending, true) && push.is_ok() && *label != "Notes" && *label != "Notes/Px");
                }
            }
        }
        assert_eq!(checked, 7 * 7 * labels.len());
        // Not vacuous: every kind of push decision was met.
        assert!(blocks > 0 && waits > 0 && through_refused_delete > 0, "blocks={blocks} waits={waits} through={through_refused_delete}");
    }

    #[test]
    fn a_note_under_a_pending_rename_waits_and_one_elsewhere_does_not() {
        let db = temp_db();
        let acct = "a@example.com";
        db.upsert_folder_from_remote(acct, "Notes/A", "Label_A").unwrap();
        db.rename_subtree(acct, "Notes/A", "Notes/B").unwrap();
        let held = note(acct, "u1").label("Notes/B").build();
        let free = note(acct, "u2").label("Notes/Elsewhere").build();

        let err = label_wait_for_folder_push(&db, &held).unwrap_err();
        assert!(err.contains("Notes/B"), "{err}");
        assert!(label_wait_for_folder_push(&db, &free).is_ok());

        // Once the rename pushes, the same note goes ahead.
        db.mark_folder_renamed(acct, "Notes/B").unwrap();
        assert!(label_wait_for_folder_push(&db, &held).is_ok());
    }

    /// A refused rename blocks the folder; a note inside it must not push by
    /// name (it would be filed into the other folder holding that name), and
    /// must not retry forever either. It is blocked naming the folder, and
    /// re-armed once the folder's block is gone — here by "Try again".
    #[test]
    fn a_note_under_a_refused_rename_is_blocked_and_re_armed_with_its_folder() {
        let db = temp_db();
        let acct = "a@example.com";
        db.upsert_folder_from_remote(acct, "Notes/A", "Label_A").unwrap();
        note(acct, "u1").label("Notes/A").insert(&db);
        db.rename_subtree(acct, "Notes/A", "Notes/B").unwrap();
        db.apply_local_edit("u1", acct, "edited", "<div>edited</div>", "Notes/B", &crate::provenance::Actor::test()).unwrap();
        db.mark_folder_push_blocked(acct, "Notes/B", db::FolderSyncState::DirtyRenamed, "Gmail refused").unwrap();
        let n = db.get("u1", acct).unwrap().unwrap();
        assert_eq!(n.label, "Notes/B");

        let err = label_wait_for_folder_push(&db, &n).unwrap_err();
        assert!(err.contains("blocked"), "{err}");
        let blocked = db.get("u1", acct).unwrap().unwrap();
        assert!(blocked.push_blocked_reason.as_deref().unwrap().starts_with(FOLDER_WAIT_PREFIX));
        assert!(db.list_dirty().unwrap().is_empty(), "no retry every tick");
        assert!(!db.has_pending_pushes(acct).unwrap(), "a Draining account can still be removed");

        // Still blocked folder: the note stays blocked.
        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 0);
        // "Try again" on the folder clears its block; the note follows.
        assert!(db.clear_folder_push_block(acct, "Notes/B").unwrap());
        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 1);
        assert!(db.get("u1", acct).unwrap().unwrap().push_blocked_reason.is_none());
        assert_eq!(db.list_dirty().unwrap().len(), 1);
    }

    /// A note filed into a new folder whose create was refused used to push
    /// anyway, meet the same refusal (on Gmail `adopt_on_conflict`'s), and be
    /// blocked with the backend's text — which no re-arm matches, so when a
    /// pull later adopted the folder (`upsert_folder_from_remote`) the note
    /// stayed blocked. It is held by the folder instead, and re-armed with it.
    #[test]
    fn a_note_in_a_refused_new_folder_is_re_armed_when_a_pull_adopts_the_folder() {
        let db = temp_db();
        let acct = "a@example.com";
        db.create_folder_local_new(acct, "Notes/New").unwrap();
        note(acct, "u1").label("Notes/New").insert(&db);
        db.apply_local_edit("u1", acct, "t", "<div>t</div>", "Notes/New", &crate::provenance::Actor::test()).unwrap();
        db.mark_folder_push_blocked(
            acct, "Notes/New", db::FolderSyncState::DirtyNew,
            "permanent: Gmail refused to create label 'Notes/New' (HTTP 409) and has no label of exactly that name to adopt: {}",
        ).unwrap();
        let n = db.get("u1", acct).unwrap().unwrap();

        assert!(label_wait_for_folder_push(&db, &n).unwrap_err().contains("blocked"));
        let reason = db.get("u1", acct).unwrap().unwrap().push_blocked_reason.unwrap();
        assert!(reason.starts_with(FOLDER_WAIT_PREFIX), "{reason}");
        assert!(reason.contains("could not be created"), "says what happened to the folder: {reason}");
        assert!(!db.has_pending_pushes(acct).unwrap());
        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 0, "folder still blocked");

        db.upsert_folder_from_remote(acct, "Notes/New", "Label_9").unwrap(); // the pull adopts it

        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 1);
        assert_eq!(db.list_dirty().unwrap().len(), 1, "pushes again");
    }

    /// A new folder whose create is merely pending does not hold its notes:
    /// the note's push creates the label itself and the folder's adopts it.
    #[test]
    fn a_note_in_a_pending_new_folder_is_not_held() {
        let db = temp_db();
        let acct = "a@example.com";
        db.create_folder_local_new(acct, "Notes/New").unwrap();
        let n = note(acct, "u1").label("Notes/New").build();
        assert!(label_wait_for_folder_push(&db, &n).is_ok());
    }

    /// A folder whose DELETE was refused still exists remotely under its
    /// name, so a note filed there (it is listed again) pushes into it. Held,
    /// it could never push: Try again on the delete is refused while the note
    /// is in it (review of this PR). A pending delete still holds it.
    #[test]
    fn a_note_under_a_refused_delete_is_not_held() {
        let db = temp_db();
        let acct = "a@example.com";
        db.upsert_folder_from_remote(acct, "Notes/Old", "Label_5").unwrap();
        db.mark_folder_deleted(acct, "Notes/Old").unwrap();
        note(acct, "u1").label("Notes/Old").insert(&db);
        let n = db.get("u1", acct).unwrap().unwrap();
        assert!(label_wait_for_folder_push(&db, &n).unwrap_err().contains("waits"), "pending delete: wait");
        db.mark_push_blocked("u1", acct, &format!("{FOLDER_WAIT_PREFIX}Notes/Old' could not be deleted")).unwrap();

        db.mark_folder_push_blocked(acct, "Notes/Old", db::FolderSyncState::DeletedPending, "permanent: busy").unwrap();

        assert!(label_wait_for_folder_push(&db, &n).is_ok());
        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 1, "an older hold is released");
    }

    /// Only the folder-caused blocks are re-armed; any other refusal stays.
    #[test]
    fn clearing_folder_waits_leaves_other_blocks_alone() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").label("Notes").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: attachment on Exchange").unwrap();
        assert_eq!(db.clear_folder_wait_blocks(acct, FOLDER_WAIT_PREFIX).unwrap(), 0);
        assert!(db.get("u1", acct).unwrap().unwrap().push_blocked_reason.is_some());
    }
}

pub(super) async fn push_one_dirty(
    state: &State<'_, AppState>,
    n: &db::CachedNote,
) -> Result<Option<PushConfirmation>, PushFailure> {
    let existing_gmail_id = if n.id.is_empty() { None } else { Some(n.id.as_str()) };
    // Captured before save_note_full runs: whether THIS push is a create
    // (no remote object exists yet) is exactly "no id going in" — the
    // signal push_one_dirty_db needs to decide whether to persist `id`
    // unconditionally afterward. See push_one_dirty_db's doc comment.
    let was_create = existing_gmail_id.is_none();
    let existing_uuid = Some(n.uuid.as_str());
    let existing_x_mail = n.x_mail_created_date.as_deref();
    // Load this note's stored attachments so save_note can re-emit any the body
    // still references (multipart/related) instead of stripping them.
    let attachments = state
        .db
        .list_attachments(&n.account_id, &n.uuid)
        .unwrap_or_default();
    // `Capabilities::for_backend(_).save_semantics`, not the raw
    // `backend_kind` — see `not_found_means_deleted_remotely`'s doc comment
    // for why this indirection is itself the altitude fix, not decoration.
    let (save_semantics, writes, kind) = {
        let list = state.accounts.lock().unwrap();
        let kind = list.iter().find(|a| a.id == n.account_id).map(|a| a.backend_kind);
        let caps = kind.map(backend::Capabilities::for_backend);
        (caps.map(|c| c.save_semantics), caps.map(|c| c.writes), kind)
    };
    // Before any remote work, and for every push kind: a note under a pending
    // or refused folder rename must not reach the remote by its new name.
    label_wait_for_folder_push(&state.db, n)?;
    let v = vertical_for(state, &n.account_id).await?;

    // `None` (account not found — should not happen, `vertical_for` above
    // would already have refused) defaults to `Writes::ALL` rather than
    // `Unsupported`: this branch must never CHANGE behaviour for a backend
    // it does not recognise, and every backend before iCloud always took the
    // content path regardless.
    match dirty_push_kind(writes.unwrap_or(backend::Writes::ALL), was_create) {
        DirtyPushKind::Unsupported => {
            let reason = "this backend cannot accept this write".to_string();
            log!(
                "push_one_dirty: uuid={} — {} (writes.notes=false, writes.relocate=false, \
                 or a create with content refused)",
                n.uuid, reason
            );
            state.db.mark_push_blocked(&n.uuid, &n.account_id, &reason)
                .map_err(|e| e.to_string())?;
            return Err(reason.into());
        }
        // **Bypasses `save_note_full` entirely.** The whole point: a backend
        // in this branch refuses almost every content push
        // (`compose::writability`'s CRDT gate on iCloud), and this row's
        // content did not change — only `move_notes_batch` can dirty a row
        // here, per this function's own doc comment. Sending it through
        // `save_note_full` anyway would hit that gate for no reason and
        // permanently block a note whose folder change CloudKit accepts fine
        // on its own (measured live, `icloud_relocation_selftest`, 2026-08-24).
        DirtyPushKind::MoveOnly => {
            let moved = match v.move_note(&n.id, std::slice::from_ref(&n.label), &[]).await {
                Ok(m) => m,
                Err(backend::TransportError::NotFound)
                    if not_found_means_deleted_remotely(save_semantics, /* was_create */ false) =>
                {
                    log!(
                        "push_one_dirty: uuid={} remote id={} 404'd on a move-only push — \
                         deleted remotely while dirty locally; dropping the local row",
                        n.uuid, n.id
                    );
                    state.db.delete(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
                    return Ok(None);
                }
                Err(e @ backend::TransportError::Permanent { .. }) => {
                    log!(
                        "push_one_dirty: uuid={} move-only push refused permanently: {}",
                        n.uuid, e
                    );
                    return Err(record_permanent_refusal(&state.db, n, &e)?.into());
                }
                Err(e) => return Err(e.to_string().into()),
            };
            // iCloud's `move_note` always returns `Some` — it writes the
            // note's own record, so it always has a fresh version to report
            // (see `Transport::move_note`'s doc comment). `None` is only
            // possible for a hypothetical future MoveOnly backend whose move
            // is genuinely separate from the note object; falling back to
            // what was already cached is the safe default for that case,
            // not a path this account's writes take.
            let (version, date) = match moved {
                Some(v) => (v.version, v.date),
                None => (n.remote_version.clone().unwrap_or_default(), n.date.clone()),
            };
            let saved = backend::SavedNote {
                id: n.id.clone(),
                version,
                uuid: n.uuid.clone(),
                date,
                created_date: None,
                body_html: n.body_html.clone(),
                local_version: 0,
            };
            // A move never assigns a new identity — rekeyed is always false.
            push_one_dirty_db(&state.db, n, &saved, &n.uuid, false, false)?;
            // No content receipt: `push_confirms_content(MoveOnly)` is false
            // because this path never sent a body.
            debug_assert!(!push_confirms_content(DirtyPushKind::MoveOnly));
            return Ok(None);
        }
        DirtyPushKind::Content => {}
    }

    // Is the remote still at the revision this edit was based on? A content
    // push carries the whole note, so one based on a stale copy would erase
    // whatever another device wrote since. See `check_push_base`.
    if let Some(k) = kind {
        let labels = (push_base_check(k) == PushBaseCheck::Replaced).then(|| GmailLabelCopies::new(state, &n.account_id));
        let probe = VerticalBaseProbe { v: v.as_ref(), labels };
        if let BasePlan::Reconciled(outcome) = check_push_base(&state.db, n, k, &probe).await? {
            if let Some(copy) = &outcome.copy_uuid {
                await_conflict_copy_push(&n.account_id, copy);
            }
            return Err(PushFailure {
                message: "the remote changed since this edit's base — reconciled instead of written over".into(),
                remote_changed: outcome.changed,
            });
        }
    }

    // A Gmail create whose answer an earlier attempt lost may already be in
    // Gmail; push over that message instead of inserting a second one — see
    // `prepare_gmail_create`. A failed lookup fails this push: inserting
    // blind is the duplicate.
    let create_target = if was_create && kind.is_some_and(orphan_cleanup_supported) {
        let lookup = GmailLabelCopies::new(state, &n.account_id);
        let target = prepare_gmail_create(&state.db, n, &lookup).await?;
        if let Some(found) = &target.existing {
            log!(
                "push_one_dirty: uuid={} an earlier create already landed as {} (+{} more) — \
                 replacing it rather than inserting again",
                n.uuid, found, target.stale.len()
            );
        }
        target
    } else {
        CreateTarget::default()
    };
    let op = backend::SaveOp {
        title: &n.title, body_html: &n.body_html,
        existing_remote_id: create_target.existing.as_deref().or(existing_gmail_id), existing_uuid,
        existing_created_date: existing_x_mail.or(create_target.created_date.as_deref()), label: &n.label,
        base_version: n.remote_version.as_deref(),
    };
    // Read before the push: afterwards the label exists and the stale cache
    // is exactly what this has to detect. See `label_cache_lacks`.
    let creates_label = label_cache_lacks(state, &n.account_id, &n.label);
    let pushed = v.save_note_full(&op, &attachments).await;
    // Whatever the outcome: the label may exist now even if the insert after
    // it failed, and a stale map would let the folder prune drop its row.
    if creates_label {
        invalidate_label_cache(state, &n.account_id);
    }
    let mut saved = match pushed {
        Ok(s) => s,
        // The note exists locally and is dirty, but no longer exists
        // remotely — measured on Microsoft: `classify_status` maps a PATCH's
        // 404 to `NotFound`, which is exactly what an Apple-side hard delete
        // (no undo path — `Capabilities::has_trash` is false on measured
        // evidence) leaves behind for a stale id. Left unhandled the row
        // retries every tick forever: `has_pending_pushes` never clears for
        // this uuid, the account can never leave Draining, and
        // `remove_account` refuses a Draining account (gotcha #2) — the
        // account becomes permanently unremovable.
        //
        // MUST be gated to `InPlaceUpdateNeedsExplicitMove`
        // (`not_found_means_deleted_remotely` takes `save_semantics`, not
        // just `was_create`). `RelocatesOnContentPush` backends (Gmail) are
        // NOT exempt by construction: every save failure routes through
        // `classify_str` (`backend/gmail/transport.rs`), a substring test —
        // `err.contains(" 404")` against `format!("Save failed {}: {}",
        // status, text)` (`backend/gmail/wire.rs`) — so any HTTP 404 from
        // `POST /gmail/v1/users/me/messages` (rate limiting, a malformed
        // body, an account-level restriction — nothing to do with the note
        // being gone) yields `TransportError::NotFound` too, with
        // `was_create == false` for any note that already has an id. Without
        // the gate this arm would silently destroy the user's unpushed
        // edit — tags, attachments, FTS, edges, all of it — on Gmail, the
        // product's primary backend, for what was previously a harmless
        // retry.
        //
        // Only on an UPDATE (an existing remote id that's now gone) — a
        // CREATE 404ing means the destination FOLDER vanished, a different
        // and much rarer failure this fix does not attempt to characterise;
        // it falls through to the generic error path below and keeps
        // retrying, same as before this fix.
        Err(backend::TransportError::NotFound) if not_found_means_deleted_remotely(save_semantics, was_create) => {
            // Drop the row rather than re-create it. Re-creating would
            // silently resurrect the note under a fresh remote identity —
            // undoing an Apple-side delete that has, by design, no undo path
            // to offer (measured: Deleted Items held zero items afterward).
            // The pending local edit is lost, but that mirrors what already
            // happened on every OTHER replica the moment the user deleted
            // the note there; clearing `dirty` without deleting the row
            // would be worse — it would mark a note "synced" that was never
            // actually written anywhere.
            log!(
                "push_one_dirty: uuid={} remote id={} 404'd on push — deleted remotely \
                 while dirty locally; dropping the local row rather than retrying forever \
                 or resurrecting a note the user explicitly deleted",
                n.uuid, n.id
            );
            state.db.delete(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
            return Ok(None);
        }
        // Refused permanently: retrying THIS push unchanged can never
        // succeed (see `TransportError`'s doc comment). Every other arm
        // below flattens the error to a String and lets the worker log it,
        // which for a Permanent means re-issuing the identical doomed
        // request every 5 seconds until the app is closed — measured
        // 2026-08-17 on a Microsoft account whose Notes folder had no
        // discoverable id: 5,816 attempts, zero successes, and the note
        // meanwhile showed "Saved" in the toolbar and then dropped out of
        // the list entirely (no list path returns a note the remote has
        // never seen).
        //
        // Record the reason on the row and stop. Three things this
        // deliberately does NOT do:
        //
        //   - It does not clear `dirty`. The note really does hold unsent
        //     content; saying otherwise is the lie being fixed.
        //   - It does not delete the row the way `push_folder` does for a
        //     folder it cannot create. For a note that is data loss.
        //   - It does not schedule its own retry. `Db::clear_push_blocks`
        //     (user action) and `apply_local_edit` (user edits again) are
        //     the re-arm paths; see `clear_push_blocks` for why there is no
        //     automatic one.
        //
        // `has_pending_pushes` stops counting the row once it is blocked, so
        // this cannot wedge a Draining account the way the unhandled case
        // could have (gotcha #2).
        Err(e @ backend::TransportError::Permanent { .. }) => {
            log!(
                "push_one_dirty: uuid={} refused permanently — recording it on the row and \
                 giving up rather than retrying every tick: {}",
                n.uuid, e
            );
            return Err(record_permanent_refusal(&state.db, n, &e)?.into());
        }
        // See `refetch_on_conflict`. The push still reports the conflict; the
        // refetch only makes sure the keep-both reconcile happens now rather
        // than on a pull that may never come.
        Err(e @ backend::TransportError::Conflict { .. }) if kind.is_some_and(refetch_on_conflict) => {
            let mut remote_changed = false;
            if let Some(k) = kind {
                if let Some(outcome) = refetch_after_conflict(&state.db, v.as_ref(), n, k).await {
                    if let Some(copy) = &outcome.copy_uuid {
                        await_conflict_copy_push(&n.account_id, copy);
                    }
                    remote_changed = outcome.changed;
                }
            }
            return Err(PushFailure { message: e.to_string(), remote_changed });
        }
        Err(e) => return Err(e.to_string().into()),
    };

    // Exchange's PATCH is a real in-place update that never touches
    // `parentFolderId` (spec §B1's third dispatch — `POST /me/messages/
    // {id}/move` — was never wired anywhere before this fix). A label change
    // on this backend therefore needs an EXPLICIT move after the PATCH, or
    // the remote note stays in its old folder forever while the local cache
    // believes it moved (Critical 2, whole-branch review 2026-08-15).
    //
    // Scoped to `InPlaceUpdateNeedsExplicitMove` backends, not dispatched
    // generically for every backend: `RelocatesOnContentPush` backends
    // (Gmail, LocalFs) already relocate the note as an intrinsic part of
    // `save_note_full` (Gmail inserts under the new label and trashes the
    // old message; LocalFs writes into the new folder's directory and
    // removes the old file), so an extra `move_note` call there would be
    // redundant at best — and for Gmail specifically WRONG, since its
    // `Transport::move_note` expects resolved Gmail label ids (see
    // `restore_note`'s `id_of` resolution), not the Jodd PATH this check
    // has on hand.
    //
    // "Previous remote folder" comes from the cached row's `remote_label`
    // (db.rs migration #16) rather than a fetch or a `folder_ids` reverse
    // lookup: a fetch would cost a full mailbox scan on EVERY content edit
    // (`fetch_note`'s own doc comment prices that at "an explicit user
    // action", which a 5-second worker tick is not), and `folder_ids` is
    // Microsoft-internal to the vertical with no path here to read it from.
    // `remote_label` is a plain local-first SQLite read, and it doubles as
    // the "did the label actually change" signal: `None` (never confirmed,
    // e.g. before this migration ships or before the row's first push)
    // safely defaults to "no move" rather than firing on every edit — the
    // gap is bounded to one push and self-heals via the very next
    // `upsert_from_remote` or `mark_pushed`. Only runs on an UPDATE: a
    // CREATE already lands directly in the right folder via `folder_ids`
    // inside `save_note_full`, so there is nothing to move.
    if push_needs_explicit_move_dispatch(save_semantics, was_create) {
        let remote_label = state.db.get_remote_label(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
        if note_needs_explicit_move(remote_label.as_deref(), &n.label) {
            // The move PATCHes the SAME message the content push above may
            // have just PATCHed — its response, not the content push's, is
            // the authoritative version afterward. See `apply_move_version`.
            let moved = v.move_note(&saved.id, std::slice::from_ref(&n.label), &[])
                .await
                .map_err(|e| e.to_string())?;
            apply_move_version(&mut saved, moved);
        }
    }

    // The backend may assign an identity Jodd cannot choose, and the cache
    // must converge to it. Exchange does this on every create
    // (internetMessageId); Gmail does it too whenever the cached uuid fails
    // to canonicalize and `resolve_uuid_for_save` (gmail/wire.rs) mints a
    // fresh one — so this is backend-agnostic, not Microsoft-only, even
    // though Microsoft's create path is the only place it fires today in
    // practice. Guarding on is_empty keeps LocalFs (which may not fill uuid)
    // on its current path.
    let pushed_uuid = if saved.uuid.is_empty() { n.uuid.clone() } else { saved.uuid.clone() };
    let rekeyed = pushed_uuid != n.uuid;

    // Extend the in-flight guard to the NEW uuid before the row moves — see
    // PushingGuard's doc comment for the race this closes. `_guard` releases
    // on every exit from this scope, including the `?`s inside
    // push_one_dirty_db, so no fallible step between here and mark_pushed
    // can leak the entry.
    let _guard = rekeyed.then(|| {
        PushingGuard::new(&state.pushing, (n.account_id.clone(), pushed_uuid.clone()))
    });

    push_one_dirty_db(&state.db, n, &saved, &pushed_uuid, rekeyed, was_create)?;

    // Further copies earlier lost creates left. Trashed only now, after the
    // insert landed — the same delete-last order as `save_note`'s trash-old,
    // and like it best-effort: a miss leaves a duplicate, never a loss.
    for stale in &create_target.stale {
        match v.delete(stale).await {
            Ok(()) => log!("push_one_dirty: uuid={} trashed earlier create's copy {}", pushed_uuid, stale),
            Err(e) => log!("push_one_dirty: uuid={} could not trash earlier create's copy {}: {}", pushed_uuid, stale, e),
        }
    }

    // The content receipt. `saved.body_html` is what actually reached the
    // backend, and `pushed_uuid` is the identity the row now lives under (a
    // create may have rekeyed it out from under the open editor — gotcha
    // #16), so the frontend can match it against the note it is showing.
    Ok(push_confirms_content(DirtyPushKind::Content).then(|| PushConfirmation {
        account_id: n.account_id.clone(),
        uuid: pushed_uuid,
        body_html: saved.body_html.clone(),
    }))
}

/// Record a `Permanent` push refusal on the row (gotcha #14) and return the
/// reason the user reads. A refusal of the remote's own document
/// (`is_blocked_by_remote_document`) is recorded as such, and the editor
/// locks the note on it; any other block leaves the editor open, since an
/// edit or a move may be the fix. DB-only for the same reason
/// `push_one_dirty_db` is.
pub(super) fn record_permanent_refusal(
    db: &db::Db,
    n: &db::CachedNote,
    e: &backend::TransportError,
) -> Result<String, String> {
    let reason = e.to_string();
    if e.is_blocked_by_remote_document() {
        db.mark_push_blocked_by_remote(&n.uuid, &n.account_id, &reason)
    } else {
        db.mark_push_blocked(&n.uuid, &n.account_id, &reason)
    }
    .map_err(|e| e.to_string())?;
    Ok(reason)
}

/// The DB-only tail of `push_one_dirty` — rekey (if the backend assigned a
/// new identity), persist the remote id unconditionally when this push was a
/// CREATE, then the optimistic-locked `mark_pushed`. Split out the same way
/// `reconcile_one_db` is (see its doc comment): `tauri::State` has no public
/// constructor outside a running Tauri app, so this is what makes the
/// sequence testable at all — including the duplicate-create race a
/// fix-round-1 review on Task 6 caught (`push_one_dirty_db_tests` below).
pub(super) fn push_one_dirty_db(
    db: &db::Db,
    n: &db::CachedNote,
    saved: &backend::SavedNote,
    pushed_uuid: &str,
    rekeyed: bool,
    was_create: bool,
) -> Result<(), String> {
    if rekeyed {
        db.rekey_note_uuid(&n.uuid, pushed_uuid, &n.account_id).map_err(|e| e.to_string())?;
    }

    // A Gmail update is a create too, as far as `id` is concerned: it inserts
    // a new message and trashes the one `n.id` named, so a guard miss that
    // left `id` behind would aim the next push's trash-old at the trashed
    // message and orphan the live one (measured 2026-09-26, see
    // `a_concurrent_edit_during_a_gmail_update_still_records_the_new_message_id`).
    if was_create || saved.id != n.id {
        // Unconditional, deliberately NOT gated by mark_pushed's
        // local_version guard below — see `Db::set_remote_id`'s doc comment.
        // Without this, a local edit landing mid-flight makes mark_pushed's
        // guarded UPDATE a no-op, `id` stays empty, and the NEXT tick reads
        // `existing_remote_id: None` again — taking the CREATE branch a
        // second time. On Microsoft that mints a second, genuinely distinct
        // `internetMessageId`: a visible duplicate note with no dedupe to
        // collapse it (`find_ids_for_uuid` is still unimplemented,
        // `DedupSummary` is always empty for this backend).
        db.set_remote_id(pushed_uuid, &n.account_id, &saved.id).map_err(|e| e.to_string())?;
    }

    // Unguarded for the same reason as `set_remote_id`: the remote now holds
    // this creation date whether or not a concurrent edit makes the guard
    // below miss, and the next push must carry it rather than mint "now".
    // Fill-only, so a date the row already has is never replaced.
    if let Some(created) = saved.created_date.as_deref().filter(|s| !s.is_empty()) {
        db.keep_created_date(pushed_uuid, &n.account_id, created).map_err(|e| e.to_string())?;
    }

    // No separate re-derive call follows: `rekey_note_uuid` already moves
    // `note_tags`/`tag_tombstones`/`attachments`/`edges` to `pushed_uuid` and
    // re-indexes FTS under it, all inside its own transaction (see that
    // function's doc comment in db.rs). `saved.body_html` is byte-identical
    // to `n.body_html` here (save_note_full always returns the editor-view
    // input unchanged), so the content `rekey_note_uuid` just re-derived FTS
    // from is exactly what `mark_pushed` below writes back — nothing for a
    // second derivation pass to catch that the first one missed.
    db.mark_pushed(
        pushed_uuid,
        &n.account_id,
        &saved.id,
        &saved.version,
        &saved.date,
        &saved.body_html,
        n.local_version,
    ).map_err(|e| e.to_string())?;
    // If an edit landed mid-flight, the guard above missed and the row is
    // still dirty — but the remote now holds this push, and the newer edit was
    // made on top of it. Without this its base stays the version BEFORE the
    // push, and the next push's base check (or a pull) reads Jodd's own write
    // as another device's edit. Dirty rows only, so a clean push is untouched.
    db.adopt_pushed_base(pushed_uuid, &n.account_id, &saved.version, &saved.body_html).map_err(|e| e.to_string())?;
    Ok(())
}

/// The merge that keeps an unsendable note on screen.
///
/// Measured 2026-08-17: `list_cached_notes` reported 2 notes for the account
/// while `list_notes` reported 0 on three consecutive polls, because both list
/// paths are built from what the backend returned and a note whose create was
/// refused has no backend object. The frontend reads "absent from the fetch"
/// as "gone" after a 30 s grace window, so the note the toolbar had just
/// called "Saved" left the list on its own.
#[cfg(test)]
mod append_unpushed_notes_tests {
    use super::*;
    use crate::test_support::note;

    fn temp_db() -> db::Db {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        db::Db::open_unencrypted(&path).expect("open temp db")
    }

    #[test]
    fn a_note_the_remote_has_never_seen_is_added_back_to_the_listing() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: no Exchange folder id").unwrap();

        // What the backend returned: nothing. This IS the measured case.
        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, None, &mut result);

        assert_eq!(result.len(), 1, "the note must not vanish just because Graph never saw it");
        assert_eq!(result[0].uuid, "u1");
        assert!(result[0].push_blocked_reason.is_some(), "and it must carry WHY");
    }

    /// A blocked note that the remote DOES return (a blocked update, where the
    /// old remote copy still exists) must appear once, not twice.
    #[test]
    fn a_blocked_note_the_remote_still_holds_is_not_duplicated() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: nope").unwrap();

        let mut result = vec![db.get("u1", acct).unwrap().unwrap().to_frontend_note()];
        append_unpushed_notes(&db, acct, None, &mut result);

        assert_eq!(result.len(), 1);
    }

    /// The folder-scoped path replaces exactly the notes in one folder, so a
    /// blocked note from a different folder would be filed in the wrong place
    /// rather than merely shown twice.
    #[test]
    fn the_folder_scoped_merge_only_adds_notes_from_that_folder() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").label("Notes").insert(&db);
        note(acct, "u2").label("Notes/Other").insert(&db);
        db.mark_push_blocked("u1", acct, "permanent: nope").unwrap();
        db.mark_push_blocked("u2", acct, "permanent: nope").unwrap();

        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, Some("Notes"), &mut result);

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].uuid, "u1");
    }

    /// 2026-11-18: moved to another folder, the note showed there, vanished,
    /// and came back. Until the worker pushes the move the remote has nothing
    /// in the destination, so the destination's listing came back without it
    /// and the frontend dropped it. SQLite already files it there.
    #[test]
    fn a_moved_note_not_yet_pushed_stays_in_its_new_folder() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").label("Notes/A").insert(&db);
        db.move_notes_batch(acct, &["u1".to_string()], "Notes/B", &crate::provenance::Actor::test()).unwrap();

        // The remote's Notes/B: nothing yet.
        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, Some("Notes/B"), &mut result);
        assert_eq!(result.iter().map(|n| (n.uuid.as_str(), n.label.as_str())).collect::<Vec<_>>(), [("u1", "Notes/B")]);

        // The full listing too, whatever folder the remote still has it in.
        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, None, &mut result);
        assert_eq!(result.len(), 1);
    }

    /// The other half: the folder the note LEFT still returns its message
    /// until the push lands, and a folder view that took it would file it
    /// back there (and, beside the moved copy, twice in the store).
    #[test]
    fn a_folder_listing_leaves_out_a_note_filed_elsewhere() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").label("Notes/A").insert(&db);
        let mut stale = db.get("u1", acct).unwrap().unwrap().to_frontend_note();
        db.move_notes_batch(acct, &["u1".to_string()], "Notes/B", &crate::provenance::Actor::test()).unwrap();
        crate::listing_commands::overlay_cached_row(&mut stale, &db.get("u1", acct).unwrap().unwrap());

        let mut result = vec![stale];
        append_unpushed_notes(&db, acct, Some("Notes/A"), &mut result);
        assert!(result.is_empty(), "{result:?}");
    }

    /// A CLEAN row the listing lacks is a note the remote deleted — the prune
    /// owns that, and the listing must not bring it back.
    #[test]
    fn a_clean_note_the_listing_lacks_is_not_added_back() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);

        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, None, &mut result);
        assert!(result.is_empty());
    }

    /// Another account's problems must not appear in this account's listing.
    #[test]
    fn the_merge_is_scoped_to_one_account() {
        let db = temp_db();
        note("a@example.com", "u1").insert(&db);
        note("b@example.com", "u2").insert(&db);
        db.mark_push_blocked("u2", "b@example.com", "permanent: nope").unwrap();

        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, "a@example.com", None, &mut result);

        assert!(result.is_empty());
    }

    /// The listing is how the editor learns a note is locked; a blocked note
    /// merged back in must say which kind of block it is.
    #[test]
    fn a_note_blocked_by_the_remote_says_so_in_the_listing() {
        let db = temp_db();
        let acct = "a@example.com";
        note(acct, "u1").insert(&db);
        db.mark_push_blocked_by_remote("u1", acct, "permanent: open it in Apple Notes").unwrap();

        let mut result: Vec<gmail::Note> = Vec::new();
        append_unpushed_notes(&db, acct, None, &mut result);

        assert!(result[0].push_blocked_by_remote);
    }
}

/// `record_permanent_refusal` is the part of `push_one_dirty`'s two
/// `Permanent` arms that can be tested without a `tauri::State`.
#[cfg(test)]
mod record_permanent_refusal_tests {
    use super::*;
    use crate::test_support::{note, temp_db};

    fn dirty(db: &db::Db, acct: &str, uuid: &str) -> db::CachedNote {
        note(acct, uuid).insert(db);
        db.apply_local_edit(uuid, acct, "t", "<div>edit</div>", "Notes", &crate::provenance::Actor::test()).unwrap();
        db.get(uuid, acct).unwrap().unwrap()
    }

    /// The 2026-08-27 case: iCloud refused a note on the remote's own
    /// document. The row must be blocked, flagged so the editor locks, and
    /// out of the next tick's queue.
    #[test]
    fn a_refusal_of_the_remote_document_blocks_flags_and_stops_the_retry() {
        let db = temp_db();
        let acct = "icloud:a@example.com";
        let n = dirty(&db, acct, "u1");
        let e = crate::backend::icloud::refused(
            crate::backend::icloud::compose::Unwritable::LayersDoNotRoundTrip,
        );

        let reason = record_permanent_refusal(&db, &n, &e).unwrap();

        let row = db.get("u1", acct).unwrap().unwrap();
        assert_eq!(row.push_blocked_reason.as_deref(), Some(reason.as_str()));
        assert!(reason.contains("open it in Apple Notes"), "the reason is the user's instruction");
        assert!(row.push_blocked_by_remote, "the editor locks on this");
        assert!(db.list_dirty().unwrap().is_empty(), "the next tick does not retry it");
    }

    /// The 2026-08-17 case: Microsoft's missing folder id. Blocked, but an
    /// edit or a move can fix it, so the editor must stay open.
    #[test]
    fn an_ordinary_permanent_refusal_blocks_without_the_flag() {
        let db = temp_db();
        let acct = "microsoft:a@example.com";
        let n = dirty(&db, acct, "u1");
        let e = crate::backend::TransportError::Permanent {
            source: anyhow::anyhow!("no Exchange folder id for 'Notes'"),
        };

        record_permanent_refusal(&db, &n, &e).unwrap();

        let row = db.get("u1", acct).unwrap().unwrap();
        assert!(row.push_blocked_reason.is_some());
        assert!(!row.push_blocked_by_remote);
        assert!(db.list_dirty().unwrap().is_empty(), "the next tick does not retry it");
    }
}

#[cfg(test)]
mod push_one_dirty_db_tests {
    use super::*;

    fn saved_note(id: &str, uuid: &str, version: &str, body_html: &str) -> backend::SavedNote {
        backend::SavedNote {
            id: id.to_string(),
            version: version.to_string(),
            uuid: uuid.to_string(),
            date: "Mon, 14 Aug 2026 10:00:00 +0700".to_string(),
            created_date: None,
            body_html: body_html.to_string(),
            local_version: 0,
        }
    }

    /// The exact race fix-round-1's review (finding 1) caught, reproduced at
    /// the DB layer `reconcile_one_db` already proved out is testable
    /// without `tauri::State`.
    ///
    /// A note is created locally (dirty, `id=""`, `local_version=1`). The
    /// worker starts pushing it — captures `n.local_version=1` — but before
    /// the push's DB tail runs, a second local edit lands and bumps
    /// `local_version` to 2. The push then succeeds remotely (Exchange
    /// assigns `saved.id`), so `push_one_dirty_db` runs with the STALE
    /// `n.local_version=1` a caller captured before that edit.
    ///
    /// `mark_pushed`'s optimistic lock correctly refuses to match (the row
    /// really has moved past what this push reflects) — the row must stay
    /// `Dirty` with the newer body intact. But `id` must NOT stay empty:
    /// that would make the next tick's `existing_remote_id` read `None`
    /// again and re-CREATE, minting a second Exchange identity for what the
    /// user experiences as one note.
    #[test]
    fn a_concurrent_edit_during_a_create_does_not_leave_id_empty() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n0 = db::CachedNote {
            uuid: "placeholder-uuid".to_string(),
            account_id: "acc".to_string(),
            id: String::new(),
            title: "Title".to_string(),
            body_html: "<p>v1</p>".to_string(),
            date: "Mon, 14 Aug 2026 09:00:00 +0700".to_string(),
            x_mail_created_date: None,
            label: "Notes".to_string(),
            local_version: 1,
            remote_version: None,
            sync_state: db::SyncState::Dirty,
            last_synced_at: None,
            last_local_modified_at: db::now_ms(),
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
            push_blocked_reason: None,
            push_blocked_by_remote: false,
        };
        db.insert_local_new(&n0, &crate::provenance::Actor::test()).unwrap();
        // The worker's snapshot of the row (n), captured before the push —
        // still local_version 1.
        let n = db.get(&n0.uuid, "acc").unwrap().unwrap();
        assert_eq!(n.local_version, 1);

        // A second edit lands mid-flight: local_version -> 2, still dirty.
        db.apply_local_edit(&n0.uuid, "acc", "Title", "<p>v1</p><p>appended</p>", "Notes", &crate::provenance::Actor::test()).unwrap();

        // The push completes: Exchange assigned a real identity, different
        // from the local placeholder — a create, so `was_create=true` and
        // `rekeyed=true`.
        let saved = saved_note("GRAPH-ID", "real@exchange", "2026-08-14T10:00:00Z", "<p>v1</p>");
        push_one_dirty_db(&db, &n, &saved, "real@exchange", true, true).unwrap();

        let row = db.get("real@exchange", "acc").unwrap().unwrap();
        assert_eq!(row.id, "GRAPH-ID",
            "id must be remembered even though the concurrent edit made mark_pushed's guard miss — \
             otherwise the next tick reads existing_remote_id=None and creates a SECOND note");
        assert_eq!(row.sync_state, db::SyncState::Dirty,
            "mark_pushed's guard must still refuse to clean the row — the newer edit isn't pushed yet");
        assert_eq!(row.body_html, "<p>v1</p><p>appended</p>",
            "the newer local content must survive, not the stale pushed body");
    }

    /// The same guard miss on a Gmail UPDATE, which is not a create but has
    /// the create's consequence: `save_note_full` inserted a new message and
    /// trashed the old one, so `saved.id` is now the ONLY live remote copy.
    /// Measured 2026-09-26 (note 7A4C7C2F, jodd.log 10:49:36–41): a local
    /// save landed 375 ms into a push, the guard missed, `id` stayed on the
    /// already-trashed message, and the next push re-trashed that one while
    /// the message the first push inserted — 1a0dbd52d42cf728 — stayed live
    /// in the label forever. Three such orphans in Gmail for that one note.
    #[test]
    fn a_concurrent_edit_during_a_gmail_update_still_records_the_new_message_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n0 = db::CachedNote {
            uuid: "UUID-1".to_string(),
            account_id: "acc".to_string(),
            id: "OLD-MSG".to_string(),
            title: "Title".to_string(),
            body_html: "<p>v1</p>".to_string(),
            date: "Mon, 14 Aug 2026 09:00:00 +0700".to_string(),
            x_mail_created_date: None,
            label: "Notes".to_string(),
            local_version: 1,
            remote_version: None,
            sync_state: db::SyncState::Dirty,
            last_synced_at: None,
            last_local_modified_at: db::now_ms(),
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
            push_blocked_reason: None,
            push_blocked_by_remote: false,
        };
        db.insert_local_new(&n0, &crate::provenance::Actor::test()).unwrap();
        let n = db.get("UUID-1", "acc").unwrap().unwrap();

        db.apply_local_edit("UUID-1", "acc", "Title", "<p>v1</p><p>appended</p>", "Notes", &crate::provenance::Actor::test()).unwrap();

        // An update: same uuid, no rekey, not a create — but a new message id.
        let saved = saved_note("NEW-MSG", "UUID-1", "v2", "<p>v1</p>");
        push_one_dirty_db(&db, &n, &saved, "UUID-1", false, false).unwrap();

        let row = db.get("UUID-1", "acc").unwrap().unwrap();
        assert_eq!(row.id, "NEW-MSG",
            "OLD-MSG is already in Gmail's trash; the next push must replace NEW-MSG, \
             or NEW-MSG is orphaned as a live duplicate");
        assert_eq!(row.sync_state, db::SyncState::Dirty);
        assert_eq!(row.body_html, "<p>v1</p><p>appended</p>");
    }

    /// Companion to the race test above: when nothing races the push (the
    /// common case), the DB tail still ends up fully converged — rekeyed,
    /// `id`/`remote_version` stamped, and clean.
    #[test]
    fn an_uncontested_create_ends_up_clean_with_the_real_identity() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let n0 = db::CachedNote {
            uuid: "placeholder-uuid".to_string(),
            account_id: "acc".to_string(),
            id: String::new(),
            title: "Title".to_string(),
            body_html: "<p>v1</p>".to_string(),
            date: "Mon, 14 Aug 2026 09:00:00 +0700".to_string(),
            x_mail_created_date: None,
            label: "Notes".to_string(),
            local_version: 1,
            remote_version: None,
            sync_state: db::SyncState::Dirty,
            last_synced_at: None,
            last_local_modified_at: db::now_ms(),
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
            push_blocked_reason: None,
            push_blocked_by_remote: false,
        };
        db.insert_local_new(&n0, &crate::provenance::Actor::test()).unwrap();
        let n = db.get(&n0.uuid, "acc").unwrap().unwrap();

        let saved = saved_note("GRAPH-ID", "real@exchange", "2026-08-14T10:00:00Z", "<p>v1</p>");
        push_one_dirty_db(&db, &n, &saved, "real@exchange", true, true).unwrap();

        let row = db.get("real@exchange", "acc").unwrap().unwrap();
        assert_eq!(row.id, "GRAPH-ID");
        assert_eq!(row.remote_version, Some("2026-08-14T10:00:00Z".to_string()));
        assert_eq!(row.sync_state, db::SyncState::Clean);
        assert!(db.get(&n0.uuid, "acc").unwrap().is_none(), "the placeholder uuid must be gone after rekey");
    }

    /// The duplicate-on-edit defect, end to end: push → DB → push again.
    ///
    /// This is deliberately NOT a transport test. `ms_write_probe` drove the
    /// Graph calls directly and reported "create / patch / retitle / move /
    /// delete all 2xx", which was true and said nothing about whether the
    /// next edit finds the row the push left behind — so M2 shipped a defect
    /// that multiplied the user's real mailbox. CLAUDE.md's own rule, in a
    /// new costume: a gate that differs from the merge gate only proves it
    /// agrees with itself.
    ///
    /// The sequence measured on alex.h@outlook.example 2026-08-18:
    ///
    ///   1. The editor creates a note. Row is dirty, `id=""`, keyed by a
    ///      locally-minted Apple-shaped uuid.
    ///   2. The worker pushes. Exchange assigns `internetMessageId`, so the
    ///      row is REKEYED to it — the uuid the editor is holding no longer
    ///      names any row.
    ///   3. The user keeps typing. The editor autosaves under the uuid it
    ///      still holds, because nothing told it otherwise.
    ///
    /// Before the fix, step 3 inserted a second dirty row with an empty
    /// `id`, the worker CREATEd it, and one note became two — then three.
    #[test]
    fn an_edit_arriving_under_a_pre_rekey_uuid_updates_the_note_instead_of_duplicating_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();

        // 1. The editor creates the note and saves it once.
        let created = save_note_db(
            &db, "acc", accounts::BackendKind::Microsoft, None, "Note 1", "<p>first line</p>", "Notes", None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        let editor_uuid = created.uuid.clone();
        assert!(created.id.is_empty(), "nothing pushed yet");

        // 2. The worker pushes it; Exchange assigns the identity.
        let n = db.get(&editor_uuid, "acc").unwrap().unwrap();
        let saved = saved_note("GRAPH-ID", "<msg1@exchange>", "2026-08-18T04:21:04Z", "<p>first line</p>");
        push_one_dirty_db(&db, &n, &saved, "<msg1@exchange>", true, true).unwrap();
        assert!(db.get(&editor_uuid, "acc").unwrap().is_none(),
            "precondition: the rekey really did move the row out from under the editor's uuid");

        // 3. The user types more. The editor still holds the PRE-rekey uuid
        //    — it was never told about the change — and `expected_local_
        //    version` is likewise the value it last saw.
        let after = save_note_db(
            &db, "acc", accounts::BackendKind::Microsoft, Some(&editor_uuid), "Note 1", "<p>first line</p><p>second line</p>",
            "Notes", None, Some(created.local_version), &crate::provenance::Actor::test(), None,
        ).unwrap();

        let all = db.list_notes("acc").unwrap();
        assert_eq!(all.len(), 1,
            "one note the user edited twice must be ONE row, not two — a second row here is a \
             second Exchange note on the next tick, with no dedupe to collapse it");
        assert_eq!(after.uuid, "<msg1@exchange>",
            "the edit must land on the rekeyed row, and the response must echo the note's \
             CURRENT uuid — that echo is how the editor stops using the stale one");
        assert_eq!(after.id, "GRAPH-ID",
            "the surviving row keeps the remote id, so the next push PATCHes in place \
             instead of taking save_note_full's create branch again");
        assert_eq!(after.body_html, "<p>first line</p><p>second line</p>",
            "the user's newer text must be what gets pushed");
        assert_eq!(after.sync_state, db::SyncState::Dirty, "the new edit still needs pushing");
    }

    /// The forwarding address must survive being followed twice, and must
    /// not depend on the editor ever catching up.
    ///
    /// A user typing steadily produces exactly this: every push rekeys, and
    /// every autosave in between is still addressed to the ORIGINAL uuid the
    /// editor was handed when the note was created. Chain collapsing in
    /// `rekey_note_uuid` is what keeps that resolvable after the second
    /// rekey rather than dead-ending at an intermediate identity.
    #[test]
    fn a_stale_uuid_still_resolves_after_a_second_rekey() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();

        let created = save_note_db(&db, "acc", accounts::BackendKind::Microsoft, None, "N", "<p>a</p>", "Notes", None, None, &crate::provenance::Actor::test(), None).unwrap();
        let original_uuid = created.uuid.clone();

        let n = db.get(&original_uuid, "acc").unwrap().unwrap();
        let s1 = saved_note("GRAPH-1", "<msg1@exchange>", "2026-08-18T04:21:00Z", "<p>a</p>");
        push_one_dirty_db(&db, &n, &s1, "<msg1@exchange>", true, true).unwrap();

        // A second rekey of the SAME note (the identity changed again).
        let n2 = db.get("<msg1@exchange>", "acc").unwrap().unwrap();
        let s2 = saved_note("GRAPH-2", "<msg2@exchange>", "2026-08-18T04:21:19Z", "<p>a</p>");
        push_one_dirty_db(&db, &n2, &s2, "<msg2@exchange>", true, true).unwrap();

        // The editor never learned either new uuid.
        let after = save_note_db(
            &db, "acc", accounts::BackendKind::Microsoft, Some(&original_uuid), "N", "<p>a</p><p>b</p>", "Notes", None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();

        assert_eq!(after.uuid, "<msg2@exchange>",
            "A→B→C must resolve straight to C; stopping at B would leave the edit on a row \
             that no longer exists and insert a duplicate anyway");
        assert_eq!(db.list_notes("acc").unwrap().len(), 1);
    }

    /// The forwarding address must not resurrect a deleted note.
    ///
    /// If the rekeyed row is gone, the alias points nowhere. Following it
    /// anyway would file the user's edit under the REMOTE identity of a note
    /// they deleted, and the next poll would show it back. Falling back to
    /// the uuid as sent keeps this on the ordinary brand-new-note path.
    #[test]
    fn an_alias_to_a_deleted_row_does_not_resurrect_it_under_the_remote_identity() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();

        let created = save_note_db(&db, "acc", accounts::BackendKind::Microsoft, None, "N", "<p>a</p>", "Notes", None, None, &crate::provenance::Actor::test(), None).unwrap();
        let editor_uuid = created.uuid.clone();
        let n = db.get(&editor_uuid, "acc").unwrap().unwrap();
        let saved = saved_note("GRAPH-ID", "<msg1@exchange>", "2026-08-18T04:21:00Z", "<p>a</p>");
        push_one_dirty_db(&db, &n, &saved, "<msg1@exchange>", true, true).unwrap();

        db.delete("<msg1@exchange>", "acc").unwrap();

        let after = save_note_db(
            &db, "acc", accounts::BackendKind::Microsoft, Some(&editor_uuid), "N", "<p>a</p>", "Notes", None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        assert_eq!(after.uuid, editor_uuid,
            "with the target gone the alias must be ignored, not followed onto a dead row");
        assert!(after.id.is_empty(), "this is a genuinely new note, not the deleted one revived");
    }

    /// The iCloud identity trap, in the shape gotcha #16 says a regression
    /// test here must take: save → DB → save, never the wire.
    ///
    /// A CloudKit `recordName` is a plain **lowercase** UUID, so it parses —
    /// which is exactly why the old unconditional `canonicalize_uuid` call
    /// would have rewritten it. The row is keyed by the id as stored, so the
    /// second save would miss, fall into the brand-new-note branch, and leave
    /// TWO rows for one note. That is the same defect that turned one
    /// Exchange note into three (measured 2026-08-18), reached by a different
    /// road, and it would have surfaced only as "a lookup that 404s after the
    /// first save".
    #[test]
    fn an_icloud_record_name_survives_a_save_without_being_uppercased() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();

        // Exactly the recordName the live probe returned (docs/PRIOR-ART.md).
        let record_name = "f8bf619a-1b84-40eb-932d-6318ee9aeeb4";

        let first = save_note_db(
            &db, "acc", accounts::BackendKind::ICloud, Some(record_name),
            "Note", "<div>one</div>", "Notes", None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        assert_eq!(first.uuid, record_name, "the record's own identity must be what keys the row");

        // The editor saves again under the id it was handed.
        let second = save_note_db(
            &db, "acc", accounts::BackendKind::ICloud, Some(record_name),
            "Note", "<div>one</div><div>two</div>", "Notes", None,
            Some(first.local_version), &crate::provenance::Actor::test(), None,
        ).unwrap();

        assert_eq!(second.uuid, record_name);
        assert_eq!(
            db.list_notes("acc").unwrap().len(),
            1,
            "one note edited twice must be ONE row — an uppercased uuid misses the lookup and \
             inserts a second"
        );
        assert_eq!(second.body_html, "<div>one</div><div>two</div>");

        // And the contrast that makes the policy visible: the same string on
        // Gmail IS uppercased, because Apple's email backend reconciles
        // `X-Universally-Unique-Identifier` by strcmp.
        let on_gmail = save_note_db(
            &db, "gmail-acc", accounts::BackendKind::Gmail, Some(record_name),
            "Note", "<p>x</p>", "Notes", None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        assert_eq!(on_gmail.uuid, record_name.to_uppercase());
    }

    /// The `X-Mail-Created-Date` a note's first push wrote, read back out of
    /// the bytes that push sent.
    fn created_header(raw: &str) -> String {
        raw.lines()
            .find_map(|l| l.strip_prefix("X-Mail-Created-Date: "))
            .expect("every composed note carries X-Mail-Created-Date")
            .trim()
            .to_string()
    }

    /// A note created in Jodd keeps its creation date across the edits that
    /// follow its first push. Apple Notes sorts by that header.
    ///
    /// Measured 2026-10-08 in Gmail (note 31799985-DA5B-…, revisions
    /// 1a11bd4faa101645, 1a11bd5d0ab3f6b3, 1a11be4b1905bee4): three Jodd
    /// revisions of one note, each with `X-Mail-Created-Date` equal to its
    /// own `Date` — 21:05:05, 21:06:00, 21:22:15. The row was born with no
    /// created date, the push did not record the one it wrote, and a pull
    /// never repairs it because Gmail's listing reuses the cached row by id.
    #[test]
    fn a_new_gmail_note_keeps_its_created_date_across_later_pushes() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let gmail = backend::gmail::GmailVertical::new(
            "t".into(), std::collections::HashMap::new(), "a@b.com".into(), "meta".into(),
        );
        // The op `push_one_dirty` builds from the row.
        fn op_for(n: &db::CachedNote) -> backend::SaveOp<'_> {
            backend::SaveOp {
                title: &n.title, body_html: &n.body_html,
                existing_remote_id: if n.id.is_empty() { None } else { Some(n.id.as_str()) },
                existing_uuid: Some(n.uuid.as_str()),
                existing_created_date: n.x_mail_created_date.as_deref(),
                label: &n.label, base_version: n.remote_version.as_deref(),
            }
        }

        // The editor creates the note; nothing has given it a created date.
        let created = save_note_db(
            &db, "acc", accounts::BackendKind::Gmail, None, "Note", "<div>one</div>", "Notes",
            None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        assert_eq!(created.x_mail_created_date, None);

        // The worker pushes it: the CREATE mints the created date.
        let n = db.get(&created.uuid, "acc").unwrap().unwrap();
        let first = gmail.compose_note(&op_for(&n), &[]);
        let born = created_header(&first.raw);
        let first_date = first.date_header.clone();
        let saved = first.into_saved("MSG-1".into(), &n.body_html);
        push_one_dirty_db(&db, &n, &saved, &n.uuid, false, true).unwrap();

        let row = db.get(&created.uuid, "acc").unwrap().unwrap();
        assert_eq!(row.x_mail_created_date.as_deref(), Some(born.as_str()),
            "the row must remember the created date its first push wrote");

        // A later edit, pushed before any pull, carries that same date.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        save_note_db(
            &db, "acc", accounts::BackendKind::Gmail, Some(&created.uuid), "Note",
            "<div>one</div><div>two</div>", "Notes", None, Some(row.local_version),
            &crate::provenance::Actor::test(), None,
        ).unwrap();
        let n2 = db.get(&created.uuid, "acc").unwrap().unwrap();
        let second = gmail.compose_note(&op_for(&n2), &[]);
        assert_ne!(second.date_header, first_date, "precondition: a later Date header");
        assert_eq!(created_header(&second.raw), born,
            "an edit must not move the note's creation time to the moment of the edit");
    }

    /// An edit landing mid-push makes `mark_pushed`'s guard miss. The created
    /// date the push wrote is on the remote all the same, so the row keeps it
    /// — otherwise the push that follows mints another one.
    #[test]
    fn a_concurrent_edit_during_the_create_still_keeps_its_created_date() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let created = save_note_db(
            &db, "acc", accounts::BackendKind::Gmail, None, "Note", "<div>one</div>", "Notes",
            None, None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        let n = db.get(&created.uuid, "acc").unwrap().unwrap();
        db.apply_local_edit(&n.uuid, "acc", "Note", "<div>one</div><div>two</div>", "Notes",
            &crate::provenance::Actor::test()).unwrap();

        let mut saved = saved_note("MSG-1", &n.uuid, "MSG-1", "<div>one</div>");
        saved.created_date = Some("Thu, 8 Oct 2026 21:05:05 +0700".into());
        push_one_dirty_db(&db, &n, &saved, &n.uuid, false, true).unwrap();

        let row = db.get(&n.uuid, "acc").unwrap().unwrap();
        assert_eq!(row.sync_state, db::SyncState::Dirty, "precondition: the guard missed");
        assert_eq!(row.x_mail_created_date.as_deref(), Some("Thu, 8 Oct 2026 21:05:05 +0700"));
    }

    /// Fill-only: a row that already knows its creation date (a pull, or a
    /// note created in Apple Notes) keeps it whatever a push reports.
    #[test]
    fn a_push_never_replaces_a_created_date_the_row_already_has() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let created = save_note_db(
            &db, "acc", accounts::BackendKind::Gmail, None, "Note", "<div>one</div>", "Notes",
            Some("Mon, 1 Jan 2024 09:00:00 +0700"), None, &crate::provenance::Actor::test(), None,
        ).unwrap();
        let n = db.get(&created.uuid, "acc").unwrap().unwrap();

        let mut saved = saved_note("MSG-1", &n.uuid, "MSG-1", "<div>one</div>");
        saved.created_date = Some("Thu, 15 Oct 2026 09:00:00 +0700".into());
        push_one_dirty_db(&db, &n, &saved, &n.uuid, false, true).unwrap();

        let row = db.get(&n.uuid, "acc").unwrap().unwrap();
        assert_eq!(row.x_mail_created_date.as_deref(), Some("Mon, 1 Jan 2024 09:00:00 +0700"));
    }
}

#[cfg(test)]
mod sidecar_gate_tests {
    use super::*;

    fn dirty_note(uuid: &str, account_id: &str) -> db::CachedNote {
        db::CachedNote {
            uuid: uuid.to_string(),
            account_id: account_id.to_string(),
            id: "remote-id".to_string(),
            title: "Title".to_string(),
            body_html: "<p>#work</p>".to_string(),
            date: "Mon, 14 Aug 2026 09:00:00 +0700".to_string(),
            x_mail_created_date: None,
            label: "Notes".to_string(),
            local_version: 1,
            remote_version: Some("v1".to_string()),
            sync_state: db::SyncState::Clean,
            last_synced_at: None,
            last_local_modified_at: db::now_ms(),
            last_remote_modified_at: None,
            pinned: false,
            meta_msg_id: None,
            pin_dirty: false,
        push_blocked_reason: None,
        push_blocked_by_remote: false,
        }
    }

    /// Before M4, a Microsoft account's `pin_dirty` row (set via `set_pin`)
    /// would retry `put_sidecar` forever (`Err(milestone_2())`), so this
    /// short-circuit cleared it instead of pushing — otherwise
    /// `has_pending_pushes` would never clear, permanently blocking Draining
    /// -> Inactive and so `remove_account`. M4 turned
    /// `Capabilities::for_backend(Microsoft).writes.sidecars` on (a named
    /// MAPI property on the note itself, not a second message), so
    /// `sidecars_supported` now reports Microsoft as supported and this
    /// short-circuit must NOT fire — the row is correctly left for the real
    /// push (`push_one_pin`, `wire::put_pin`). Mirrors
    /// `a_gmail_pin_dirty_row_is_left_for_the_real_push` below.
    #[test]
    fn a_microsoft_pin_dirty_row_is_now_left_for_the_real_push_too() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let mut n = dirty_note("u3", "ms-acct-2");
        n.pin_dirty = true;
        n.pinned = true;
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();
        assert!(db.has_pending_pushes("ms-acct-2").unwrap());

        let handled = clear_pin_if_sidecars_unsupported(&db, Some(accounts::BackendKind::Microsoft), &n)
            .unwrap();

        assert!(!handled, "M4: Microsoft has a sidecar store now — the drain must attempt the real push");
        assert!(db.has_pending_pushes("ms-acct-2").unwrap(), "pin_dirty must stay set for the real push");
        let row = db.get("u3", "ms-acct-2").unwrap().unwrap();
        assert!(row.pin_dirty, "must not have been cleared out from under the real push path");
        assert!(row.pinned);
    }

    /// Negative case: Gmail and LocalFs DO have a sidecar store, so a
    /// pin_dirty row must NOT be short-circuited — it has to stay dirty for
    /// `push_one_pin`'s real vertical call to handle.
    #[test]
    fn a_gmail_pin_dirty_row_is_left_for_the_real_push() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let mut n = dirty_note("u2", "gmail-acct");
        n.pin_dirty = true;
        n.pinned = true;
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        let handled = clear_pin_if_sidecars_unsupported(&db, Some(accounts::BackendKind::Gmail), &n)
            .unwrap();

        assert!(!handled, "Gmail has a sidecar store — the drain must still attempt the real push");
        let row = db.get("u2", "gmail-acct").unwrap().unwrap();
        assert!(row.pin_dirty, "must not have been cleared out from under the real push path");
    }

    /// `None` (account not found) reads as supported, matching
    /// `write_refusal_for`'s "defer to the caller's own not-found path"
    /// convention. Never exercised in practice — the sync worker's drain
    /// loops already filter to accounts present in `state.accounts` before
    /// calling this — but pinning the default matters since a silent flip
    /// here would clear a real backend's dirty row.
    #[test]
    fn unknown_account_defers_rather_than_clearing() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        let mut n = dirty_note("u4", "ghost-acct");
        n.pin_dirty = true;
        db.insert_local_new(&n, &crate::provenance::Actor::test()).unwrap();

        assert!(!clear_pin_if_sidecars_unsupported(&db, None, &n).unwrap());
    }
}

/// `note-transfer-called-off`'s payload: which original came back and why
/// (spec 2026-11-13-cross-account-move-copy §4.3). Ids and a reason only,
/// never content — the frontend reads the note from SQLite.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TransferCalledOff {
    pub source_account: String,
    pub source_uuid: String,
    pub target_account: String,
    pub reason: db::TransferCallOff,
}

impl TransferCalledOff {
    pub(crate) fn new(t: &db::NoteTransfer, reason: db::TransferCallOff) -> Self {
        TransferCalledOff {
            source_account: t.source_account.clone(),
            source_uuid: t.source_uuid.clone(),
            target_account: t.target_account.clone(),
            reason,
        }
    }
}

pub(super) async fn push_one_deletion(
    state: &State<'_, AppState>,
    n: &db::CachedNote,
) -> Result<(), String> {
    // If the note never reached Gmail (no remote_version), just drop the row.
    // Nothing on the server to trash. Sidecars only exist after a push, and
    // a push can only happen after Gmail has a copy of the note, so no
    // sidecar can exist for a never-pushed note either.
    if n.id.is_empty() {
        state.db.delete(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let v = vertical_for(state, &n.account_id).await?;
    // **A deletion can be refused permanently, and until 2026-08-27 this
    // flattened that to a `String` and let the worker retry forever** — the
    // exact defect gotcha #14 records for the CONTENT path, on the path that
    // never got the rule. Measured live on iCloud: deleting a
    // password-protected note answers HTTP 400 every time, and the worker
    // re-issued the identical request 491 times over 3.5 hours, one every
    // ~5 seconds, with nothing anywhere saying why.
    //
    // Same three refusals as `push_one_dirty`'s Permanent arm: do not clear
    // the state (the note really is still on the server), do not drop the
    // row (that would hide a note the remote still has), and do not schedule
    // a retry. `list_deleted_pending` skips blocked rows, so the loop stops;
    // `has_pending_pushes` stops counting it, so one unsendable deletion
    // cannot wedge a Draining account (gotcha #2).
    // By uuid as well as id: on SSH the id is the path this device last saw,
    // and another device may have moved the note since — a delete by path
    // alone found nothing, "succeeded", dropped the row, and the note came
    // back on the next listing.
    if let Err(e) = v.delete_with_uuid(&n.id, &n.uuid).await {
        if matches!(e, backend::TransportError::Permanent { .. }) {
            let reason = e.to_string();
            log!(
                "push_one_deletion: uuid={} refused permanently — recording it on the row and \
                 giving up rather than retrying every tick: {}",
                n.uuid, reason
            );
            state
                .db
                .mark_push_blocked(&n.uuid, &n.account_id, &reason)
                .map_err(|e| e.to_string())?;
            return Err(reason);
        }
        return Err(e.to_string());
    }
    // Best-effort trash of any pin sidecar in Notes-Meta. Without this,
    // deleted notes leave an orphan metadata message that accumulates over
    // time. Failure is logged but doesn't fail the deletion — the user's
    // intent ("remove this note") is more important than sidecar hygiene,
    // and the next sync_pin_state pass will notice the orphan (it has no
    // matching note locally) and the user can clean it up via the
    // dup-cleanup flow.
    // **Trashing `n.id` removes ONE message; the note may be several.** Gmail
    // has no REPLACE, so every save is insert-new + trash-old, and a trash
    // that fails leaves a second message carrying the same X-UUID. Measured
    // 2026-09-20: note 99E83857 was five messages; deleting it trashed the
    // cached keeper only, the row was dropped below, and with it the
    // `deleted_pending` guard (D8) that hides a note mid-deletion — so the
    // next list pass promoted a surviving copy, an OLDER body, back into the
    // folder. Sweep the copies BEFORE the row goes. A sweep that cannot
    // finish returns Err, which leaves the row `deleted_pending` (still
    // hidden, retried next tick) rather than completing a delete that did
    // not happen. Re-trashing `n.id` on that retry is idempotent.
    let kind = {
        let list = state.accounts.lock().unwrap();
        list.iter().find(|a| a.id == n.account_id).map(|a| a.backend_kind)
    };
    if kind.is_some_and(orphan_cleanup_supported) {
        let swept = sweep_deleted_note_copies(state, n).await?;
        if swept > 0 {
            log!("push_one_deletion: uuid={} trashed {} leftover cop(ies) in '{}'", n.uuid, swept, n.label);
        }
    }
    if let Some(pin_sidecar) = n.meta_msg_id.as_deref().filter(|s| !s.is_empty()) {
        if let Err(e) = v.remove_sidecar(pin_sidecar).await {
            log!("push_one_deletion: trash pin sidecar {} failed: {}", pin_sidecar, e);
        }
    }
    state.db.delete(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
    Ok(())
}

/// Trash every other Gmail message in the deleted note's own label that
/// carries its X-UUID. Returns how many were trashed.
///
/// Scoped to the note's own label plus the labels it was MOVED BETWEEN
/// (`Db::label_trail`, migration 35: both ends of each move) on purpose. The whole-mailbox scan
/// (`gmail::find_all_duplicate_ids`) measured 34–37 s on a 216-message
/// mailbox — too slow for the worker's tick — and every leftover copy
/// measured on 2026-09-20 (4 of 4 sampled) sat in the same label as its note,
/// because a failed trash-old leaves the copy beside the insert-new. A move
/// adds the other place a copy can turn up: Apple appending an edit in the
/// folder the note was moved out of, before it synced the move (T4,
/// 2026-11-13) — and, once the row stays on Apple's newer revision, Jodd's own
/// moved copy in the label it went to. Either stayed live after the delete,
/// and Notes.app still showed the note. A label the note never lived in is
/// still out of reach.
///
/// Errors propagate instead of skipping. The report-only lookups in
/// `wire.rs` `continue` past a failed header fetch, which is fine for a
/// count and wrong here: a copy skipped is a copy left, and the caller would
/// then drop the row and the note would come back.
async fn sweep_deleted_note_copies(
    state: &State<'_, AppState>,
    n: &db::CachedNote,
) -> Result<usize, String> {
    // A label gone from Gmail has nothing left to list — not a reason to keep
    // the deletion pending forever, so it reads as no copies.
    let lookup = GmailLabelCopies::new(state, &n.account_id);
    let mut labels = vec![n.label.clone()];
    labels.extend(state.db.label_trail(&n.account_id, &n.uuid).map_err(|e| e.to_string())?);
    let copies = copies_across_labels(&state.db, &n.account_id, &n.uuid, &labels, &n.id, &lookup).await?;
    if copies.is_empty() {
        return Ok(0);
    }
    let (token, label_map) = lookup.parts().await?.clone();
    let v = vertical_from_parts(state, &n.account_id, token, label_map)?;
    for id in &copies {
        v.delete(id).await.map_err(|e| e.to_string())?;
    }
    Ok(copies.len())
}

/// Ids in the deleted note's label whose X-UUID must be read before the
/// deletion can be called complete: everything except the keeper (already
/// trashed) and messages the cache already knows belong to another note.
///
/// Leaving a known id out can only cause a MISSED copy, never a wrong trash —
/// a cached id is by construction some note's own live message, and
/// `(uuid, account_id)` is the cache's primary key, so it cannot carry the
/// deleted uuid. That is why it is safe to use as a pure optimisation.
pub(super) fn sweep_candidates(
    in_label: &[String],
    deleted_id: &str,
    live_ids: &std::collections::HashSet<String>,
) -> Vec<String> {
    in_label
        .iter()
        .filter(|id| id.as_str() != deleted_id && !live_ids.contains(id.as_str()))
        .cloned()
        .collect()
}

/// Of the `(message id, raw X-UUID header)` pairs read from Gmail, the ids
/// that are copies of the note — a deleted one, or a create being retried
/// (`copies_in_label` serves both). Compared canonically — the header is
/// Apple's, and a textual mismatch (case, hyphenation) would leave a copy
/// behind to resurrect the note. A missing or unparseable header is never a
/// copy: it is not evidence the message belongs to this note.
pub(super) fn copies_of_deleted(deleted_uuid: &str, fetched: &[(String, String)]) -> Vec<String> {
    let Some(want) = crate::mime822::canonicalize_uuid(deleted_uuid) else {
        return Vec::new();
    };
    fetched
        .iter()
        .filter(|(_, header)| crate::mime822::canonicalize_uuid(header).as_deref() == Some(want.as_str()))
        .map(|(id, _)| id.clone())
        .collect()
}

/// The Gmail reads that find a note's copies in one label, behind a trait so
/// the decisions built on them are testable without HTTP.
#[async_trait::async_trait]
pub(super) trait LabelCopies: Send + Sync {
    /// Every message id in `label`, or `None` when Gmail has no such label.
    async fn ids_in_label(&self, label: &str) -> Result<Option<Vec<String>>, String>;
    /// One message's raw X-UUID header; empty for a message that is gone.
    async fn uuid_header(&self, id: &str) -> Result<String, String>;
    /// One message's X-Mail-Created-Date, if it has one.
    async fn created_date(&self, id: &str) -> Result<Option<String>, String>;
}

/// `LabelCopies` over the account's Gmail. Lazy: the token and label map are
/// fetched on the first read, so a first create — which never reads — pays
/// nothing for holding one.
pub(super) struct GmailLabelCopies<'r> {
    state: State<'r, AppState>,
    account_id: String,
    parts: tokio::sync::OnceCell<(String, HashMap<String, String>)>,
}

impl<'r> GmailLabelCopies<'r> {
    pub(super) fn new(state: &State<'r, AppState>, account_id: &str) -> Self {
        GmailLabelCopies { state: state.clone(), account_id: account_id.to_string(), parts: tokio::sync::OnceCell::new() }
    }

    /// The token and label map, fetched once.
    pub(super) async fn parts(&self) -> Result<&(String, HashMap<String, String>), String> {
        self.parts
            .get_or_try_init(|| async {
                let token = ensure_token(&self.state, &self.account_id).await?;
                let label_map = cached_label_map(&self.state, &self.account_id, &token).await?;
                Ok::<_, String>((token, label_map))
            })
            .await
    }
}

#[async_trait::async_trait]
impl LabelCopies for GmailLabelCopies<'_> {
    async fn ids_in_label(&self, label: &str) -> Result<Option<Vec<String>>, String> {
        let (token, label_map) = self.parts().await?;
        let Some(label_id) = label_map.iter().find(|(_, name)| name.as_str() == label).map(|(id, _)| id) else {
            return Ok(None);
        };
        gmail::list_all_message_ids(token, label_id).await.map(Some)
    }
    async fn uuid_header(&self, id: &str) -> Result<String, String> {
        gmail::fetch_uuid_header(&self.parts().await?.0, id).await
    }
    async fn created_date(&self, id: &str) -> Result<Option<String>, String> {
        let date = gmail::fetch_metadata_header(&self.parts().await?.0, id, "X-Mail-Created-Date").await?;
        Ok(Some(date).filter(|d| !d.is_empty()))
    }
}

/// The messages in `label` that carry `uuid`, never counting `skip_id`.
///
/// Only messages the cache cannot vouch for have their header read (see
/// `sweep_candidates`), so a label of known notes costs one listing. A header
/// read that fails is an error, not "not a copy": both callers act on the
/// answer, and a copy missed is a duplicate left.
pub(super) async fn copies_in_label(
    db: &db::Db,
    account_id: &str,
    uuid: &str,
    label: &str,
    skip_id: &str,
    lookup: &dyn LabelCopies,
) -> Result<Vec<String>, String> {
    let Some(in_label) = lookup.ids_in_label(label).await? else {
        log!("copies_in_label: uuid={} label '{}' not on Gmail — no copies to find", uuid, label);
        return Ok(Vec::new());
    };
    let live: std::collections::HashSet<String> = db
        .list_notes(account_id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| c.id)
        .collect();
    let mut fetched = Vec::new();
    for id in sweep_candidates(&in_label, skip_id, &live) {
        let header = lookup.uuid_header(&id).await?;
        fetched.push((id, header));
    }
    Ok(copies_of_deleted(uuid, &fetched))
}

/// `copies_in_label` over every label in `labels`, each id once. A label that
/// is gone from Gmail reads as no copies (as in `copies_in_label`); a read that
/// fails in ANY label is an error, not "no copies" — the caller drops the row
/// next, and a copy missed in one label brings the note back from it.
pub(super) async fn copies_across_labels(
    db: &db::Db,
    account_id: &str,
    uuid: &str,
    labels: &[String],
    skip_id: &str,
    lookup: &dyn LabelCopies,
) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for label in labels {
        for id in copies_in_label(db, account_id, uuid, label, skip_id, lookup).await? {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    Ok(out)
}

/// What a Gmail content push replaces: `existing` goes in as the push's
/// `existing_remote_id` (insert-new, then trash it), each of `stale` is
/// trashed after the push succeeds, and `created_date` is the note's first
/// creation time, read from the copy being replaced.
#[derive(Debug, Default)]
pub(super) struct CreateTarget {
    pub existing: Option<String>,
    pub stale: Vec<String>,
    pub created_date: Option<String>,
}

/// Decide what a Gmail push replaces, making a CREATE safe to retry.
///
/// **A Gmail insert has no idempotency key.** If Gmail committed a CREATE but
/// its answer never reached Jodd, `id` stays empty and the next push inserts
/// the note a second time. Measured 2026-10-13: two Share-to-Jodd captures on
/// Android each became two messages with the same X-UUID and body, about 2 h
/// and a night apart — the next time the app ran. Each copy had its own
/// X-Mail-Created-Date, so both were CREATEs and nothing trashed the first.
///
/// So a create marks the row before its request goes out (migration 27), and
/// only a row already marked looks in its label for what an earlier attempt
/// left. That keeps a first create free of any extra Gmail read. A lost copy
/// is adopted as the message the push replaces, so the push still ends with
/// one message, carrying the current body and the copy's creation date (kept
/// on the row, so later edits carry it too).
///
/// The id is deliberately NOT written to the row here: until this push lands,
/// a failed push must look again next tick and find every copy. A pull that
/// meets a copy first adopts it itself (`reconcile_one_db`). A copy left in
/// another label (the note moved between attempts) is out of reach, the same
/// limit as `sweep_deleted_note_copies`.
pub(super) async fn prepare_gmail_create(
    db: &db::Db,
    n: &db::CachedNote,
    lookup: &dyn LabelCopies,
) -> Result<CreateTarget, String> {
    if !n.id.is_empty() {
        return Ok(CreateTarget { existing: Some(n.id.clone()), ..CreateTarget::default() });
    }
    let mut target = CreateTarget::default();
    if db.create_attempted(&n.uuid, &n.account_id).map_err(|e| e.to_string())? {
        let mut copies = copies_in_label(db, &n.account_id, &n.uuid, &n.label, "", lookup).await?.into_iter();
        target.existing = copies.next();
        target.stale = copies.collect();
        if let Some(found) = &target.existing {
            target.created_date = lookup.created_date(found).await?;
            if let Some(date) = &target.created_date {
                db.keep_created_date(&n.uuid, &n.account_id, date).map_err(|e| e.to_string())?;
            }
        }
    }
    db.mark_create_attempted(&n.uuid, &n.account_id).map_err(|e| e.to_string())?;
    Ok(target)
}

#[cfg(test)]
mod delete_sweep_tests {
    use super::*;

    // Real ids from the measurement that found this defect (2026-09-20,
    // gmail:alex@example.com). Note 99E83857 lived in Notes/_test_ as
    // five messages; deleting it trashed only the cached keeper, and the
    // next list pass promoted a surviving copy — an OLDER body — back into
    // the folder.
    const DELETED_UUID: &str = "99E83857-DEBC-4722-98E3-808A87BEEFBD";
    const KEEPER: &str = "1a09f01f61e7b402";
    const ORPHANS: [&str; 3] = ["1a09f00035697118", "1a09effd72e52c9e", "1a09eff7d2b951c8"];

    fn ids(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn candidates_skip_the_trashed_keeper_and_every_other_notes_live_message() {
        let label = ids(&[KEEPER, ORPHANS[0], "other-note-a", ORPHANS[1], "other-note-b", ORPHANS[2]]);
        let live: std::collections::HashSet<String> =
            ["other-note-a", "other-note-b", KEEPER].iter().map(|s| s.to_string()).collect();

        let got = sweep_candidates(&label, KEEPER, &live);

        assert_eq!(got, ids(&ORPHANS), "only ids the cache cannot vouch for need their header read");
    }

    // A message the cache has never seen is not assumed to be a copy — a
    // concurrent push for some OTHER note can land a fresh message in this
    // label between the cache read and the listing. Candidacy only earns a
    // header read; the header decides.
    #[test]
    fn an_unknown_message_is_a_candidate_not_a_verdict() {
        let label = ids(&["brand-new-from-another-push"]);
        let got = sweep_candidates(&label, KEEPER, &Default::default());
        assert_eq!(got, ids(&["brand-new-from-another-push"]));

        let fetched = vec![(
            "brand-new-from-another-push".to_string(),
            "0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0".to_string(),
        )];
        assert!(copies_of_deleted(DELETED_UUID, &fetched).is_empty());
    }

    #[test]
    fn copies_are_exactly_the_messages_carrying_the_deleted_uuid() {
        let fetched = vec![
            (ORPHANS[0].to_string(), DELETED_UUID.to_string()),
            ("other-note".to_string(), "7A4C7C2F-2D97-4385-9390-0E7211F8DA46".to_string()),
            (ORPHANS[1].to_string(), DELETED_UUID.to_string()),
            (ORPHANS[2].to_string(), DELETED_UUID.to_string()),
        ];
        assert_eq!(copies_of_deleted(DELETED_UUID, &fetched), ids(&ORPHANS));
    }

    // The header is Apple's, not ours: compare by canonical form, never by
    // raw string, or a lowercase/unhyphenated header survives the sweep and
    // resurrects the note exactly as before the fix.
    #[test]
    fn uuid_comparison_is_canonical_not_textual() {
        let fetched = vec![(ORPHANS[0].to_string(), DELETED_UUID.to_lowercase())];
        assert_eq!(copies_of_deleted(DELETED_UUID, &fetched), ids(&[ORPHANS[0]]));
    }

    // A message in a Notes label with no X-UUID at all (hand-filed mail,
    // a broken save) is not evidence of anything. It must not be trashed.
    #[test]
    fn a_message_without_a_uuid_header_is_never_a_copy() {
        let fetched = vec![(ORPHANS[0].to_string(), String::new())];
        assert!(copies_of_deleted(DELETED_UUID, &fetched).is_empty());
    }

    // ── across labels (T4, measured live 2026-11-13) ─────────────────────────
    //
    // Jodd moved a note out of `_test_`; before Notes.app synced the move it
    // appended an edit in `_test_`. The delete trashed the cached message and
    // swept `_test_` — and Jodd's own moved copy, in the label the note had
    // left, stayed live; so did the note in Gmail and Notes.app. The sweep now
    // also reads each label in `Db::label_trail`.

    const ACC: &str = "gmail:a@b.c";
    const HOME: &str = "Notes/_test_";
    const LEFT: &str = "Notes/BBMedia/new-dest-totest-move";
    const OTHER_UUID: &str = "7A4C7C2F-2D97-4385-9390-0E7211F8DA46";

    /// Several labels, each `(message id, raw X-UUID header)`.
    struct FakeLabels(HashMap<&'static str, Vec<(&'static str, &'static str)>>);

    #[async_trait::async_trait]
    impl LabelCopies for FakeLabels {
        async fn ids_in_label(&self, label: &str) -> Result<Option<Vec<String>>, String> {
            Ok(self.0.get(label).map(|ms| ms.iter().map(|(id, _)| id.to_string()).collect()))
        }
        async fn uuid_header(&self, id: &str) -> Result<String, String> {
            Ok(self.0.values().flatten().find(|(m, _)| *m == id).map(|(_, h)| h.to_string()).unwrap_or_default())
        }
        async fn created_date(&self, _id: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
    }

    /// The cache holds the note's keeper (Apple's edit, in HOME) and another
    /// note's live message in LEFT.
    fn cached(db: &db::Db) {
        for (uuid, id, label) in [(DELETED_UUID, "apple-edit", HOME), (OTHER_UUID, "other-live", LEFT)] {
            let n = crate::test_support::note(ACC, uuid).id(id).label(label).build();
            db.upsert_from_remote(&n, db::RemotePin::LocalWins).unwrap();
        }
    }

    fn account() -> FakeLabels {
        FakeLabels(HashMap::from([
            (HOME, vec![("apple-edit", DELETED_UUID)]),
            (LEFT, vec![("jodd-moved", DELETED_UUID), ("other-live", OTHER_UUID)]),
        ]))
    }

    /// THE BUG, then the fix. Reading only the note's own label finds nothing,
    /// so the copy in the label it left survives the delete.
    #[tokio::test]
    async fn a_copy_left_in_the_label_a_note_was_moved_out_of_is_swept_with_it() {
        let db = crate::test_support::temp_db();
        cached(&db);
        let gmail = account();

        let own_only = copies_across_labels(&db, ACC, DELETED_UUID, &[HOME.to_string()], "apple-edit", &gmail).await.unwrap();
        assert!(own_only.is_empty(), "the sweep as it was: nothing in the note's own label");

        let labels = [HOME.to_string(), LEFT.to_string()];
        let both = copies_across_labels(&db, ACC, DELETED_UUID, &labels, "apple-edit", &gmail).await.unwrap();
        assert_eq!(both, ids(&["jodd-moved"]), "the copy in the label it left, and not the other note's message");
    }

    /// A label in the trail may have been deleted since: no copies there, not
    /// an error that would keep the deletion pending forever.
    #[tokio::test]
    async fn a_trail_label_gone_from_gmail_reads_as_no_copies() {
        let db = crate::test_support::temp_db();
        cached(&db);
        let labels = [HOME.to_string(), "Notes/Deleted/Folder".to_string()];
        let got = copies_across_labels(&db, ACC, DELETED_UUID, &labels, "apple-edit", &account()).await.unwrap();
        assert!(got.is_empty());
    }

    /// The same label twice (own label also in the trail after a move back)
    /// must not report a copy twice.
    #[tokio::test]
    async fn each_copy_is_reported_once_when_a_label_repeats() {
        let db = crate::test_support::temp_db();
        cached(&db);
        let labels = [LEFT.to_string(), LEFT.to_string()];
        let got = copies_across_labels(&db, ACC, DELETED_UUID, &labels, "apple-edit", &account()).await.unwrap();
        assert_eq!(got, ids(&["jodd-moved"]));
    }
}

/// The DB-only tail of the sidecars-unsupported short-circuit used by
/// `push_one_pin` — no `State`, no vertical, so it's testable without a
/// running Tauri app (same reason `push_one_dirty_db` is split out).
/// Clearing `pin_dirty` here (rather than leaving it to retry `put_sidecar`
/// forever) is the truthful state, not a fudge: a backend with no sidecar
/// store genuinely has nothing pending to push, and the pin stays
/// Jodd-local — already how the compatibility tiers describe it. Returns
/// `true` if it handled the row (caller should return early).
pub(super) fn clear_pin_if_sidecars_unsupported(
    db: &db::Db,
    kind: Option<accounts::BackendKind>,
    n: &db::CachedNote,
) -> Result<bool, String> {
    if sidecars_supported(kind) {
        return Ok(false);
    }
    db.mark_pin_pushed(&n.uuid, &n.account_id, None, n.pinned, None).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Push one note's pin sidecar to Gmail. Reads the configured meta_label
/// from the account's settings, ensures the label exists (creates it on
/// first push for this account), then either:
///   - pinned=true  → insert a new sidecar message (Subject "___<uuid>"),
///                    trash the previous one if `meta_msg_id` is set
///   - pinned=false → trash the existing sidecar (if any), set
///                    meta_msg_id=NULL on success
/// After the network round-trip, calls mark_pin_pushed which conditionally
/// clears pin_dirty IF the SQLite-side pinned value still equals what we
/// just pushed (a concurrent re-toggle mid-push leaves pin_dirty=1 so the
/// worker re-pushes next tick). Short-circuits first via
/// `clear_pin_if_sidecars_unsupported` when this backend has no sidecar
/// store at all — see that function's doc comment. A permanent refusal
/// blocks the pin (`block_pin_on_permanent`) rather than retrying.
///
/// **Threads the sidecar write's `RemoteNoteVersion` through to
/// `mark_pin_pushed`.** On Microsoft the pin lives on the note's own remote
/// object, so the PATCH that (un)pins it also advances that object's
/// `lastModifiedDateTime` — discarding that response used to leave
/// `notes.remote_version` stale, so a fast follow-up local edit would read
/// as a remote conflict that never happened (see `RemoteNoteVersion`'s doc
/// comment). On Gmail/LocalFs the sidecar is a separate object and this is
/// always `None`, so `mark_pin_pushed` leaves `remote_version` untouched —
/// exactly the prior behavior for those backends.
/// What `push_one_pin` did. `Blocked` is not an error to retry but a state
/// change the UI must hear about (gotcha #6): the pin marker and the editor's
/// "Pin not synced" line read `list_sync_blocks`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PinPush {
    Pushed,
    Blocked,
}

pub(super) async fn push_one_pin(
    state: &State<'_, AppState>,
    n: &db::CachedNote,
) -> Result<PinPush, String> {
    let kind = {
        let list = state.accounts.lock().unwrap();
        list.iter().find(|a| a.id == n.account_id).map(|a| a.backend_kind)
    };
    if clear_pin_if_sidecars_unsupported(&state.db, kind, n)? {
        return Ok(PinPush::Pushed);
    }
    let v = vertical_for(state, &n.account_id).await?;

    let mut new_note_version: Option<backend::RemoteNoteVersion> = None;
    let new_meta_id: Option<String> = if n.pinned {
        let payload = serde_json::json!({ "pinned": true }).to_string();
        let (id, version) = match v.put_sidecar(&n.uuid, SidecarKind::Pin, Some(payload.as_bytes()), n.meta_msg_id.as_deref()).await {
            Ok(r) => r,
            Err(e) => {
                if block_pin_on_permanent(&state.db, n, &e)? {
                    return Ok(PinPush::Blocked);
                }
                return Err(e.to_string());
            }
        };
        new_note_version = version;
        Some(id)
    } else {
        if let Some(old) = n.meta_msg_id.as_deref().filter(|s| !s.is_empty()) {
            // Best-effort trash. If the sidecar was already trashed by
            // another Jodd instance we still want to clear meta_msg_id
            // locally — mark_pin_pushed runs regardless.
            match v.remove_sidecar(old).await {
                Ok(version) => new_note_version = version,
                Err(e) => log!("push_one_pin: trash sidecar {} failed: {}", old, e),
            }
        }
        None
    };
    let _ = state.db.mark_pin_pushed(
        &n.uuid,
        &n.account_id,
        new_meta_id.as_deref(),
        n.pinned,
        new_note_version.as_ref().map(|v| (v.version.as_str(), v.date.as_str())),
    ).map_err(|e| e.to_string())?;
    Ok(PinPush::Pushed)
}

/// What one folder pin push must do, decided without the network (spec
/// 2026-12-10-folder-pins-design).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FolderPinStep {
    /// Not yet: the account is gone, the folder is not on the backend yet
    /// (or is being deleted), or Gmail has not given it a label id.
    Wait,
    /// The backend keeps no folder pins: the pin stays on this device.
    LocalOnly,
    /// Write a record naming the folder by `key`, replacing the old one.
    Put { key: String },
    /// Remove every record naming the folder by `key` (several devices can
    /// each have written one), and the record this device knows of. `key`
    /// is `None` when the folder can't be named yet (Gmail, no label id).
    Remove { key: Option<String> },
}

pub(super) fn folder_pin_step(kind: Option<accounts::BackendKind>, r: &db::FolderPinRow) -> FolderPinStep {
    use db::FolderSyncState::*;
    let Some(kind) = kind else { return FolderPinStep::Wait };
    let Some(key_kind) = backend::folder_pin_key(kind) else { return FolderPinStep::LocalOnly };
    let key = match key_kind {
        backend::FolderPinKey::Path => Some(r.path.clone()),
        backend::FolderPinKey::LabelId => r.label_id.clone().filter(|s| !s.is_empty()),
    };
    if !r.pinned {
        return FolderPinStep::Remove { key };
    }
    if matches!(r.sync_state, DirtyNew | DeletedPending) {
        return FolderPinStep::Wait;
    }
    match key {
        Some(key) => FolderPinStep::Put { key },
        None => FolderPinStep::Wait,
    }
}

/// The records an unpin must remove: every one naming the folder by `key`,
/// plus `known` (the record this device wrote, which after a rename names
/// the folder's old path). Leaving any behind would pin the folder again on
/// the next listing, here and on every other device.
pub(super) fn folder_pin_records_to_remove(
    records: &[backend::FolderPinRecord],
    key: Option<&str>,
    known: Option<&str>,
) -> Vec<String> {
    let mut ids: Vec<String> = records
        .iter()
        .filter(|rec| key.is_some_and(|k| rec.key == k) || known.is_some_and(|id| rec.id == id))
        .map(|rec| rec.id.clone())
        .collect();
    if let Some(id) = known.filter(|id| !ids.iter().any(|x| x == id)) {
        ids.push(id.to_string());
    }
    ids
}

/// Push one folder pin. `Ok(true)` when the row settled. A `Permanent`
/// refusal settles the row too — the pin stays on this device and is not
/// retried every tick (gotcha #14); anything else is retried next tick.
///
/// Both directions read the backend's listing first. A pin adopts a record
/// another device already wrote for the folder instead of adding a second;
/// an unpin removes every record naming the folder, and an unpin that could
/// not remove one is retried, since a record left behind pins the folder
/// again on the next listing.
pub(super) async fn push_one_folder_pin(
    state: &State<'_, AppState>,
    r: &db::FolderPinRow,
) -> Result<bool, String> {
    let kind = account_backend_kind(state, &r.account_id);
    let db = &state.db;
    let known = r.pin_remote_id.as_deref().filter(|s| !s.is_empty());
    match folder_pin_step(kind, r) {
        FolderPinStep::Wait => Ok(false),
        FolderPinStep::LocalOnly => {
            db.mark_folder_pin_pushed(&r.account_id, &r.path, r.pinned, None).map_err(|e| e.to_string())?;
            Ok(true)
        }
        FolderPinStep::Put { key } => {
            let v = vertical_for(state, &r.account_id).await?;
            let listed = v.list_folder_pins().await.map_err(|e| e.to_string())?;
            if let Some(existing) = listed.as_deref().and_then(|recs| recs.iter().find(|rec| rec.key == key)) {
                // Already on the backend: this device's own record, or
                // another device's. Adopt it, and drop the record this
                // device held for the folder's old name, if any.
                if let Some(old) = known.filter(|old| *old != existing.id) {
                    if let Err(e) = v.remove_folder_pin(old).await {
                        log!("push_folder_pin: removing stale {} for '{}' failed: {}", old, r.path, e);
                    }
                }
                db.mark_folder_pin_pushed(&r.account_id, &r.path, true, Some(&existing.id))
                    .map_err(|e| e.to_string())?;
                return Ok(true);
            }
            match v.put_folder_pin(&key, known).await {
                Ok(id) => {
                    db.mark_folder_pin_pushed(&r.account_id, &r.path, true, Some(&id)).map_err(|e| e.to_string())?;
                    Ok(true)
                }
                Err(e @ backend::TransportError::Permanent { .. }) => {
                    log!("push_folder_pin: '{}' on {} refused permanently, kept on this device: {}", r.path, r.account_id, e);
                    db.mark_folder_pin_pushed(&r.account_id, &r.path, true, known).map_err(|e| e.to_string())?;
                    Ok(true)
                }
                Err(e) => Err(e.to_string()),
            }
        }
        FolderPinStep::Remove { key } => {
            let v = vertical_for(state, &r.account_id).await?;
            let listed = v.list_folder_pins().await.map_err(|e| e.to_string())?;
            let ids = folder_pin_records_to_remove(listed.as_deref().unwrap_or(&[]), key.as_deref(), known);
            for id in &ids {
                match v.remove_folder_pin(id).await {
                    Ok(()) | Err(backend::TransportError::NotFound) => {}
                    Err(e @ backend::TransportError::Permanent { .. }) => {
                        log!("push_folder_pin: removing {} for '{}' refused permanently: {}", id, r.path, e);
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
            db.mark_folder_pin_pushed(&r.account_id, &r.path, false, None).map_err(|e| e.to_string())?;
            Ok(true)
        }
    }
}

#[cfg(test)]
mod folder_pin_step_tests {
    use super::*;
    use accounts::BackendKind::*;
    use db::FolderSyncState::*;

    fn row(pinned: bool, state: db::FolderSyncState, label_id: Option<&str>) -> db::FolderPinRow {
        db::FolderPinRow {
            account_id: "a".into(),
            path: "Notes/Work".into(),
            label_id: label_id.map(Into::into),
            sync_state: state,
            pinned,
            pin_remote_id: None,
        }
    }

    #[test]
    fn gmail_names_the_label_and_waits_for_one() {
        assert_eq!(folder_pin_step(Some(Gmail), &row(true, Clean, Some("L1"))), FolderPinStep::Put { key: "L1".into() });
        assert_eq!(folder_pin_step(Some(Gmail), &row(true, Clean, None)), FolderPinStep::Wait);
        assert_eq!(folder_pin_step(Some(Gmail), &row(true, Clean, Some(""))), FolderPinStep::Wait);
    }

    #[test]
    fn local_folder_and_ssh_name_the_path() {
        for kind in [LocalFs, Ssh] {
            assert_eq!(
                folder_pin_step(Some(kind), &row(true, DirtyRenamed, None)),
                FolderPinStep::Put { key: "Notes/Work".into() },
            );
        }
    }

    #[test]
    fn a_folder_not_on_the_backend_yet_or_being_deleted_waits() {
        assert_eq!(folder_pin_step(Some(LocalFs), &row(true, DirtyNew, None)), FolderPinStep::Wait);
        assert_eq!(folder_pin_step(Some(Gmail), &row(true, DeletedPending, Some("L1"))), FolderPinStep::Wait);
        // An unpin removes the record whatever the folder is doing.
        assert_eq!(
            folder_pin_step(Some(Gmail), &row(false, DeletedPending, Some("L1"))),
            FolderPinStep::Remove { key: Some("L1".into()) },
        );
        assert_eq!(folder_pin_step(Some(Gmail), &row(false, DirtyNew, None)), FolderPinStep::Remove { key: None });
    }

    #[test]
    fn icloud_and_outlook_keep_the_pin_on_this_device() {
        for kind in [ICloud, Microsoft] {
            assert_eq!(folder_pin_step(Some(kind), &row(true, Clean, Some("x"))), FolderPinStep::LocalOnly);
            assert_eq!(folder_pin_step(Some(kind), &row(false, Clean, Some("x"))), FolderPinStep::LocalOnly);
        }
    }

    fn rec(id: &str, key: &str) -> backend::FolderPinRecord {
        backend::FolderPinRecord { id: id.into(), key: key.into() }
    }

    #[test]
    fn an_unpin_removes_every_record_naming_the_folder() {
        // Two devices pinned Notes/Work before either saw the other's record.
        let recs = [rec("r1", "Notes/Work"), rec("r2", "Notes/Home"), rec("r3", "Notes/Work")];
        assert_eq!(folder_pin_records_to_remove(&recs, Some("Notes/Work"), Some("r1")), vec!["r1", "r3"]);
    }

    #[test]
    fn an_unpin_after_a_rename_removes_the_record_under_the_old_name_too() {
        let recs = [rec("r1", "Notes/Old"), rec("r2", "Notes/Home")];
        assert_eq!(folder_pin_records_to_remove(&recs, Some("Notes/New"), Some("r1")), vec!["r1"]);
    }

    #[test]
    fn an_unpin_with_no_listing_still_removes_the_record_it_knows() {
        assert_eq!(folder_pin_records_to_remove(&[], Some("L1"), Some("m1")), vec!["m1"]);
        assert_eq!(folder_pin_records_to_remove(&[], None, None), Vec::<String>::new());
        assert_eq!(folder_pin_records_to_remove(&[rec("m2", "L1")], None, None), Vec::<String>::new());
    }

    #[test]
    fn a_removed_account_pushes_nothing() {
        assert_eq!(folder_pin_step(None, &row(true, Clean, Some("L1"))), FolderPinStep::Wait);
    }
}

/// Worker-level backstop for `Capabilities::for_backend(_).writes.folders`,
/// mirroring `clear_pin_if_sidecars_unsupported` (see that function's doc
/// comment for why the execution point needs its own guard rather than
/// trusting every caller to have checked `refuse_write` first).
///
/// Today every path that can insert a `dirty_new`/`dirty_renamed`/
/// `deleted_pending` folder row already calls `refuse_write(Write::Folders)`
/// first, so this should never actually fire — but `push_one_folder` is the
/// point that turns such a row into a real Graph call, and on Microsoft that
/// call is not merely rejected, it *succeeds* (per M3: Graph accepts a
/// `POST /me/mailFolders/{root}/childFolders` and returns 201) while
/// producing a folder Apple's sync will never show, with no error surfaced
/// anywhere. A caller-side gate that gets bypassed by a future command, a
/// migration, or a reordered check would fail silently without this. Drop
/// the row rather than retry: retrying forever would count against
/// `has_pending_pushes` and wedge a Draining account's path to Inactive,
/// same reasoning as the `Permanent`-error handling below. Returns `true`
/// if it handled the row (caller should return early).
pub(super) fn drop_folder_row_if_writes_unsupported(
    db: &db::Db,
    kind: Option<accounts::BackendKind>,
    f: &db::CachedFolder,
) -> Result<bool, String> {
    if write_refusal_for(kind, backend::Write::Folders).is_none() {
        return Ok(false);
    }
    log!(
        "push_folder: dropping '{}' for account {} — folder writes are not \
         supported on this backend (Capabilities::writes.folders is false)",
        f.path, f.account_id
    );
    db.drop_folder_row(&f.account_id, &f.path).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Push one dirty folder row. `Ok(true)` when the push changed something the
/// sidebar shows — the tree's shape (a row dropped) or a row's block
/// marker (a refused create, rename or delete, or a child of one) — and nothing but the caller's
/// `remote-changed` tells it so (gotcha #6).
pub(super) async fn push_one_folder(
    state: &State<'_, AppState>,
    f: &db::CachedFolder,
) -> Result<bool, String> {
    use db::FolderSyncState::*;
    let kind = {
        let list = state.accounts.lock().unwrap();
        list.iter().find(|a| a.id == f.account_id).map(|a| a.backend_kind)
    };
    if drop_folder_row_if_writes_unsupported(&state.db, kind, f)? {
        return Ok(true);
    }
    // A child waits for a parent whose create or rename has not landed: on
    // iCloud the child's parent is looked up on the remote by path, so pushing
    // it first is refused as permanent although the parent lands next tick.
    if folder_waits_on_ancestor(&state.db, f)? {
        return Ok(true);
    }
    let v = vertical_for(state, &f.account_id).await?;
    match f.sync_state {
        DirtyNew => {
            // Create on the backend. Returns the new label_id.
            match v.create_folder(&f.path).await {
                Ok(folder) => {
                    state.db.mark_folder_created(&f.account_id, &f.path, &folder.id)
                        .map_err(|e| e.to_string())?;
                    // Invalidate label_map cache so subsequent note saves see
                    // the new label (they look up label_id by path in that map).
                    invalidate_label_cache(state, &f.account_id);
                }
                // `Permanent` means retrying THIS operation will never
                // succeed (see `TransportError`'s doc comment / gmail
                // transport's `classify_str`) — e.g. Microsoft's create_folder
                // refuses outright when the Notes root has no reachable
                // Exchange id (gotcha #12: no note has ever been filed
                // directly in Notes, so there is nothing to derive a parent
                // id from). Retrying forever would leave this row `dirty_new`
                // permanently — `has_pending_pushes` counts it, so a Draining
                // account could never reach Inactive and `remove_account`
                // would refuse it forever. Same wedge the sidecar fix
                // (`clear_pin_if_sidecars_unsupported`) closes one layer up.
                // Block the row (gotcha #14) rather than drop it: dropping made
                // a folder the user had just created vanish with only a log
                // line. Blocked, it stays listed and stops counting as
                // pending; renaming it (or deleting it, when no other row shares
                // its label id) re-arms it, and a pull that
                // lists the exact name adopts it. Notes filed into it are held
                // by it (`label_wait_for_folder_push`) rather than pushed into
                // the same refusal, and re-armed once its block is gone.
                Err(e @ crate::backend::TransportError::Permanent { .. }) => {
                    log!(
                        "push_folder: blocking dirty_new '{}' — create refused \
                         permanently: {}",
                        f.path, e
                    );
                    state.db.mark_folder_push_blocked(&f.account_id, &f.path, f.sync_state, &e.to_string())
                        .map_err(|e| e.to_string())?;
                    return Ok(true);
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        DirtyRenamed => {
            // Need label_id. If we don't have one yet, the folder was
            // created locally and the create push hasn't fired yet — skip
            // this tick; we'll be back.
            let Some(label_id) = f.label_id.as_deref() else {
                return Err("rename pending but label_id is None — wait for create push".into());
            };
            // Empty label_id is a stale artifact from pre-fix builds where
            // reconcile_folders_from_paths passed "" as the label_id. There is
            // no valid source path to rename from. Mark clean so the retry loop
            // stops; the next full-sync reconcile re-derives the correct state.
            if label_id.is_empty() {
                log!("push_folder: dirty_renamed '{}' has empty label_id (stale row) — marking clean", f.path);
                state.db.mark_folder_renamed(&f.account_id, &f.path).map_err(|e| e.to_string())?;
                invalidate_label_cache(state, &f.account_id);
                return Ok(false);
            }
            match v.rename_folder(label_id, &f.path).await {
                Ok(()) => {}
                Err(crate::backend::TransportError::NotFound) => {
                    // Source gone AND destination absent — the folder was deleted
                    // externally while a rename was pending. Drop the stale row
                    // instead of retrying forever.
                    log!(
                        "push_folder: stale dirty_renamed '{}' (source '{}' gone) — dropping row",
                        f.path, label_id
                    );
                    state.db.drop_folder_row(&f.account_id, &f.path).map_err(|e| e.to_string())?;
                    invalidate_label_cache(state, &f.account_id);
                    return Ok(true);
                }
                // The identical rename can never succeed (on Gmail, a 409
                // whose target name another label holds —
                // `wire::adopt_rename_on_conflict`; on iCloud, a rename that
                // would move the folder). Retrying every tick held a Draining
                // account forever; settle it against the remote's current
                // folders instead. A failed refetch retries the whole push.
                Err(e) if rename_refused(kind, &e) => {
                    let remote = v.list_folders().await.map_err(|le| {
                        format!("rename refused permanently ({e}); refetching folders failed: {le}")
                    })?;
                    let outcome = settle_refused_rename(&state.db, f, &remote, &refused_rename_reason(&e))?;
                    log!(
                        "push_folder: rename to '{}' refused permanently ({}) — {:?}",
                        f.path, e, outcome
                    );
                    invalidate_label_cache(state, &f.account_id);
                    return Ok(outcome != RenameRefusal::AlreadyRenamed);
                }
                Err(e) => return Err(e.to_string()),
            }
            // For LocalFs, note `id` = file path, so renaming the folder
            // changes the path. Update cached IDs so future fetches/saves
            // use the correct path. For Gmail this is a safe no-op (Gmail
            // message IDs don't follow the `Notes/<folder>/…` path pattern).
            if let Err(e) = state.db.rename_note_ids_for_folder(&f.account_id, label_id, &f.path) {
                log!("push_folder: rename_note_ids_for_folder failed: {}", e);
            }
            state.db.mark_folder_renamed(&f.account_id, &f.path)
                .map_err(|e| e.to_string())?;
            invalidate_label_cache(state, &f.account_id);
        }
        DeletedPending => {
            // If no label_id, this folder was created locally and never pushed —
            // the mark_folder_deleted helper already dropped the row in that
            // case, so we shouldn't see it here. Belt-and-suspenders: handle
            // gracefully.
            let Some(label_id) = f.label_id.as_deref() else {
                state.db.drop_folder_row(&f.account_id, &f.path)
                    .map_err(|e| e.to_string())?;
                return Ok(false);
            };
            // Empty label_id is as dangerous as None here: delete_folder("") on
            // LocalFs resolves to notes_dir() and would wipe the entire vault.
            // Drop the stale row instead.
            if label_id.is_empty() {
                log!("push_folder: deleted_pending '{}' has empty label_id — dropping stale row", f.path);
                state.db.drop_folder_row(&f.account_id, &f.path).map_err(|e| e.to_string())?;
                invalidate_label_cache(state, &f.account_id);
                return Ok(false);
            }
            // Re-check at push time: a pull may have landed a row sharing this
            // label id after the delete was queued (or the delete was queued by
            // an older build). Deleting by label id would then delete that
            // folder and its notes — block instead (gotcha #14).
            if let Some(other) = state.db.shared_label_partner(&f.account_id, &f.path).map_err(|e| e.to_string())? {
                let reason = format!(
                    "Not deleted: '{}' is now the same folder on the server as '{}'. To keep it, \
                     rename '{}' to '{}'.",
                    f.path, other, f.path, other
                );
                state.db.mark_folder_push_blocked(&f.account_id, &f.path, f.sync_state, &reason)
                    .map_err(|e| e.to_string())?;
                return Ok(true);
            }
            // Read before the row can be dropped: a deleted folder's pin
            // record would otherwise outlive it on the backend (spec
            // 2026-12-10-folder-pins-design).
            let pin_record = state.db.folder_pin_remote_id(&f.account_id, &f.path).ok().flatten();
            let res = v.delete_folder(label_id).await;
            let deleted = res.is_ok();
            let changed = settle_folder_delete(&state.db, f, res)?;
            invalidate_label_cache(state, &f.account_id);
            if let (true, Some(id)) = (deleted, pin_record) {
                if let Err(e) = v.remove_folder_pin(&id).await {
                    log!("push_folder: removing the pin of deleted '{}' failed: {}", f.path, e);
                }
            }
            return Ok(changed);
        }
        Clean => {} // shouldn't get here — list_dirty_folders filters Clean
    }
    Ok(false)
}

#[cfg(test)]
mod folder_write_guard_tests {
    use super::*;

    /// The regression this guard exists to prevent: a `dirty_new` folder row
    /// for a Microsoft account reaching the worker must never turn into a
    /// real `create_folder` Graph call — M3 proved that call succeeds (201)
    /// while producing a folder Apple's sync will never show, silently.
    #[test]
    fn a_microsoft_dirty_folder_row_is_dropped_not_pushed() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.create_folder_local_new("ms-acct", "Notes/Ideas").unwrap();
        assert!(db.has_pending_pushes("ms-acct").unwrap());
        let f = db.get_folder("ms-acct", "Notes/Ideas").unwrap().unwrap();

        let handled =
            drop_folder_row_if_writes_unsupported(&db, Some(accounts::BackendKind::Microsoft), &f)
                .unwrap();

        assert!(handled, "folder writes are permanently unsupported on Microsoft");
        assert!(db.get_folder("ms-acct", "Notes/Ideas").unwrap().is_none(), "row must be dropped");
        assert!(!db.has_pending_pushes("ms-acct").unwrap(), "must not wedge Draining -> Inactive");
    }

    /// Negative case: Gmail and LocalFs DO support folder writes, so a dirty
    /// row must be left alone for `push_one_folder`'s real vertical call.
    #[test]
    fn a_gmail_dirty_folder_row_is_left_for_the_real_push() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.create_folder_local_new("gmail-acct", "Notes/Ideas").unwrap();
        let f = db.get_folder("gmail-acct", "Notes/Ideas").unwrap().unwrap();

        let handled =
            drop_folder_row_if_writes_unsupported(&db, Some(accounts::BackendKind::Gmail), &f)
                .unwrap();

        assert!(!handled, "Gmail supports folder writes — the drain must still attempt the real push");
        assert!(db.get_folder("gmail-acct", "Notes/Ideas").unwrap().is_some(), "row must survive");
    }

    /// `None` (account not found) reads as supported, matching
    /// `write_refusal_for`'s "defer to the caller's own not-found path"
    /// convention — same reasoning as the pin guard's equivalent test.
    #[test]
    fn unknown_account_defers_rather_than_dropping() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open_unencrypted(&dir.path().to_path_buf()).unwrap();
        db.create_folder_local_new("ghost-acct", "Notes/Ideas").unwrap();
        let f = db.get_folder("ghost-acct", "Notes/Ideas").unwrap().unwrap();

        assert!(!drop_folder_row_if_writes_unsupported(&db, None, &f).unwrap());
    }
}

/// The DB tail of `push_one_pin`'s error path. A `Permanent` sidecar refusal
/// — on Gmail, `put_sidecar`'s `ensure_label(meta_label)` meeting a 409 its
/// `labels.list` cannot explain — blocks the pin (gotcha #14) instead of
/// retrying every tick with `pin_dirty = 1` holding a Draining account
/// (gotcha #2). Not `clear_pin_if_sidecars_unsupported`'s answer: clearing
/// `pin_dirty` claims a push that never happened, and once the meta label
/// exists the next pull's `clear_pins_not_in` would quietly unpin the note.
/// Returns `true` if it blocked; anything else stays queued for a retry.
pub(super) fn block_pin_on_permanent(
    db: &db::Db,
    n: &db::CachedNote,
    e: &backend::TransportError,
) -> Result<bool, String> {
    if !matches!(e, backend::TransportError::Permanent { .. }) {
        return Ok(false);
    }
    log!("push_one_pin: blocking pin of uuid={} — refused permanently: {}", n.uuid, e);
    db.mark_pin_push_blocked(&n.uuid, &n.account_id, n.pinned, &e.to_string())
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// The DB tail of a `deleted_pending` folder push. Done, or `NotFound` (the
/// folder is already gone, which is what the delete wanted): the row is
/// dropped. `Permanent` — on LocalFs every io error, e.g. a directory held
/// open — blocks the row (gotcha #14): it flattened to a retry every tick,
/// and since `has_pending_pushes` counts the row, a Draining account could
/// never be removed (gotcha #2). Blocked, it leaves that queue, is listed
/// again (`Db::list_folders`) and shows in `list_sync_blocks` with Try again;
/// it is not dropped, since the folder still exists remotely. Anything else
/// is retried. `Ok(true)` whenever the row was dropped or blocked: either way
/// the sidebar learns it only from a `remote-changed` (gotcha #6).
pub(super) fn settle_folder_delete(
    db: &db::Db,
    f: &db::CachedFolder,
    res: Result<(), backend::TransportError>,
) -> Result<bool, String> {
    match res {
        // `true`: the sidebar removes a folder optimistically on delete, but
        // not on Try again of a refused one — that row is still on screen.
        Ok(()) | Err(backend::TransportError::NotFound) => {
            db.drop_folder_row(&f.account_id, &f.path).map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e @ backend::TransportError::Permanent { .. }) => {
            log!("push_folder: blocking deleted_pending '{}' — delete refused permanently: {}", f.path, e);
            let why = e.to_string();
            let why = why.strip_prefix("permanent: ").unwrap_or(&why);
            let reason = format!(
                "The server refused to delete this folder ({why}), so it is still there. \
                 Try again, or rename it to keep it."
            );
            db.mark_folder_push_blocked(&f.account_id, &f.path, f.sync_state, &reason)
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e) => Err(e.to_string()),
    }
}

/// A folder's create or rename depends on its nearest pending ancestor:
/// while that ancestor is pending, a plain retry (`Err`); once the backend
/// refused it (blocked), this row is blocked too — `Ok(true)`, the tree
/// changed — because pushed by name it would be renamed or created inside
/// the OTHER folder holding the ancestor's new name. `Ok(false)`: nothing
/// above it is pending, push as usual. Re-armed by
/// `Db::clear_folder_wait_folder_blocks` once the ancestor's block is gone.
pub(super) fn folder_waits_on_ancestor(db: &db::Db, f: &db::CachedFolder) -> Result<bool, String> {
    use db::FolderSyncState::*;
    if !matches!(f.sync_state, DirtyNew | DirtyRenamed) {
        return Ok(false);
    }
    match db.pending_ancestor_push(&f.account_id, &f.path).map_err(|e| e.to_string())? {
        None => Ok(false),
        Some((parent, None)) => Err(format!("waits for parent folder '{parent}' to push first")),
        Some((parent, Some(_))) => {
            let reason = format!(
                "{FOLDER_WAIT_PREFIX}{parent}' could not be saved on the server, so this folder \
                 inside it is not sent either. Rename '{parent}' or press Try again on it."
            );
            db.mark_folder_push_blocked(&f.account_id, &f.path, f.sync_state, &reason)
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
    }
}

/// Can the identical folder rename never succeed, so the row must settle
/// against the remote's folders (`settle_refused_rename`) instead of retrying
/// every tick? Always for `Permanent`. For `Conflict` only where it means
/// "the target name is taken" — SSH's `rename_dir` exits 3 when the target
/// directory exists, and until 2026-11-22 that retried forever: the notes
/// under it waited on it (`label_wait_for_folder_push`) and a Draining
/// account never emptied (gotcha #2). iCloud's `Conflict` is a stale change
/// tag that the next attempt re-reads, and Gmail's bare 409 on a label rename
/// is unmeasured (the named one is already `Permanent`), so both stay
/// retries. Exhaustive, so a new backend has to decide.
pub(super) fn rename_refused(kind: Option<accounts::BackendKind>, e: &backend::TransportError) -> bool {
    use accounts::BackendKind::*;
    match e {
        backend::TransportError::Permanent { .. } => true,
        backend::TransportError::Conflict { .. } => match kind {
            Some(Ssh) => true,
            Some(Gmail | Microsoft | LocalFs | ICloud) | None => false,
        },
        _ => false,
    }
}

/// The reason a refused rename's block carries — shown to the user, both on
/// the folder and (through `label_wait_for_folder_push`) on its notes.
pub(super) fn refused_rename_reason(e: &backend::TransportError) -> String {
    match e {
        backend::TransportError::Conflict { .. } => "a folder with that name already exists there".to_string(),
        other => other.to_string(),
    }
}

/// What `settle_refused_rename` did with a `dirty_renamed` row the backend
/// refused permanently.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RenameRefusal {
    /// The remote already shows the folder under the new name.
    AlreadyRenamed,
    /// The row stays under the user's new name, blocked (gotcha #14).
    Blocked,
    /// The folder is gone remotely — `NotFound`'s answer.
    Dropped,
}

/// Is this snapshot row still the row the worker should push? The folder
/// loop pushes from a `list_dirty_folders` snapshot taken before any push;
/// a row the user renamed, deleted or that a pull adopted since is not.
pub(super) fn folder_row_still_due(db: &db::Db, f: &db::CachedFolder) -> bool {
    matches!(
        db.get_folder(&f.account_id, &f.path),
        Ok(Some(cur)) if cur.sync_state == f.sync_state && cur.label_id == f.label_id
    )
}

/// The DB tail of a permanently refused rename, given the remote's current
/// folders. Settled only on evidence: the remote already shows the new name,
/// or no longer has the folder at all. Otherwise the row is BLOCKED under the
/// user's new name — never reverted. Reverting undid the user's rename on
/// refusals that were not really permanent (a LocalFs directory held open on
/// Windows, an iCloud child pushed before its parent landed) and needed a
/// route back to the screen it did not have (PR #146 review). Notes inside
/// keep the new name and are held by `label_wait_for_folder_push`, so none is
/// filed by name into the other folder that holds it; renaming the folder
/// again (back to its old name works) or "Try again" re-arms the row — not
/// deleting it once a pull has mirrored it (`folder_delete_refusal`) — and, through
/// `clear_folder_wait_blocks`, its notes.
pub(super) fn settle_refused_rename(
    db: &db::Db,
    f: &db::CachedFolder,
    remote: &[backend::RemoteFolder],
    reason: &str,
) -> Result<RenameRefusal, String> {
    let label_id = f.label_id.as_deref().unwrap_or_default();
    let Some(current) = remote.iter().find(|r| r.id == label_id) else {
        db.drop_folder_row(&f.account_id, &f.path).map_err(|e| e.to_string())?;
        return Ok(RenameRefusal::Dropped);
    };
    if current.path == f.path {
        db.mark_folder_renamed(&f.account_id, &f.path).map_err(|e| e.to_string())?;
        return Ok(RenameRefusal::AlreadyRenamed);
    }
    db.mark_folder_push_blocked(&f.account_id, &f.path, f.sync_state, reason).map_err(|e| e.to_string())?;
    Ok(RenameRefusal::Blocked)
}

/// SSH holes found 2026-11-22 against a real local-`sh` vault: the scripts
/// are the ones shipped, only the transport is a local shell.
#[cfg(all(test, unix))]
mod ssh_push_hole_tests {
    use super::*;
    use crate::backend::{Transport, TransportError};
    use crate::test_support::{note, temp_db};

    const A: &str = "ssh:test";

    /// `rename_dir` answers exit 3 — `Conflict` — when the target directory
    /// already exists. Only `Permanent` was settled, so the row went back to
    /// retry every tick, the notes under it waited on it forever
    /// (`label_wait_for_folder_push`) and a Draining account never emptied
    /// (gotcha #2).
    #[tokio::test]
    async fn an_ssh_rename_onto_an_existing_folder_settles_and_releases_its_notes() {
        let (d, v) = crate::backend::ssh::read::tests::vault();
        std::fs::create_dir_all(d.path().join("Notes/A")).unwrap();
        std::fs::create_dir_all(d.path().join("Notes/B")).unwrap();
        let db = temp_db();
        // Another device made "Notes/B" after this one last listed folders.
        db.upsert_folder_from_remote(A, "Notes/A", "Notes/A").unwrap();
        note(A, "u1").label("Notes/A").insert(&db);
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let f = db.get_folder(A, "Notes/B").unwrap().unwrap();
        assert!(db.has_pending_pushes(A).unwrap(), "precondition: the rename is queued");

        let e = v.rename_folder("Notes/A", "Notes/B").await.unwrap_err();
        assert!(matches!(e, TransportError::Conflict { .. }), "{e}");
        assert!(rename_refused(Some(accounts::BackendKind::Ssh), &e), "a Conflict here can never succeed on retry");

        let remote = v.list_folders().await.unwrap();
        assert_eq!(settle_refused_rename(&db, &f, &remote, &refused_rename_reason(&e)).unwrap(), RenameRefusal::Blocked);
        assert!(!db.list_dirty_folders().unwrap().iter().any(|r| r.path == "Notes/B"), "no retry every tick");

        // The note under it leaves the queue with a reason instead of waiting.
        let n = db.get("u1", A).unwrap().unwrap();
        assert_eq!(n.label, "Notes/B");
        assert!(label_wait_for_folder_push(&db, &n).is_err());
        let why = db.get("u1", A).unwrap().unwrap().push_blocked_reason.unwrap_or_default();
        assert!(why.contains("'Notes/B' could not be renamed") && why.contains("already exists"), "{why}");
        assert!(!db.has_pending_pushes(A).unwrap(), "a Draining account can empty");
        assert!(d.path().join("Notes/A").exists() && d.path().join("Notes/B").exists(), "nothing nested or lost");
    }

    /// A retry fixes these, so they stay retries: iCloud's `Conflict` is a
    /// stale change tag (`rename_folder` re-reads it each attempt), Gmail's
    /// bare 409 is unmeasured for a label rename.
    #[test]
    fn only_ssh_treats_a_rename_conflict_as_a_refusal() {
        use accounts::BackendKind::*;
        let conflict = TransportError::Conflict { remote_etag: None };
        assert!(rename_refused(Some(Ssh), &conflict));
        for k in [Gmail, Microsoft, LocalFs, ICloud] {
            assert!(!rename_refused(Some(k), &conflict), "{k:?}");
            assert!(rename_refused(Some(k), &TransportError::Permanent { source: anyhow::anyhow!("no") }), "{k:?}");
            assert!(!rename_refused(Some(k), &TransportError::RateLimited { retry_after: None }), "{k:?}");
        }
        assert!(!rename_refused(None, &conflict));
    }

    /// The deletion must carry the row's uuid to the backend: on SSH the
    /// path is only where the note was when this device last listed it.
    #[test]
    fn push_one_deletion_deletes_by_uuid_not_by_path_alone() {
        let body = crate::test_support::extract_fn_body(include_str!("sync_worker.rs"), "pub(super) async fn push_one_deletion(");
        assert!(body.contains("delete_with_uuid(&n.id, &n.uuid)"), "{body}");
        assert!(!body.contains("v.delete(&n.id)"), "{body}");
    }
}

#[cfg(test)]
mod refused_push_tests {
    use super::*;
    use crate::backend::{RemoteFolder, TransportError};
    use crate::test_support::{note, temp_db};

    const A: &str = "acct";

    fn permanent(msg: &str) -> TransportError {
        TransportError::Permanent { source: anyhow::anyhow!("{msg}") }
    }

    fn remote(pairs: &[(&str, &str)]) -> Vec<RemoteFolder> {
        pairs.iter().map(|(id, path)| RemoteFolder { id: id.to_string(), path: path.to_string() }).collect()
    }

    /// `push_one_pin` flattened `put_sidecar`'s error with `.to_string()?`,
    /// so a refused meta label retried every tick and `pin_dirty` held a
    /// Draining account forever (gotcha #2).
    #[test]
    fn a_permanent_sidecar_refusal_blocks_the_pin() {
        let db = temp_db();
        note(A, "u1").insert(&db);
        db.set_pin("u1", A, true).unwrap();
        let n = db.get("u1", A).unwrap().unwrap();

        assert!(block_pin_on_permanent(&db, &n, &permanent("Gmail refused to create label 'Notes-Meta'")).unwrap());

        assert!(db.list_pin_dirty().unwrap().is_empty());
        assert!(!db.has_pending_pushes(A).unwrap());
    }

    /// Anything a retry can fix keeps retrying.
    #[test]
    fn a_transient_sidecar_failure_leaves_the_pin_queued() {
        let db = temp_db();
        note(A, "u1").insert(&db);
        db.set_pin("u1", A, true).unwrap();
        let n = db.get("u1", A).unwrap().unwrap();

        assert!(!block_pin_on_permanent(&db, &n, &TransportError::RateLimited { retry_after: None }).unwrap());
        assert!(!block_pin_on_permanent(&db, &n, &TransportError::Conflict { remote_etag: None }).unwrap());

        assert_eq!(db.list_pin_dirty().unwrap().len(), 1);
    }

    /// Folder `Notes/A` (Label_1, with `Notes/A/x` under it and a note in it)
    /// was renamed locally to `Notes/B`, and the remote refused because
    /// another label (Label_9) holds `Notes/B`. The user's rename is kept and
    /// the row blocked — not reverted (PR #146 review: a revert undid renames
    /// on refusals that were not really permanent, and never reached the
    /// screen). It leaves the pending queue; the note keeps the new name.
    #[test]
    fn a_refused_rename_is_blocked_under_the_new_name_not_reverted() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.upsert_folder_from_remote(A, "Notes/A/x", "Label_2").unwrap();
        note(A, "u1").label("Notes/A").insert(&db);
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let f = db.get_folder(A, "Notes/B").unwrap().unwrap();

        let out = settle_refused_rename(
            &db,
            &f,
            &remote(&[("Label_1", "Notes/A"), ("Label_2", "Notes/A/x"), ("Label_9", "Notes/B")]),
            "refused",
        )
        .unwrap();

        assert_eq!(out, RenameRefusal::Blocked);
        assert!(db.get_folder(A, "Notes/A").unwrap().is_none(), "not reverted");
        let b = db.get_folder(A, "Notes/B").unwrap().unwrap();
        assert_eq!(b.sync_state, db::FolderSyncState::DirtyRenamed);
        assert_eq!(db.get("u1", A).unwrap().unwrap().label, "Notes/B");
        assert!(!db.list_dirty_folders().unwrap().iter().any(|f| f.path == "Notes/B"), "no retry every tick");
        let blocks = db.list_sync_blocks(A).unwrap();
        assert_eq!(blocks.folders.iter().map(|b| b.path.as_str()).collect::<Vec<_>>(), vec!["Notes/B"], "shown with its reason");
    }

    /// The loop pushes from a snapshot taken before any push. A row the user
    /// renamed again since must not be pushed under its stale name.
    #[test]
    fn a_snapshot_row_renamed_since_is_not_pushed() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.upsert_folder_from_remote(A, "Notes/A/x", "Label_2").unwrap();
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let child = db.get_folder(A, "Notes/B/x").unwrap().unwrap();
        assert!(folder_row_still_due(&db, &child));

        db.rename_subtree(A, "Notes/B", "Notes/C").unwrap();

        assert!(!folder_row_still_due(&db, &child));
    }

    /// A child folder waits while its parent's create or rename is pending
    /// (iCloud looks the parent up on the remote by path). Once the parent is
    /// BLOCKED the child is blocked too — PR #147 review: pushed by name,
    /// `Notes/B/x` would be renamed into the other `Notes/B` on Gmail — and
    /// re-armed when the parent's block is gone.
    #[test]
    fn a_child_folder_waits_for_a_pending_parent_and_is_blocked_with_a_blocked_one() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.upsert_folder_from_remote(A, "Notes/A/x", "Label_2").unwrap();
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let child = db.get_folder(A, "Notes/B/x").unwrap().unwrap();

        assert!(folder_waits_on_ancestor(&db, &child).unwrap_err().contains("Notes/B"), "pending parent: retry");
        assert_eq!(db.pending_ancestor_push(A, "Notes/B").unwrap(), None, "not its own ancestor");
        assert_eq!(db.pending_ancestor_push(A, "Notes/Bx").unwrap(), None, "a prefix is not a parent");

        db.mark_folder_push_blocked(A, "Notes/B", db::FolderSyncState::DirtyRenamed, "refused").unwrap();
        assert!(folder_waits_on_ancestor(&db, &child).unwrap(), "blocked parent: the child is blocked");
        assert!(db.list_dirty_folders().unwrap().is_empty(), "neither retries every tick");
        assert!(!db.has_pending_pushes(A).unwrap());
        assert_eq!(db.clear_folder_wait_folder_blocks(A, FOLDER_WAIT_PREFIX).unwrap(), 0, "parent still blocked");

        db.clear_folder_push_block(A, "Notes/B").unwrap();
        assert_eq!(db.clear_folder_wait_folder_blocks(A, FOLDER_WAIT_PREFIX).unwrap(), 1);
        assert_eq!(db.list_dirty_folders().unwrap().len(), 2, "both pushable again");
    }

    /// A pull while the rename is refused mirrors the remote's old name (and
    /// relabels the clean notes to it). Renaming back to that name is how the
    /// user settles it, so it must not fail as "already exists".
    #[test]
    fn renaming_back_over_a_pull_mirror_of_the_same_folder_works() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.upsert_folder_from_remote(A, "Notes/A/x", "Label_2").unwrap();
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        db.mark_folder_push_blocked(A, "Notes/B", db::FolderSyncState::DirtyRenamed, "refused").unwrap();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap(); // the pull's mirror
        db.upsert_folder_from_remote(A, "Notes/A/x", "Label_2").unwrap();
        db.create_folder_local_new(A, "Notes/Other").unwrap();

        assert!(db.is_mirror_of(A, "Notes/A", "Notes/B").unwrap());
        assert!(!db.is_mirror_of(A, "Notes/Other", "Notes/B").unwrap(), "a different folder is not a mirror");

        db.rename_subtree_over_mirror(A, "Notes/B", "Notes/A").unwrap();
        let a = db.get_folder(A, "Notes/A").unwrap().unwrap();
        assert_eq!(a.label_id.as_deref(), Some("Label_1"));
        assert!(db.get_folder(A, "Notes/B").unwrap().is_none());
        assert_eq!(db.list_folders(A).unwrap().iter().filter(|f| f.label_id.as_deref() == Some("Label_1")).count(), 1, "one row per folder");
        assert!(db.list_sync_blocks(A).unwrap().folders.is_empty(), "renaming re-arms it");
    }

    /// The wait must run on EVERY note push, not only one that creates its
    /// label: under a refused rename the label cache is NOT missing the new
    /// name — the other folder holds it — so a check gated on `creates_label`
    /// let the note be filed into that folder.
    #[test]
    fn the_note_wait_is_not_gated_on_creating_the_label() {
        let src = include_str!("sync_worker.rs");
        let body = crate::test_support::extract_fn_body(src, "pub(super) async fn push_one_dirty(");
        let wait = body.find("label_wait_for_folder_push(&state.db, n)?").expect("push_one_dirty calls the wait");
        let gate = body.find("if creates_label").unwrap_or(usize::MAX);
        assert!(wait < body.find("let v = vertical_for").unwrap(), "before any remote work");
        assert!(wait < gate, "not inside the creates_label branch");
    }

    fn deleted_pending(db: &db::Db) -> db::CachedFolder {
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.mark_folder_deleted(A, "Notes/A").unwrap();
        db.get_folder(A, "Notes/A").unwrap().unwrap()
    }

    /// The `DeletedPending` arm flattened every error, `Permanent` included,
    /// so a refused delete (LocalFs maps every io error to `Permanent`)
    /// retried every tick and held a Draining account forever (gotcha #2).
    /// Blocked instead: out of the queue, still listed, shown with its reason.
    #[test]
    fn a_permanently_refused_folder_delete_is_blocked_not_retried() {
        let db = temp_db();
        let f = deleted_pending(&db);
        assert!(db.has_pending_pushes(A).unwrap());

        assert!(settle_folder_delete(&db, &f, Err(permanent("Directory not empty (os error 66)"))).unwrap());

        let row = db.get_folder(A, "Notes/A").unwrap().expect("not dropped — the folder still exists remotely");
        assert_eq!(row.sync_state, db::FolderSyncState::DeletedPending);
        assert!(db.list_dirty_folders().unwrap().is_empty(), "no retry every tick");
        assert!(!db.has_pending_pushes(A).unwrap(), "a Draining account can still be removed");
        let blocks = db.list_sync_blocks(A).unwrap();
        assert_eq!(blocks.folders.len(), 1);
        assert!(blocks.folders[0].reason.contains("Directory not empty"), "{}", blocks.folders[0].reason);

        // "Try again" re-arms it.
        assert!(db.clear_folder_push_block(A, "Notes/A").unwrap());
        assert_eq!(db.list_dirty_folders().unwrap().len(), 1);
    }

    /// Already gone remotely: the delete's goal is met, drop the row.
    #[test]
    fn a_folder_delete_that_finds_nothing_drops_the_row() {
        let db = temp_db();
        let f = deleted_pending(&db);

        assert!(
            settle_folder_delete(&db, &f, Err(TransportError::NotFound)).unwrap(),
            "the tree changed: a delete retried from a listed, blocked row is still on screen (gotcha #6)"
        );

        assert!(db.get_folder(A, "Notes/A").unwrap().is_none());
        let f = deleted_pending(&db);
        assert!(settle_folder_delete(&db, &f, Ok(())).unwrap());
        assert!(!db.has_pending_pushes(A).unwrap());
    }

    /// Anything a retry can fix keeps retrying, unblocked.
    #[test]
    fn a_transient_folder_delete_failure_stays_queued() {
        let db = temp_db();
        let f = deleted_pending(&db);

        for e in [
            TransportError::Transient { source: anyhow::anyhow!("error sending request") },
            TransportError::RateLimited { retry_after: None },
            TransportError::Auth,
        ] {
            assert!(settle_folder_delete(&db, &f, Err(e)).is_err());
        }

        assert_eq!(db.list_dirty_folders().unwrap().len(), 1);
        assert!(db.list_sync_blocks(A).unwrap().folders.is_empty());
    }

    /// Mirrors the `NotFound` arm: the folder is gone remotely.
    #[test]
    fn a_refused_rename_whose_folder_is_gone_drops_the_row() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let f = db.get_folder(A, "Notes/B").unwrap().unwrap();

        let out = settle_refused_rename(&db, &f, &remote(&[("Label_9", "Notes/B")]), "refused").unwrap();

        assert_eq!(out, RenameRefusal::Dropped);
        assert!(db.get_folder(A, "Notes/B").unwrap().is_none());
    }

    /// The remote already shows this folder under the new name.
    #[test]
    fn a_refused_rename_that_already_landed_is_marked_clean() {
        let db = temp_db();
        db.upsert_folder_from_remote(A, "Notes/A", "Label_1").unwrap();
        db.rename_subtree(A, "Notes/A", "Notes/B").unwrap();
        let f = db.get_folder(A, "Notes/B").unwrap().unwrap();

        let out = settle_refused_rename(&db, &f, &remote(&[("Label_1", "Notes/B")]), "refused").unwrap();

        assert_eq!(out, RenameRefusal::AlreadyRenamed);
        assert_eq!(db.get_folder(A, "Notes/B").unwrap().unwrap().sync_state, db::FolderSyncState::Clean);
    }
}

/// Explicit flush waits for each account; periodic rounds coalesce if already queued.
pub(super) async fn sync_worker_tick(app: &AppHandle) {
    let mut tasks = tokio::task::JoinSet::new();
    dispatch_accounts(app, false, &mut tasks);
    while let Some(result) = tasks.join_next().await {
        if let Err(e) = result { log!("sync worker task failed: {e}"); }
    }
}

fn dispatch_accounts(app: &AppHandle, periodic: bool, tasks: &mut tokio::task::JoinSet<()>) {
    let ids: Vec<_> = app.state::<AppState>().accounts.lock().unwrap()
        .iter().map(|a| (a.id.clone(), a.backend_kind)).collect();
    for (id, kind) in ids {
        let app = app.clone();
        tasks.spawn(async move {
            let state = app.state::<AppState>();
            let lease = if kind == accounts::BackendKind::LocalFs {
                state.sync_schedule.enter_local(&id, periodic).await
            } else {
                state.sync_schedule.enter(&id, periodic).await
            };
            let Some(_lease) = lease else { return };
            sync_account_round(&app, &id).await;
        });
    }
}

/// Account lease is held before reading ANY queue through lifecycle and pull.
async fn sync_account_round(app: &AppHandle, account_id: &str) {
    let state = app.state::<AppState>();
    // Snapshot live accounts at the top of the tick. Dirty/deletion rows
    // for an account that no longer exists (signed out mid-cycle) would
    // otherwise generate ~5 errors per tick until the next index sweep —
    // and would burn refresh-token lookups against the keychain for
    // accounts the user has explicitly removed. Skip them silently.
    //
    // Accounts the worker will still push for. Inactive accounts are excluded
    // outright; Draining accounts stay IN, because draining is the whole point
    // of that state — they are hidden from the user but still owe the backend
    // whatever was queued before they were dismissed.
    let live_accts: std::collections::HashSet<String> = state
        .accounts
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.id == account_id && a.status != accounts::AccountStatus::Inactive)
        .map(|a| a.id.clone())
        .collect();

    // BEFORE any push: bring SQLite up to a zone walk that only filled the
    // shared cache (`AccountCache::unreconciled_walk` says why that happens).
    // First, because an iCloud update is built against that cached walk — a
    // dirty row whose remote moved must meet `reconcile_one` before the push
    // writes over it, not after. iCloud only: no other backend has a shared
    // read for SQLite to fall behind. Reads the cache, never walks it.
    if live_accts.contains(account_id)
        && account_backend_kind(&state, account_id) == Some(accounts::BackendKind::ICloud)
    {
        if let Some(walk) = icloud_scan_cache(&state, account_id).unreconciled_walk() {
            let changed = catch_up_with_walk_db(&state.db, account_id, accounts::BackendKind::ICloud, &walk.notes);
            if changed > 0 {
                log!("walk catch-up: {changed} note(s) on {account_id} brought up to the cached walk");
                // gotcha #6: rows changed with no command asking — route it back.
                let _ = app.emit("remote-changed", account_id.to_string());
            }
        }
    }

    // FOLDERS FIRST. Creates should reach Gmail before notes that target the
    // new label try to save (otherwise save_note finds no label and has to
    // create it itself, and the folder push then adopts it). Renames must propagate
    // before list_notes sees a stale name. Deletions go last (deepest
    // first via list_dirty_folders' ordering) so children are cleared
    // before parents.
    // Folder rows blocked only because an ancestor was: re-armed once that
    // ancestor's block is gone, before this round's folder pushes.
    if let Err(e) = state.db.clear_folder_wait_folder_blocks(account_id, FOLDER_WAIT_PREFIX) {
        log!("sync_worker: clear_folder_wait_folder_blocks failed: {e}");
    }
    let dirty_folders = match state.db.list_dirty_folders() {
        Ok(v) => v,
        Err(e) => { log!("sync_worker: list_dirty_folders failed: {}", e); vec![] }
    };
    for f in dirty_folders {
        if !live_accts.contains(&f.account_id) { continue; }
        if !folder_row_still_due(&state.db, &f) { continue; }
        match push_one_folder(&state, &f).await {
            Err(e) => log!(
                "sync_worker: push folder '{}' ({:?}) failed: {}",
                f.path, f.sync_state, e
            ),
            Ok(tree_changed) => {
                log!(
                    "sync_worker: pushed folder '{}' ({:?})",
                    f.path, f.sync_state
                );
                if tree_changed {
                    let _ = app.emit("remote-changed", f.account_id.clone());
                }
            }
        }
    }

    // Notes blocked only because their folder was: re-armed once that
    // folder's block is gone (Try again, renamed or deleted again) — after
    // this round's folder pushes, before its note pushes. Local and
    // condition-based; see `clear_folder_wait_blocks`.
    match state.db.clear_folder_wait_blocks(account_id, FOLDER_WAIT_PREFIX) {
        Ok(0) => {}
        Ok(n) => {
            log!("sync_worker: re-armed {n} note(s) whose folder is no longer blocked");
            let _ = app.emit("remote-changed", account_id.to_string());
        }
        Err(e) => log!("sync_worker: clear_folder_wait_blocks failed: {e}"),
    }

    // Drain dirty rows first (creates/edits), then deletions. Order matters
    // a little: pushing edits before deletions means that if the user
    // edits-then-deletes the same uuid in quick succession, the edit's
    // network call still goes (and gets trashed by the delete). Harmless.
    let dirty = match state.db.list_dirty() {
        Ok(v) => v,
        Err(e) => { log!("sync_worker: list_dirty failed: {}", e); vec![] }
    };
    for n in dirty {
        if !live_accts.contains(&n.account_id) { continue; }
        // Debounce: don't re-push a note that is still being actively edited.
        // Push once it has settled (quiet >= PUSH_SETTLE_MS) or is overdue
        // (synced-note cap). Cuts insert-new/trash-old churn that wedges
        // Apple Notes' per-mailbox sync. See note_push_due.
        if !note_push_due(
            db::now_ms(),
            n.last_local_modified_at,
            n.last_synced_at,
            PUSH_SETTLE_MS,
            MAX_DEFER_MS,
        ) {
            continue;
        }
        // Mark in-flight BEFORE gmail::save_note so any concurrent poll/
        // reconcile sees this push as "ours, don't conflict" — closes the
        // race that caused spurious self-conflicts.
        let key = (n.account_id.clone(), n.uuid.clone());
        let pushing_guard = PushingGuard::new(&state.pushing, key);
        let res = push_one_dirty(&state, &n).await;
        drop(pushing_guard);
        // Always nudge after an attempt: permanent failure changes state too.
        // SQLite resolves the pre-push UUID and guards the current version.
        let _ = app.emit("note-persistence-changed", serde_json::json!({
            "accountId": n.account_id, "uuid": n.uuid,
        }));
        match res {
            Err(e) => {
                log!("sync_worker: push dirty uuid={} failed: {}", n.uuid, e);
                // The conflict refetch rewrote this note's row and minted a
                // copy (`refetch_on_conflict`). Same event, same reason as
                // the change detector's below (gotcha #6).
                if e.remote_changed {
                    let _ = app.emit("remote-changed", n.account_id.clone());
                }
            }
            Ok(confirmation) => {
                log!("sync_worker: pushed dirty uuid={}", n.uuid);
                // A conflict copy is in no listing until this push; now the
                // list can show it.
                if conflict_copy_pushed(&n.account_id, &n.uuid) {
                    let _ = app.emit("remote-changed", n.account_id.clone());
                }
                // Tell the open editor which bytes the backend accepted.
                //
                // Without this the editor anchored `isEcho` to `save_note`'s
                // return — but `save_note` is local-first (SQLite, then
                // return; the push happens here, up to a tick later), so that
                // value named a body the backend had never seen. Any refresh
                // landing in the gap (App.svelte's 10s focus/folder settle)
                // read the PREVIOUS body, matched neither the rendered nor the
                // "pushed" one, and raised "Edited on another device" for this
                // device's own sync lag.
                //
                // Emitted at the CALLER, not inside `push_one_dirty`, for the
                // same reason `remote-changed` is: the push path takes a
                // `State` and stays a pure DB/transport sequence, while the
                // `AppHandle` lives only out here (gotcha #6).
                if let Some(c) = confirmation {
                    let _ = app.emit("note-pushed", c);
                }
            }
        }
    }
    // Moves to another account (spec 2026-11-13-cross-account-move-copy
    // §4.2–4.3): let an original's deletion through once its copy is safe,
    // or call the move off and bring the original back. Before the deletion
    // drain, so a copy that became safe this tick deletes its original now.
    // A call-off is a change the worker makes on its own, so it reaches the
    // list only through `remote-changed` (gotcha #6) — for both accounts —
    // and the UI says why through `note-transfer-called-off`.
    match state.db.settle_transfers() {
        Ok(s) => {
            for (t, why) in &s.called_off {
                log!(
                    "sync_worker: move {}:{} → {} called off ({:?}); the original is back",
                    t.source_account, t.source_uuid, t.target_account, why
                );
                let _ = app.emit("remote-changed", t.source_account.clone());
                let _ = app.emit("remote-changed", t.target_account.clone());
                let _ = app.emit("note-transfer-called-off", TransferCalledOff::new(t, *why));
            }
        }
        Err(e) => log!("sync_worker: settle_transfers failed: {}", e),
    }
    let deleted = match state.db.list_deleted_pending() {
        Ok(v) => v,
        Err(e) => { log!("sync_worker: list_deleted_pending failed: {}", e); vec![] }
    };
    for n in deleted {
        if !live_accts.contains(&n.account_id) { continue; }
        // Same in-flight tracking applies to deletes — a poll during trash
        // would see the message has not yet been trashed (if Apple Notes/
        // Gmail web hasn't refreshed) and could incorrectly re-upsert it.
        // For deletions the row is already in deleted_pending state, which
        // reconcile_one skips anyway, but we mark it for symmetry and
        // future-proofing.
        let key = (n.account_id.clone(), n.uuid.clone());
        let pushing_guard = PushingGuard::new(&state.pushing, key);
        let res = push_one_deletion(&state, &n).await;
        drop(pushing_guard);
        if let Err(e) = res {
            log!("sync_worker: push deletion uuid={} failed: {}", n.uuid, e);
        } else {
            log!("sync_worker: trashed + removed cached row uuid={}", n.uuid);
        }
    }

    // Drain pin sidecars. Independent of content-dirty / deleted_pending:
    // a row can be content-dirty AND pin-dirty in the same tick and both
    // push paths run for it (the sidecar lives in a different label, so
    // there's no Gmail-side ordering constraint). We drain AFTER content
    // and deletes only because pin-sync is the lowest-priority operation
    // (purely UX, not correctness) and starving it briefly is fine if a
    // large content backlog is in flight.
    let dirty_pin = match state.db.list_pin_dirty() {
        Ok(v) => v,
        Err(e) => { log!("sync_worker: list_pin_dirty failed: {}", e); vec![] }
    };
    for n in dirty_pin {
        if !live_accts.contains(&n.account_id) { continue; }
        match push_one_pin(&state, &n).await {
            Err(e) => log!("sync_worker: push pin uuid={} failed: {}", n.uuid, e),
            Ok(PinPush::Pushed) => log!(
                "sync_worker: pushed pin sidecar uuid={} pinned={}",
                n.uuid, n.pinned
            ),
            Ok(PinPush::Blocked) => {
                let _ = app.emit("remote-changed", n.account_id.clone());
            }
        }
    }

    // Folder pins (spec 2026-12-10-folder-pins-design): after the folder
    // pushes above, so a folder created this tick already has the label id a
    // Gmail pin names. Not counted by `has_pending_pushes` — removing an
    // account does not wait on one.
    let dirty_folder_pins = match state.db.list_folder_pin_dirty() {
        Ok(v) => v,
        Err(e) => { log!("sync_worker: list_folder_pin_dirty failed: {}", e); vec![] }
    };
    for r in dirty_folder_pins {
        if !live_accts.contains(&r.account_id) { continue; }
        match push_one_folder_pin(&state, &r).await {
            Err(e) => log!("sync_worker: push folder pin '{}' failed: {}", r.path, e),
            Ok(true) => log!("sync_worker: pushed folder pin '{}' pinned={}", r.path, r.pinned),
            Ok(false) => {}
        }
    }

    // A Draining account with every queue empty has finished quiescing. This
    // is the ONLY transition into Inactive, which is what lets the rest of the
    // app treat Inactive as "nothing is pending" rather than a mere label.
    //
    // `queued_for_removal` is snapshotted in the SAME lock acquisition, and
    // deliberately BEFORE the flip loop below writes anything — so an account
    // the flip is about to move to Inactive in THIS tick is excluded here.
    // That is what makes "flip now, remove on the next tick" true rather than
    // incidental: the two are separate proofs (has_pending_pushes now vs.
    // status already settled as of the top of this tick), not one loop
    // treating its own write as trustworthy in the same breath.
    let (draining, queued_for_removal): (Vec<String>, Vec<String>) = {
        let list = state.accounts.lock().unwrap();
        (
            list.iter()
                .filter(|a| a.id == account_id && a.status == accounts::AccountStatus::Draining)
                .map(|a| a.id.clone())
                .collect(),
            list.iter()
                .filter(|a| a.id == account_id && should_complete_pending_removal(a.status, a.pending_removal))
                .map(|a| a.id.clone())
                .collect(),
        )
    };
    for id in draining {
        match state.db.has_pending_pushes(&id) {
            Ok(false) => {
                let mut list = state.accounts.lock().unwrap();
                if let Some(a) = list.iter_mut().find(|a| a.id == id) {
                    // Re-check under the lock: the `draining` snapshot above
                    // is from earlier in the tick, and a reactivate
                    // (Inactive -> Active, Task 5) can land in between.
                    // Flipping unconditionally would clobber the user's
                    // Active back to Inactive.
                    if should_flip_to_inactive(a.status, true) {
                        a.status = accounts::AccountStatus::Inactive;
                        if let Err(e) = accounts::save_accounts(&list) {
                            log!("sync_worker: saving drained status for {} failed: {}", id, e);
                        }
                        log!("sync_worker: {} finished draining — now inactive", id);
                    }
                }
            }
            Ok(true) => {}
            Err(e) => log!("sync_worker: has_pending_pushes({}) failed: {}", id, e),
        }
    }

    // An account queued for removal while it was still Draining
    // (`remove_account`'s gentler `pending_removal` path) finishes here —
    // one tick after the snapshot above found it already `Inactive`, per the
    // comment there.
    for id in queued_for_removal {
        log!(
            "sync_worker: {} is inactive and was queued for removal — removing it now",
            id
        );
        // `true` here is only the default: `pending_removal` stores that a
        // removal was requested, not how, so a user who unticked "Also
        // remove Jodd's key" had that choice written into the key directory
        // at queue time (`record_keep_key_choice`), and
        // `setup::retire_managed_key` honours it over this argument.
        if let Err(e) = perform_account_removal(&state, &id, true).await {
            log!("sync_worker: pending_removal completion failed for {}: {}", id, e);
        }
    }

    // LAST in the tick, and after the drain flip on purpose. It is the only
    // step that talks to a remote without a local row asking it to, so a tick
    // whose pushes are backed up should spend its time on those; and a
    // Draining account that just went Inactive must not then be polled.
    //
    // Runs on its own cadence (`PULL_INTERVAL`), not the worker's: 5 s is right
    // for draining a queue and far too fast for somebody's private API.
    let due: Vec<String> = {
        let now = std::time::Instant::now();
        let candidates: Vec<String> = state
            .accounts
            .lock()
            .unwrap()
            .iter()
            .filter(|a| a.id == account_id && a.status == accounts::AccountStatus::Active)
            // An account a read has already found unusable — Advanced Data
            // Protection is the only producer today — cannot become usable by
            // being asked again on a timer. Polling it would be a request a
            // minute against somebody's private API for an answer that is
            // already known, and `index_account` re-stamps the field on every
            // pass, so it clears itself the moment the account works again.
            .filter(|a| a.blocked_reason.is_none())
            .filter(|a| incremental_pull_supported(a.backend_kind))
            .map(|a| a.id.clone())
            .collect();
        let mut last = state.last_pull.lock().unwrap();
        let mut due = Vec::new();
        for id in candidates {
            if last.get(&id).is_none_or(|t| now.duration_since(*t) >= PULL_INTERVAL) {
                // Stamped BEFORE the run, not after: a detector that hangs on a
                // dead session would otherwise be re-entered on every 5 s tick,
                // each one harvesting cookies from the webview again.
                last.insert(id.clone(), now);
                due.push(id);
            }
        }
        due
    };
    for id in due {
        if detect_remote_changes(&state, &id).await {
            // gotcha #6: state the worker changes on its own needs a route back
            // to the frontend. Dropping the cache is invisible from up there —
            // nothing re-reads through it until the ten-minute authoritative
            // poll comes round, so an edit made in Apple Notes sat unseen for
            // up to ten minutes with the detector having known about it the
            // whole time.
            //
            // The payload is the account id and nothing else, on purpose. The
            // detector's own design rule is that a `RemoteChange` carries an id
            // and a kind but never content, because applying one here would
            // cost a whole zone read; the event keeps that shape — it says "go
            // and look", and the paths that already read authoritatively do the
            // reading. A backend with no incremental detector never reaches
            // this line, so nothing about its behaviour changes.
            let _ = app.emit("remote-changed", id.clone());
        }
    }
}

// ─── Incremental pull: the change detector ───────────────────────────────────

/// How often one account may ask its backend "what changed?".
///
/// The worker ticks every `SYNC_INTERVAL` (5 s), which is right for draining a
/// local queue and far too fast for a request against somebody's private API.
/// A minute is slower than the 2500 ms folder sweep the user actually watches
/// and twenty times faster than the ten-minute authoritative poll it front-runs.
pub(super) const PULL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// Bound on how many `changes_since` pages one detector run will walk.
///
/// `more` is server-controlled, so an unbounded loop is a server-controlled
/// loop. The detector only needs to know **whether** anything changed and what
/// the resume token now is, so stopping early costs one extra run rather than
/// anything correctness-shaped.
pub(super) const MAX_PULL_PAGES: usize = 20;

/// Does this backend have a real incremental read to drive a detector with?
///
/// Written as an exhaustive match rather than `== ICloud` so a fifth backend
/// fails closed — excluded by default — rather than silently inheriting a poll
/// against an endpoint it does not have. Same shape, and the same reason, as
/// `orphan_cleanup_supported`: the alternative is a raw `backend_kind` check
/// buried in shared sync code, which is the altitude defect `Capabilities`
/// exists to prevent.
///
/// Gmail and Microsoft return an inert cursor from `changes_since` — a detector
/// there would report "nothing changed" forever, which is worse than not
/// running. LocalFs implements it, but its notes are files on the user's own
/// disk with no rate limit and no session to spend; its refresh is already
/// cheap.
pub(super) fn incremental_pull_supported(kind: accounts::BackendKind) -> bool {
    match kind {
        accounts::BackendKind::ICloud => true,
        // SSH: the detector primes through the iCloud vertical, so a file
        // backend has no cursor to start from; the UI's list polling covers
        // it (spec A8).
        accounts::BackendKind::Gmail
        | accounts::BackendKind::Microsoft
        | accounts::BackendKind::LocalFs
        | accounts::BackendKind::Ssh => false,
    }
}

/// What one detector run learned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PullOutcome {
    /// There was no stored cursor, so this run established one. **It reports
    /// nothing changed even when the backend handed back the whole account**:
    /// with no previous token there is nothing to have changed *since*, and
    /// treating a from-scratch read as "everything just changed" would drop the
    /// cache on every fresh install and every restart that lost the file.
    Primed,
    /// A cursor was in hand and the backend reported no changes.
    Quiet,
    /// A cursor was in hand and this many records changed.
    Changed(usize),
}

/// The detector's whole decision, as a pure function over what it observed.
///
/// Split out because the run itself needs a live `AppState` and a network, and
/// the interesting rule — priming is not a change — is decidable without either.
pub(super) fn pull_outcome(stored_cursor: Option<&str>, changed: usize) -> PullOutcome {
    match (stored_cursor, changed) {
        (None, _) => PullOutcome::Primed,
        (Some(_), 0) => PullOutcome::Quiet,
        (Some(_), n) => PullOutcome::Changed(n),
    }
}

/// Does this outcome justify rewriting `accounts.json`?
///
/// The file also holds the user's settings, and the backend hands back a fresh
/// token on every call — so persisting each one would churn it once a minute
/// for the life of the process to record that nothing happened. A token only
/// has to advance past changes that were actually acted on.
pub(super) fn cursor_write_needed(outcome: PullOutcome) -> bool {
    match outcome {
        PullOutcome::Primed | PullOutcome::Changed(_) => true,
        PullOutcome::Quiet => false,
    }
}

/// Does this outcome justify telling the frontend to go and read again?
///
/// Deliberately **not** the same rule as `cursor_write_needed`, which they
/// would otherwise look like: `Primed` writes a cursor and must NOT wake the
/// frontend. Priming happens on every fresh install and every restart that
/// lost the file, and it hands back the whole account — so treating it as a
/// change would make the app re-read everything at startup for nothing, which
/// is the same mistake `PullOutcome::Primed`'s own doc comment exists to
/// prevent one layer down.
pub(super) fn frontend_wakeup_needed(outcome: PullOutcome) -> bool {
    match outcome {
        PullOutcome::Changed(_) => true,
        PullOutcome::Primed | PullOutcome::Quiet => false,
    }
}

/// Stores an account's resume token, in memory and on disk.
///
/// Failure to persist is logged and swallowed: a cursor is a hint, and an
/// account whose accounts.json write failed must not stop syncing over it.
pub(super) fn store_sync_cursor(state: &State<'_, AppState>, account_id: &str, cursor: Option<String>) {
    let mut list = state.accounts.lock().unwrap();
    let Some(a) = list.iter_mut().find(|a| a.id == account_id) else { return };
    if a.sync_cursor == cursor {
        return;
    }
    a.sync_cursor = cursor;
    if let Err(e) = accounts::save_accounts(&list) {
        log!("pull: could not persist the sync cursor for {account_id}: {e}");
    }
}

/// Ensures the account has a CRDT replica id, persisting a freshly minted
/// one immediately — mirrors `store_sync_cursor`'s lock/find/mutate/save
/// shape. `None` only if the account has vanished from the list since the
/// caller looked it up.
///
/// Compares the replica id before and after the call, so both "never had one"
/// and "had a corrupted one that got replaced" cases persist correctly. A call
/// where nothing changed (already has a valid id) does not write.
///
/// Called by `icloud_content_write_selftest` — the CRDT engine's live proof
/// needs a real replica id to mint `CharID`s under, same as any future
/// caller once `Capabilities::for_backend(ICloud).writes.notes` turns on.
pub(super) fn ensure_icloud_replica_id(state: &State<'_, AppState>, account_id: &str) -> Option<[u8; 16]> {
    let mut list = state.accounts.lock().unwrap();
    let a = list.iter_mut().find(|a| a.id == account_id)?;
    let before = a.icloud_replica_id.clone();
    let id = a.ensure_icloud_replica_id();
    if a.icloud_replica_id != before {
        if let Err(e) = accounts::save_accounts(&list) {
            log!("icloud: could not persist the replica id for {account_id}: {e}");
        }
    }
    Some(id)
}

/// Asks one account's backend what changed, and drops its cached read if
/// anything did.
///
/// **A detector, not a pull.** It deliberately does NOT apply the changes: a
/// `RemoteChange` carries a `remote_id` and a kind, never content, so applying
/// one would mean fetching each changed note — and on the backend this runs
/// against, a per-note fetch costs a whole zone read (`fetch_note`'s own doc
/// comment prices it at "an explicit user action"). Dropping the cached scan
/// instead hands the work to the paths that already do it authoritatively, and
/// the user sees the result on the next folder sweep.
///
/// That is also the answer to gotcha #6 — state the worker changes on its own
/// needs a route back to the frontend. This one needs no new channel because it
/// changes nothing the frontend reads directly: it invalidates a cache the
/// frontend's existing 2500 ms sweep re-reads through. **Do not "improve" this
/// by reconciling into SQLite here** without deciding how the UI learns.
/// Returns whether this run observed a real remote change — i.e. whether the
/// cached read was dropped. The caller turns that into the `remote-changed`
/// event, because **this function has no `AppHandle` and must not grow one**:
/// everything it decides is decidable from `AppState` alone, which is what
/// keeps `pull_outcome` a pure function with unit tests. Emitting here would
/// thread a `tauri::AppHandle` through a code path whose whole design is that
/// it needs no window.
///
/// Priming and a quiet run both answer `false`. Priming especially: a
/// from-scratch read is not "everything changed" (see `PullOutcome::Primed`),
/// so it must not wake the frontend either.
pub(super) async fn detect_remote_changes(state: &State<'_, AppState>, account_id: &str) -> bool {
    let stored = {
        let list = state.accounts.lock().unwrap();
        list.iter().find(|a| a.id == account_id).and_then(|a| a.sync_cursor.clone())
    };

    let v = match vertical_for(state, account_id).await {
        Ok(v) => v,
        // Not an error worth shouting about on a background tick: a session
        // that has expired is exactly what the next user action will surface.
        Err(e) => {
            log!("pull: {account_id} has no usable vertical right now ({e})");
            return false;
        }
    };

    // **Priming reads nothing.** The zone walk the app already performs ends on
    // a token that covers the whole zone, so the cursor can be taken from it
    // instead of paged for a second time through `changes_since`.
    //
    // Doing it the other way was measured wrong on a live account
    // (2026-08-24): priming walked all 29 pages a second time, hit
    // `MAX_PULL_PAGES` before the end, and stored a token from the MIDDLE of
    // the zone — so the next run reported **648 records changed** on an account
    // where nothing had, and dropped the cache for it. A truncated prime is not
    // a prime; it is a cursor pointing at a place the reader has not reached.
    if stored.is_none() {
        #[cfg(icloud_webview)]
        if let Ok(v) = icloud_vertical_for(state, account_id).await {
            if let Some(token) = v.sync_token().await {
                store_sync_cursor(state, account_id, Some(token));
                log!("pull: {account_id} took its first cursor from the zone read it already did");
                return false;
            }
        }
        log!("pull: {account_id} has no cursor and no completed read to take one from");
        return false;
    }

    let mut cursor = stored.clone().map(|c| backend::SyncCursor(c.into_bytes()));
    let mut changed = 0usize;
    for _ in 0..MAX_PULL_PAGES {
        let set = match v.changes_since(cursor.as_ref()).await {
            Ok(s) => s,
            Err(e) => {
                log!("pull: changes_since failed for {account_id}: {e}");
                return false;
            }
        };
        changed += set.changes.len();
        let more = set.more;
        cursor = Some(set.next_cursor);
        if !more {
            break;
        }
    }

    let next = cursor
        .map(|c| String::from_utf8_lossy(&c.0).into_owned())
        .filter(|c| !c.is_empty());

    match pull_outcome(stored.as_deref(), changed) {
        // Unreachable from here — the no-cursor case returned above, having
        // taken its cursor from the app's own read. Kept as an arm rather than
        // an `unreachable!` because the rule it encodes is the one that was
        // got wrong: a from-scratch read is not "everything changed".
        outcome @ PullOutcome::Primed => {
            debug_assert!(cursor_write_needed(outcome));
            debug_assert!(!frontend_wakeup_needed(outcome));
            store_sync_cursor(state, account_id, next);
            false
        }
        // **Nothing is written on a quiet run**, and that is not laziness. The
        // backend hands back a fresh token on every call, so persisting each
        // one would rewrite accounts.json every `PULL_INTERVAL` for the life of
        // the process — a file that also holds the user's settings, churned
        // once a minute to record that nothing happened. The cursor already in
        // hand is still valid: re-sending it next time asks the same question
        // and gets the same empty answer. A token only has to advance past
        // changes that were actually acted on, and icloud-md measured a
        // fifteen-day-old one still syncing incrementally.
        PullOutcome::Quiet => false,
        outcome @ PullOutcome::Changed(n) => {
            debug_assert!(cursor_write_needed(outcome));
            debug_assert!(frontend_wakeup_needed(outcome));
            // Stored BEFORE the invalidate: if the process dies between the
            // two, the worst case is a cursor that has moved past a change the
            // cache never dropped — and the ten-minute authoritative poll reads
            // everything regardless. Storing after would risk re-reporting the
            // same change every minute forever if the write kept failing.
            store_sync_cursor(state, account_id, next);
            log!("pull: {n} record(s) changed on {account_id} — dropping the cached read");
            icloud_scan_cache(state, account_id).invalidate().await;
            true
        }
    }
}

pub(super) fn spawn_sync_worker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tasks = tokio::task::JoinSet::new();
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + SYNC_INTERVAL, SYNC_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => dispatch_accounts(&app, true, &mut tasks),
                Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                    if let Err(e) = result { log!("sync worker task failed: {e}"); }
                }
            }
        }
    });
}

#[cfg(test)]
mod create_retry_tests {
    use super::*;
    use crate::provenance::Actor;
    use crate::test_support::note;
    use std::sync::Mutex;

    // Real ids from the measurement that found this defect (2026-10-13,
    // gmail:alex@example.com, a Share-to-Jodd capture on Android). Gmail
    // took the first CREATE as 1a134095a6f1793c at 13:53; Jodd never stamped
    // that id, so at 15:45 it created the note a second time as
    // 1a134705ec89270a. Both carried this X-UUID, the same body and their own
    // X-Mail-Created-Date — two CREATEs, nothing to trash the first.
    const UUID: &str = "526F5203-98E6-4AFB-99C7-C03D7CA06A07";
    const LANDED: &str = "1a134095a6f1793c";
    const INBOX: &str = "Notes/Inbox";

    /// One Gmail label, as far as a create retry can see it. Counts every
    /// remote read so a test can prove the first attempt makes none.
    struct FakeLabel {
        label: &'static str,
        messages: Vec<(String, String)>,
        fail: bool,
        reads: Mutex<usize>,
    }

    /// Every fake message was created at the first attempt's time.
    const CREATED: &str = "Tue, 13 Oct 2026 13:53:11 +0700";

    impl FakeLabel {
        fn new(messages: &[(&str, &str)]) -> Self {
            FakeLabel {
                label: INBOX,
                messages: messages.iter().map(|(id, h)| (id.to_string(), h.to_string())).collect(),
                fail: false,
                reads: Mutex::new(0),
            }
        }
        fn reads(&self) -> usize {
            *self.reads.lock().unwrap()
        }
    }

    #[async_trait::async_trait]
    impl LabelCopies for FakeLabel {
        async fn ids_in_label(&self, label: &str) -> Result<Option<Vec<String>>, String> {
            *self.reads.lock().unwrap() += 1;
            if self.fail {
                return Err("Gmail unreachable".into());
            }
            Ok((label == self.label).then(|| self.messages.iter().map(|(id, _)| id.clone()).collect()))
        }
        async fn uuid_header(&self, id: &str) -> Result<String, String> {
            *self.reads.lock().unwrap() += 1;
            Ok(self.messages.iter().find(|(m, _)| m == id).map(|(_, h)| h.clone()).unwrap_or_default())
        }
        async fn created_date(&self, id: &str) -> Result<Option<String>, String> {
            *self.reads.lock().unwrap() += 1;
            Ok(self.messages.iter().any(|(m, _)| m == id).then(|| CREATED.to_string()))
        }
    }

    fn captured(db: &db::Db) -> db::CachedNote {
        let n = note("gmail:a@b.c", UUID)
            .id("")
            .label(INBOX)
            .title("DONT PUT API KEYS IN AI CHATS! DO THIS INSTEAD!")
            .body("<div>https://youtube.com/shorts/X5Ig6AIzVa4</div>")
            .build();
        let n = db::CachedNote { sync_state: db::SyncState::Dirty, last_synced_at: None, last_remote_modified_at: None, ..n };
        db.insert_local_new(&n, &Actor::Human).unwrap();
        db.get(UUID, "gmail:a@b.c").unwrap().unwrap()
    }

    /// Case B end to end, minus the network. Tick 1 decides to insert; Gmail
    /// commits the message, but the answer never reaches Jodd (the process
    /// was frozen and killed). SQLite is reopened as on the next launch, and
    /// the row is still dirty with no id. Tick 2 must find the message the
    /// lost attempt left and push over it — insert-new + trash-it, one
    /// message in the end — never a second plain insert.
    #[tokio::test]
    async fn a_create_whose_answer_was_lost_adopts_the_message_it_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        {
            let db = db::Db::open_unencrypted(&path).unwrap();
            let n = captured(&db);
            let empty = FakeLabel::new(&[]);
            let first = prepare_gmail_create(&db, &n, &empty).await.unwrap();
            assert_eq!(first.existing, None, "a first create has nothing to replace");
            // Gmail commits LANDED here. The process dies before the answer
            // is read, so nothing below the insert ever runs.
        }

        let db = db::Db::open_unencrypted(&path).unwrap();
        let n = db.get(UUID, "gmail:a@b.c").unwrap().unwrap();
        assert!(n.id.is_empty(), "the lost answer leaves the row without an id");

        let gmail = FakeLabel::new(&[
            ("other-capture", "12C9F0A9-4048-4764-978D-9BC5B10F1A2B"),
            (LANDED, UUID),
        ]);
        let retry = prepare_gmail_create(&db, &n, &gmail).await.unwrap();
        assert_eq!(retry.existing.as_deref(), Some(LANDED),
            "the retry must push over the message its lost attempt left, or Gmail ends with two");
        assert!(retry.stale.is_empty());
        assert_eq!(retry.created_date.as_deref(), Some(CREATED),
            "the replacement keeps the note's first creation time, not the retry's");

        // The creation time is kept on the row, so the edits after this push
        // carry it too. The id is NOT: until the push lands, the row is still
        // a create, so a push that fails here looks again next tick and finds
        // every copy — and a pull meanwhile adopts the copy (reconcile.rs).
        let row = db.get(UUID, "gmail:a@b.c").unwrap().unwrap();
        assert_eq!(row.x_mail_created_date.as_deref(), Some(CREATED));
        assert!(row.id.is_empty());
        assert!(db.create_attempted(UUID, "gmail:a@b.c").unwrap());
    }

    /// The marker is what keeps this cheap: a create that has never been
    /// attempted cannot have left anything, so it must not read Gmail at all.
    #[tokio::test]
    async fn a_first_create_reads_nothing_from_gmail() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        let gmail = FakeLabel::new(&[(LANDED, UUID)]);
        let target = prepare_gmail_create(&db, &n, &gmail).await.unwrap();
        assert_eq!(target.existing, None);
        assert_eq!(gmail.reads(), 0, "every capture would otherwise pay a label listing");
    }

    /// An attempt that failed before reaching Gmail left nothing: the retry
    /// looks, finds no copy, and inserts.
    #[tokio::test]
    async fn a_retry_that_finds_no_copy_inserts() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        prepare_gmail_create(&db, &n, &FakeLabel::new(&[])).await.unwrap();

        let gmail = FakeLabel::new(&[("other-capture", "12C9F0A9-4048-4764-978D-9BC5B10F1A2B")]);
        let retry = prepare_gmail_create(&db, &n, &gmail).await.unwrap();
        assert_eq!(retry.existing, None);
        assert!(gmail.reads() > 0, "a retry must look before it inserts");
    }

    /// Two lost attempts that both landed: replace one, trash the other.
    #[tokio::test]
    async fn every_extra_copy_is_returned_for_trashing() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        prepare_gmail_create(&db, &n, &FakeLabel::new(&[])).await.unwrap();

        let gmail = FakeLabel::new(&[(LANDED, UUID), ("1a134705ec89270a", UUID)]);
        let retry = prepare_gmail_create(&db, &n, &gmail).await.unwrap();
        let mut all: Vec<String> = retry.existing.into_iter().chain(retry.stale).collect();
        all.sort();
        assert_eq!(all, vec!["1a134095a6f1793c".to_string(), "1a134705ec89270a".to_string()]);
    }

    /// Not being able to look is not "nothing there": inserting blindly is
    /// exactly the duplicate. The push fails this tick and retries.
    #[tokio::test]
    async fn a_retry_that_cannot_read_gmail_does_not_insert() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        prepare_gmail_create(&db, &n, &FakeLabel::new(&[])).await.unwrap();

        let mut gmail = FakeLabel::new(&[(LANDED, UUID)]);
        gmail.fail = true;
        assert!(prepare_gmail_create(&db, &n, &gmail).await.is_err());
    }

    /// The label is gone from Gmail (or was never created): nothing can be
    /// in it, and `save_note` creates it on the insert.
    #[tokio::test]
    async fn a_retry_into_a_label_gmail_lacks_inserts() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        prepare_gmail_create(&db, &n, &FakeLabel::new(&[])).await.unwrap();

        let mut gmail = FakeLabel::new(&[(LANDED, UUID)]);
        gmail.label = "Notes/Elsewhere";
        assert_eq!(prepare_gmail_create(&db, &n, &gmail).await.unwrap().existing, None);
    }

    /// An update is not a create: the cached id is the message to replace,
    /// and nothing is read.
    #[tokio::test]
    async fn an_update_keeps_its_cached_id_and_reads_nothing() {
        let db = crate::test_support::temp_db();
        let mut n = captured(&db);
        n.id = "1a1351efb3c26682".into();
        let gmail = FakeLabel::new(&[(LANDED, UUID)]);
        let target = prepare_gmail_create(&db, &n, &gmail).await.unwrap();
        assert_eq!(target.existing.as_deref(), Some("1a1351efb3c26682"));
        assert_eq!(gmail.reads(), 0);
    }

    /// Once Jodd knows the message's id the note is no longer a create, so
    /// the marker must not outlive it.
    #[test]
    fn recording_the_remote_id_forgets_the_create_attempt() {
        let db = crate::test_support::temp_db();
        let n = captured(&db);
        db.mark_create_attempted(&n.uuid, &n.account_id).unwrap();
        assert!(db.create_attempted(&n.uuid, &n.account_id).unwrap());
        db.set_remote_id(&n.uuid, &n.account_id, LANDED).unwrap();
        assert!(!db.create_attempted(&n.uuid, &n.account_id).unwrap());
    }
}
