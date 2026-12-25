//! Background AI jobs (spec 2026-12-14-background-ai-jobs-design). The runner
//! calls the same `run_*` bodies the commands do, passing `Some(&JobCtx)`, so
//! a job's note and its `done` state commit in one transaction.

pub mod android;
pub mod awake;
#[cfg(target_os = "macos")]
pub mod macos_terminate;
pub mod notify;
pub mod quit;
pub mod runner;

use crate::ai_commands::{AppendExtractArgs, AppendWorkflowArgs, ExtractArgs, WorkflowArgs};
use crate::db::{JobDone, JobRow, JobState};
use crate::ingest::run::IngestProgress;
use crate::ingest_commands::IngestArgs;
use crate::studio::run::StudioProgress;
use crate::studio_commands::StudioArgs;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// The event every job change sends: ids and state, never the label, the
/// input or the result (spec 2026-12-14 §6.2).
pub const EVENT: &str = "ai-jobs-changed";

/// What a job runs: one command's arguments. The tag is the spec's `kind`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobInput {
    Extract(ExtractArgs),
    Workflow(WorkflowArgs),
    AppendExtract(AppendExtractArgs),
    AppendWorkflow(AppendWorkflowArgs),
    Ingest(IngestArgs),
    Studio(StudioArgs),
}

impl JobInput {
    /// The `ai_jobs.kind` value, the same string as the serde tag.
    pub fn kind(&self) -> &'static str {
        match self {
            JobInput::Extract(_) => "extract",
            JobInput::Workflow(_) => "workflow",
            JobInput::AppendExtract(_) => "append_extract",
            JobInput::AppendWorkflow(_) => "append_workflow",
            JobInput::Ingest(_) => "ingest",
            JobInput::Studio(_) => "studio",
        }
    }

    pub fn account_id(&self) -> &str {
        match self {
            JobInput::Extract(a) => &a.account_id,
            JobInput::Workflow(a) => &a.account_id,
            JobInput::AppendExtract(a) => &a.account_id,
            JobInput::AppendWorkflow(a) => &a.account_id,
            JobInput::Ingest(a) => &a.account_id,
            JobInput::Studio(a) => &a.account_id,
        }
    }

    /// Text the user pasted or shared, which exists nowhere else. A note
    /// picked as the source is already saved, and Studio reads notes only.
    pub fn user_text(&self) -> Option<&str> {
        use crate::privacy::ai_scope::AiSource;
        let (source, text) = match self {
            JobInput::Extract(a) => (&a.source, a.source_text.as_str()),
            JobInput::Workflow(a) => (&a.source, a.source_text.as_str()),
            JobInput::AppendExtract(a) => (&a.source, a.source_text.as_str()),
            JobInput::AppendWorkflow(a) => (&a.source, a.source_text.as_str()),
            JobInput::Ingest(a) => (&a.source, a.context_text.as_str()),
            JobInput::Studio(_) => return None,
        };
        (matches!(source, AiSource::Pasted) && !text.trim().is_empty()).then_some(text)
    }
}

/// The job a run belongs to. `None` in its place means a plain command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobCtx {
    pub job_id: String,
    /// The states this path may finish the job from (`JobDone::from`).
    pub from: &'static [JobState],
    /// What `done` records beyond the note, when the path itself says
    /// something about it (`SAVED_WITHOUT_AI`).
    pub result_json: Option<&'static str>,
}

/// A job finished by "Save the text without AI" (ruling R23): Open runs no
/// suggestions for it, since that choice starts no AI call.
pub const SAVED_WITHOUT_AI: &str = r#"{"savedWithoutAi":true}"#;

impl JobCtx {
    /// The runner's run: finishes a `running` job.
    pub fn run(job_id: impl Into<String>) -> JobCtx {
        JobCtx { job_id: job_id.into(), from: crate::db::FROM_RUN, result_json: None }
    }

    /// A confirmed low-confidence preview: finishes a `needs_user` job.
    pub fn preview(job_id: impl Into<String>) -> JobCtx {
        JobCtx { job_id: job_id.into(), from: crate::db::FROM_PREVIEW, result_json: None }
    }

    /// "Save the text without AI": finishes a failed, stopped or interrupted
    /// job, marked `SAVED_WITHOUT_AI`.
    pub fn ended(job_id: impl Into<String>) -> JobCtx {
        JobCtx { job_id: job_id.into(), from: crate::db::FROM_ENDED, result_json: Some(SAVED_WITHOUT_AI) }
    }

    /// What the note writer records with the note: this job is done, and
    /// made `uuid` in `label`.
    pub fn done<'a>(&'a self, uuid: &'a str, label: &'a str) -> JobDone<'a> {
        JobDone { job_id: &self.job_id, result_uuid: uuid, result_label: label, result_json: self.result_json, from: self.from }
    }

    /// The same run, its note recorded as saved without AI (ruling R28): the
    /// dialog's "Save the text without AI" button.
    pub fn saving_without_ai(self) -> Self {
        JobCtx { result_json: Some(SAVED_WITHOUT_AI), ..self }
    }

    /// This finish is "Save the text without AI": from the jobs list
    /// (`JobCtx::ended`) or the dialog's button (`saving_without_ai`).
    pub fn saves_without_ai(&self) -> bool {
        self.result_json == Some(SAVED_WITHOUT_AI)
    }
}

/// A running job's progress, as the dialogs show it. Counts and a host, never
/// content. Held in memory only: it is never written to the database.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", content = "progress", rename_all = "snake_case")]
pub enum Progress {
    Ingest(IngestProgress),
    Studio(StudioProgress),
}

/// `Progress` as the frontend receives it.
pub type ProgressDto = Progress;

/// The `ai-jobs-changed` payload.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub id: String,
    pub account_id: String,
    /// The row's state; for a removed row, its last known state.
    pub state: JobState,
    pub progress: Option<ProgressDto>,
    /// The row is gone (removed by the user, or with its account): the list
    /// drops it (gotcha #6: a deletion needs a route to the screen too).
    pub removed: bool,
}

impl JobEvent {
    pub fn changed(id: impl Into<String>, account_id: impl Into<String>, state: JobState, progress: Option<ProgressDto>) -> JobEvent {
        JobEvent { id: id.into(), account_id: account_id.into(), state, progress, removed: false }
    }

    pub fn removed(id: impl Into<String>, account_id: impl Into<String>, state: JobState) -> JobEvent {
        JobEvent { id: id.into(), account_id: account_id.into(), state, progress: None, removed: true }
    }
}

/// One `removed` event per job of `account_id` that went with it.
pub(crate) fn removed_events(account_id: &str, jobs: &[(String, JobState)]) -> Vec<JobEvent> {
    jobs.iter().map(|(id, state)| JobEvent::removed(id.clone(), account_id, *state)).collect()
}

/// Tell the screen these jobs are gone: one `ai-jobs-changed` per id, with
/// `removed: true`. Called by `perform_account_removal` (both the immediate
/// removal and the worker's `pending_removal` completion go through it) and
/// by `remove_ai_job`.
pub(crate) fn emit_removed(app: &tauri::AppHandle, account_id: &str, jobs: &[(String, JobState)]) {
    use tauri::Emitter;
    for event in removed_events(account_id, jobs) {
        let _ = app.emit(EVENT, event);
    }
}

/// A row of the AI jobs list: `JobRow` without its input and form.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct JobDto {
    pub id: String,
    pub request_id: String,
    pub account_id: String,
    pub kind: String,
    pub state: JobState,
    pub label: String,
    pub result_uuid: Option<String>,
    pub result_label: Option<String>,
    pub result_json: Option<String>,
    pub message: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    /// The source is text the user pasted or shared (Remove asks first).
    pub has_user_text: bool,
    pub suggest_links: bool,
    pub progress: Option<ProgressDto>,
}

impl JobDto {
    pub fn from_row(row: JobRow, progress: Option<ProgressDto>) -> JobDto {
        let has_user_text = row
            .input_json
            .as_deref()
            .and_then(|j| serde_json::from_str::<JobInput>(j).ok())
            .is_some_and(|i| i.user_text().is_some());
        let JobRow { id, request_id, account_id, kind, state, label, input_json: _, form_json: _, result_uuid, result_label, result_json, message, created_at, finished_at, suggest_links } = row;
        JobDto { id, request_id, account_id, kind, state, label, result_uuid, result_label, result_json, message, created_at, finished_at, has_user_text, suggest_links, progress }
    }
}

/// Spec §5.4's texts.
pub const STOPPED: &str = "Stopped";
pub const SETTINGS_CHANGED: &str = "Stopped because AI or account settings changed";
pub const CHECK_PREVIEW: &str = "Check this before saving";
pub const READER_PAGE_GONE: &str = "Open this page again to read it";
pub const UNREADABLE_INPUT: &str = "Couldn't read what this job was asked to do. Start it again from its dialog.";

/// The AI-permission refusal, as `src/lib/aiConsent.ts`'s `isConsentRefusal`
/// matches it: anywhere in the text, behind any prefix.
pub fn needs_consent(msg: &str) -> bool {
    msg.contains(crate::llm::policy::AI_CONSENT_NEEDED)
}

/// A cancelled run, as `isCancelledError` in `src/lib/extract/helpers.ts`
/// reads it.
pub fn is_cancelled(msg: &str) -> bool {
    msg == "cancelled" || msg.ends_with(": cancelled")
}

/// Spec §6.2: a page the user opened in the private reader is not stored in
/// the job. If its copy is no longer in memory, the job must not fetch it the
/// ordinary way. Same links as `run_ingest` keeps (canonical, in the run).
pub fn lost_reader_page(a: &IngestArgs) -> bool {
    let Some(rendered) = a.rendered.as_deref().filter(|r| !r.is_empty()) else { return false };
    let urls = crate::ingest::urls::canonical_unique(&a.urls);
    let in_run = crate::ingest::links::plan_followed(&urls, a.followed.as_deref().unwrap_or_default())
        .map(|(all, _)| all)
        .unwrap_or(urls);
    let wanted: Vec<String> = crate::ingest::urls::canonical_unique(rendered)
        .into_iter()
        .filter(|u| in_run.contains(u))
        .collect();
    crate::ingest::render::cached(&wanted).len() < wanted.len()
}

/// The queue width: `max(1, max_concurrent − 1)`, so at the default limit of
/// 2 one slot stays free for Ask (spec §6.2).
pub fn queue_width(max_concurrent: usize) -> usize {
    max_concurrent.saturating_sub(1).max(1)
}

/// The runner's memory: progress, the ids the user stopped, the running
/// count, and the `Notify` that kicks the queue. Cheap to clone; every clone
/// is the same queue.
#[derive(Clone, Default)]
pub struct Jobs(Arc<JobsInner>);

#[derive(Default)]
struct JobsInner {
    mem: Mutex<Mem>,
    kick: tokio::sync::Notify,
}

#[derive(Default)]
struct Mem {
    progress: HashMap<String, Progress>,
    /// Ids the user stopped (`stop_ai_job`). Only these end as `stopped`.
    stopped: HashSet<String>,
    /// One token per running job, fired by a stop.
    stops: HashMap<String, CancellationToken>,
    running: usize,
    /// Held while `running > 0`: the computer does not idle-sleep (§7.1).
    awake: Option<awake::Awake>,
}

impl Jobs {
    /// Wake the runner. A kick with no one waiting is kept for the next wait.
    pub fn kick(&self) {
        self.0.kick.notify_one();
    }

    pub(crate) async fn kicked(&self) {
        self.0.kick.notified().await;
    }

    pub fn running(&self) -> usize {
        self.0.mem.lock().unwrap().running
    }

    /// A job starts: count it and give it a stop token, already fired if a
    /// stop arrived between the claim and now.
    pub(crate) fn begin(&self, id: &str) -> CancellationToken {
        let mut m = self.0.mem.lock().unwrap();
        m.running += 1;
        let token = CancellationToken::new();
        if m.stopped.contains(id) {
            token.cancel();
        }
        m.stops.insert(id.to_string(), token.clone());
        token
    }

    /// A job ended: forget everything held for it.
    pub(crate) fn end(&self, id: &str) {
        self.end_with(id, false);
    }

    /// A job goes back to the queue: release its slot, token and progress,
    /// but keep a user's Stop, so its next try stops before it runs.
    pub(crate) fn end_keeping_stop(&self, id: &str) {
        self.end_with(id, true);
    }

    fn end_with(&self, id: &str, keep_stop: bool) {
        let released = {
            let mut m = self.0.mem.lock().unwrap();
            m.running = m.running.saturating_sub(1);
            m.progress.remove(id);
            if !keep_stop {
                m.stopped.remove(id);
            }
            m.stops.remove(id);
            if m.running == 0 { m.awake.take() } else { None }
        };
        // The last run let go: the computer may sleep again (outside the lock).
        drop(released);
    }

    /// While a job runs, hold one `Awake` (spec §7.1, "Sleep"): made by
    /// `make` when the first job starts, dropped by `end` when none runs.
    pub(crate) fn hold_awake(&self, make: impl FnOnce() -> awake::Awake) {
        let mut m = self.0.mem.lock().unwrap();
        if m.running > 0 && m.awake.is_none() {
            m.awake = Some(make());
        }
    }

    /// Whether the computer is being kept awake now.
    #[cfg(test)]
    pub(crate) fn holding_awake(&self) -> bool {
        self.0.mem.lock().unwrap().awake.is_some()
    }

    /// The user's Stop: remember it, and fire the job's token if it runs.
    pub fn request_stop(&self, id: &str) {
        let mut m = self.0.mem.lock().unwrap();
        m.stopped.insert(id.to_string());
        if let Some(t) = m.stops.get(id) {
            t.cancel();
        }
    }

    /// Try again starts clean: a Stop that landed after the run ended is not
    /// carried into the next one.
    pub fn clear_stop(&self, id: &str) {
        self.0.mem.lock().unwrap().stopped.remove(id);
    }

    pub fn stop_requested(&self, id: &str) -> bool {
        self.0.mem.lock().unwrap().stopped.contains(id)
    }

    pub(crate) fn set_progress(&self, id: &str, p: Progress) {
        self.0.mem.lock().unwrap().progress.insert(id.to_string(), p);
    }

    pub fn progress(&self, id: &str) -> Option<Progress> {
        self.0.mem.lock().unwrap().progress.get(id).cloned()
    }
}

/// How many jobs run now (Tasks 8–10: the Android service, quit).
pub(crate) fn running_count(state: &crate::AppState) -> usize {
    state.jobs.running()
}

/// Nothing runs and nothing waits. A database error reads as "not empty", so
/// nothing that waits on this gives up on a job early.
pub(crate) fn queue_empty(state: &crate::AppState) -> bool {
    // By the rows too: a requeued job's row is `running` while its memory is released.
    running_count(state) == 0 && state.db.job_has_unfinished().map(|q| !q).unwrap_or(false)
}

/// The event for a job whose low-confidence preview was just saved: the row as
/// it now stands (`done`). `None` for no job, or one that is gone.
pub(crate) fn preview_confirmed_event(db: &crate::db::Db, job_id: Option<&str>) -> Option<JobEvent> {
    let row = db.job_get(job_id?).ok().flatten()?;
    Some(JobEvent::changed(row.id, row.account_id, row.state, None))
}

/// Tell the screen a job's preview was confirmed, or the badge keeps "needs
/// you" and Open fails on a job that already finished (gotcha #6).
pub(crate) fn announce_preview_confirmed(app: &tauri::AppHandle, db: &crate::db::Db, job_id: Option<&str>) {
    use tauri::Emitter;
    if let Some(ev) = preview_confirmed_event(db, job_id) {
        let _ = app.emit(EVENT, ev);
    }
}

/// `confirm_extract_preview` with a job id: the job must be the one waiting
/// on this preview — `needs_user`, and the preview's account.
pub(crate) fn check_preview_job(db: &crate::db::Db, job_id: &str, account_id: &str) -> Result<JobCtx, String> {
    let row = db.job_get(job_id).map_err(|e| e.to_string())?;
    match row {
        Some(r) if r.state == JobState::NeedsUser && r.account_id == account_id => {
            Ok(JobCtx::preview(job_id))
        }
        _ => Err("That AI job is not waiting for this preview anymore. Open it again from AI jobs.".into()),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::db::{Db, JobRow, JobState};

    /// A `running` job row for `account_id`, as the runner leaves it.
    pub(crate) fn running_job(db: &Db, id: &str, account_id: &str) -> super::JobCtx {
        db.job_insert(&JobRow {
            id: id.into(),
            request_id: format!("req-{id}"),
            account_id: account_id.into(),
            kind: "extract".into(),
            state: JobState::Running,
            label: "a job".into(),
            input_json: Some("{}".into()),
            form_json: None,
            result_uuid: None,
            result_label: None,
            result_json: None,
            message: None,
            created_at: 1_000,
            finished_at: None,
            suggest_links: false,
        })
        .unwrap();
        super::JobCtx::run(id)
    }

    /// The job is `done` and names `uuid` in `label`.
    pub(crate) fn assert_done(db: &Db, id: &str, uuid: &str, label: &str) {
        let row = db.job_get(id).unwrap().expect("the job row");
        assert_eq!(row.state, JobState::Done, "job {id}");
        assert_eq!(row.result_uuid.as_deref(), Some(uuid), "job {id}: the note's uuid");
        assert_eq!(row.result_label.as_deref(), Some(label), "job {id}: the note's folder");
    }

    /// A job that was never recorded (its account was removed mid-run).
    pub(crate) fn ghost() -> super::JobCtx {
        super::JobCtx::run("ghost")
    }
}

#[cfg(test)]
mod wire_tests {
    use super::JobInput;

    /// The JobInput each dialog sends, pinned on the frontend by
    /// `jobInputWire.test.ts` and `StudioModal.test.ts`. The tests' job bridge
    /// camelCases keys for the old commands, so it would hide a mismatch here:
    /// every kind must deserialize, and every key the dialog sends must come
    /// back out — an unknown key is dropped by serde, not refused.
    #[test]
    fn the_dialogs_job_inputs_deserialize() {
        let all: serde_json::Value = serde_json::from_str(include_str!("../../../src/lib/components/__fixtures__/jobInputs.json")).unwrap();
        let kinds = ["extract", "workflow", "append_extract", "append_workflow", "ingest", "studio"];
        let mut seen = std::collections::BTreeSet::new();
        for (name, sent) in all.as_object().unwrap().iter().filter(|(k, _)| !k.starts_with('_')) {
            let input: JobInput = serde_json::from_value(sent.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(input.kind(), sent["kind"].as_str().unwrap(), "{name}");
            seen.insert(input.kind());
            let back = serde_json::to_value(&input).unwrap();
            for (key, value) in sent.as_object().unwrap() {
                assert_eq!(&back[key], value, "{name}.{key} did not survive the round trip");
            }
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), { let mut k = kinds.to_vec(); k.sort(); k }, "every kind is pinned");
        // R28: the button's flag is read; an ingest without it is not without AI.
        let JobInput::Ingest(a) = serde_json::from_value(all["ingest_without_ai"].clone()).unwrap() else { panic!("ingest") };
        assert!(a.without_ai);
        let JobInput::Ingest(a) = serde_json::from_value(all["ingest"].clone()).unwrap() else { panic!("ingest") };
        assert!(!a.without_ai);
    }
}

#[cfg(test)]
mod preview_event_tests {
    use super::*;
    use crate::test_support::temp_db;

    /// Gotcha #6: a confirmed preview finishes its job in SQLite; the screen
    /// hears about it only through this event.
    #[test]
    fn a_confirmed_preview_names_its_job_in_the_state_it_now_has() {
        let db = temp_db();
        test_support::running_job(&db, "j1", "gmail:a@example.com");
        db.job_set_state_if("j1", JobState::Running, JobState::Done, None, None).unwrap();
        let ev = preview_confirmed_event(&db, Some("j1")).expect("an event");
        assert_eq!((ev.id.as_str(), ev.account_id.as_str(), ev.state, ev.removed), ("j1", "gmail:a@example.com", JobState::Done, false));
        assert!(preview_confirmed_event(&db, None).is_none());
        assert!(preview_confirmed_event(&db, Some("gone")).is_none());
    }

    #[test]
    fn confirm_extract_preview_announces_on_both_returns() {
        let src = include_str!("../ai_commands.rs");
        let start = src.find("pub fn confirm_extract_preview(").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert_eq!(body.matches("announce_preview_confirmed(").count(), 2, "append and create both tell the screen");
    }
}
