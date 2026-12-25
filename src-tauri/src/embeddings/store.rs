//! Pure-Rust SQLite `BLOB` vector store, cosine similarity, RRF fusion,
//! and incremental background indexer (Phase 5a).

use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::{content_hash, prepare_note_text, HttpEmbeddingProvider};
use crate::db::{now_ms, row_to_note, CachedNote, Db};

pub const MIN_COSINE_SIMILARITY: f32 = 0.25;
pub const RRF_K: f64 = 60.0;

pub fn encode_f32(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &v in vec {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn decode_f32(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(out)
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 {
        0.0
    } else {
        (dot / denom) as f32
    }
}

/// Reciprocal Rank Fusion (`score = sum 1 / (k + rank_1based)`).
/// Preserves deterministic order by descending score then earliest appearance.
pub fn rrf_fuse<K: Eq + Hash + Clone>(lists: &[&[K]], k: f64) -> Vec<(K, f64)> {
    let mut scores: HashMap<K, (f64, usize)> = HashMap::new();
    let mut order = 0usize;
    for list in lists {
        for (idx, item) in list.iter().enumerate() {
            let add = 1.0 / (k + (idx as f64) + 1.0);
            scores
                .entry(item.clone())
                .and_modify(|(s, _)| *s += add)
                .or_insert_with(|| {
                    let o = order;
                    order += 1;
                    (add, o)
                });
        }
    }
    let mut ranked: Vec<(K, f64, usize)> = scores
        .into_iter()
        .map(|(key, (score, first))| (key, score, first))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.2.cmp(&b.2))
    });
    ranked.into_iter().map(|(key, score, _)| (key, score)).collect()
}

pub fn upsert_embedding(
    db: &Db,
    account_id: &str,
    uuid: &str,
    model: &str,
    hash: &str,
    vec: &[f32],
) -> rusqlite::Result<()> {
    let blob = encode_f32(vec);
    let dims = vec.len() as i64;
    db.with_conn(|conn| -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO note_embeddings (account_id, uuid, model, content_hash, dims, vector, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(account_id, uuid, model) DO UPDATE SET
               content_hash = excluded.content_hash,
               dims         = excluded.dims,
               vector       = excluded.vector,
               updated_at   = excluded.updated_at",
            params![account_id, uuid, model, hash, dims, blob, now_ms()],
        )?;
        Ok(())
    })
}

pub fn count_embeddings(
    db: &Db,
    model: &str,
    exclude_accounts: &[String],
) -> rusqlite::Result<(usize, usize)> {
    let excluded: HashSet<&str> = exclude_accounts.iter().map(String::as_str).collect();
    db.with_conn(|conn| -> rusqlite::Result<(usize, usize)> {
        let mut total_stmt = conn.prepare(
            "SELECT account_id, uuid FROM notes
             WHERE sync_state != 'deleted_pending'
               AND NOT (label = 'Notes/__Views__' OR label LIKE 'Notes/__Views__/%')
               AND NOT (label = 'Notes/__Templates__' OR label LIKE 'Notes/__Templates__/%')",
        )?;
        let visible: HashSet<(String, String)> = total_stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|(a, _)| !excluded.contains(a.as_str()))
            .collect();

        let mut emb_stmt = conn.prepare(
            "SELECT account_id, uuid FROM note_embeddings WHERE model = ?1",
        )?;
        let indexed = emb_stmt
            .query_map(params![model], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|k| visible.contains(k))
            .count();

        Ok((indexed, visible.len()))
    })
}

/// Load up to `limit` visible notes whose `note_embeddings` row for `model`
/// is absent or stale (`content_hash` differs).
pub fn notes_needing_embedding(
    db: &Db,
    model: &str,
    exclude_accounts: &[String],
    limit: usize,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    let excluded: HashSet<&str> = exclude_accounts.iter().map(String::as_str).collect();
    db.with_conn(|conn| -> rusqlite::Result<Vec<(String, String, String, String)>> {
        let mut stmt = conn.prepare(
            "SELECT n.account_id, n.uuid, n.title, n.body_html, e.content_hash
             FROM notes n
             LEFT JOIN note_embeddings e
               ON e.account_id = n.account_id AND e.uuid = n.uuid AND e.model = ?1
             WHERE n.sync_state != 'deleted_pending'
               AND NOT (n.label = 'Notes/__Views__' OR n.label LIKE 'Notes/__Views__/%')
               AND NOT (n.label = 'Notes/__Templates__' OR n.label LIKE 'Notes/__Templates__/%')
             ORDER BY COALESCE(n.last_remote_modified_at, n.last_local_modified_at) DESC",
        )?;
        let rows = stmt
            .query_map(params![model], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut out = Vec::new();
        for (acct, uuid, title, body, existing_hash) in rows {
            if excluded.contains(acct.as_str()) {
                continue;
            }
            let text = prepare_note_text(&title, &body);
            if text.trim().is_empty() {
                continue;
            }
            let hash = content_hash(&text);
            if existing_hash.as_deref() == Some(hash.as_str()) {
                continue;
            }
            out.push((acct, uuid, hash, text));
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    })
}

/// Index up to `batch_size` notes via `provider` without holding the DB lock
/// during network/HTTP I/O.
pub async fn index_batch_once(
    db: &Db,
    provider: &HttpEmbeddingProvider,
    model: &str,
    exclude_accounts: &[String],
    batch_size: usize,
) -> Result<usize, String> {
    let todo = notes_needing_embedding(db, model, exclude_accounts, batch_size)
        .map_err(|e| e.to_string())?;
    if todo.is_empty() {
        return Ok(0);
    }
    let inputs: Vec<String> = todo.iter().map(|(_, _, _, t)| t.clone()).collect();
    let vecs = provider.embed_batch(&inputs).await?;
    let mut written = 0usize;
    db.with_conn(|conn| -> rusqlite::Result<()> {
        let tx = conn.unchecked_transaction()?;
        let ts = now_ms();
        for ((acct, uuid, hash, _), vec) in todo.iter().zip(vecs.iter()) {
            if vec.is_empty() {
                continue;
            }
            tx.execute(
                "INSERT INTO note_embeddings (account_id, uuid, model, content_hash, dims, vector, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(account_id, uuid, model) DO UPDATE SET
                   content_hash = excluded.content_hash,
                   dims         = excluded.dims,
                   vector       = excluded.vector,
                   updated_at   = excluded.updated_at",
                params![acct, uuid, model, hash, vec.len() as i64, encode_f32(vec), ts],
            )?;
            written += 1;
        }
        tx.commit()?;
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(written)
}

/// Top-K semantic search over stored embeddings for `model`, returning
/// `(CachedNote, cosine_score)` sorted descending.
pub fn semantic_search_notes(
    db: &Db,
    model: &str,
    query_vec: &[f32],
    account_id: Option<&str>,
    label: Option<&str>,
    exclude_accounts: &[String],
    limit: usize,
) -> rusqlite::Result<Vec<(CachedNote, f32)>> {
    if query_vec.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let excluded: HashSet<&str> = exclude_accounts.iter().map(String::as_str).collect();
    let scored_keys: Vec<(String, String, f32)> = db.with_conn(|conn| -> rusqlite::Result<_> {
        let mut stmt = conn.prepare(
            "SELECT e.account_id, e.uuid, e.vector, n.label
             FROM note_embeddings e
             JOIN notes n ON n.account_id = e.account_id AND n.uuid = e.uuid
             WHERE e.model = ?1
               AND n.sync_state != 'deleted_pending'
               AND NOT (n.label = 'Notes/__Views__' OR n.label LIKE 'Notes/__Views__/%')
               AND NOT (n.label = 'Notes/__Templates__' OR n.label LIKE 'Notes/__Templates__/%')",
        )?;
        let rows = stmt
            .query_map(params![model], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut hits = Vec::new();
        for (acct, uuid, blob, note_label) in rows {
            if excluded.contains(acct.as_str()) {
                continue;
            }
            if let Some(req_acct) = account_id {
                if acct != req_acct {
                    continue;
                }
            }
            if let Some(req_label) = label {
                if note_label != req_label {
                    continue;
                }
            }
            if let Some(vec) = decode_f32(&blob) {
                let sim = cosine_similarity(query_vec, &vec);
                if sim >= MIN_COSINE_SIMILARITY {
                    hits.push((acct, uuid, sim));
                }
            }
        }
        hits.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
        hits.truncate(limit);
        Ok(hits)
    })?;

    let mut out = Vec::with_capacity(scored_keys.len());
    db.with_conn(|conn| -> rusqlite::Result<()> {
        let sql = format!(
            "SELECT {} FROM notes n WHERE n.account_id = ?1 AND n.uuid = ?2",
            Db::NOTE_COLS
        );
        let mut stmt = conn.prepare(&sql)?;
        for (acct, uuid, sim) in scored_keys {
            if let Some(note) = stmt
                .query_row(params![acct, uuid], row_to_note)
                .optional()?
            {
                out.push((note, sim));
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// Stored embedding vector for `(account_id, uuid, model)` (if indexed).
pub fn get_note_embedding(
    db: &Db,
    account_id: &str,
    uuid: &str,
    model: &str,
) -> rusqlite::Result<Option<Vec<f32>>> {
    db.with_conn(|conn| -> rusqlite::Result<Option<Vec<f32>>> {
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT vector FROM note_embeddings
                 WHERE account_id = ?1 AND uuid = ?2 AND model = ?3",
                params![account_id, uuid, model],
                |r| r.get(0),
            )
            .optional()?;
        Ok(blob.as_deref().and_then(decode_f32))
    })
}
