//! Tauri commands for Phase 5a Local Embeddings configuration & indexing.

use std::time::Duration;
use tauri::State;

use crate::embeddings::store::{count_embeddings, index_batch_once};
use crate::embeddings::{
    load_embedding_config, save_embedding_config, EmbeddingConfig, EmbeddingStatus,
    HttpEmbeddingProvider,
};
use crate::{hidden_account_ids, AppState};

const INDEX_BATCH_TIMEOUT: Duration = Duration::from_secs(15);
const INDEX_BATCH_SIZE: usize = 24;
const MAX_BATCHES_PER_CLICK: usize = 20;

#[tauri::command]
pub async fn get_embedding_status(state: State<'_, AppState>) -> Result<EmbeddingStatus, String> {
    let cfg = load_embedding_config();
    let hidden = hidden_account_ids(&state);
    let model = cfg.model.clone();
    let (indexed_notes, total_notes) = crate::db_blocking(&state, move |db| {
        count_embeddings(db, &model, &hidden).map_err(|e| e.to_string())
    })
    .await?;
    Ok(EmbeddingStatus {
        enabled: cfg.enabled,
        endpoint: cfg.endpoint,
        model: cfg.model,
        indexed_notes,
        total_notes,
    })
}

#[tauri::command]
pub async fn save_embedding_settings(
    config: EmbeddingConfig,
    state: State<'_, AppState>,
) -> Result<EmbeddingStatus, String> {
    save_embedding_config(&config)?;
    get_embedding_status(state).await
}

#[tauri::command]
pub async fn index_note_embeddings_now(
    state: State<'_, AppState>,
) -> Result<EmbeddingStatus, String> {
    let cfg = load_embedding_config();
    if !cfg.enabled {
        return Err("Enable Local Embeddings first.".to_string());
    }
    let provider = HttpEmbeddingProvider::from_config(&cfg, INDEX_BATCH_TIMEOUT)?;
    // Quick health/model probe before scanning notes so offline errors surface clearly.
    let _ = provider.embed_one("jodd embedding probe").await?;

    let hidden = hidden_account_ids(&state);
    let db = std::sync::Arc::clone(&state.db);
    for _ in 0..MAX_BATCHES_PER_CLICK {
        let written =
            index_batch_once(&db, &provider, &cfg.model, &hidden, INDEX_BATCH_SIZE).await?;
        if written == 0 {
            break;
        }
    }
    get_embedding_status(state).await
}
