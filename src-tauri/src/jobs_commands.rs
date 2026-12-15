//! Tauri face of background AI jobs (spec 2026-12-14 §6.2): start, list,
//! stop, retry and remove a job, read its form for Open, save its text
//! without AI, and the app's executor, which runs a job through the same
//! `run_*` bodies the commands use. The queue itself is `jobs::runner`.

use std::sync::Arc;
use std::time::Duration;

use tauri::{Emitter, Manager, State};

use crate::capture_commands::{append_capture_to_note_for_job, typed_capture, write_capture_note_for_job};
use crate::db::{self, JobState};
use crate::jobs::runner::{self, Executor, Run, RunFuture, Runner, Stopped};
use crate::jobs::{JobCtx, JobDto, JobEvent, JobInput, Progress, EVENT, UNREADABLE_INPUT};
use crate::{AppState, ExtractedNoteDto};

/// How long a job refused admission (the slot was taken outside the queue)
/// waits before it goes back to the queue.
const REQUEUE_AFTER: Duration = Duration::from_secs(2);
/// How often a stopped job's run is looked for in `in_flight_extracts` until
/// its `run_*` has registered it.
const STOP_POLL: Duration = Duration::from_millis(100);

fn emit(app: &tauri::AppHandle, event: JobEvent) {
    let _ = app.emit(EVENT, event);
}

fn emit_row(app: &tauri::AppHandle, row: &db::JobRow) {
    emit(app, JobEvent::changed(row.id.clone(), row.account_id.clone(), row.state, None));
}

/// Record a job and return its id at once; the queue runs it.
#[tauri::command]
pub fn start_ai_job(input: JobInput, form_json: String, label: String, suggest_links: bool, state: State<'_, AppState>) -> Result<String, String> {
    let row = runner::start(&state.db, &state.jobs, &input, form_json, label, suggest_links)?;
    crate::log!("ai jobs: queued {} ({})", row.id, row.kind);
    // Android: the service starts on this tap or not at all (API 31+ refuses
    // a start from the background), and covers the queue behind it.
    crate::jobs::android::service_start(&state.app_handle);
    emit_row(&state.app_handle, &row);
    Ok(row.id)
}

/// Every job, newest first, without its input or form. Prunes first.
#[tauri::command]
pub fn list_ai_jobs(state: State<'_, AppState>) -> Result<Vec<JobDto>, String> {
    runner::list(&state.db, &state.jobs, db::now_ms())
}

/// What the dialog showed, for Open and refill. Nothing else reads it.
#[tauri::command]
pub fn get_ai_job_form(id: String, state: State<'_, AppState>) -> Result<Option<String>, String> {
    Ok(state.db.job_get(&id).map_err(|e| e.to_string())?.and_then(|r| r.form_json))
}

/// The user's Stop: a waiting job is `stopped` without running; a running
/// one is cancelled as `cancel_extraction` cancels a dialog's run.
#[tauri::command]
pub fn stop_ai_job(id: String, state: State<'_, AppState>) -> Result<(), String> {
    match runner::stop(&state.db, &state.jobs, &id)? {
        Stopped::BeforeStart => {
            crate::log!("ai jobs: stopped {id} before it started");
            if let Ok(Some(row)) = state.db.job_get(&id) {
                emit_row(&state.app_handle, &row);
            }
        }
        Stopped::Running { request_id } => {
            let cancelled = crate::ai_commands::cancel_in_flight(&state.in_flight_extracts, &request_id);
            crate::log!("ai jobs: stop {id} (request_id={request_id}, cancelled now: {cancelled})");
        }
        Stopped::Nothing => {}
    }
    Ok(())
}

/// Try again: the same input, a new request id, back in the queue.
#[tauri::command]
pub fn retry_ai_job(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let row = runner::retry(&state.db, &state.jobs, &id)?;
    crate::log!("ai jobs: try again {id} (request_id={})", row.request_id);
    crate::jobs::android::service_start(&state.app_handle);
    emit_row(&state.app_handle, &row);
    Ok(())
}

/// Remove a job and everything it holds. A running job is refused.
#[tauri::command]
pub fn remove_ai_job(id: String, state: State<'_, AppState>) -> Result<(), String> {
    if let Some(gone) = runner::remove(&state.db, &id)? {
        crate::log!("ai jobs: removed {id}");
        crate::jobs::emit_removed(&state.app_handle, &gone.account_id, &[(gone.id, gone.state)]);
    }
    Ok(())
}

/// "Save the text without AI" (spec §6.5): the job's own text, as the
/// no-AI Save would file it, and the job is `done` in the same transaction.
#[tauri::command]
pub fn save_ai_job_text(id: String, state: State<'_, AppState>) -> Result<ExtractedNoteDto, String> {
    let account_id = state
        .db
        .job_get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("That AI job no longer exists.")?
        .account_id;
    // Refuse a write this account can't accept BEFORE SQLite, as the no-AI
    // Save does. See `refuse_write`.
    crate::refuse_write(&state, &account_id, crate::backend::Write::Notes)?;
    let backend_kind = crate::capture_commands::active_backend(&state, &account_id)?;
    let can_create = crate::account_can_create_folders(&state, &account_id);
    let saved = save_job_text(&state.db, &id, backend_kind, can_create)?;
    crate::log!("ai jobs: saved the text of {id} as note uuid={} in {}", saved.uuid, saved.label);
    if let Ok(Some(row)) = state.db.job_get(&id) {
        emit_row(&state.app_handle, &row);
    }
    Ok(saved)
}

/// `save_ai_job_text` past its account gates, free of `AppState`. Only a
/// job that ended without a note, and only text the user pasted or shared.
pub(crate) fn save_job_text(
    db: &db::Db,
    id: &str,
    backend_kind: crate::accounts::BackendKind,
    can_create_folders: bool,
) -> Result<ExtractedNoteDto, String> {
    let row = db.job_get(id).map_err(|e| e.to_string())?.ok_or("That AI job no longer exists.")?;
    if !matches!(row.state, JobState::Failed | JobState::Stopped | JobState::Interrupted) {
        return Err("Only a stopped, failed or interrupted job's text can be saved.".into());
    }
    let input: JobInput = row
        .input_json
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok())
        .ok_or(UNREADABLE_INPUT)?;
    let text = input.user_text().ok_or("This job holds no text of yours to save.")?;
    let capture = typed_capture(text)?;
    let job = JobCtx::ended(id);
    let account_id = input.account_id();
    let new_note = |title: Option<&str>| {
        write_capture_note_for_job(db, account_id, backend_kind, can_create_folders, &capture, title, None, Some(&job))
    };
    let stamp = || chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    match &input {
        JobInput::Extract(a) => new_note(a.title_override.as_deref()),
        JobInput::Workflow(a) => new_note(a.title_override.as_deref()),
        JobInput::Ingest(a) => new_note(a.title_override.as_deref()),
        JobInput::AppendExtract(a) => append_capture_to_note_for_job(db, account_id, &a.target_uuid, &capture, &stamp(), Some(&job)),
        JobInput::AppendWorkflow(a) => append_capture_to_note_for_job(db, account_id, &a.target_uuid, &capture, &stamp(), Some(&job)),
        JobInput::Studio(_) => Err("This job holds no text of yours to save.".into()),
    }
}

/// The app's executor: a job runs through the same `run_*` body its command
/// calls, with `Some(&JobCtx)`. Every gate is in there, in order, and so is
/// the `in_flight_extracts` registration under the run's `request_id`.
pub(crate) struct AppExecutor {
    app: tauri::AppHandle,
}

impl Executor for AppExecutor {
    fn execute(&self, input: JobInput, run: Run) -> RunFuture<'_> {
        Box::pin(async move {
            let state = self.app.state::<AppState>();
            tokio::select! {
                r = execute_input(&state, input, &run) => r,
                () = follow_stop(&state, &run) => Err("cancelled".into()),
            }
        })
    }

    fn max_concurrent(&self) -> usize {
        crate::llm::budget::get_ai_limits()
            .map(|s| s.max_concurrent)
            .unwrap_or_else(|_| crate::llm::budget::Settings::default().max_concurrent)
    }

    fn changed(&self, event: JobEvent) {
        emit(&self.app, event);
    }

    fn queue_empty(&self) {
        crate::jobs::android::service_stop(&self.app);
        // A pending "Finish, then quit" (desktop) leaves now.
        crate::jobs::quit::on_queue_empty(&self.app);
    }

    fn note_ready(&self) {
        crate::jobs::notify::ready(&self.app);
    }

    fn keep_awake(&self) -> crate::jobs::awake::Awake {
        crate::jobs::awake::Awake::hold(&self.app)
    }
}

async fn execute_input(state: &State<'_, AppState>, input: JobInput, run: &Run) -> Result<(), String> {
    let job = Some(&run.job);
    let request_id = run.request_id.as_str();
    match input {
        JobInput::Extract(a) => crate::ai_commands::run_extract(state, a, request_id, job).await.map(drop),
        JobInput::Workflow(a) => crate::ai_commands::run_workflow(state, a, request_id, job).await.map(drop),
        JobInput::AppendExtract(a) => crate::ai_commands::run_append_extract(state, a, request_id, job).await.map(drop),
        JobInput::AppendWorkflow(a) => crate::ai_commands::run_append_workflow(state, a, request_id, job).await.map(drop),
        JobInput::Ingest(a) => crate::ingest_commands::run_ingest(state, a, request_id, job, &|p| (run.progress)(Progress::Ingest(p))).await.map(drop),
        JobInput::Studio(a) => crate::studio_commands::run_studio(state, a, request_id, job, &|p| (run.progress)(Progress::Studio(p))).await.map(drop),
    }
}

/// After the user's Stop, cancel the run's request as `cancel_extraction`
/// does, and keep doing so: a Stop that lands before `run_*` has registered
/// its token would otherwise be lost. Never completes on its own; the run
/// ends with "cancelled" and this future is dropped with it.
async fn follow_stop(state: &AppState, run: &Run) {
    run.stop.cancelled().await;
    loop {
        crate::ai_commands::cancel_in_flight(&state.in_flight_extracts, &run.request_id);
        tokio::time::sleep(STOP_POLL).await;
    }
}

/// Android's time limit for the foreground service ran out (`onTimeout`,
/// spec §7.2): every queued or running job is interrupted, each change goes
/// to the screen (gotcha #6), and the service stops. Called from the plugin's
/// `serviceTimeout` event on the Rust side, so it does not depend on the
/// webview running then.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn interrupt_jobs(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    match runner::interrupt(&state.db, &state.jobs) {
        Ok(rows) => {
            crate::log!("ai jobs: Android's time limit for the service ran out; {} job(s) interrupted", rows.len());
            for row in &rows {
                emit_row(app, row);
            }
        }
        Err(e) => crate::log!("ai jobs: could not interrupt jobs at the service's time limit: {e}"),
    }
    crate::jobs::android::service_stop(app);
}

/// Launch (spec §6.3): after the cache opened and only if it is not locked
/// (gotcha #44), nothing is running, so every queued or running row becomes
/// interrupted; nothing is restarted. Then old rows go, with their input.
pub(crate) fn recover_at_launch(db: &db::Db) {
    match db.job_interrupt_unfinished() {
        Ok(0) => {}
        Ok(n) => crate::log!("ai jobs: {n} job(s) did not finish before Jodd closed"),
        Err(e) => crate::log!("ai jobs: could not mark unfinished jobs: {e}"),
    }
    if let Err(e) = db.job_prune(db::now_ms()) {
        crate::log!("ai jobs: could not prune old jobs: {e}");
    }
}

/// Start the queue's one task. After `recover_at_launch`.
pub(crate) fn spawn_runner(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let runner = Arc::new(Runner {
        db: state.db.clone(),
        jobs: state.jobs.clone(),
        exec: Arc::new(AppExecutor { app: app.clone() }),
        requeue_after: REQUEUE_AFTER,
        idle_wake: runner::IDLE_WAKE,
    });
    tauri::async_runtime::spawn(runner.run());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::test_support::running_job;
    use crate::test_support::temp_db;

    fn job_with(db: &db::Db, id: &str, state: JobState, input: &JobInput) {
        let row = db::JobRow {
            id: id.into(),
            request_id: format!("req-{id}"),
            account_id: input.account_id().into(),
            kind: input.kind().into(),
            state,
            label: "a job".into(),
            input_json: Some(serde_json::to_string(input).unwrap()),
            form_json: Some("{}".into()),
            result_uuid: None,
            result_label: None,
            result_json: None,
            message: Some("m".into()),
            created_at: 1_000,
            finished_at: None,
            suggest_links: false,
        };
        db.job_insert(&row).unwrap();
    }

    fn pasted(text: &str) -> JobInput {
        JobInput::Extract(crate::ai_commands::ExtractArgs {
            account_id: "a".into(),
            source_text: text.into(),
            source: crate::privacy::ai_scope::AiSource::Pasted,
            title_override: Some("Kept".into()),
        })
    }

    #[test]
    fn saving_a_failed_jobs_text_writes_it_and_finishes_the_job() {
        let db = temp_db();
        job_with(&db, "j", JobState::Failed, &pasted("my pasted words"));
        let saved = save_job_text(&db, "j", crate::accounts::BackendKind::Gmail, true).unwrap();
        let note = db.get(&saved.uuid, "a").unwrap().expect("the note");
        assert_eq!(note.title, "Kept");
        assert!(note.body_html.contains("my pasted words"));
        crate::jobs::test_support::assert_done(&db, "j", &saved.uuid, &saved.label);
    }

    /// Ruling R23: a note saved without AI is marked so, and Open (the
    /// store) runs no suggestions for it — "Save the text without AI"
    /// starts no AI call (spec §9).
    #[test]
    fn saving_without_ai_marks_the_job_saved_without_ai() {
        let db = temp_db();
        job_with(&db, "j", JobState::Stopped, &pasted("my words"));
        save_job_text(&db, "j", crate::accounts::BackendKind::Gmail, true).unwrap();
        let row = db.job_get("j").unwrap().unwrap();
        assert_eq!(row.result_json.as_deref(), Some(r#"{"savedWithoutAi":true}"#));

        db.insert_local_new(&crate::test_support::note("a", "t").title("T").body("<div>T</div>").build(), &crate::provenance::Actor::test()).unwrap();
        let append = JobInput::AppendExtract(crate::ai_commands::AppendExtractArgs {
            account_id: "a".into(),
            target_uuid: "t".into(),
            source_text: "more words".into(),
            source: crate::privacy::ai_scope::AiSource::Pasted,
        });
        job_with(&db, "k", JobState::Failed, &append);
        save_job_text(&db, "k", crate::accounts::BackendKind::Gmail, true).unwrap();
        assert_eq!(db.job_get("k").unwrap().unwrap().result_json.as_deref(), Some(r#"{"savedWithoutAi":true}"#));
    }

    #[test]
    fn saving_appends_an_append_jobs_text_to_its_target() {
        let db = temp_db();
        db.insert_local_new(&crate::test_support::note("a", "t").title("T").body("<div>T</div>").build(), &crate::provenance::Actor::test()).unwrap();
        let input = JobInput::AppendExtract(crate::ai_commands::AppendExtractArgs {
            account_id: "a".into(),
            target_uuid: "t".into(),
            source_text: "appended words".into(),
            source: crate::privacy::ai_scope::AiSource::Pasted,
        });
        job_with(&db, "j", JobState::Interrupted, &input);
        let saved = save_job_text(&db, "j", crate::accounts::BackendKind::Gmail, true).unwrap();
        assert_eq!(saved.uuid, "t");
        assert!(db.get("t", "a").unwrap().unwrap().body_html.contains("appended words"));
        assert_eq!(db.job_get("j").unwrap().unwrap().state, JobState::Done);
    }

    #[test]
    fn saving_text_is_refused_unless_the_job_ended_without_a_note_and_holds_user_text() {
        let db = temp_db();
        for (id, state) in [("q", JobState::Queued), ("n", JobState::NeedsUser), ("d", JobState::Done)] {
            job_with(&db, id, state, &pasted("words"));
            assert!(save_job_text(&db, id, crate::accounts::BackendKind::Gmail, true).is_err(), "{id}");
        }
        running_job(&db, "r", "a");
        assert!(save_job_text(&db, "r", crate::accounts::BackendKind::Gmail, true).is_err());
        let note_source = JobInput::Extract(crate::ai_commands::ExtractArgs {
            account_id: "a".into(),
            source_text: "<p>already a note</p>".into(),
            source: crate::privacy::ai_scope::AiSource::Note { uuid: "x".into() },
            title_override: None,
        });
        job_with(&db, "note", JobState::Failed, &note_source);
        assert_eq!(
            save_job_text(&db, "note", crate::accounts::BackendKind::Gmail, true).unwrap_err(),
            "This job holds no text of yours to save."
        );
        assert!(save_job_text(&db, "missing", crate::accounts::BackendKind::Gmail, true).is_err());
        assert!(db.list_notes("a").unwrap().is_empty(), "nothing was written");
    }

    /// The real executor is thin: each kind goes through its `run_*` body
    /// (which holds every gate, the in-flight registration and the job's
    /// one-transaction write) with the job. Pinned by source, since no test
    /// can build an `AppState` (Ruling R9/R10).
    #[test]
    fn the_app_executor_runs_each_kind_through_its_command_body() {
        let src = include_str!("jobs_commands.rs");
        let body = crate::test_support::extract_fn_body(src, "async fn execute_input(");
        for call in [
            "crate::ai_commands::run_extract(state, a, request_id, job)",
            "crate::ai_commands::run_workflow(state, a, request_id, job)",
            "crate::ai_commands::run_append_extract(state, a, request_id, job)",
            "crate::ai_commands::run_append_workflow(state, a, request_id, job)",
            "crate::ingest_commands::run_ingest(state, a, request_id, job,",
            "crate::studio_commands::run_studio(state, a, request_id, job,",
        ] {
            assert!(body.contains(call), "execute_input must call {call}");
        }
        assert!(body.contains("let job = Some(&run.job);"));
        // The runner registers nothing in `in_flight_extracts`: `run_*` does,
        // and a second token under the same id would replace the run's own.
        let runner = include_str!("jobs/runner.rs");
        let runner_code = &runner[..runner.find("#[cfg(test)]").unwrap()];
        for code in [runner_code, &src[..src.find("#[cfg(test)]").unwrap()]] {
            assert!(!code.contains("in_flight_extracts.lock().unwrap().insert("), "only run_* registers a request");
        }
        // Stop cancels exactly as `cancel_extraction` does.
        let stop = crate::test_support::extract_fn_body(src, "pub fn stop_ai_job(");
        let (record, cancel) = (stop.find("runner::stop(").unwrap(), stop.find("cancel_in_flight(&state.in_flight_extracts").unwrap());
        assert!(record < cancel, "the stop is recorded before the run is cancelled");
        let cancel_extraction = crate::test_support::extract_fn_body(include_str!("ai_commands.rs"), "pub fn cancel_extraction(");
        assert!(cancel_extraction.contains("cancel_in_flight(&state.in_flight_extracts, &request_id)"));
        let follow = crate::test_support::extract_fn_body(src, "async fn follow_stop(");
        assert!(follow.contains("cancel_in_flight(&state.in_flight_extracts, &run.request_id)"));
    }

    /// `save_ai_job_text` keeps the no-AI Save's gates, before SQLite.
    #[test]
    fn saving_a_jobs_text_checks_the_account_first() {
        let body = crate::test_support::extract_fn_body(include_str!("jobs_commands.rs"), "pub fn save_ai_job_text(");
        let refuse = body.find("refuse_write(&state, &account_id, crate::backend::Write::Notes)").unwrap();
        let active = body.find("active_backend(&state, &account_id)").unwrap();
        let write = body.find("save_job_text(").unwrap();
        assert!(refuse < active && active < write);
    }
}
