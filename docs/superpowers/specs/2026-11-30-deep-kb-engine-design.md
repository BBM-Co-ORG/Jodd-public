# Phase 5 Design Spec — Deep KB Engine (Hybrid Search, PDF Ingest & Attachments)

> **Date:** 2026-11-30  
> **Branching & Delivery:** Split into **Phase 5a** (`phase5a/hybrid-search`) and **Phase 5b** (`phase5b/pdf-and-attachments`), each passing all 5 CI merge gates + Mac live pass + local `--no-ff` merge to `main`.  
> **User Rulings Locked:**
> - **5-A:** Pure-Rust SQLite `BLOB` vector store + Local OpenAI-compatible `/v1/embeddings` client (zero C/native deps; loopback-first).
> - **5-B:** Explicit `writes.attachments` capability enabled for **Gmail**, **LocalFS**, and **SSH** (via new `_attachments/` wire protocol); **Microsoft** and **iCloud** remain `false` with honest refusal.
> - **5-C:** Ship **5a** first, then **5b**.

---

## 1. Track 5a — Local Hybrid Search (FTS5 + Local Embeddings)

### 1.1 Schema & Derived Storage (Migration v40)
- Add table in `src-tauri/src/db/migrate.rs` (schema v40):
  ```sql
  CREATE TABLE IF NOT EXISTS note_embeddings (
    account_id   TEXT NOT NULL,
    uuid         TEXT NOT NULL,
    model        TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    dims         INTEGER NOT NULL,
    vector       BLOB NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (account_id, uuid, model)
  );
  ```
- **Invariants:**
  - Account-scoped `(account_id, uuid)` identity; updated in `Db::rekey_note_uuid` and deleted in `Db::delete_account`.
  - Purely derived & re-derivable: never touches `body_html` or sync state.
  - Excludes `deleted_pending = 1`, `NOT_A_VIEW_SQL` (`__Views__`), and `NOT_A_TEMPLATE_SQL` (`__Templates__`).
  - `vector` stores little-endian `f32` bytes (`dims * 4` bytes).

### 1.2 Embedding Config & Provider (`src-tauri/src/embeddings/`)
- **`app_embeddings.json`** (via `paths::config_base().join("jodd")`):
  - `enabled: bool` (default `false`, opt-in)
  - `endpoint: String` (default `"http://127.0.0.1:11434/v1/embeddings"`)
  - `model: String` (default `"bge-m3"`)
- **`HttpEmbeddingProvider` (`reqwest`):**
  - Calls `POST {endpoint}` with `{ "model": ..., "input": [...] }` (OpenAI `/v1/embeddings` contract; works with Ollama, `llama-server`, LM Studio, or SSH-tunneled `jodd-ai-host`).
  - **Privacy:** Local-first by default; respects `AiScope::allows` and excludes inactive/hidden accounts before ever indexing or querying.
  - **Text preparation:** Strips HTML (`strip_html_to_text`), prepends `title`, omits verbatim `Source` blocks if oversized, truncates safely to model budget (`<= 6,000` chars), hashes `(title + clean_body)` with SHA-256 (`content_hash`) so unchanged notes are skipped.

### 1.3 Hybrid Ranking (Reciprocal Rank Fusion) & Background Indexer
- **RRF (`k = 60`):**
  $$\text{score}(d) = \sum_{r \in \{\text{FTS5}, \text{Vector}\}} \frac{1}{60 + \text{rank}_r(d)}$$
  - Pure-Rust cosine similarity over `note_embeddings` (`f32` dot / norms), scanning typical vaults (1k–5k notes) in `< 3 ms`.
  - **Graceful degradation:** If embeddings are disabled, no vectors exist for `model`, or the local embedding server is offline/times out (`1500 ms` query budget), every retrieval path falls back seamlessly to pure FTS5 without errors.
- **Background incremental indexer:**
  - Runs asynchronously off `Db`'s `Mutex<Connection>` (reads batch of stale/missing notes in a short lock → calls HTTP `/v1/embeddings` with lock released → writes vectors in short transaction). Never blocks editor typing or sync worker.

### 1.4 Retrieval Surfaces Upgraded
1. **`search_palette` & `search_notes` (`listing_commands.rs` / `db/search.rs`):** Fuses FTS5 tier results with top semantic hits via RRF (both `async fn` + `db_blocking`).
2. **`ask::pool` (`src-tauri/src/ask/pool.rs`):** Adds top semantic candidates alongside FTS + recency; **`AiScope::allows` filters every hit BEFORE the `400`-note candidate cap**.
3. **Related Notes in Right Context Pane (`listing_commands::related_notes` + `ContextPanel.svelte`):** Local-only, zero LLM call. Uses cosine similarity (when indexed) + shared tags/title-term fallback to show top 5 **Related** notes in `ContextPanel.svelte` (excluding already-linked `outgoing` / `backlinks`).
4. **Auto-Link (`src-tauri/src/llm/autolink.rs`):** Supplements `extract_keywords` candidates with top semantic neighbors.
5. **`jodd-mcp` (`jodd-mcp/src/write.rs::do_search_notes`):** Uses hybrid RRF when enabled & indexed, filtered by `load_scope_for_read()` hidden folders before `.take(50)`.
6. **Recall Benchmark (`embeddings/bench.rs`):** Deterministic unit test measuring Top-5 Recall (FTS5-only vs Hybrid RRF) on a bilingual Thai + English paraphrase/synonym corpus.

### 1.5 Settings UI (`Settings › AI` or `Settings › Workspace`)
- Compact **Local Embeddings** section: opt-in toggle, endpoint URL input (`SectionForm`), model name input, `Test & Index now` button, and live status (`N / M notes indexed` or offline hint).

---

## 2. Track 5b — PDF Ingest, Attachment Insert & SSH `_attachments/` Protocol

### 2.1 Capability Model (`src-tauri/src/backend/mod.rs`)
- Add `pub attachments: bool` to `Writes` (`Capabilities::for_backend`):
  - `Gmail`: `true`
  - `LocalFs`: `true`
  - `Ssh`: `true`
  - `Microsoft`: `false` *(Exchange `IPM.StickyNote` has no multipart container)*
  - `iCloud`: `false` *(Apple Notes CKAsset `TextDataAsset` upload deferred)*
- Expose `writes.attachments` in `CapabilitiesDto` (`account_commands.rs` & `src/lib/stores/notes.ts`).
- Replace hardcoded `matches!(kind, Gmail | LocalFs)` in `src-tauri/src/transfer.rs::holds_attachments` and `src-tauri/src/backup/restore/plan.rs::TargetTraits` with `Capabilities::for_backend(kind).writes.attachments`.

### 2.2 SSH `_attachments/` Wire Protocol (`src-tauri/src/backend/ssh/`)
- **Remote vault layout (at `<vault_root>/_attachments/<uuid>/`):**
  - `_attachments/<uuid>/<cid>.bin` — raw attachment bytes.
  - `_attachments/<uuid>/<cid>.meta.json` — `{ "content_id": "...", "mime_type": "...", "filename": "..." }` (preserves exact MIME type and Thai/Unicode filenames cleanly across filesystems).
- **Markdown body representation (`src-tauri/src/backend/ssh/mdconv.rs`):**
  - **Images (`image/*`):** `![<filename>](cid:<cid>)` → converts back to `<object type="application/x-apple-msg-attachment" data="cid:<cid>"></object>` (and `mdconv::vocabulary_ok` permits `cid:` images/objects).
  - **Non-image files (`application/pdf`, etc.):** `[<filename>](cid:<cid>)` (with `data-jodd-cid` / `<object>` round-trip in `mdconv`).
- **Sync & Bandwidth Safety:**
  - `list_notes_in_folder` (`ssh/read.rs`) stays fast: it **never** downloads `_attachments/` binaries during folder indexing.
  - `fetch_note` (`ssh/read.rs`) parses `referenced_cids(&body_html)` and fetches only the referenced `_attachments/<uuid>/<cid>.{meta.json,bin}` files when opening/pulling that note.
  - `save_full` (`ssh/write.rs`) removes the blanket `ATTACHMENTS_REFUSAL`, filters `attachments` by `referenced_cids(op.body_html)`, uploads each `<cid>.meta.json` + `<cid>.bin`, and cleans up orphaned files under `_attachments/<uuid>/` when a note drops an attachment or is deleted.

### 2.3 Cross-Account Copy/Move & Backup Export/Import Impact
- **Export (`backup/export`):** Reads `db.list_attachments(account_id, uuid)` directly from SQLite — works identically for Gmail, LocalFS, and SSH without extra backend logic.
- **Import / Restore (`backup/restore/{plan,apply}.rs`):** `TargetTraits::holds_attachments` now reads `Capabilities::writes.attachments`. Restoring a Gmail/LocalFS/SSH backup into SSH writes `_attachments/<uuid>/...` automatically; restoring into Microsoft/iCloud drops attachments with the existing honest warning.
- **Cross-Account Copy/Move (`transfer.rs`):** `holds_attachments` reads `Capabilities::writes.attachments`. Copying/moving notes with images or PDFs across **Gmail ↔ LocalFS ↔ SSH** carries all attachments intact; targeting Microsoft/iCloud refuses/warns as before.
- **Prerequisite for lazy-fetched SSH notes:** `transfer.rs` and `backup/export` should ensure any note whose `body_html` references `cid:` has its attachments hydrated in SQLite (`fetch_note` if missing locally) before copying/exporting.

### 2.4 MIME Safety & Attachment Commands (`mime822.rs`, `db.rs`, `note_commands.rs`)
- **MIME header encoding (`mime822::build_note_mime`):** Properly quote and RFC 2047-encode `filename` / `name` parameters so filenames with spaces or Thai/Unicode characters remain valid RFC 2047 / RFC 2231 MIME headers.
- **SQLite pruning:** On local note save/push, prune `attachments` rows for `(account_id, uuid)` whose `content_id` is no longer in `referenced_cids(body_html)`, preventing `NoteEditor.svelte`'s stale-body self-heal from falsely refetching intentionally deleted attachments.
- **New Tauri commands (registered in `lib.rs` write-kind guard):**
  - `add_note_attachment(account_id, uuid, filename, mime_type, bytes_b64)` → `refuse_write(..., Write::Notes)` + `Capabilities::writes.attachments` check, size caps (`10 MB` per file / `20 MB` per note on Gmail; `25 MB` per file on LocalFS & SSH), persists to `attachments`, returns `AttachmentDto { content_id, mime_type, filename, data_uri, size }`.
  - `read_note_attachment_bytes(account_id, uuid, content_id)` → saves/opens non-image attachment (desktop Save/Open, Android share/open).

### 2.5 PDF Ingest (`src-tauri/Cargo.toml`, `src-tauri/src/ingest/`)
- **Crate:** Pure-Rust, Android-NDK-safe PDF text extractor (`lopdf` / `pdf-extract`, zero C/C++ deps).
- **Extraction behavior:** Extracts text with page headings (`Page 1`, `Page 2`, ...); if extracted text is empty/whitespace (scanned/image-only PDF), returns an honest error: `"This PDF has no selectable text layer."`
- **URL PDF ingest (`ingest/web.rs`):** Allow `Content-Type: application/pdf` (and `%PDF-` magic bytes) via `send_guarded` (SSRF-safe, `15 MB` cap).
- **Local PDF ingest (`ingest_commands.rs` + `LessonExtractModal.svelte`):** File picker (`*.pdf`) feeds extracted text into `ingest_to_note`, with an optional toggle `"Attach original PDF"` (enabled only when target account has `writes.attachments`).

### 2.6 Editor Attachment UX (`NoteEditor.svelte`, `FormatBar.svelte`)
- **Insert trigger:** `📎 Attach` button in desktop toolbar & phone `FormatBar` (disabled with `"Attachments are not supported on this account"` when `!canWrite(caps, 'attachments')`).
- **Paste & Drag-Drop:** `onEditorPaste` checks `clipboardData.files` for images/PDFs; `.editor-body` supports file drag-and-drop on attachment-capable accounts.
- **Non-image chips:** `<object data="cid:...">` with non-image `mime_type` renders as an inline clickable chip (`filename` + size + Open + Remove) that round-trips cleanly back to `<object type="application/x-apple-msg-attachment" data="cid:..."></object>` on save.
