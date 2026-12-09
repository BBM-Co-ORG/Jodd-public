//! Hybrid retrieval helpers (FTS5 + local embeddings via RRF) and local
//! Related Notes (Phase 5a).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::store::{
    get_note_embedding, rrf_fuse, semantic_search_notes, RRF_K,
};
use super::{load_embedding_config, HttpEmbeddingProvider};
use crate::db::search::{make_palette_snippet, PaletteNoteHit};
use crate::db::{CachedNote, Db};

const QUERY_EMBED_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Embed `query` when local embeddings are enabled. Returns `None` (silent
/// fallback to pure FTS5) when disabled, empty, or the local server is down.
pub async fn try_embed_query(query: &str) -> Option<(String, Vec<f32>)> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let cfg = load_embedding_config();
    if !cfg.enabled || cfg.model.trim().is_empty() {
        return None;
    }
    let provider = HttpEmbeddingProvider::from_config(&cfg, QUERY_EMBED_TIMEOUT).ok()?;
    let vec = provider.embed_one(q).await.ok()?;
    if vec.is_empty() {
        return None;
    }
    Some((cfg.model, vec))
}

/// Hybrid note search: fuses FTS5 results with semantic neighbors via RRF.
pub fn hybrid_search_notes(
    db: &Db,
    query: &str,
    account_id: Option<&str>,
    label: Option<&str>,
    exclude_accounts: &[String],
    query_vec: Option<(&str, &[f32])>,
) -> rusqlite::Result<Vec<CachedNote>> {
    let fts_rows = db.search_notes(account_id, label, query, exclude_accounts)?;
    let Some((model, qv)) = query_vec else {
        return Ok(fts_rows);
    };
    let sem_rows =
        semantic_search_notes(db, model, qv, account_id, label, exclude_accounts, 40)?;
    if sem_rows.is_empty() {
        return Ok(fts_rows);
    }

    let mut by_key: HashMap<(String, String), CachedNote> = HashMap::new();
    let fts_keys: Vec<(String, String)> = fts_rows
        .into_iter()
        .map(|n| {
            let k = (n.account_id.clone(), n.uuid.clone());
            by_key.entry(k.clone()).or_insert(n);
            k
        })
        .collect();
    let sem_keys: Vec<(String, String)> = sem_rows
        .into_iter()
        .map(|(n, _)| {
            let k = (n.account_id.clone(), n.uuid.clone());
            by_key.entry(k.clone()).or_insert(n);
            k
        })
        .collect();

    let fused = rrf_fuse(&[&fts_keys, &sem_keys], RRF_K);
    Ok(fused
        .into_iter()
        .filter_map(|(k, _)| by_key.remove(&k))
        .collect())
}

/// Hybrid Command Palette search: fuses `Db::search_palette` with semantic hits.
pub fn hybrid_search_palette(
    db: &Db,
    query: &str,
    limit: usize,
    exclude_accounts: &[String],
    query_vec: Option<(&str, &[f32])>,
) -> rusqlite::Result<Vec<PaletteNoteHit>> {
    let fts_hits = db.search_palette(query, limit, exclude_accounts)?;
    let Some((model, qv)) = query_vec else {
        return Ok(fts_hits);
    };
    let sem_rows = semantic_search_notes(db, model, qv, None, None, exclude_accounts, limit)?;
    if sem_rows.is_empty() {
        return Ok(fts_hits);
    }

    let mut by_key: HashMap<(String, String), PaletteNoteHit> = HashMap::new();
    let fts_keys: Vec<(String, String)> = fts_hits
        .into_iter()
        .map(|h| {
            let k = (h.account_id.clone(), h.uuid.clone());
            by_key.entry(k.clone()).or_insert(h);
            k
        })
        .collect();
    let sem_keys: Vec<(String, String)> = sem_rows
        .into_iter()
        .map(|(n, _)| {
            let k = (n.account_id.clone(), n.uuid.clone());
            by_key.entry(k.clone()).or_insert_with(|| PaletteNoteHit {
                account_id: n.account_id.clone(),
                uuid: n.uuid.clone(),
                title: n.title.clone(),
                label: n.label.clone(),
                snippet: make_palette_snippet(&n.body_html),
                modified_ms: n.last_remote_modified_at.unwrap_or(n.last_local_modified_at),
                pinned: n.pinned,
            });
            k
        })
        .collect();

    let fused = rrf_fuse(&[&fts_keys, &sem_keys], RRF_K);
    Ok(fused
        .into_iter()
        .take(limit)
        .filter_map(|(k, _)| by_key.remove(&k))
        .collect())
}

/// Local-only Related Notes for `(account_id, uuid)` (zero LLM calls).
/// Excludes self and already-linked `outgoing_links` / `backlinks`.
pub fn related_notes_local(
    db: &Db,
    account_id: &str,
    uuid: &str,
    exclude_accounts: &[String],
    limit: usize,
) -> rusqlite::Result<Vec<CachedNote>> {
    if limit == 0 || exclude_accounts.iter().any(|a| a == account_id) {
        return Ok(Vec::new());
    }
    let Some(seed) = db.get(uuid, account_id)? else {
        return Ok(Vec::new());
    };
    let mut skip: HashSet<(String, String)> = HashSet::new();
    skip.insert((account_id.to_string(), uuid.to_string()));
    for n in db.outgoing_links(account_id, uuid)? {
        skip.insert((n.account_id, n.uuid));
    }
    for n in db.backlinks(account_id, uuid)? {
        skip.insert((n.account_id, n.uuid));
    }

    let mut out: Vec<CachedNote> = Vec::new();
    let cfg = load_embedding_config();
    if cfg.enabled && !cfg.model.trim().is_empty() {
        if let Some(seed_vec) = get_note_embedding(db, account_id, uuid, &cfg.model)? {
            let neighbors = semantic_search_notes(
                db,
                &cfg.model,
                &seed_vec,
                None,
                None,
                exclude_accounts,
                limit + skip.len() + 4,
            )?;
            for (n, _) in neighbors {
                let k = (n.account_id.clone(), n.uuid.clone());
                if skip.insert(k) {
                    out.push(n);
                    if out.len() >= limit {
                        return Ok(out);
                    }
                }
            }
        }
    }

    // Supplement / fallback: shared tags + title terms via FTS5.
    let mut candidates: Vec<CachedNote> = Vec::new();
    let tags = crate::db::tags_for_account(account_id, &seed.body_html);
    if !tags.is_empty() {
        if let Ok(list) = db.notes_sharing_tags(account_id, &tags, uuid) {
            candidates.extend(list);
        }
    }
    for term in crate::ask::terms::extract_query_terms(&seed.title, 4) {
        if let Ok(hits) = db.search_notes(Some(account_id), None, &term, exclude_accounts) {
            candidates.extend(hits);
        }
    }
    for n in candidates {
        if n.sync_state == crate::db::SyncState::DeletedPending
            || n.label == "Notes/__Views__"
            || n.label.starts_with("Notes/__Views__/")
            || n.label == crate::templates::TEMPLATES_FOLDER
            || n.label.starts_with("Notes/__Templates__/")
        {
            continue;
        }
        let k = (n.account_id.clone(), n.uuid.clone());
        if skip.insert(k) {
            out.push(n);
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}
