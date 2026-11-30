//! Templates (`Notes/__Templates__`), Daily Note (`Notes/Daily` + `YYYY-MM-DD`),
//! and Workspace P5 settings (`app_workspace.json`) — spec 2026-11-30 §6.
//!
//! Pure SQLite + config-file core shared by Tauri commands (`daily_commands.rs`)
//! and `jodd-mcp`. Never performs remote I/O.

use chrono::{Datelike, Local, NaiveDate, Timelike};
use rusqlite::{params, OptionalExtension, Result as SqlResult};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::accounts::BackendKind;
use crate::backend::{Capabilities, Write};
use crate::db::{CachedNote, Db, IS_A_TEMPLATE_SQL};
use crate::folder_label::validate_label_path;
use crate::provenance::Actor;
use crate::save_note_db;

/// Workflow folder leaf holding templates (`Notes/__Templates__`).
pub const TEMPLATES_FOLDER: &str = "__Templates__";

/// Default flat folder for Daily Notes (spec §6.2; never `YYYY/MM` subfolders).
pub const DEFAULT_DAILY_FOLDER: &str = "Notes/Daily";

/// Default OS-wide hotkey on Desktop when Global Quick Capture is enabled.
pub const DEFAULT_CAPTURE_SHORTCUT: &str = "CommandOrControl+Shift+Space";

/// Refusal copy when creating a template on a folder-restricted backend (spec §6.1).
pub const TEMPLATES_NEED_FOLDERS_MSG: &str = "Templates need an account that can create folders.";

/// Starter template title and body created by `create_template`.
const NEW_TEMPLATE_TITLE: &str = "New template";
const NEW_TEMPLATE_BODY: &str = "<div>Type: note</div><div>Created: {{date}}</div><div><br></div><div><b>{{title}}</b></div><div><br></div><div><input type=\"checkbox\" contenteditable=\"false\">&nbsp;First item</div>";

/// Lightweight metadata for one template note in `Notes/__Templates__`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateSummary {
    pub account_id: String,
    pub uuid: String,
    pub title: String,
    pub label: String,
    pub preview: String,
}

/// Template variable values expanded once at instantiation (spec §6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVars {
    pub date: String,
    pub time: String,
    pub weekday: String,
    pub title: String,
}

impl TemplateVars {
    /// Build variables for the device's current local date/time.
    pub fn now_local(title: impl Into<String>) -> Self {
        let now = Local::now();
        let weekday = match now.weekday() {
            chrono::Weekday::Mon => "Monday",
            chrono::Weekday::Tue => "Tuesday",
            chrono::Weekday::Wed => "Wednesday",
            chrono::Weekday::Thu => "Thursday",
            chrono::Weekday::Fri => "Friday",
            chrono::Weekday::Sat => "Saturday",
            chrono::Weekday::Sun => "Sunday",
        };
        Self {
            date: now.format("%Y-%m-%d").to_string(),
            time: format!("{:02}:{:02}", now.hour(), now.minute()),
            weekday: weekday.to_string(),
            title: title.into(),
        }
    }

    /// Build variables for an explicit date and time (deterministic for tests).
    pub fn for_date(date: NaiveDate, time: impl Into<String>, title: impl Into<String>) -> Self {
        let weekday = match date.weekday() {
            chrono::Weekday::Mon => "Monday",
            chrono::Weekday::Tue => "Tuesday",
            chrono::Weekday::Wed => "Wednesday",
            chrono::Weekday::Thu => "Thursday",
            chrono::Weekday::Fri => "Friday",
            chrono::Weekday::Sat => "Saturday",
            chrono::Weekday::Sun => "Sunday",
        };
        Self {
            date: date.format("%Y-%m-%d").to_string(),
            time: time.into(),
            weekday: weekday.to_string(),
            title: title.into(),
        }
    }
}

fn escape_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Expand `{{date}}`, `{{time}}`, `{{weekday}}`, `{{title}}` in plain text (e.g. title).
pub fn expand_template_vars_plain(input: &str, vars: &TemplateVars) -> String {
    input
        .replace("{{date}}", &vars.date)
        .replace("{{time}}", &vars.time)
        .replace("{{weekday}}", &vars.weekday)
        .replace("{{title}}", &vars.title)
}

/// Expand `{{date}}`, `{{time}}`, `{{weekday}}`, `{{title}}` inside HTML body.
/// Escapes HTML special characters in substituted values so user titles never
/// break surrounding markup.
pub fn expand_template_vars_html(body_html: &str, vars: &TemplateVars) -> String {
    let safe_title = escape_html_text(&vars.title);
    body_html
        .replace("{{date}}", &vars.date)
        .replace("{{time}}", &vars.time)
        .replace("{{weekday}}", &vars.weekday)
        .replace("{{title}}", &safe_title)
}

fn template_preview(body_html: &str) -> String {
    let text = crate::db::strip_html_to_text(body_html);
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(100).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

/// P5 Workspace settings stored in `app_workspace.json` beside `accounts.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    /// Preferred account for Daily Notes (`None` = auto-pick first writable account).
    #[serde(default)]
    pub daily_account_id: Option<String>,
    /// Flat folder for Daily Notes (default `Notes/Daily`).
    #[serde(default = "default_daily_folder")]
    pub daily_folder: String,
    /// Optional template account id used when creating a new Daily Note.
    #[serde(default)]
    pub daily_template_account_id: Option<String>,
    /// Optional template note uuid used when creating a new Daily Note.
    #[serde(default)]
    pub daily_template_uuid: Option<String>,
    /// Desktop Global Quick Capture opt-in toggle (default `false`).
    #[serde(default)]
    pub global_capture_enabled: bool,
    /// Desktop Global Quick Capture chord (default `CommandOrControl+Shift+Space`).
    #[serde(default = "default_capture_shortcut")]
    pub global_capture_shortcut: String,
}

fn default_daily_folder() -> String {
    DEFAULT_DAILY_FOLDER.to_string()
}

fn default_capture_shortcut() -> String {
    DEFAULT_CAPTURE_SHORTCUT.to_string()
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            daily_account_id: None,
            daily_folder: default_daily_folder(),
            daily_template_account_id: None,
            daily_template_uuid: None,
            global_capture_enabled: false,
            global_capture_shortcut: default_capture_shortcut(),
        }
    }
}

fn settings_path() -> Result<PathBuf, String> {
    let base = crate::paths::config_base().ok_or("no config dir on this OS")?;
    let dir = base.join("jodd");
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir: {e}"))?;
    Ok(dir.join("app_workspace.json"))
}

/// Missing or unreadable config reads as defaults.
pub fn load_workspace_settings() -> WorkspaceSettings {
    settings_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_workspace_settings(settings: &WorkspaceSettings) -> Result<(), String> {
    let folder = settings.daily_folder.trim();
    if !folder.is_empty() {
        validate_label_path(folder).map_err(|e| format!("Invalid daily folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(settings_path()?, json)
        .map_err(|e| format!("Could not save workspace settings: {e}"))
}

fn make_local_folder(account_id: &str, path: &str) -> crate::db::CachedFolder {
    crate::db::CachedFolder {
        account_id: account_id.to_string(),
        path: path.to_string(),
        label_id: None,
        sync_state: crate::db::FolderSyncState::DirtyNew,
        last_local_modified_at: crate::db::now_ms(),
        last_synced_at: None,
        kind: "user".to_string(),
    }
}

impl Db {
    /// List all non-deleted template notes in `account_id`'s `Notes/__Templates__`
    /// (and nested `__Templates__` folders), sorted alphabetically by title.
    pub fn list_templates(&self, account_id: &str) -> SqlResult<Vec<TemplateSummary>> {
        self.with_conn(|conn| {
            let sql = format!(
                "SELECT n.account_id, n.uuid, n.title, n.label, n.body_html
                 FROM notes n
                 WHERE n.account_id = ?1
                   AND n.sync_state != 'deleted_pending'
                   AND {IS_A_TEMPLATE_SQL}
                 ORDER BY lower(n.title) ASC, n.uuid ASC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![account_id], |r| {
                let body: String = r.get(4)?;
                Ok(TemplateSummary {
                    account_id: r.get(0)?,
                    uuid: r.get(1)?,
                    title: r.get(2)?,
                    label: r.get(3)?,
                    preview: template_preview(&body),
                })
            })?;
            rows.collect()
        })
    }

    /// Find an existing non-deleted Daily Note titled `today_iso` (`YYYY-MM-DD`)
    /// directly inside `(account_id, folder)` (spec §6.2).
    pub fn find_daily_note(
        &self,
        account_id: &str,
        folder: &str,
        today_iso: &str,
    ) -> SqlResult<Option<CachedNote>> {
        self.with_conn(|conn| {
            let sql = format!(
                "SELECT {} FROM notes n
                 WHERE n.account_id = ?1
                   AND n.label = ?2
                   AND trim(n.title) = ?3
                   AND n.sync_state != 'deleted_pending'
                 ORDER BY {}
                 LIMIT 1",
                Self::NOTE_COLS,
                Self::NEWEST_FIRST
            );
            let mut stmt = conn.prepare(&sql)?;
            stmt.query_row(params![account_id, folder, today_iso], crate::db::row_to_note)
                .optional()
        })
    }
}

/// Create a starter template note inside `Notes/__Templates__` for `account_id`.
pub fn create_template_db(
    db: &Db,
    account_id: &str,
    kind: BackendKind,
    title: Option<&str>,
    actor: &Actor,
) -> Result<CachedNote, String> {
    if !Capabilities::for_backend(kind).writes.allows(Write::Folders) {
        return Err(TEMPLATES_NEED_FOLDERS_MSG.to_string());
    }
    let label = db
        .ensure_workflow_folder(account_id, TEMPLATES_FOLDER)
        .map_err(|e| format!("create_template: {e}"))?;
    let note_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(NEW_TEMPLATE_TITLE);
    let saved = save_note_db(
        db,
        account_id,
        kind,
        None,
        note_title,
        NEW_TEMPLATE_BODY,
        &label,
        None,
        None,
        actor,
        None,
    )?;
    db.note_by_uuid(account_id, &saved.uuid)
        .map_err(|e| format!("create_template reload: {e}"))?
        .ok_or_else(|| "Created template vanished from cache.".to_string())
}

/// Instantiate a new note in `(target_account_id, target_folder)` from the
/// template note `(template_account_id, template_uuid)` (cross-account allowed).
#[allow(clippy::too_many_arguments)]
pub fn create_note_from_template_db(
    db: &Db,
    target_account_id: &str,
    target_kind: BackendKind,
    target_folder: &str,
    template_account_id: &str,
    template_uuid: &str,
    title_override: Option<&str>,
    vars_override: Option<TemplateVars>,
    actor: &Actor,
) -> Result<CachedNote, String> {
    if !Capabilities::for_backend(target_kind).writes.allows(Write::Notes) {
        return Err("This account cannot create notes from Jodd.".to_string());
    }
    validate_label_path(target_folder)?;
    let template = db
        .note_by_uuid(template_account_id, template_uuid)
        .map_err(|e| format!("Failed to read template: {e}"))?
        .ok_or_else(|| "Selected template no longer exists.".to_string())?;

    // Ensure target folder exists locally if it's not the implicit Notes root.
    if target_folder != "Notes"
        && db
            .get_folder(target_account_id, target_folder)
            .map_err(|e| format!("Failed to check folder: {e}"))?
            .is_none()
    {
        if !Capabilities::for_backend(target_kind).writes.allows(Write::Folders) {
            return Err(format!(
                "Folder '{target_folder}' does not exist and this account cannot create folders."
            ));
        }
        db.insert_folder_local_new(&make_local_folder(target_account_id, target_folder))
            .map_err(|e| format!("Failed to create folder '{target_folder}': {e}"))?;
    }

    let raw_title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&template.title);
    let base_vars = vars_override.unwrap_or_else(|| TemplateVars::now_local(raw_title));
    let final_title = expand_template_vars_plain(raw_title, &base_vars);
    let final_vars = TemplateVars {
        title: final_title.clone(),
        ..base_vars
    };
    let rendered_body = expand_template_vars_html(&template.body_html, &final_vars);

    let saved = save_note_db(
        db,
        target_account_id,
        target_kind,
        None,
        &final_title,
        &rendered_body,
        target_folder,
        None,
        None,
        actor,
        None,
    )?;
    db.note_by_uuid(target_account_id, &saved.uuid)
        .map_err(|e| format!("create_note_from_template reload: {e}"))?
        .ok_or_else(|| "Created note vanished from cache.".to_string())
}

/// Outcome of `open_or_create_daily_note_db`.
#[derive(Debug, Clone)]
pub struct DailyNoteOutcome {
    pub note: CachedNote,
    pub created: bool,
}

/// Idempotently open or create today's Daily Note (`YYYY-MM-DD`) in a flat
/// folder (`target_folder`, default `Notes/Daily`) — spec §6.2.
#[allow(clippy::too_many_arguments)]
pub fn open_or_create_daily_note_db(
    db: &Db,
    target_account_id: &str,
    target_kind: BackendKind,
    target_folder: &str,
    today: NaiveDate,
    time_hhmm: &str,
    template: Option<(&str, &str)>,
    actor: &Actor,
) -> Result<DailyNoteOutcome, String> {
    if !Capabilities::for_backend(target_kind).writes.allows(Write::Notes) {
        return Err("This account cannot create notes from Jodd.".to_string());
    }
    validate_label_path(target_folder)?;
    let today_iso = today.format("%Y-%m-%d").to_string();

    if let Some(existing) = db
        .find_daily_note(target_account_id, target_folder, &today_iso)
        .map_err(|e| format!("Failed to search for daily note: {e}"))?
    {
        return Ok(DailyNoteOutcome {
            note: existing,
            created: false,
        });
    }

    // Folder does not exist yet: require Write::Folders before creating it locally.
    if target_folder != "Notes"
        && db
            .get_folder(target_account_id, target_folder)
            .map_err(|e| format!("Failed to check daily folder: {e}"))?
            .is_none()
    {
        if !Capabilities::for_backend(target_kind).writes.allows(Write::Folders) {
            return Err(format!(
                "Daily folder '{target_folder}' does not exist and this account cannot create folders. Pick an existing folder in Settings › Workspace."
            ));
        }
        db.insert_folder_local_new(&make_local_folder(target_account_id, target_folder))
            .map_err(|e| format!("Failed to create daily folder '{target_folder}': {e}"))?;
    }

    let vars = TemplateVars::for_date(today, time_hhmm, &today_iso);
    let body_html = if let Some((tmpl_acct, tmpl_uuid)) = template {
        match db
            .note_by_uuid(tmpl_acct, tmpl_uuid)
            .map_err(|e| format!("Failed to read daily template: {e}"))?
        {
            Some(t) => expand_template_vars_html(&t.body_html, &vars),
            None => "<div><br></div>".to_string(),
        }
    } else {
        "<div><br></div>".to_string()
    };

    let saved = save_note_db(
        db,
        target_account_id,
        target_kind,
        None,
        &today_iso,
        &body_html,
        target_folder,
        None,
        None,
        actor,
        None,
    )?;
    let created = db
        .note_by_uuid(target_account_id, &saved.uuid)
        .map_err(|e| format!("open_or_create_daily_note reload: {e}"))?
        .ok_or_else(|| "Created daily note vanished from cache.".to_string())?;
    Ok(DailyNoteOutcome {
        note: created,
        created: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_db;

    const A: &str = "gmail:a@example.com";
    const MS: &str = "microsoft:a@outlook.com";

    #[test]
    fn expand_template_vars_expands_all_tokens_and_escapes_html() {
        let d = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let vars = TemplateVars::for_date(d, "09:15", "Q4 <Plan> & สรุป");
        assert_eq!(
            expand_template_vars_plain("{{date}} — {{weekday}} {{time}} {{title}}", &vars),
            "2026-11-30 — Monday 09:15 Q4 <Plan> & สรุป"
        );
        let body = "<div>Date: {{date}}</div><div><b>{{title}}</b> ({{weekday}} {{time}})</div>";
        let out = expand_template_vars_html(body, &vars);
        assert!(out.contains("<div>Date: 2026-11-30</div>"), "{out}");
        assert!(
            out.contains("<b>Q4 &lt;Plan&gt; &amp; สรุป</b> (Monday 09:15)"),
            "{out}"
        );
    }

    #[test]
    fn template_creation_listing_and_cross_account_instantiation() {
        let db = temp_db();
        let actor = Actor::Human;

        // Folder-restricted backend (Microsoft) refuses creating templates.
        let err = create_template_db(&db, MS, BackendKind::Microsoft, Some("Meeting"), &actor)
            .unwrap_err();
        assert_eq!(err, TEMPLATES_NEED_FOLDERS_MSG);

        // Writable backend creates Notes/__Templates__ and lists it.
        let tmpl =
            create_template_db(&db, A, BackendKind::Gmail, Some("Meeting Notes"), &actor).unwrap();
        assert_eq!(tmpl.label, "Notes/__Templates__");
        assert_eq!(tmpl.title, "Meeting Notes");
        let list = db.list_templates(A).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].uuid, tmpl.uuid);

        // Unchecked tasks inside templates MUST NOT appear in list_notes_with_checkboxes,
        // orphaned, stale, or property_vocabulary.
        assert!(db.list_notes_with_checkboxes(A, None).unwrap().is_empty());
        assert!(db.list_orphaned_notes(A).unwrap().is_empty());
        assert!(db.property_vocabulary(A).unwrap().is_empty());

        // Applying a template from Gmail into Microsoft's existing `Notes` root succeeds!
        let d = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let vars = TemplateVars::for_date(d, "14:30", "Kickoff");
        let made = create_note_from_template_db(
            &db,
            MS,
            BackendKind::Microsoft,
            "Notes",
            A,
            &tmpl.uuid,
            Some("Kickoff"),
            Some(vars),
            &actor,
        )
        .unwrap();
        assert_eq!(made.account_id, MS);
        assert_eq!(made.label, "Notes");
        assert_eq!(made.title, "Kickoff");
        assert!(made.body_html.contains("Created: 2026-11-30"), "{}", made.body_html);
        assert!(made.body_html.contains("<b>Kickoff</b>"), "{}", made.body_html);
        // Derived P1 property from expanded template works immediately!
        let props = db.props_for_note(MS, &made.uuid).unwrap();
        assert!(props.iter().any(|p| p.key == "created" && p.value == "2026-11-30"));
    }

    #[test]
    fn daily_note_is_idempotent_flat_and_uses_optional_template() {
        let db = temp_db();
        let actor = Actor::Human;
        let d = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        let tmpl = create_template_db(&db, A, BackendKind::Gmail, Some("Daily"), &actor).unwrap();
        db.apply_local_edit(
            &tmpl.uuid,
            A,
            "Daily",
            "<div>Type: daily</div><div>Date: {{date}}</div><div><br></div><div>{{weekday}} Plan</div>",
            &tmpl.label,
            &actor,
        )
        .unwrap();

        // First call creates Notes/Daily and note titled 2026-11-30.
        let first = open_or_create_daily_note_db(
            &db,
            A,
            BackendKind::Gmail,
            DEFAULT_DAILY_FOLDER,
            d,
            "08:00",
            Some((A, &tmpl.uuid)),
            &actor,
        )
        .unwrap();
        assert!(first.created);
        assert_eq!(first.note.label, "Notes/Daily");
        assert_eq!(first.note.title, "2026-11-30");
        assert!(first.note.body_html.contains("Monday Plan"));
        assert!(db.get_folder(A, "Notes/Daily").unwrap().is_some());

        // Second call is idempotent — returns same uuid, created = false.
        let second = open_or_create_daily_note_db(
            &db,
            A,
            BackendKind::Gmail,
            DEFAULT_DAILY_FOLDER,
            d,
            "08:05",
            Some((A, &tmpl.uuid)),
            &actor,
        )
        .unwrap();
        assert!(!second.created);
        assert_eq!(second.note.uuid, first.note.uuid);

        // Microsoft refuses creating a missing Notes/Daily, but succeeds into Notes root.
        let ms_err = open_or_create_daily_note_db(
            &db,
            MS,
            BackendKind::Microsoft,
            DEFAULT_DAILY_FOLDER,
            d,
            "08:00",
            None,
            &actor,
        )
        .unwrap_err();
        assert!(ms_err.contains("cannot create folders"), "{ms_err}");

        let ms_ok = open_or_create_daily_note_db(
            &db,
            MS,
            BackendKind::Microsoft,
            "Notes",
            d,
            "08:00",
            None,
            &actor,
        )
        .unwrap();
        assert!(ms_ok.created);
        assert_eq!(ms_ok.note.label, "Notes");
        assert_eq!(ms_ok.note.title, "2026-11-30");
    }
}
