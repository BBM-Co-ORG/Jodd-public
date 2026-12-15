//! Gmail Transport + MetadataSidecar impls — thin wrappers over the existing
//! crate::gmail free functions, plus HTTP-status classification into
//! TransportError.

use crate::backend::TransportError;
use std::time::Duration;

/// Map an HTTP status (+ optional Retry-After secs) to a TransportError.
///
/// This is the *canonical* classifier the design intends — it reads the real
/// status code and Retry-After header. It is reserved for a transport that
/// talks raw HTTP itself (JMAP, or a future Gmail rewrite that stops returning
/// `String`). Today's wrappers delegate to the existing `crate::backend::gmail::wire::*`
/// functions, which return `String`, so they use `classify_str` instead. Kept
/// (not deleted) so the next backend author has the correct contract in place;
/// `#[allow(dead_code)]` because it has no caller until that backend lands.
#[allow(dead_code)]
pub(crate) fn classify_status(status: u16, retry_after: Option<u64>, body: &str) -> TransportError {
    match status {
        429 => TransportError::RateLimited { retry_after: retry_after.map(Duration::from_secs) },
        403 if says_rate_limited(body) => TransportError::RateLimited { retry_after: retry_after.map(Duration::from_secs) },
        401 | 403 => TransportError::Auth,
        404 => TransportError::NotFound,
        409 => TransportError::Conflict { remote_etag: None },
        500..=599 => TransportError::Transient { source: anyhow::anyhow!("HTTP {}: {}", status, body) },
        _ => TransportError::Permanent { source: anyhow::anyhow!("HTTP {}: {}", status, body) },
    }
}

/// Classify an error string produced by the existing crate::gmail functions,
/// which embed " HTTP {status}" / " {status}" markers. Bridge classifier used by
/// the current wrappers; see `classify_status` for the canonical status-based
/// form a raw-HTTP transport should use.
///
/// **A request that never got an answer is `Transient`, and is checked first.**
/// Every `wire.rs` send site does `.send().await.map_err(|e| e.to_string())`,
/// and reqwest's `Display` for a connect / DNS / TLS / timeout failure is
/// `"error sending request for url (…)"` — no status, and no source chain (so
/// "operation timed out" never reaches this string). Falling through to
/// `Permanent` made `push_one_dirty` block the note (gotcha #14) and
/// `push_folder` drop a new folder's row on a network blip (observed on
/// Android 2026-09-16). Checked before the status markers because such an
/// error can never carry a status, only a URL.
///
/// `"error decoding response body"` deliberately stays `Permanent`: reqwest
/// uses it both for a truncated read and for a JSON shape mismatch, and on
/// `save_note` it follows a 200 insert, where a retry would duplicate the note.
pub(crate) fn classify_str(err: &str) -> TransportError {
    let has = |code: &str| err.contains(code);
    if has(crate::backend::gmail::wire::LABEL_CREATE_REFUSED)
        || has(crate::backend::gmail::wire::LABEL_RENAME_REFUSED)
    {
        // Names its 409, but is no conflict a retry or a refetch resolves.
        TransportError::Permanent { source: anyhow::anyhow!("{}", err) }
    } else if has("error sending request") {
        TransportError::Transient { source: anyhow::anyhow!("{}", err) }
    } else if says_rate_limited(err) {
        // Before the 403 arm: Gmail's "slow down" is usually a 403 (gotcha #42).
        TransportError::RateLimited { retry_after: None }
    } else if has(" 401") || has("UNAUTHENTICATED") || has("Invalid Credentials") || has(" 403") {
        TransportError::Auth
    } else if has(" 429") {
        TransportError::RateLimited { retry_after: None }
    } else if has(" 404") {
        TransportError::NotFound
    } else if has(" 409") {
        TransportError::Conflict { remote_etag: None }
    } else if has(" 500") || has(" 502") || has(" 503") || has(" 504") {
        TransportError::Transient { source: anyhow::anyhow!("{}", err) }
    } else {
        TransportError::Permanent { source: anyhow::anyhow!("{}", err) }
    }
}

/// Gmail answers "too many requests" with a **403** as often as a 429, so the
/// status alone cannot tell a rate limit from a refusal (gotcha #42). The
/// error body's `reason` can: `rateLimitExceeded`, `userRateLimitExceeded`,
/// `dailyLimitExceeded`, `quotaExceeded`, or the `RATE_LIMIT_EXCEEDED` in its
/// ErrorInfo. Every `wire.rs` error string carries the body, so this reads it.
fn says_rate_limited(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    ["ratelimitexceeded", "rate_limit_exceeded", "dailylimitexceeded", "quotaexceeded"]
        .iter()
        .any(|reason| t.contains(reason))
}

#[cfg(test)]
mod classify_tests {
    use super::*;
    #[test]
    fn classify_str_maps_known_codes() {
        assert!(matches!(classify_str("Save failed 401: x"), TransportError::Auth));
        assert!(matches!(classify_str("HTTP 404 (id=z)"), TransportError::NotFound));
        assert!(matches!(classify_str("foo 503 bar"), TransportError::Transient { .. }));
        assert!(matches!(classify_str("weird 418"), TransportError::Permanent { .. }));
        // Observed verbatim on Android 2026-09-16 (`list_all_message_ids`);
        // later sweeps of the same label succeeded.
        assert!(matches!(
            classify_str("error sending request for url (https://gmail.googleapis.com/gmail/v1/users/me/messages?labelIds=Label_85&maxResults=500)"),
            TransportError::Transient { .. }
        ));
        // A genuine refusal must stay Permanent — it is what gotcha #14's
        // push block exists for.
        assert!(matches!(
            classify_str("Save failed 400 Bad Request: {\"error\":{\"code\":400}}"),
            TransportError::Permanent { .. }
        ));
    }

    /// Gmail says "slow down" with a 403, not only a 429. Measured on Android
    /// 2026-10-22 during a fresh sign-in's first sync: ~290 of these in four
    /// minutes, every one shown to the user as a red "auth" bar while the
    /// sign-in was fine. The error is the wire string exactly as the push
    /// logged it (`list_all_message_ids` → `copies_in_label`), project number zeroed.
    const QUOTA_403: &str = "messages.list HTTP 403 Forbidden (label=Label_68, page=1): {\n  \"error\": {\n    \"code\": 403,\n    \"message\": \"Quota exceeded for quota metric 'Total Query Cost' and limit 'Units per minute per user' of service 'gmail.googleapis.com' for consumer 'project_number:000000000000'.\",\n    \"errors\": [\n      {\n        \"message\": \"Quota exceeded for quota metric 'Total Query Cost' and limit 'Units per minute per user' of service 'gmail.googleapis.com' for consumer 'project_number:000000000000'.\",\n        \"domain\": \"usageLimits\",\n        \"reason\": \"rateLimitExceeded\"\n      }\n    ],\n    \"status\": \"PERMISSION_DENIED\"\n  }\n}";

    #[test]
    fn a_403_that_says_rate_limit_is_rate_limited_not_auth() {
        assert!(matches!(classify_str(QUOTA_403), TransportError::RateLimited { .. }), "got {:?}", classify_str(QUOTA_403));
        let per_user = "Save failed 403 Forbidden: {\"error\":{\"code\":403,\"errors\":[{\"domain\":\"usageLimits\",\"reason\":\"userRateLimitExceeded\"}]}}";
        assert!(matches!(classify_str(per_user), TransportError::RateLimited { .. }));
        let daily = "fetch_metadata_header x HTTP 403 Forbidden {\"error\":{\"code\":403,\"errors\":[{\"reason\":\"dailyLimitExceeded\"}]}}";
        assert!(matches!(classify_str(daily), TransportError::RateLimited { .. }));
        let body = &QUOTA_403[QUOTA_403.find('{').unwrap()..];
        assert!(matches!(classify_status(403, None, body), TransportError::RateLimited { .. }));
    }

    /// The other 403s are still what they were: a refusal no retry fixes.
    #[test]
    fn a_403_without_a_rate_limit_reason_is_still_auth() {
        let scopes = "Save failed 403 Forbidden: {\"error\":{\"code\":403,\"message\":\"Request had insufficient authentication scopes.\",\"errors\":[{\"domain\":\"global\",\"reason\":\"insufficientPermissions\"}],\"status\":\"PERMISSION_DENIED\"}}";
        assert!(matches!(classify_str(scopes), TransportError::Auth));
        assert!(matches!(classify_status(403, None, "{\"error\":{\"code\":403}}"), TransportError::Auth));
    }

    /// Not a hand-written string: a real reqwest failure, stringified exactly
    /// the way every `wire.rs` send site does (`.map_err(|e| e.to_string())`).
    /// Pins the classifier to reqwest's actual `Display`, so a reqwest upgrade
    /// that rewords it fails here rather than silently blocking pushes again.
    #[tokio::test]
    async fn a_real_connection_failure_is_transient_not_permanent() {
        let dead = crate::test_support::refused_port();
        let err = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{}/gmail/v1/users/me/messages", dead.port))
            .send()
            .await
            .expect_err("a closed port must fail")
            .to_string();
        assert!(
            matches!(classify_str(&err), TransportError::Transient { .. }),
            "a dropped connection must retry, not block the push; got {:?} for {err:?}",
            classify_str(&err),
        );
    }
}

// ── Transport impl ───────────────────────────────────────────────────────────

use crate::backend::{
    ChangeKind, ChangeSet, NoteStore, RemoteChange, RemoteFolder, SaveOp, SaveOutcome,
    SyncCursor, Transport,
};
use super::GmailVertical;
use async_trait::async_trait;

#[async_trait]
impl Transport for GmailVertical {
    async fn changes_since(&self, _cursor: Option<&SyncCursor>) -> Result<ChangeSet, TransportError> {
        // Gmail full-scans today (no cursor wired). Every Notes message id as an
        // Upsert with an inert cursor. The worker is NOT yet driven by this
        // (Pragmatic scope) — it exists so the surface is real and JMAP can
        // implement a real cursor without changing the trait.
        let idx = crate::backend::gmail::wire::list_account_index(&self.token, &self.user_email, &self.label_map)
            .await.map_err(|e| classify_str(&e))?;
        let changes = idx.into_iter().map(|m| RemoteChange {
            remote_id: m.id, kind: ChangeKind::Upserted, folder_hint: Some(m.label),
        }).collect();
        Ok(ChangeSet { changes, next_cursor: SyncCursor::default(), more: false })
    }

    async fn save(&self, op: SaveOp<'_>) -> Result<SaveOutcome, TransportError> {
        let saved = self.save_note_full(&op, &[]).await?;
        Ok(SaveOutcome { remote_id: saved.id, cursor_hint: None })
    }

    async fn delete(&self, remote_id: &str) -> Result<(), TransportError> {
        crate::backend::gmail::wire::delete_note(&self.token, &self.user_email, remote_id)
            .await.map_err(|e| classify_str(&e))
    }

    async fn list_folders(&self) -> Result<Vec<RemoteFolder>, TransportError> {
        // Intentionally fetches a FRESH label map rather than reusing
        // `self.label_map`: this is a backend-discovery primitive (the generic
        // sync loop wants current backend state), unlike ensure_folder/save
        // which resolve a known path from the construction-time snapshot.
        let map = crate::backend::gmail::wire::get_label_map(&self.token).await.map_err(|e| classify_str(&e))?;
        Ok(map.into_iter()
            .filter(|(_, n)| n == "Notes" || n.starts_with("Notes/"))
            .map(|(id, path)| RemoteFolder { id, path })
            .collect())
    }

    async fn ensure_folder(&self, path: &str) -> Result<RemoteFolder, TransportError> {
        let id = crate::backend::gmail::wire::ensure_label(&self.token, path, &self.label_map)
            .await.map_err(|e| classify_str(&e))?;
        Ok(RemoteFolder { id, path: path.to_string() })
    }

    async fn create_folder(&self, name: &str) -> Result<RemoteFolder, TransportError> {
        let info = crate::backend::gmail::wire::create_label(&self.token, name).await.map_err(|e| classify_str(&e))?;
        Ok(RemoteFolder { id: info.id, path: info.name })
    }

    async fn rename_folder(&self, id: &str, new_name: &str) -> Result<(), TransportError> {
        crate::backend::gmail::wire::rename_label(&self.token, id, new_name).await.map_err(|e| classify_str(&e))
    }

    async fn delete_folder(&self, id: &str) -> Result<(), TransportError> {
        crate::backend::gmail::wire::delete_label(&self.token, id).await.map_err(|e| classify_str(&e))
    }

    async fn move_note(&self, remote_id: &str, add: &[String], remove: &[String]) -> Result<Option<crate::backend::RemoteNoteVersion>, TransportError> {
        crate::backend::gmail::wire::modify_message_labels(&self.token, remote_id, add, remove)
            .await.map_err(|e| classify_str(&e))?;
        // A labels.modify call never re-mints the message id, and `id` IS
        // this backend's version (see `Note::version`'s doc comment) — so
        // nothing about the note's version changed.
        Ok(None)
    }
}

// ── MetadataSidecar impl ─────────────────────────────────────────────────────

use crate::backend::{MetadataSidecar, SidecarKind, SidecarRecord};

#[async_trait]
impl MetadataSidecar for GmailVertical {
    async fn list_sidecars(&self, kind: SidecarKind) -> Result<Option<Vec<SidecarRecord>>, TransportError> {
        let SidecarKind::Pin = kind;
        let meta_id = match self.label_map.iter().find(|(_, n)| n.as_str() == self.meta_label) {
            // Meta-label not yet created on Gmail — signal "store not initialized"
            // so callers skip pruning local state rather than wiping it.
            Some((id, _)) => id.clone(),
            None => return Ok(None),
        };
        let refs = crate::backend::gmail::wire::list_meta_sidecars(&self.token, &meta_id)
            .await.map_err(|e| classify_str(&e))?;
        Ok(Some(refs.into_iter()
            // A folder pin shares the meta label; it is not a note's.
            .filter(|r| !r.note_uuid.starts_with(crate::backend::gmail::wire::FOLDER_PIN_KEY_PREFIX))
            .map(|r| SidecarRecord {
                id: r.id,
                note_uuid: r.note_uuid,
                kind: SidecarKind::Pin,
                body: None,
            }).collect()))
    }

    async fn put_sidecar(&self, note_uuid: &str, kind: SidecarKind, body: Option<&[u8]>, replace: Option<&str>) -> Result<(String, Option<crate::backend::RemoteNoteVersion>), TransportError> {
        let SidecarKind::Pin = kind;
        let meta_id = crate::backend::gmail::wire::ensure_label(&self.token, &self.meta_label, &self.label_map)
            .await.map_err(|e| classify_str(&e))?;
        let payload = body
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_else(|| "{}".to_string());
        let id = crate::backend::gmail::wire::save_meta_sidecar(
            &self.token, note_uuid, &payload, &meta_id, replace, &self.user_email,
        ).await.map_err(|e| classify_str(&e))?;
        // The sidecar is a wholly separate Gmail message — this write never
        // touches the note's own object, so its remote_version is unchanged.
        Ok((id, None))
    }

    async fn remove_sidecar(&self, id: &str) -> Result<Option<crate::backend::RemoteNoteVersion>, TransportError> {
        crate::backend::gmail::wire::trash_meta_sidecar(&self.token, id).await.map_err(|e| classify_str(&e))?;
        Ok(None)
    }
}

// ── FolderPinStore impl ──────────────────────────────────────────────────────

/// A folder pin is a sidecar message in the meta label like a note pin, with
/// Subject `___folder:<label_id>` — keyed by label id, which a rename (Jodd's
/// or Apple's) leaves unchanged (spec 2026-12-10-folder-pins-design).
#[async_trait]
impl crate::backend::FolderPinStore for GmailVertical {
    async fn list_folder_pins(&self) -> Result<Option<Vec<crate::backend::FolderPinRecord>>, TransportError> {
        use crate::backend::gmail::wire::FOLDER_PIN_KEY_PREFIX;
        let meta_id = match self.label_map.iter().find(|(_, n)| n.as_str() == self.meta_label) {
            Some((id, _)) => id.clone(),
            None => return Ok(None),
        };
        let refs = crate::backend::gmail::wire::list_meta_sidecars(&self.token, &meta_id)
            .await.map_err(|e| classify_str(&e))?;
        Ok(Some(refs.into_iter().filter_map(|r| {
            let key = r.note_uuid.strip_prefix(FOLDER_PIN_KEY_PREFIX)?.trim();
            (!key.is_empty()).then(|| crate::backend::FolderPinRecord { id: r.id.clone(), key: key.to_string() })
        }).collect()))
    }

    async fn put_folder_pin(&self, key: &str, replace: Option<&str>) -> Result<String, TransportError> {
        use crate::backend::gmail::wire::FOLDER_PIN_KEY_PREFIX;
        let meta_id = crate::backend::gmail::wire::ensure_label(&self.token, &self.meta_label, &self.label_map)
            .await.map_err(|e| classify_str(&e))?;
        crate::backend::gmail::wire::save_meta_sidecar(
            &self.token,
            &format!("{FOLDER_PIN_KEY_PREFIX}{key}"),
            r#"{"pinned":true}"#,
            &meta_id,
            replace,
            &self.user_email,
        ).await.map_err(|e| classify_str(&e))
    }

    async fn remove_folder_pin(&self, id: &str) -> Result<(), TransportError> {
        crate::backend::gmail::wire::trash_meta_sidecar(&self.token, id).await.map_err(|e| classify_str(&e))
    }
}
