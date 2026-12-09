//! Phase 5a — Local Hybrid Search (FTS5 + Local Embeddings).
//!
//! Pure-Rust SQLite `BLOB` vector store + OpenAI-compatible `/v1/embeddings`
//! HTTP client (Ollama, `llama-server`, LM Studio, or SSH-tunneled
//! `jodd-ai-host`). Zero C/native deps so SQLCipher, Android NDK, and `jodd-mcp`
//! stay clean. Disabled by default (`enabled: false`); all callers fall back
//! seamlessly to FTS5 when disabled or unreachable.

pub mod search;
pub mod store;
#[cfg(test)]
mod bench;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

pub const DEFAULT_EMBEDDING_ENDPOINT: &str = "http://127.0.0.1:11434/v1/embeddings";
pub const DEFAULT_EMBEDDING_MODEL: &str = "bge-m3";
const MAX_EMBED_CHARS: usize = 6_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddingConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: DEFAULT_EMBEDDING_ENDPOINT.to_string(),
            model: DEFAULT_EMBEDDING_MODEL.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EmbeddingStatus {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
    pub indexed_notes: usize,
    pub total_notes: usize,
}

fn config_path() -> Result<PathBuf, String> {
    let base = crate::paths::config_base().ok_or("no config dir on this OS")?;
    let dir = base.join("jodd");
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir: {e}"))?;
    Ok(dir.join("app_embeddings.json"))
}

pub fn load_embedding_config() -> EmbeddingConfig {
    config_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_embedding_config(cfg: &EmbeddingConfig) -> Result<(), String> {
    let endpoint = cfg.endpoint.trim();
    if cfg.enabled && !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        return Err("Embedding endpoint must start with http:// or https://".to_string());
    }
    if cfg.enabled && cfg.model.trim().is_empty() {
        return Err("Enter an embedding model name.".to_string());
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(config_path()?, json).map_err(|e| format!("Could not save embedding config: {e}"))
}

/// Prepare note text for embedding: strip HTML, drop oversized verbatim Source
/// dumps, prepend title, and cap cleanly at a UTF-8 char boundary.
pub fn prepare_note_text(title: &str, body_html: &str) -> String {
    let plain = crate::db::strip_html_to_text(body_html);
    let body = match plain.find("\nSource\n") {
        Some(idx) if idx > 80 => &plain[..idx],
        _ => plain.as_str(),
    };
    let mut combined = String::new();
    let t = title.trim();
    if !t.is_empty() {
        combined.push_str(t);
        if !body.trim().is_empty() {
            combined.push_str("\n\n");
        }
    }
    combined.push_str(body.trim());
    if combined.chars().count() > MAX_EMBED_CHARS {
        combined = combined.chars().take(MAX_EMBED_CHARS).collect();
    }
    combined
}

pub fn content_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Serialize)]
struct EmbedRequest<'a> {
    model: &'a str,
    input: &'a [String],
}

#[derive(Deserialize)]
struct EmbedResponse {
    data: Vec<EmbedDatum>,
}

#[derive(Deserialize)]
struct EmbedDatum {
    index: Option<usize>,
    embedding: Vec<f32>,
}

pub struct HttpEmbeddingProvider {
    client: reqwest::Client,
    endpoint: String,
    model: String,
}

impl HttpEmbeddingProvider {
    pub fn new(endpoint: impl Into<String>, model: impl Into<String>, timeout: Duration) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(1_000))
            .timeout(timeout)
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        Ok(Self {
            client,
            endpoint: endpoint.into().trim().to_string(),
            model: model.into().trim().to_string(),
        })
    }

    pub fn from_config(cfg: &EmbeddingConfig, timeout: Duration) -> Result<Self, String> {
        Self::new(&cfg.endpoint, &cfg.model, timeout)
    }

    pub async fn embed_one(&self, text: &str) -> Result<Vec<f32>, String> {
        let mut out = self.embed_batch(&[text.to_string()]).await?;
        out.pop().ok_or_else(|| "empty embedding response".to_string())
    }

    pub async fn embed_batch(&self, inputs: &[String]) -> Result<Vec<Vec<f32>>, String> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let body = EmbedRequest {
            model: &self.model,
            input: inputs,
        };
        let resp = self
            .client
            .post(&self.endpoint)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("embedding request failed: {e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            return Err(format!("embedding server returned {status}: {err_text}"));
        }
        let mut parsed: EmbedResponse = resp
            .json()
            .await
            .map_err(|e| format!("invalid embedding JSON: {e}"))?;
        parsed.data.sort_by_key(|d| d.index.unwrap_or(0));
        if parsed.data.len() != inputs.len() {
            return Err(format!(
                "embedding count mismatch: expected {}, got {}",
                inputs.len(),
                parsed.data.len()
            ));
        }
        Ok(parsed.data.into_iter().map(|d| d.embedding).collect())
    }
}
