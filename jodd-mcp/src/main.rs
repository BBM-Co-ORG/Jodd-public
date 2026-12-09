use std::path::PathBuf;
use std::sync::Arc;

mod memory;
mod scope;
mod views;
mod write;

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{ServerCapabilities, ServerInfo},
    tool, tool_handler, tool_router,
    transport::stdio,
    Peer, RoleServer, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::Deserialize;

/// Account ids the app has dismissed. Read fresh on each call rather than
/// cached at startup: the MCP server is long-lived and the user may deactivate
/// an account while a Claude Code session is open.
fn hidden_account_ids() -> Vec<String> {
    jodd_lib::accounts::load_accounts()
        .into_iter()
        .filter(|a| !a.is_active())
        .map(|a| a.id)
        .collect()
}

/// Resolve the SQLite cache path: `--db-path <path>` or `JODD_DB_PATH` env
/// var override, else the same default the Tauri app itself uses
/// (`dirs::data_dir().join("jodd")`, see `src-tauri/src/lib.rs:3949`),
/// joined with `jodd.sqlite3`.
fn resolve_db_path() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    if let Some(idx) = args.iter().position(|a| a == "--db-path") {
        if let Some(path) = args.get(idx + 1) {
            return PathBuf::from(path);
        }
    }
    if let Ok(path) = std::env::var("JODD_DB_PATH") {
        return PathBuf::from(path);
    }
    let data_dir = dirs::data_dir()
        .map(|d| d.join("jodd"))
        .unwrap_or_else(|| std::env::temp_dir().join("jodd"));
    data_dir.join("jodd.sqlite3")
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchNotesParams {
    /// Restrict to one account (Jodd account id). Omit to search every
    /// account.
    account_id: Option<String>,
    /// Restrict to one folder label (e.g. "Notes/Work"). Omit to search
    /// every folder.
    label: Option<String>,
    /// The search query. FTS5, trigram-tokenized (Thai-aware).
    query: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct NoteConnectionsParams {
    /// The account this note belongs to.
    account_id: String,
    /// The note's UUID.
    uuid: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct CreateNoteParams {
    /// Target account. Get valid ids from list_accounts.
    account_id: String,
    /// Target folder label, e.g. "Notes/__Claude__". Must be inside the
    /// account's allowed_folders (see list_accounts). Created if missing.
    folder: String,
    /// Note title.
    title: String,
    /// Note body as Markdown (GFM). Jodd converts and sanitizes it —
    /// never send HTML. #hashtags in the text tag the note where list_accounts
    /// reports tag_model "body_text"; on "inline_objects" (iCloud) they stay
    /// plain text — Jodd cannot create Apple tags yet.
    body_markdown: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct UpdateNoteParams {
    /// Target account (see list_accounts).
    account_id: String,
    /// The note's UUID (from search_notes or create_note).
    uuid: String,
    /// Content to add, as Markdown (never HTML). #hashtags become tags only
    /// where list_accounts reports tag_model "body_text"; on "inline_objects"
    /// (iCloud) they stay plain text.
    body_markdown: String,
    /// "append" (default, always safe — existing content is never touched)
    /// or "replace" (full rewrite; refused if the note contains content you
    /// cannot see and would destroy, e.g. Apple checklist state — unless
    /// force=true).
    mode: Option<String>,
    /// New title; omit to keep the current one.
    title: Option<String>,
    /// Only meaningful with mode="replace": override the destroy-guard.
    force: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListTasksParams {
    /// Target account (see list_accounts). Omit to list tasks across every active account.
    account_id: Option<String>,
    /// Restrict to one folder and its subfolders, e.g. "Notes/Work". Omit for the whole account.
    label: Option<String>,
    /// Include already-completed tasks. Defaults to false (outstanding only).
    include_done: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListViewsParams {
    /// Target account (see list_accounts).
    account_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct QueryNotesParams {
    /// Target account (see list_accounts). Required when `view` is passed; omit with `lines` to query all active accounts.
    account_id: Option<String>,
    /// A saved view's name or uuid (see list_views). Pass this OR `lines`, not both.
    view: Option<String>,
    /// Ad-hoc query, one `Key: value` per line, e.g. ["Show: tasks", "Due: this week", "Done: no"]. Pass this OR `view`.
    lines: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TodaySummaryParams {
    /// Target account (see list_accounts). Omit for all active accounts (default).
    account_id: Option<String>,
    /// Include open tasks due in the next 7 days. Defaults to false.
    include_upcoming: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SetTaskStateParams {
    /// Target account (see list_accounts).
    account_id: String,
    /// The note's UUID.
    uuid: String,
    /// 0-based task index within the note, as returned by list_tasks.
    index: usize,
    /// true to complete the task, false to reopen it.
    checked: bool,
    /// Required: the task text you believe is at this index, from list_tasks.
    /// `index` alone is not a stable identity — the same index can validly
    /// exist in an unrelated note — so if the text does not match, the call
    /// is refused instead of ticking the wrong box.
    expect_text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SetTaskDueParams {
    /// Target account (see list_accounts).
    account_id: String,
    /// The note's UUID.
    uuid: String,
    /// 0-based task index within the note, as returned by list_tasks / today_summary.
    index: usize,
    /// New due date in ISO YYYY-MM-DD form, or null/omitted to clear the due date.
    due: Option<String>,
    /// Required: the current task text at this index (from list_tasks / today_summary).
    expect_text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SetPinParams {
    /// Target account (see list_accounts).
    account_id: String,
    /// The note's UUID.
    uuid: String,
    /// true to pin the note, false to unpin it.
    pinned: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct CreateFolderParams {
    /// Target account (see list_accounts).
    account_id: String,
    /// Full folder path under Notes/, e.g. "Notes/__Claude__/Research".
    /// Must be inside the account's allowed_folders. A __name__ leaf is
    /// classified as a system-workflow folder (grouped with __Extracts__).
    path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ReadNoteParams {
    /// The account this note belongs to.
    account_id: String,
    /// The note's UUID (from search_notes, note_connections or list_topics).
    uuid: String,
    /// Character offset to continue from — the `next_offset` of the previous call.
    offset: Option<usize>,
    /// Include the verbatim source text an ingest saved at the end of the
    /// note. Defaults to false: it is often most of the note.
    include_source: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RememberParams {
    /// What kind of knowledge this line is.
    kind: memory::KindParam,
    /// One line, in your own words. Never a secret.
    text: String,
    /// For coding work: the repository name, e.g. "Jodd". Omit to let Jodd
    /// take it from your workspace folder, when your client shares it.
    project: Option<String>,
    /// For other work: an existing area from list_topics. An unknown area is
    /// refused with suggestions unless new_area is true.
    area: Option<String>,
    /// Create `area` as a new page. Only when list_topics has nothing that fits.
    new_area: Option<bool>,
    /// Titles of related pages, recorded as relates_to [[Title]] once per page.
    relates_to: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct StartProjectParams {
    /// The user's brief, as they gave it.
    brief: String,
    /// The words the notes would use for this work — methods, documents,
    /// domain terms — in EVERY language the notes may be written in, with
    /// synonyms (e.g. "ระบบขายหน้าร้าน", "POS", "point of sale", "inventory",
    /// "สต็อก"). 1 to 30. Jodd ranks notes by how many different keywords
    /// they match; use find_terms first to learn the knowledge base's own words.
    keywords: Vec<String>,
    /// The project (repository) name, for its page and skills in the agent
    /// workspace. Omit to let Jodd take it from your workspace folder.
    project: Option<String>,
    /// How many matching notes to return: default 20, at most 40.
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FindTermsParams {
    /// Words you would search with, in any language (1 to 20). For each, Jodd
    /// returns the closest tags, folder names and note titles the user's
    /// notes actually use.
    words: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListTemplatesParams {
    /// Optional account id. Omit to list templates across every active account.
    account_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct OpenOrCreateDailyNoteParams {
    /// Target account id (must allow writes to `folder` in mcp_write_scope.json).
    account_id: String,
    /// Flat folder path (default `Notes/Daily`). Never uses YYYY/MM subfolders.
    folder: Option<String>,
    /// Optional template account id (must not be hidden).
    template_account_id: Option<String>,
    /// Optional template note uuid from `list_templates`.
    template_uuid: Option<String>,
}

/// Read tools never fail on a MISSING scope file — it means nothing is
/// hidden, as before hidden folders existed — but an UNPARSEABLE one now
/// refuses (spec 2026-10-06 §5.3): it may be the file that hides the
/// user's private folders, and reading as if it hid nothing would expose them.
fn load_scope_for_read() -> Result<scope::WriteScope, rmcp::ErrorData> {
    match scope::load_write_scope_from(&scope::scope_path()) {
        Ok(s) => Ok(s),
        Err(scope::ScopeError::NotConfigured) => Ok(scope::WriteScope::default()),
        Err(scope::ScopeError::Unparseable(e)) => Err(rmcp::ErrorData::invalid_params(
            format!("mcp_write_scope.json is unreadable ({e}) — fix it at {}. Jodd refuses to read or write until it parses, since it may be what hides private folders.", scope::scope_path().display()),
            None,
        )),
    }
}

/// The OKF actor for this MCP client (spec §3.2). `client_info.version` is a
/// required `String` in rmcp 2.2; an empty one becomes `unknown`.
fn actor_of(peer: &Peer<RoleServer>) -> jodd_lib::provenance::Actor {
    actor_of_info(peer.peer_info().as_deref())
}

/// `actor_of` without the live peer, so the `client/version` shape is testable.
fn actor_of_info(info: Option<&rmcp::model::ClientInfo>) -> jodd_lib::provenance::Actor {
    match info {
        Some(i) => jodd_lib::provenance::Actor::agent(&i.client_info.name, &i.client_info.version),
        None => jodd_lib::provenance::Actor::agent("", ""),
    }
}

/// The project for `remember` when the agent passed none: the client's first
/// `file://` root, if it advertises roots (spec §5.5). Logs what it saw — the
/// evidence §5.10's live probe records.
async fn project_from_roots(peer: &Peer<RoleServer>, client: &str) -> Option<String> {
    let advertises = peer.peer_info().is_some_and(|i| i.capabilities.roots.is_some());
    if !advertises {
        eprintln!("jodd-mcp: client {client}: no roots capability");
        return None;
    }
    let roots = match tokio::time::timeout(std::time::Duration::from_secs(3), peer.list_roots()).await {
        Ok(Ok(r)) => r.roots,
        other => {
            eprintln!("jodd-mcp: client {client}: list_roots failed: {:?}", other.map(|r| r.map(|_| ())));
            return None;
        }
    };
    eprintln!("jodd-mcp: client {client}: {} root(s)", roots.len());
    roots.iter().find_map(|r| {
        let path = root_dir(&r.uri)?;
        jodd_lib::agent_memory::project::project_from_dir(&path)
    })
}

/// A root's directory: a properly decoded `file://` URI (`%20`, Thai,
/// `localhost`), and only one that exists — walking up from a path that is
/// not there could land in an unrelated repo such as a dotfiles `~` (review
/// finding 4).
fn root_dir(uri: &str) -> Option<PathBuf> {
    let path = url::Url::parse(uri).ok().filter(|u| u.scheme() == "file")?.to_file_path().ok()?;
    path.is_dir().then_some(path)
}

/// Shared by every write tool (spec §5's missing/unparseable behavior): an
/// unconfigured or unparseable mcp_write_scope.json must fail loudly here,
/// not be silently downgraded to an empty allowlist the way read tools do.
fn load_scope_for_write() -> Result<scope::WriteScope, rmcp::ErrorData> {
    match scope::load_write_scope_from(&scope::scope_path()) {
        Ok(s) => Ok(s),
        Err(scope::ScopeError::NotConfigured) => Err(rmcp::ErrorData::invalid_params(
            format!("No write scope configured. Create {} with {{\"accounts\":{{\"<account_id>\":{{\"allowed_folders\":[\"Notes/__Claude__\"]}}}}}} to grant write access.", scope::scope_path().display()),
            None,
        )),
        Err(scope::ScopeError::Unparseable(e)) => Err(rmcp::ErrorData::invalid_params(
            format!("mcp_write_scope.json is unreadable ({e}) — fix it at {}. Write tools refuse until it parses; read tools are unaffected.", scope::scope_path().display()),
            None,
        )),
    }
}

/// Serialize a write tool's success payload. Hand-built via `format!` until
/// finding M1: every field is agent-controlled (a folder path, a uuid, a
/// title), so a single `"` in one of them produced malformed JSON the client
/// then failed to parse — a write that succeeded reported as a protocol
/// error. `serde_json` escapes; `format!` does not.
fn ok_json(value: serde_json::Value) -> Result<String, rmcp::ErrorData> {
    serde_json::to_string(&value)
        .map_err(|e| rmcp::ErrorData::internal_error(format!("serializing result: {e}"), None))
}

#[derive(Clone)]
struct JoddMcp {
    db: Arc<jodd_lib::db::Db>,
    // Read by the `#[tool_handler]`-generated `ServerHandler` impl, not by
    // hand-written code, so rustc's dead-code pass can't see the use.
    #[allow(dead_code)]
    tool_router: ToolRouter<JoddMcp>,
}

#[tool_router]
impl JoddMcp {
    #[tool(
        description = "Hybrid search over Jodd's notes (FTS5 Thai-aware trigram + local semantic embeddings when enabled). Pass account_id and/or label to narrow scope; omit both to search every account and folder. Each match's body is a bounded, tag-stripped text preview (not the full body_html) — there is currently no tool to look up a note's complete content by uuid. At most 50 matches are returned, best-ranked first; if that may not be all of them, narrow with account_id/label or a more specific query rather than assuming you have seen everything."
    )]
    async fn search_notes(
        &self,
        Parameters(params): Parameters<SearchNotesParams>,
    ) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let qvec = jodd_lib::embeddings::search::try_embed_query(&params.query).await;
        let qref = qvec.as_ref().map(|(m, v)| (m.as_str(), v.as_slice()));
        let notes = write::do_search_notes_with_vec(
            &self.db,
            params.account_id.as_deref(),
            params.label.as_deref(),
            &params.query,
            &hidden_account_ids(),
            &scope,
            qref,
        )
        .map_err(|e| rmcp::ErrorData::internal_error(format!("search_notes: {e}"), None))?;
        serde_json::to_string(&notes).map_err(|e| {
            rmcp::ErrorData::internal_error(format!("search_notes: serializing results: {e}"), None)
        })
    }

    #[tool(
        description = "A note's [[wikilink]] connections: notes it links to (outgoing) and notes that link to it (backlinks). Given an account_id and a note uuid. Each connected note's body is the same bounded, tag-stripped text preview search_notes returns — not its full content. outgoing and backlinks share a combined budget of 50 notes total (outgoing fills first), not 50 each — a hub note's response can otherwise blow past the same size bound search_notes is held to."
    )]
    fn note_connections(
        &self,
        Parameters(params): Parameters<NoteConnectionsParams>,
    ) -> Result<String, rmcp::ErrorData> {
        let result = write::do_note_connections(&self.db, &params.account_id, &params.uuid, &load_scope_for_read()?)
            .map_err(|e| rmcp::ErrorData::internal_error(e, None))?;
        serde_json::to_string(&result).map_err(|e| {
            rmcp::ErrorData::internal_error(
                format!("note_connections: serializing results: {e}"),
                None,
            )
        })
    }

    #[tool(
        description = "List Jodd accounts available to this server: account_id, backend_kind (Gmail notes eventually reach Apple Notes; LocalFs notes stay in an on-disk vault), tag_model (whether #hashtags in a body become tags: \"body_text\" yes, \"inline_objects\" (iCloud) no), and which folders write tools may touch (allowed_folders, from mcp_write_scope.json; empty = no write access). Call this FIRST before any write tool."
    )]
    fn list_accounts(&self) -> Result<String, rmcp::ErrorData> {
        // Unparseable scope must not break a read-style tool (§5): degrade to
        // empty allowlists; the write tools themselves will refuse loudly.
        let scope = scope::load_write_scope_from(&scope::scope_path()).unwrap_or_default();
        let entries = write::do_list_accounts(&jodd_lib::accounts::load_accounts(), &scope);
        serde_json::to_string(&entries)
            .map_err(|e| rmcp::ErrorData::internal_error(format!("list_accounts: {e}"), None))
    }

    #[tool(
        description = "Create a new note in a Jodd account. Body is Markdown (never HTML); #hashtags in the body become the note's tags where list_accounts reports tag_model \"body_text\"; on \"inline_objects\" (iCloud) they stay plain text, because Jodd cannot create Apple tags yet. The folder must be inside the account's allowed_folders (call list_accounts first). The note syncs to the backend (Gmail/Apple Notes or a local vault) next time the Jodd app runs."
    )]
    async fn create_note(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<CreateNoteParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let accounts = jodd_lib::accounts::load_accounts();
        let actor = actor_of(&peer);
        let uuid = write::do_create_note(&self.db, &accounts, &scope, &p.account_id, &p.folder, &p.title, &p.body_markdown, &actor)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "uuid": uuid, "folder": p.folder }))
    }

    #[tool(
        description = "Update an existing Jodd note. Default mode 'append' adds your Markdown after the current content and is always safe. Mode 'replace' rewrites the whole body and is REFUSED when the note holds content outside the safe subset (Apple checklist state, attachments) unless force=true. Prefer append. #hashtags become tags only where list_accounts reports tag_model \"body_text\"."
    )]
    async fn update_note(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<UpdateNoteParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let actor = actor_of(&peer);
        let accounts = jodd_lib::accounts::load_accounts();
        let mode = match p.mode.as_deref() {
            None | Some("append") => write::UpdateMode::Append,
            Some("replace") => write::UpdateMode::Replace,
            Some(other) => return Err(rmcp::ErrorData::invalid_params(
                format!("Unknown mode '{other}': use \"append\" or \"replace\"."), None)),
        };
        write::do_update_note(&self.db, &accounts, &scope, &p.account_id, &p.uuid,
            &p.body_markdown, mode, p.title.as_deref(), p.force.unwrap_or(false), &actor)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "uuid": p.uuid, "updated": true }))
    }

    #[tool(
        description = "List checklist tasks across one Jodd account or (when account_id is omitted) every active account, with their completed state and due dates. Indices returned here are what set_task_state and set_task_due expect."
    )]
    fn list_tasks(&self, Parameters(p): Parameters<ListTasksParams>) -> Result<String, rmcp::ErrorData> {
        let accounts = jodd_lib::accounts::load_accounts();
        let notes = write::do_list_tasks_opt(
            &self.db,
            &accounts,
            p.account_id.as_deref(),
            p.label.as_deref(),
            p.include_done.unwrap_or(false),
            &load_scope_for_read()?,
        )
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        serde_json::to_string(&notes).map_err(|e| {
            rmcp::ErrorData::internal_error(format!("list_tasks: serializing results: {e}"), None)
        })
    }

    #[tool(
        description = "List the user's saved views (notes in a __Views__ folder whose property block is a query): uuid, name, the query lines, and any errors that stop a view from running. Call this first, then run one with query_notes. To make a view, create_note in Notes/__Views__ with one `Key: value` per line at the top of the body (e.g. \"Show: tasks\\nDue: this week\")."
    )]
    fn list_views(&self, Parameters(p): Parameters<ListViewsParams>) -> Result<String, rmcp::ErrorData> {
        let accounts = jodd_lib::accounts::load_accounts();
        let views = views::do_list_views(&self.db, &accounts, &p.account_id, &load_scope_for_read()?)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        let out: Vec<_> = views
            .iter()
            .map(|v| serde_json::json!({ "uuid": v.uuid, "name": v.name, "lines": v.lines, "errors": v.errors }))
            .collect();
        ok_json(serde_json::Value::Array(out))
    }

    #[tool(
        description = "Run a query over the user's notes or tasks with the same engine as the app's views. Pass exactly one of `view` (requires account_id; use list_views first) or `lines` (ad-hoc query, e.g. [\"Show: tasks\", \"Due: this week\"]; omit account_id to span all active accounts). Returns {show, rows, notices}."
    )]
    fn query_notes(&self, Parameters(p): Parameters<QueryNotesParams>) -> Result<String, rmcp::ErrorData> {
        let accounts = jodd_lib::accounts::load_accounts();
        // Loaded before run_view: its `hidden` callback runs under the DB lock.
        let scope = load_scope_for_read()?;
        let v = views::do_query_notes_opt(
            &self.db,
            &accounts,
            p.account_id.as_deref(),
            &scope,
            p.view.as_deref(),
            p.lines.as_deref(),
            chrono::Local::now().date_naive(),
        )
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(v)
    }

    #[tool(
        description = "Cross-account Today composite: returns overdue tasks, tasks due today, notes whose Due: property is on or before today, and badge counts (plus optional next-7-day upcoming tasks). Omit account_id to span every active account. Read-only, honoring hidden folders."
    )]
    fn today_summary(&self, Parameters(p): Parameters<TodaySummaryParams>) -> Result<String, rmcp::ErrorData> {
        let accounts = jodd_lib::accounts::load_accounts();
        let scope = load_scope_for_read()?;
        let v = views::do_today_summary(
            &self.db,
            &accounts,
            p.account_id.as_deref(),
            p.include_upcoming.unwrap_or(false),
            &scope,
            chrono::Local::now().date_naive(),
        )
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(v)
    }

    #[tool(
        description = "Complete or reopen one checklist task in a note. Surgical — only that checkbox changes, every other byte of the note is preserved, so this is the safe way to act on a task (never use update_note replace for it). Get indices AND expect_text from list_tasks first; expect_text is required and the call is refused if it doesn't match, since index alone is not a stable identity across notes."
    )]
    async fn set_task_state(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<SetTaskStateParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let accounts = jodd_lib::accounts::load_accounts();
        let actor = actor_of(&peer);
        write::do_set_task_state(&self.db, &accounts, &scope, &p.account_id, &p.uuid,
            p.index, p.checked, &p.expect_text, &actor)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "uuid": p.uuid, "index": p.index, "checked": p.checked }))
    }

    #[tool(
        description = "Set, reschedule, or clear one checklist task's due date (canonical 📅 YYYY-MM-DD) surgically without touching any other byte of the note. Pass due as ISO YYYY-MM-DD or omit/null to clear. Requires expect_text from list_tasks / today_summary and is allowlist-gated."
    )]
    async fn set_task_due(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<SetTaskDueParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let accounts = jodd_lib::accounts::load_accounts();
        let actor = actor_of(&peer);
        let parsed_due = match p.due.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(
                jodd_lib::props::parse_iso_date(s)
                    .ok_or_else(|| rmcp::ErrorData::invalid_params(format!("Invalid due date {s:?}; expected YYYY-MM-DD."), None))?,
            ),
            None => None,
        };
        write::do_set_task_due(&self.db, &accounts, &scope, &p.account_id, &p.uuid,
            p.index, parsed_due, &p.expect_text, &actor)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "uuid": p.uuid, "index": p.index, "due": parsed_due.map(|d| d.to_string()) }))
    }

    #[tool(
        description = "Pin or unpin a note. Pinned notes sort to the top in Jodd's own UI. The note must be inside the account's allowed_folders (call list_accounts first) — checked against its current folder, not wherever it was when you found the uuid."
    )]
    fn set_pin(&self, Parameters(p): Parameters<SetPinParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let accounts = jodd_lib::accounts::load_accounts();
        write::do_set_pin(&self.db, &accounts, &scope, &p.account_id, &p.uuid, p.pinned)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "uuid": p.uuid, "pinned": p.pinned }))
    }

    #[tool(
        description = "Create a folder in a Jodd account. Path must be a full label under Notes/ and inside the account's allowed_folders (call list_accounts first). Missing ancestor folders are created automatically."
    )]
    fn create_folder(&self, Parameters(p): Parameters<CreateFolderParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let accounts = jodd_lib::accounts::load_accounts();
        write::do_create_folder(&self.db, &accounts, &scope, &p.account_id, &p.path)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::json!({ "path": p.path, "created": true }))
    }

    #[tool(
        description = "Read one note in full, as text with its lines kept. Long notes come in pages of 20000 characters: pass the returned next_offset to continue. The verbatim source text an ingest saved is left out unless include_source is true."
    )]
    fn read_note(&self, Parameters(p): Parameters<ReadNoteParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let note = memory::do_read_note(&self.db, &scope, &p.account_id, &p.uuid, p.offset.unwrap_or(0), p.include_source.unwrap_or(false))
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::to_value(note).map_err(|e| rmcp::ErrorData::internal_error(e.to_string(), None))?)
    }

    #[tool(
        description = "Save one line of knowledge to the user's agent workspace in Jodd, where every agent and the user can find it later. Jodd decides the page: project (a repository) → Projects/<project>; area (a subject) → Areas/<area>; a preference with neither → About me; otherwise Inbox. Use this for decisions and their reasons, lessons, user preferences, stable facts and useful sources — not for secrets or long text (write a note with create_note and remember a line pointing to it)."
    )]
    async fn remember(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<RememberParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let client = peer.peer_info().map(|i| i.client_info.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "agent".into());
        let project = match (&p.project, &p.area) {
            (None, None) => project_from_roots(&peer, &client).await,
            _ => p.project.clone(),
        };
        let relates_to = p.relates_to.unwrap_or_default();
        let accounts = jodd_lib::accounts::load_accounts();
        let actor = actor_of(&peer);
        let saved = memory::do_remember(&self.db, &accounts, &scope, &memory::RememberArgs {
            kind: p.kind.into(),
            text: &p.text,
            project: project.as_deref(),
            area: p.area.as_deref(),
            new_area: p.new_area.unwrap_or(false),
            relates_to: &relates_to,
            client: &client,
            actor: &actor,
        })
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::to_value(saved).map_err(|e| rmcp::ErrorData::internal_error(e.to_string(), None))?)
    }

    #[tool(
        description = "Start a project from the user's knowledge base: one call that returns the notes matching the brief (methods, templates, past work, domain knowledge), notes linked from them, the project's page and the Claude Code skills it uses, and the user's preferences. Pass keywords in every language the notes may use — you translate the brief, Jodd ranks. Read-only. Call it at the start of new work, then read what you will rely on."
    )]
    async fn start_project(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<StartProjectParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let client = peer.peer_info().map(|i| i.client_info.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "agent".into());
        let project = match &p.project {
            Some(name) => Some(name.clone()),
            None => project_from_roots(&peer, &client).await,
        };
        let req = jodd_lib::agent_memory::pack::PackRequest { brief: &p.brief, keywords: &p.keywords, project: project.as_deref(), limit: p.limit };
        let pack = jodd_lib::agent_memory::pack::project_pack(&self.db, &jodd_lib::accounts::load_accounts(), &scope, &req)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::to_value(pack).map_err(|e| rmcp::ErrorData::internal_error(e.to_string(), None))?)
    }

    #[tool(
        description = "The user's own words for a topic: for each word you give, the closest tags, folder names and note titles in their notes (Thai and English alike, spelling variants included), with how many notes carry each. Use it before search_notes or start_project so you search with the words the notes actually use. Read-only."
    )]
    fn find_terms(&self, Parameters(p): Parameters<FindTermsParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let words: Vec<String> = p.words.iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() || words.len() > 20 {
            return Err(rmcp::ErrorData::invalid_params("Give 1 to 20 words.", None));
        }
        use jodd_lib::agent_memory::vocab;
        let vocabulary = vocab::vocabulary(&self.db, &jodd_lib::accounts::load_accounts(), &scope)
            .map_err(|e| rmcp::ErrorData::internal_error(e, None))?;
        let out: serde_json::Map<String, serde_json::Value> = words
            .iter()
            .map(|w| {
                let close = vocab::close_terms(&vocabulary, w, 0.3, 8, &vocab::ALL_KINDS);
                (w.clone(), serde_json::to_value(close).unwrap_or_default())
            })
            .collect();
        ok_json(serde_json::Value::Object(out))
    }

    #[tool(
        description = "List the pages of the user's agent workspace — projects, areas, About me, Inbox — with each page's one-line summary and how many lines it holds. Call it before remember with an area, to reuse an existing area instead of inventing a near-duplicate."
    )]
    fn list_topics(&self) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let topics = memory::do_list_topics(&self.db, &jodd_lib::accounts::load_accounts(), &scope)
            .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::to_value(topics).map_err(|e| rmcp::ErrorData::internal_error(e.to_string(), None))?)
    }

    #[tool(
        description = "List template notes in Notes/__Templates__ across active accounts (or one account). Read-only; excludes hidden folders."
    )]
    fn list_templates(&self, Parameters(p): Parameters<ListTemplatesParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_read()?;
        let templates = views::do_list_templates(
            &self.db,
            &jodd_lib::accounts::load_accounts(),
            p.account_id.as_deref(),
            &scope,
        )
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(serde_json::to_value(templates).map_err(|e| rmcp::ErrorData::internal_error(e.to_string(), None))?)
    }

    #[tool(
        description = "Idempotently open or create today's Daily Note (titled YYYY-MM-DD in a flat folder, default Notes/Daily). Requires folder write permission in mcp_write_scope.json."
    )]
    fn open_or_create_daily_note(&self, peer: Peer<RoleServer>, Parameters(p): Parameters<OpenOrCreateDailyNoteParams>) -> Result<String, rmcp::ErrorData> {
        let scope = load_scope_for_write()?;
        let now = chrono::Local::now();
        let today = now.date_naive();
        let time_hhmm = now.format("%H:%M").to_string();
        let actor = actor_of(&peer);
        let res = views::do_open_or_create_daily_note(
            &self.db,
            &jodd_lib::accounts::load_accounts(),
            &scope,
            &p.account_id,
            p.folder.as_deref(),
            p.template_account_id.as_deref(),
            p.template_uuid.as_deref(),
            today,
            &time_hhmm,
            &actor,
        )
        .map_err(|e| rmcp::ErrorData::invalid_params(e, None))?;
        ok_json(res)
    }
}

#[tool_handler]
impl ServerHandler for JoddMcp {
    fn get_info(&self) -> ServerInfo {
        // Re-read per handshake: the user may enable the workspace while the
        // client is not running; an unreadable file gets the "off" text.
        let scope = scope::load_write_scope_from(&scope::scope_path()).unwrap_or_default();
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(memory::instructions(&scope))
    }
}

/// `jodd-mcp brief [--cwd DIR] [--project NAME] [--max-chars N]`.
#[derive(Debug, PartialEq)]
struct BriefArgs {
    cwd: Option<PathBuf>,
    project: Option<String>,
    max_chars: usize,
}

fn parse_brief_args(args: &[String]) -> BriefArgs {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    BriefArgs {
        cwd: value("--cwd").filter(|c| !c.is_empty()).map(PathBuf::from),
        project: value("--project").filter(|p| !p.trim().is_empty()),
        max_chars: value("--max-chars").and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(8_000),
    }
}

const BRIEF_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Spec 2026-11-05 §5.7: one line saying where the mirror is, added when it
/// fits. With no workspace briefing it is the whole output.
fn with_mirror_line(briefing: String, line: Option<String>, max_chars: usize) -> String {
    let Some(line) = line else { return briefing };
    if briefing.is_empty() {
        return if line.chars().count() <= max_chars { format!("{line}\n") } else { String::new() };
    }
    let joined = format!("{}\n\n{line}\n", briefing.trim_end());
    if joined.chars().count() <= max_chars { joined } else { briefing }
}

/// `sync-agent-files [--quiet] [--deadline-secs N]` (spec 2026-11-05 §4.2).
struct SyncArgs {
    quiet: bool,
    deadline_secs: u64,
}

fn parse_sync_args(args: &[String]) -> SyncArgs {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    SyncArgs {
        quiet: args.iter().any(|a| a == "--quiet"),
        deadline_secs: value("--deadline-secs").and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(15),
    }
}

/// The hook half of the mirror. Stdout stays empty in every outcome: a
/// SessionStart hook's stdout is injected into the session, and only `brief`
/// speaks there. Every failure is one stderr line and exit 0.
fn run_sync_agent_files(args: &[String]) {
    let a = parse_sync_args(args);
    let fail = |why: &str| eprintln!("jodd-mcp sync-agent-files: {why} — not updated");
    if let Err(e) = jodd_lib::secrets::init() {
        return fail(&e.to_string());
    }
    let db_path = resolve_db_path();
    // Gotcha #44: a cache that did not open means "write nothing, delete nothing".
    if !db_path.exists() || jodd_lib::db_crypto::is_plaintext_sqlite(&db_path) {
        return fail("no encrypted Jodd database");
    }
    let db = match jodd_lib::db::Db::open(&db_path.parent().unwrap_or(&db_path).to_path_buf()) {
        Ok(d) => d,
        Err(e) => return fail(&format!("{e:?}")),
    };
    let scope = match scope::load_write_scope_from(&scope::scope_path()) {
        Ok(s) => s,
        Err(scope::ScopeError::NotConfigured) => return,
        Err(scope::ScopeError::Unparseable(e)) => return fail(&format!("mcp_write_scope.json is unreadable ({e})")),
    };
    let accounts = jodd_lib::accounts::load_accounts();
    let opts = jodd_lib::agent_files::SyncOptions {
        deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(a.deadline_secs)),
        ..Default::default()
    };
    let out = jodd_lib::agent_files::sync(&db, &accounts, &scope, &opts);
    for e in out.mirror_error.iter().chain(out.skills_error.iter()) {
        fail(e);
    }
    if let Some(st) = &out.mirror {
        let written: usize = st.accounts.iter().map(|s| s.written).sum();
        let deleted: usize = st.accounts.iter().map(|s| s.deleted).sum();
        if !a.quiet || !st.problems.is_empty() {
            eprintln!("jodd-mcp sync-agent-files: {} — {written} written, {deleted} removed, {}", st.path, st.outcome);
        }
        for p in &st.problems {
            eprintln!("jodd-mcp sync-agent-files: {p}");
        }
    }
    if let Some(st) = &out.skills {
        for s in &st.skills {
            if !a.quiet || !s.problems.is_empty() {
                eprintln!("jodd-mcp sync-agent-files: skill {} — {}", s.name, s.state);
            }
            for p in &s.problems {
                eprintln!("jodd-mcp sync-agent-files: skill {}: {p}", s.name);
            }
        }
    }
}

/// Spec §5.6: a session-start hook must never block a session. Every failure
/// prints one line to stderr and nothing to stdout, and the process exits 0.
fn run_brief(args: &[String]) {
    let a = parse_brief_args(args);
    let fail = |why: &str| eprintln!("jodd-mcp brief: {why} — no briefing");
    if let Err(e) = jodd_lib::secrets::init() {
        return fail(&e.to_string());
    }
    let db_path = resolve_db_path();
    if !db_path.exists() || jodd_lib::db_crypto::is_plaintext_sqlite(&db_path) {
        return fail("no encrypted Jodd database");
    }
    let db = match jodd_lib::db::Db::open(&db_path.parent().unwrap_or(&db_path).to_path_buf()) {
        Ok(d) => d,
        Err(e) => return fail(&format!("{e:?}")),
    };
    let scope = match scope::load_write_scope_from(&scope::scope_path()) {
        Ok(s) => s,
        Err(_) => return fail("no readable mcp_write_scope.json"),
    };
    let project = a.project.clone().or_else(|| {
        let dir = a.cwd.clone().or_else(|| std::env::current_dir().ok())?;
        jodd_lib::agent_memory::project::project_from_dir(&dir)
    });
    let briefing = jodd_lib::agent_memory::brief::briefing(&db, &scope, project.as_deref(), a.max_chars)
        .map(|text| with_mirror_line(text, jodd_lib::agent_files::brief_line(&scope), a.max_chars));
    match briefing {
        Ok(text) if !text.is_empty() => {
            // write_all, not print!: a hook runner that closed our stdout
            // must not turn into a panic.
            use std::io::Write;
            let _ = std::io::stdout().write_all(text.as_bytes()).and_then(|_| std::io::stdout().flush());
        }
        Ok(_) => {}
        Err(e) => fail(&e),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).map(String::as_str) == Some("brief") {
        // Spec §5.6, review finding 5: whatever happens — a keychain prompt
        // nobody answers, a locked DB, a panic — a session-start hook gets
        // an exit 0 within BRIEF_DEADLINE.
        //
        // The likeliest real-world stall is the macOS keychain prompt a
        // freshly built or updated binary raises for the DB key: in a hook
        // nobody answers it. The deadline turns that into "no briefing this
        // session"; `jodd-mcp --self-test` once, with "Always Allow", grants
        // the binary for good. The work stays on the main thread so the
        // Security framework sees an ordinary caller.
        std::thread::spawn(|| {
            std::thread::sleep(BRIEF_DEADLINE);
            eprintln!("jodd-mcp brief: gave up after {}s — no briefing", BRIEF_DEADLINE.as_secs());
            std::process::exit(0);
        });
        let rest = argv[2..].to_vec();
        let _ = std::panic::catch_unwind(|| run_brief(&rest));
        std::process::exit(0);
    }
    if argv.get(1).map(String::as_str) == Some("sync-agent-files") {
        // Same contract as `brief`: a hook never blocks a session and never
        // fails it. The engine stops writing at --deadline-secs and keeps its
        // progress; this thread is the hard stop if something else stalls
        // (a keychain prompt nobody answers).
        let rest = argv[2..].to_vec();
        let hard = std::time::Duration::from_secs(parse_sync_args(&rest).deadline_secs + 5);
        std::thread::spawn(move || {
            std::thread::sleep(hard);
            eprintln!("jodd-mcp sync-agent-files: gave up after {}s — not updated", hard.as_secs());
            std::process::exit(0);
        });
        let _ = std::panic::catch_unwind(|| run_sync_agent_files(&rest));
        std::process::exit(0);
    }

    // Required unconditionally, not just for --self-test: Db::open() now
    // reads/writes the OS keychain for the DB cipher key on every call, so
    // every path through main() needs the credential store registered
    // first — the same registration Jodd.app performs at startup.
    jodd_lib::secrets::init().map_err(|e| anyhow::anyhow!(e))?;

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        return match jodd_lib::db_crypto::self_test() {
            Ok(()) => {
                println!("jodd-mcp --self-test: OK — keychain access to the notes database is granted.");
                Ok(())
            }
            Err(e) => {
                eprintln!("jodd-mcp --self-test: FAILED — {e}");
                std::process::exit(1);
            }
        };
    }

    let db_path = resolve_db_path();
    // db_path here is the FILE, but Db::open takes the DIRECTORY and appends
    // "jodd.sqlite3" itself (src-tauri/src/db.rs:142-144) — pass the parent.
    let db_dir = db_path.parent().unwrap_or(&db_path).to_path_buf();

    if db_path.exists() && jodd_lib::db_crypto::is_plaintext_sqlite(&db_path) {
        eprintln!(
            "jodd-mcp: {} is not yet encrypted. Open Jodd.app once to run the \
             one-time migration to at-rest encryption, then retry.",
            db_path.display()
        );
        std::process::exit(1);
    }

    let db = match jodd_lib::db::Db::open(&db_dir) {
        Ok(d) => Arc::new(d),
        Err(jodd_lib::db_crypto::DbOpenError::KeyMismatchOrCorrupt) => {
            eprintln!(
                "jodd-mcp: the stored key does not decrypt {}. Run \
                 `jodd-mcp --self-test` once, or open Jodd.app, then retry.",
                db_path.display()
            );
            std::process::exit(1);
        }
        Err(e) => return Err(anyhow::anyhow!(e)),
    };
    eprintln!("jodd-mcp: opened DB at {}", db_path.display());

    let server = JoddMcp {
        db,
        tool_router: JoddMcp::tool_router(),
    };
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn root_dirs_are_decoded_and_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let spaced = dir.path().join("My Project ทดสอบ");
        std::fs::create_dir_all(&spaced).unwrap();
        let uri = url::Url::from_file_path(&spaced).unwrap().to_string();
        assert!(uri.contains("%20"), "{uri}");
        assert_eq!(root_dir(&uri), Some(spaced.clone()));
        assert_eq!(root_dir(&format!("{uri}-missing")), None);
        assert_eq!(root_dir("https://example.com/x"), None);
        assert_eq!(root_dir("not a uri"), None);
    }

    #[test]
    fn sync_args_parse_with_safe_defaults() {
        let d = parse_sync_args(&args(&[]));
        assert!(!d.quiet);
        assert_eq!(d.deadline_secs, 15);
        let a = parse_sync_args(&args(&["--quiet", "--deadline-secs", "40"]));
        assert!(a.quiet);
        assert_eq!(a.deadline_secs, 40);
        assert_eq!(parse_sync_args(&args(&["--deadline-secs", "0"])).deadline_secs, 15);
    }

    /// Spec 2026-11-05 §4.2: a SessionStart hook's stdout lands in the
    /// session, so the sync must never write there — only `brief` speaks.
    #[test]
    fn sync_agent_files_never_writes_to_stdout() {
        let full = include_str!("main.rs");
        let start = full.find("fn run_sync_agent_files(").unwrap();
        let body = &full[start..start + full[start..].find("\n}\n").unwrap()];
        // `eprintln!(` contains `println!(`, so count the stdout macros on their own.
        let bare = |m: &str| body.matches(m).count() - body.matches(&format!("e{m}")).count();
        assert_eq!(bare("println!("), 0, "{body}");
        assert_eq!(bare("print!("), 0, "{body}");
        assert!(!body.contains("stdout()"), "{body}");
    }

    #[test]
    fn the_mirror_line_joins_the_briefing_only_when_it_fits() {
        assert_eq!(with_mirror_line("B".into(), None, 100), "B");
        assert_eq!(with_mirror_line(String::new(), Some("L".into()), 100), "L\n");
        assert_eq!(with_mirror_line("B\n".into(), Some("L".into()), 100), "B\n\nL\n");
        assert_eq!(with_mirror_line("B".into(), Some("L".repeat(200)), 100), "B");
        assert_eq!(with_mirror_line(String::new(), Some("L".repeat(200)), 100), "");
    }

    #[test]
    fn brief_args_parse_with_safe_defaults() {
        assert_eq!(parse_brief_args(&args(&[])), BriefArgs { cwd: None, project: None, max_chars: 8_000 });
        assert_eq!(
            parse_brief_args(&args(&["--cwd", "/r/Jodd", "--project", "Jodd", "--max-chars", "300"])),
            BriefArgs { cwd: Some(PathBuf::from("/r/Jodd")), project: Some("Jodd".into()), max_chars: 300 }
        );
        // An unexpanded hook variable or a bad number never breaks the hook.
        assert_eq!(parse_brief_args(&args(&["--cwd", "", "--max-chars", "lots"])).max_chars, 8_000);
        assert_eq!(parse_brief_args(&args(&["--cwd", ""])).cwd, None);
    }

    // M11: a write records `<client>/<version>` from the MCP handshake (spec §3.2).
    #[test]
    fn actor_of_builds_client_slash_version() {
        use rmcp::model::{ClientCapabilities, ClientInfo, Implementation};
        let info = ClientInfo::new(ClientCapabilities::default(), Implementation::new("claude-code", "2.1.0"));
        assert_eq!(actor_of_info(Some(&info)).as_okf(), "claude-code/2.1.0");
        let blank = ClientInfo::new(ClientCapabilities::default(), Implementation::new("thclaws", ""));
        assert_eq!(actor_of_info(Some(&blank)).as_okf(), "thclaws/unknown");
        assert_eq!(actor_of_info(None).as_okf(), "agent/unknown");
    }

    /// Review Focus 1: a hidden note must not leak through a side door. Every
    /// tool is either a write tool or a read tool that takes the read scope —
    /// a new tool fails this test until someone decides which it is.
    #[test]
    fn every_tool_is_classified_and_every_read_tool_filters_hidden_folders() {
        const READS: &[&str] = &["search_notes", "note_connections", "list_accounts", "list_tasks", "list_views", "query_notes", "today_summary", "list_templates", "read_note", "list_topics", "start_project", "find_terms"];
        const WRITES: &[&str] = &["create_note", "update_note", "set_task_state", "set_task_due", "set_pin", "create_folder", "remember", "open_or_create_daily_note"];
        let full = include_str!("main.rs");
        // Only the code above this test module — the test itself spells `#[tool(`.
        let src = &full[..full.find("#[cfg(test)]\nmod tests").unwrap()];
        let mut found = Vec::new();
        for chunk in src.split("#[tool(").skip(1) {
            let after = chunk.split(")]").skip(1).collect::<Vec<_>>().join(")]");
            let name = after.split("fn ").nth(1).and_then(|r| r.split('(').next()).unwrap().trim().to_string();
            let body = after.split("\n    #[tool(").next().unwrap_or("");
            assert!(READS.contains(&name.as_str()) || WRITES.contains(&name.as_str()), "unclassified tool {name}");
            if READS.contains(&name.as_str()) && name != "list_accounts" {
                assert!(body.contains("load_scope_for_read()"), "read tool {name} does not load the read scope");
            }
            found.push(name);
        }
        assert_eq!(found.len(), READS.len() + WRITES.len(), "{found:?}");
    }
}
