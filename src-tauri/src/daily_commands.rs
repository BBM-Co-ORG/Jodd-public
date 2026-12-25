//! Tauri commands for Phase 3 (P5 Daily Spine): Templates, Daily Note,
//! Workspace settings, and Desktop Global Quick Capture (spec 2026-11-30 §6).

use serde::Serialize;
use tauri::{Emitter, State};

use crate::backend::Note;
use crate::folder_commands::refuse_folder_name_clash;
use crate::note_commands::push_localfs_now;
use crate::templates::{
    create_note_from_template_db, create_template_db, load_workspace_settings,
    open_or_create_daily_note_db, save_workspace_settings as persist_workspace_settings,
    TemplateSummary, WorkspaceSettings, DEFAULT_DAILY_FOLDER, TEMPLATES_NEED_FOLDERS_MSG,
};
use crate::{
    account_backend_kind, accounts, accounts_in_scope, backend, db, log, refuse_write,
    save_note_db, vertical_for, AppState,
};

/// Event emitted to the webview when the OS global quick-capture hotkey fires.
pub const QUICK_CAPTURE_OPEN: &str = "quick-capture-open";

#[derive(Debug, Serialize)]
pub struct DailyNoteDto {
    pub note: Note,
    pub created: bool,
}

async fn flush_localfs_if_needed(
    state: &State<'_, AppState>,
    account_id: &str,
    cached: db::CachedNote,
    kind: accounts::BackendKind,
) -> Result<Note, String> {
    if matches!(kind, accounts::BackendKind::LocalFs) {
        if let Ok(v) = vertical_for(state, account_id).await {
            if let Ok(Some(_)) = push_localfs_now(&state.db, v.as_ref(), account_id, &cached).await {
                if let Ok(Some(fresh)) = state.db.note_by_uuid(account_id, &cached.uuid) {
                    return Ok(fresh.to_frontend_note());
                }
            }
        }
    }
    Ok(cached.to_frontend_note())
}

fn resolve_daily_target_account(
    state: &State<'_, AppState>,
    requested: Option<String>,
) -> Result<(String, accounts::BackendKind), String> {
    let list = state.accounts.lock().unwrap();
    let active: Vec<_> = list.iter().filter(|a| a.is_active()).collect();
    if let Some(id) = requested.filter(|s| !s.trim().is_empty()) {
        let acct = active
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| format!("No active account '{id}'."))?;
        return Ok((acct.id.clone(), acct.backend_kind));
    }
    // Default: first active account with writes.folders, else first with writes.notes.
    if let Some(a) = active.iter().find(|a| {
        backend::Capabilities::for_backend(a.backend_kind)
            .writes
            .allows(backend::Write::Folders)
    }) {
        return Ok((a.id.clone(), a.backend_kind));
    }
    if let Some(a) = active.iter().find(|a| {
        backend::Capabilities::for_backend(a.backend_kind)
            .writes
            .allows(backend::Write::Notes)
    }) {
        return Ok((a.id.clone(), a.backend_kind));
    }
    Err("No writable active account is configured.".to_string())
}

/// List template notes from `Notes/__Templates__` across all active accounts
/// (`account_id: None`) or one specific account (`Some(id)`). SQLite only.
#[tauri::command]
pub async fn list_templates(
    account_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<TemplateSummary>, String> {
    let ids = {
        let accts = state.accounts.lock().unwrap();
        accounts_in_scope(&accts, account_id)
    };
    crate::db_blocking(&state, move |db| {
        let mut out = Vec::new();
        for id in &ids {
            let mut part = db
                .list_templates(id)
                .map_err(|e| format!("list_templates: {e}"))?;
            out.append(&mut part);
        }
        out.sort_by(|a, b| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then_with(|| a.account_id.cmp(&b.account_id))
                .then_with(|| a.uuid.cmp(&b.uuid))
        });
        Ok(out)
    })
    .await
}

/// Create a new starter template note inside `Notes/__Templates__`.
#[tauri::command]
pub async fn create_template(
    account_id: String,
    title: Option<String>,
    state: State<'_, AppState>,
) -> Result<Note, String> {
    refuse_write(&state, &account_id, backend::Write::Folders)
        .map_err(|_| TEMPLATES_NEED_FOLDERS_MSG.to_string())?;
    let kind = account_backend_kind(&state, &account_id)
        .ok_or_else(|| "Account not found.".to_string())?;
    let _localfs_lane = if matches!(kind, accounts::BackendKind::LocalFs) {
        state.sync_schedule.enter_local(&account_id, false).await
    } else {
        None
    };
    let acct = account_id.clone();
    let cached = crate::db_blocking(&state, move |db| {
        create_template_db(
            db,
            &acct,
            kind,
            title.as_deref(),
            &crate::provenance::Actor::Human,
        )
    })
    .await?;
    flush_localfs_if_needed(&state, &account_id, cached, kind).await
}

/// Create a new note in `(account_id, folder)` from a template note (may live
/// in another active account). Expands `{{date}}`/`{{time}}`/`{{weekday}}`/`{{title}}`.
#[tauri::command]
pub async fn create_note_from_template(
    account_id: String,
    folder: String,
    template_account_id: String,
    template_uuid: String,
    title: Option<String>,
    state: State<'_, AppState>,
) -> Result<Note, String> {
    refuse_write(&state, &account_id, backend::Write::Notes)?;
    let kind = account_backend_kind(&state, &account_id)
        .ok_or_else(|| "Account not found.".to_string())?;
    let target_folder = if folder.trim().is_empty() {
        "Notes".to_string()
    } else {
        folder.trim().to_string()
    };
    // If creating a missing folder locally, verify clash & folder capability up front.
    if target_folder != "Notes"
        && state
            .db
            .get_folder(&account_id, &target_folder)
            .map_err(|e| format!("Failed to check folder: {e}"))?
            .is_none()
    {
        if !backend::Capabilities::for_backend(kind)
            .writes
            .allows(backend::Write::Folders)
        {
            return Err(format!(
                "Folder '{target_folder}' does not exist and this account cannot create folders."
            ));
        }
        refuse_folder_name_clash(&state, &account_id, &target_folder, None)?;
    }

    let _localfs_lane = if matches!(kind, accounts::BackendKind::LocalFs) {
        state.sync_schedule.enter_local(&account_id, false).await
    } else {
        None
    };
    let acct = account_id.clone();
    let cached = crate::db_blocking(&state, move |db| {
        create_note_from_template_db(
            db,
            &acct,
            kind,
            &target_folder,
            &template_account_id,
            &template_uuid,
            title.as_deref(),
            None,
            &crate::provenance::Actor::Human,
        )
    })
    .await?;
    flush_localfs_if_needed(&state, &account_id, cached, kind).await
}

/// Open today's Daily Note (`YYYY-MM-DD`) in the configured account/folder,
/// creating it locally if absent (spec 2026-11-30 §6.2).
#[tauri::command]
pub async fn open_or_create_daily_note(
    account_id: Option<String>,
    folder: Option<String>,
    template_account_id: Option<String>,
    template_uuid: Option<String>,
    state: State<'_, AppState>,
) -> Result<DailyNoteDto, String> {
    let settings = load_workspace_settings();
    let requested_acct = account_id.or(settings.daily_account_id);
    let (account_id, kind) = resolve_daily_target_account(&state, requested_acct)?;
    refuse_write(&state, &account_id, backend::Write::Notes)?;

    let can_folders = backend::Capabilities::for_backend(kind)
        .writes
        .allows(backend::Write::Folders);
    let target_folder = folder
        .or_else(|| {
            let f = settings.daily_folder.trim();
            (!f.is_empty()).then(|| f.to_string())
        })
        .unwrap_or_else(|| {
            if can_folders {
                DEFAULT_DAILY_FOLDER.to_string()
            } else {
                "Notes".to_string()
            }
        });
    // On folder-restricted accounts (Microsoft), degrade default `Notes/Daily` to `Notes`
    // if `Notes/Daily` doesn't already exist on the account.
    let target_folder = if !can_folders
        && target_folder == DEFAULT_DAILY_FOLDER
        && state
            .db
            .get_folder(&account_id, &target_folder)
            .ok()
            .flatten()
            .is_none()
    {
        "Notes".to_string()
    } else {
        target_folder
    };

    if target_folder != "Notes"
        && state
            .db
            .get_folder(&account_id, &target_folder)
            .map_err(|e| format!("Failed to check daily folder: {e}"))?
            .is_none()
    {
        if !can_folders {
            return Err(format!(
                "Daily folder '{target_folder}' does not exist and this account cannot create folders. Pick an existing folder in Settings › Workspace."
            ));
        }
        refuse_folder_name_clash(&state, &account_id, &target_folder, None)?;
    }

    let tmpl = match (
        template_account_id.or(settings.daily_template_account_id),
        template_uuid.or(settings.daily_template_uuid),
    ) {
        (Some(ta), Some(tu)) if !ta.trim().is_empty() && !tu.trim().is_empty() => Some((ta, tu)),
        _ => None,
    };

    let _localfs_lane = if matches!(kind, accounts::BackendKind::LocalFs) {
        state.sync_schedule.enter_local(&account_id, false).await
    } else {
        None
    };

    let now = chrono::Local::now();
    let today = now.date_naive();
    let time_hhmm = now.format("%H:%M").to_string();
    let acct = account_id.clone();
    let outcome = crate::db_blocking(&state, move |db| {
        let tmpl_ref = tmpl.as_ref().map(|(a, u)| (a.as_str(), u.as_str()));
        open_or_create_daily_note_db(
            db,
            &acct,
            kind,
            &target_folder,
            today,
            &time_hhmm,
            tmpl_ref,
            &crate::provenance::Actor::Human,
        )
    })
    .await?;

    let note = if outcome.created {
        flush_localfs_if_needed(&state, &account_id, outcome.note, kind).await?
    } else {
        outcome.note.to_frontend_note()
    };
    Ok(DailyNoteDto {
        note,
        created: outcome.created,
    })
}

/// Fast local-first quick capture from the Desktop Global Quick Capture sheet
/// (spec 2026-11-30 §6.3): saves plain text or links directly into `Notes/Inbox`
/// (or `Notes` on folder-restricted accounts) and flushes LocalFs immediately.
#[tauri::command]
pub async fn quick_capture_note(
    account_id: String,
    text: String,
    title: Option<String>,
    state: State<'_, AppState>,
) -> Result<Note, String> {
    refuse_write(&state, &account_id, backend::Write::Notes)?;
    let kind = account_backend_kind(&state, &account_id)
        .ok_or_else(|| "Account not found.".to_string())?;
    let trimmed = text.trim_matches(['\n', '\r']);
    if trimmed.trim().is_empty() {
        return Err("Type a note or link to capture.".to_string());
    }
    let can_create = crate::account_can_create_folders(&state, &account_id);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let payload = crate::capture::CapturePayload {
        url: None,
        text: Some(trimmed.to_string()),
        title: None,
    };
    let note_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| crate::capture::default_title(&payload, &today));
    let body_html = crate::capture::body_html(&payload);

    let _localfs_lane = if matches!(kind, accounts::BackendKind::LocalFs) {
        state.sync_schedule.enter_local(&account_id, false).await
    } else {
        None
    };

    let acct = account_id.clone();
    let cached = crate::db_blocking(&state, move |db| {
        let label = crate::llm::filing::resolve_destination(db, &acct, can_create)
            .map_err(|e| e.to_string())?;
        let saved = save_note_db(
            db,
            &acct,
            kind,
            None,
            &note_title,
            &body_html,
            &label,
            None,
            None,
            &crate::provenance::Actor::Human,
            None,
        )?;
        db.note_by_uuid(&acct, &saved.uuid)
            .map_err(|e| format!("quick_capture_note reload: {e}"))?
            .ok_or_else(|| "Captured note vanished from cache.".to_string())
    })
    .await?;

    flush_localfs_if_needed(&state, &account_id, cached, kind).await
}

/// Read persisted P5 workspace settings (`app_workspace.json`).
#[tauri::command]
pub async fn get_workspace_settings() -> WorkspaceSettings {
    load_workspace_settings()
}

/// Persist P5 workspace settings and (on desktop) apply or unregister the
/// OS-wide Global Quick Capture shortcut. Returns an inline error if the OS
/// or another app already holds the requested shortcut (spec §6.3).
#[tauri::command]
pub async fn save_workspace_settings(
    settings: WorkspaceSettings,
    app: tauri::AppHandle,
) -> Result<WorkspaceSettings, String> {
    // Persist first (it validates the daily folder), then register the
    // shortcut. A refused chord restores the previous file and shortcut, so a
    // failed save never leaves capture silently disabled or half-applied.
    let previous = load_workspace_settings();
    persist_workspace_settings(&settings)?;
    #[cfg(not(target_os = "android"))]
    if let Err(e) = apply_global_capture_shortcut(&app, &settings) {
        let _ = persist_workspace_settings(&previous);
        let _ = apply_global_capture_shortcut(&app, &previous);
        return Err(e);
    }
    #[cfg(target_os = "android")]
    let _ = (&app, &previous);
    Ok(settings)
}

/// Desktop-only OS global shortcut registration (`tauri-plugin-global-shortcut`).
/// Unregisters any previously registered Jodd shortcuts first, then registers
/// `settings.global_capture_shortcut` when `global_capture_enabled` is true.
#[cfg(not(target_os = "android"))]
pub fn apply_global_capture_shortcut(
    app: &tauri::AppHandle,
    settings: &WorkspaceSettings,
) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if !settings.global_capture_enabled {
        return Ok(());
    }
    let chord = settings.global_capture_shortcut.trim();
    if chord.is_empty() {
        return Err("Enter a keyboard shortcut before enabling Global Quick Capture.".to_string());
    }
    gs.on_shortcut(chord, move |app_handle, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            crate::capture_commands::focus_main_window(app_handle);
            let _ = app_handle.emit(QUICK_CAPTURE_OPEN, ());
        }
    })
    .map_err(|e| {
        log!("global_shortcut: failed to register {chord:?}: {e}");
        format!(
            "Could not register shortcut \"{chord}\" — another app or the OS may already use it."
        )
    })?;
    log!("global_shortcut: registered {chord:?}");
    Ok(())
}
