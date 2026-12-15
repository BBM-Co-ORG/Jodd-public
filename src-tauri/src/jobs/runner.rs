//! The background AI jobs queue (spec 2026-12-14 §6.2–§6.4).
//!
//! One loop waits on `Jobs`' `Notify`. While fewer than
//! `queue_width(max_concurrent)` jobs run, it claims the oldest `queued` row
//! (`Db::job_start_next`) and spawns it. A job runs through an `Executor`:
//! the app's executor calls the same `run_*` bodies the commands call
//! (`jobs_commands::AppExecutor`), which hold every gate and register their
//! own `request_id` in `in_flight_extracts`; the runner registers nothing
//! there. Tests drive this loop with a fake executor on a temp database.
//!
//! The note and the job's `done` state are written together by the note
//! writer (§6.3), so a successful run needs nothing more here. Every other
//! outcome is mapped by `settle_error`. Progress lives in memory and goes out
//! as events; it is never written.

use super::{
    is_cancelled, lost_reader_page, needs_consent, queue_width, JobCtx, JobDto, JobEvent, JobInput, Jobs,
    Progress, CHECK_PREVIEW, READER_PAGE_GONE, SETTINGS_CHANGED, STOPPED, UNREADABLE_INPUT,
};
use crate::db::{Db, JobRow, JobState};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// One run of a job, as the executor receives it.
pub(crate) struct Run {
    pub job: JobCtx,
    /// This try's id: receipts, admission and `cancel_extraction` match it.
    pub request_id: String,
    /// Fired by the user's Stop. The executor makes the run's own
    /// cancellation follow it.
    pub stop: CancellationToken,
    /// Updates memory and sends the event. Never touches the database.
    pub progress: Arc<dyn Fn(Progress) + Send + Sync>,
}

pub(crate) type RunFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// What runs a job, and where its events go.
pub(crate) trait Executor: Send + Sync + 'static {
    /// Run `input`. `Ok` means the note was written, and with it the job's
    /// `done` state. `Err` carries the run's error text unchanged.
    fn execute(&self, input: JobInput, run: Run) -> RunFuture<'_>;
    /// The AI concurrency limit (`llm::budget`'s `max_concurrent`).
    fn max_concurrent(&self) -> usize;
    /// Send `ai-jobs-changed`.
    fn changed(&self, event: JobEvent);
    /// Nothing runs and nothing waits (Android stops its service here).
    /// Said on every look at an empty queue, so it must be cheap to repeat.
    fn queue_empty(&self);
    /// A job reached `done` by this run (the system notice, desktop only).
    /// Must not block: the runner does not wait for it.
    fn note_ready(&self) {}
    /// A hold on the computer's idle sleep, taken when the first job starts
    /// and dropped when none runs (`Jobs::hold_awake`).
    fn keep_awake(&self) -> super::awake::Awake {
        super::awake::Awake::none()
    }
}

pub(crate) struct Runner<E: Executor> {
    pub db: Arc<Db>,
    pub jobs: Jobs,
    pub exec: Arc<E>,
    /// How long a job refused admission waits before it goes back to the
    /// queue, so a held slot is not hammered.
    pub requeue_after: Duration,
    /// The longest the loop sleeps without a kick.
    pub idle_wake: Duration,
}

/// The longest the queue sleeps without a kick (fix round 1, minor 5).
pub(crate) const IDLE_WAKE: Duration = Duration::from_secs(30);
/// A run that returned without its note and without an error.
pub(crate) const NO_NOTE: &str = "Finished without a note";
/// The run's ending could not be recorded as it was.
pub(crate) const RECORD_FAILED: &str = "Couldn't record how this job ended. Try again.";
/// The run stopped on a fault inside Jodd.
pub(crate) const RAN_ABNORMALLY: &str = "Something went wrong inside Jodd while making this note. Try again.";

/// How a run that did not succeed ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Settle {
    /// Back to `queued` with the same request id: admission refused, nothing
    /// was spent.
    Requeue,
    /// Into `state`, with the row's message and, for a preview, its JSON.
    To { state: JobState, message: String, result_json: Option<String> },
}

impl Settle {
    fn to(state: JobState, message: &str) -> Settle {
        Settle::To { state, message: message.to_string(), result_json: None }
    }
}

/// Map a run's error (spec §5.4, §6.4). The user's Stop is decided before
/// this, from the stop set: any other cancellation is a settings change.
pub(crate) fn settle_error(msg: &str) -> Settle {
    if is_cancelled(msg) {
        return Settle::to(JobState::Failed, SETTINGS_CHANGED);
    }
    if msg == crate::llm::budget::CONCURRENCY_REFUSAL {
        return Settle::Requeue;
    }
    if let Some(preview) = crate::ai_commands::parse_low_confidence_preview(msg) {
        return Settle::To {
            state: JobState::NeedsUser,
            message: CHECK_PREVIEW.to_string(),
            result_json: serde_json::to_string(&preview).ok(),
        };
    }
    if needs_consent(msg) {
        return Settle::to(JobState::NeedsUser, msg);
    }
    Settle::to(JobState::Failed, msg)
}

impl<E: Executor> Runner<E> {
    /// The queue loop. Never returns. Besides kicks, it looks again every
    /// `IDLE_WAKE`, so a database error in `start_ready` cannot strand a
    /// queued job until the next kick.
    pub(crate) async fn run(self: Arc<Self>) {
        loop {
            self.start_ready();
            tokio::select! {
                () = self.jobs.kicked() => {}
                () = tokio::time::sleep(self.idle_wake) => {}
            }
        }
    }

    /// Start queued jobs while there is room. Returns how many started.
    pub(crate) fn start_ready(self: &Arc<Self>) -> usize {
        let mut started = 0;
        while self.jobs.running() < queue_width(self.exec.max_concurrent()) {
            let row = match self.db.job_start_next() {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(e) => {
                    crate::log!("ai jobs: could not take the next job: {e}");
                    break;
                }
            };
            let stop = self.jobs.begin(&row.id);
            self.jobs.hold_awake(|| self.exec.keep_awake());
            let guard = Release { jobs: self.jobs.clone(), id: row.id.clone(), keep_stop: false, released: false };
            self.exec.changed(JobEvent::changed(row.id.clone(), row.account_id.clone(), JobState::Running, None));
            tokio::spawn(self.clone().run_one(row, stop, guard));
            started += 1;
        }
        // Empty by the rows, not only by memory: a requeued job has let go of
        // its memory while its row is still `running` (see `requeue`). A
        // database error reads as "not empty".
        if self.jobs.running() == 0 && matches!(self.db.job_has_unfinished(), Ok(false)) {
            self.exec.queue_empty();
        }
        started
    }

    async fn run_one(self: Arc<Self>, row: JobRow, stop: CancellationToken, mut guard: Release) {
        let id = row.id.clone();
        let settle = self.attempt(&row, stop).await;
        let unsettled = settle.is_none();
        match settle {
            Some(Settle::Requeue) => self.requeue(&row, &mut guard).await,
            Some(Settle::To { state, message, result_json }) => {
                // Let go of this run's memory BEFORE the row leaves `running`:
                // after that a Try again can re-claim it at a width of 2 or
                // more, and a later release would clear the new run's stop
                // token and progress.
                guard.release();
                if let Err(e) = self.db.job_set_state_if(&id, JobState::Running, state, Some(&message), result_json.as_deref()) {
                    crate::log!("ai jobs: could not record how job {id} ended: {e}");
                    self.fail_if_running(&id, RECORD_FAILED);
                }
            }
            None => {}
        }
        // A row must never stay `running`: a run that returned `Ok` without
        // its writer finishing the job (or anything else that left it) ends
        // here. A no-op when a writer set `done`, the row moved on, or is gone.
        // Only when the run itself settled nothing: a settled row may already be
        // a re-claimed Try again, which this run must not fail.
        if unsettled && !guard.keep_stop {
            self.fail_if_running(&id, NO_NOTE);
        }
        guard.release();
        match self.db.job_get(&id) {
            Ok(Some(now)) => {
                let done = now.state == JobState::Done;
                self.exec.changed(JobEvent::changed(id, now.account_id, now.state, None));
                if done {
                    self.exec.note_ready();
                }
            }
            // Removed with its account, or by the user: the remover told the screen.
            Ok(None) => {}
            Err(e) => {
                crate::log!("ai jobs: could not read job {id} after its run: {e}");
                // The screen cannot be told the state it cannot be read: say
                // "changed" with an ended state so the store re-reads the list.
                self.exec.changed(JobEvent::changed(id, row.account_id.clone(), JobState::Interrupted, None));
            }
        }
        // `guard` drops here and kicks the queue.
    }

    fn fail_if_running(&self, id: &str, message: &str) {
        if let Err(e) = self.db.job_set_state_if(id, JobState::Running, JobState::Failed, Some(message), None) {
            crate::log!("ai jobs: could not mark job {id} failed: {e}");
        }
    }

    /// Admission refused: wait, then back to the queue with the same request
    /// id and place. Still `running` while it waits, so nothing re-claims it.
    /// The memory is released BEFORE the row is queued again, so a re-claim
    /// at a width of 2 or more never has its stop token or progress cleared
    /// by this run's end; a user's Stop is kept for the next try.
    async fn requeue(&self, row: &JobRow, guard: &mut Release) {
        let id = &row.id;
        tokio::time::sleep(self.requeue_after).await;
        if self.jobs.stop_requested(id) {
            if let Err(e) = self.db.job_set_state_if(id, JobState::Running, JobState::Stopped, Some(STOPPED), None) {
                crate::log!("ai jobs: could not record how job {id} ended: {e}");
                self.fail_if_running(id, RECORD_FAILED);
            }
            return;
        }
        guard.keep_stop = true;
        guard.release();
        match self.db.job_set_state_if(id, JobState::Running, JobState::Queued, None, None) {
            Ok(_) => {}
            Err(e) => {
                crate::log!("ai jobs: could not put job {id} back in the queue: {e}");
                self.fail_if_running(id, RECORD_FAILED);
            }
        }
    }

    /// Run the job once. `None` when the run succeeded (the note writer
    /// already set `done`).
    async fn attempt(&self, row: &JobRow, stop: CancellationToken) -> Option<Settle> {
        if self.jobs.stop_requested(&row.id) {
            return Some(Settle::to(JobState::Stopped, STOPPED));
        }
        let Some(input) = row.input_json.as_deref().and_then(|j| serde_json::from_str::<JobInput>(j).ok()) else {
            return Some(Settle::to(JobState::Failed, UNREADABLE_INPUT));
        };
        if let JobInput::Ingest(a) = &input {
            if lost_reader_page(a) {
                return Some(Settle::to(JobState::NeedsUser, READER_PAGE_GONE));
            }
        }
        let progress = {
            let (jobs, exec, id, account_id) = (self.jobs.clone(), self.exec.clone(), row.id.clone(), row.account_id.clone());
            Arc::new(move |p: Progress| {
                jobs.set_progress(&id, p.clone());
                exec.changed(JobEvent::changed(id.clone(), account_id.clone(), JobState::Running, Some(p)));
            })
        };
        let run = Run { job: JobCtx::run(row.id.clone()), request_id: row.request_id.clone(), stop, progress };
        // Its own task, so a panic in a run ends this job, not the runner's
        // bookkeeping. The job's admission counts as a job's, so Ask can say
        // so at a limit of 1.
        let exec = self.exec.clone();
        let result = tokio::spawn(async move { crate::llm::budget::as_job(exec.execute(input, run)).await }).await;
        let result = match result {
            Ok(r) => r,
            Err(e) => {
                crate::log!("ai jobs: job {} ended abnormally ({})", row.id, if e.is_panic() { "panicked" } else { "cancelled" });
                return Some(Settle::to(JobState::Failed, RAN_ABNORMALLY));
            }
        };
        match result {
            Ok(()) => None,
            // Only the user's Stop is `stopped` (§6.4), whatever the run said.
            Err(_) if self.jobs.stop_requested(&row.id) => Some(Settle::to(JobState::Stopped, STOPPED)),
            Err(m) => Some(settle_error(&m)),
        }
    }
}

/// A run's hold on the queue's memory. Released once — by the run, or by
/// this guard's drop if the run never got there — and always kicks the
/// queue when it goes, so a panic or early return cannot leak the running
/// count or stall the queue.
pub(crate) struct Release {
    jobs: Jobs,
    id: String,
    /// A requeued job keeps a user's Stop for its next try.
    keep_stop: bool,
    released: bool,
}

impl Release {
    fn release(&mut self) {
        if !self.released {
            self.released = true;
            if self.keep_stop {
                self.jobs.end_keeping_stop(&self.id);
            } else {
                self.jobs.end(&self.id);
            }
        }
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        self.release();
        self.jobs.kick();
    }
}

/// `start_ai_job`: record a `queued` row and kick the queue. Returns the row.
pub(crate) fn start(db: &Db, jobs: &Jobs, input: &JobInput, form_json: String, label: String, suggest_links: bool) -> Result<JobRow, String> {
    let row = JobRow {
        id: uuid::Uuid::new_v4().to_string(),
        request_id: uuid::Uuid::new_v4().to_string(),
        account_id: input.account_id().to_string(),
        kind: input.kind().to_string(),
        state: JobState::Queued,
        label,
        input_json: Some(serde_json::to_string(input).map_err(|e| e.to_string())?),
        form_json: Some(form_json),
        result_uuid: None,
        result_label: None,
        result_json: None,
        message: None,
        created_at: crate::db::now_ms(),
        finished_at: None,
        suggest_links,
    };
    db.job_insert(&row).map_err(|e| e.to_string())?;
    jobs.kick();
    Ok(row)
}

/// What `stop` did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// It had not started: now `stopped`, nothing ran.
    BeforeStart,
    /// It runs: the stop is recorded and its token fired. The caller cancels
    /// the run's `request_id` as `cancel_extraction` does.
    Running { request_id: String },
    /// It had already ended.
    Nothing,
}

/// `stop_ai_job`'s queue half.
pub(crate) fn stop(db: &Db, jobs: &Jobs, id: &str) -> Result<Stopped, String> {
    let row = db.job_get(id).map_err(|e| e.to_string())?.ok_or_else(gone)?;
    if row.state == JobState::Queued
        && db.job_set_state_if(id, JobState::Queued, JobState::Stopped, Some(STOPPED), None).map_err(|e| e.to_string())?
    {
        // The queue looks now: if that was the last job, it is empty, and
        // Android's service stops at once rather than at the next idle look.
        jobs.kick();
        return Ok(Stopped::BeforeStart);
    }
    // Claimed between the read and the change: it runs now.
    let row = db.job_get(id).map_err(|e| e.to_string())?.ok_or_else(gone)?;
    if row.state != JobState::Running {
        return Ok(Stopped::Nothing);
    }
    jobs.request_stop(id);
    Ok(Stopped::Running { request_id: row.request_id })
}

/// `retry_ai_job`: the same input under a new request id, back in the queue.
pub(crate) fn retry(db: &Db, jobs: &Jobs, id: &str) -> Result<JobRow, String> {
    let row = db.job_get(id).map_err(|e| e.to_string())?.ok_or_else(gone)?;
    // `needs_user` too (consent refused, reader page lost) — except a
    // low-confidence preview, which exits through confirm or remove (R15).
    let retryable = match row.state {
        JobState::Failed | JobState::Stopped | JobState::Interrupted => true,
        JobState::NeedsUser => row.result_json.is_none(),
        _ => false,
    };
    if !retryable {
        return Err(match row.state {
            JobState::Queued | JobState::Running => "This job is still running.",
            JobState::Done => "This job already finished.",
            JobState::NeedsUser => "Review the preview to save it.",
            _ => "This job can't be tried again.",
        }
        .into());
    }
    if row.input_json.is_none() {
        return Err(UNREADABLE_INPUT.into());
    }
    jobs.clear_stop(id);
    let request_id = uuid::Uuid::new_v4().to_string();
    if !db.job_requeue(id, &request_id).map_err(|e| e.to_string())? {
        // Finished or removed meanwhile (a "Save the text without AI" that
        // raced this): never queued again.
        return Err("This job has already ended. Nothing was queued.".into());
    }
    jobs.kick();
    db.job_get(id).map_err(|e| e.to_string())?.ok_or_else(gone)
}

/// `remove_ai_job`: delete the row and its input. A running job is refused.
/// Returns the row as it was, so the screen can be told it is gone; `None`
/// when there was nothing to remove.
pub(crate) fn remove(db: &Db, id: &str) -> Result<Option<JobRow>, String> {
    let Some(row) = db.job_get(id).map_err(|e| e.to_string())? else { return Ok(None) };
    if db.job_remove_unless_running(id).map_err(|e| e.to_string())? {
        return Ok(Some(row));
    }
    match db.job_get(id).map_err(|e| e.to_string())? {
        Some(_) => Err("This job is running. Stop it before removing it.".into()),
        None => Ok(None),
    }
}

/// Android's time limit for the service ran out (`onTimeout`, spec §7.2):
/// every queued or running job becomes interrupted, as after a kill, and
/// every run still going is told to stop. The rows change first, so a run
/// that ends meanwhile finds its row already ended: its note rolls back
/// (`job_finish_tx`) and its own ending changes nothing. Returns the rows it
/// ended, for their events. Their input stays for Try again.
pub(crate) fn interrupt(db: &Db, jobs: &Jobs) -> Result<Vec<JobRow>, String> {
    let since = crate::db::now_ms();
    db.job_interrupt_unfinished().map_err(|e| e.to_string())?;
    let ended: Vec<JobRow> = db
        .job_list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.state == JobState::Interrupted && r.finished_at.is_some_and(|t| t >= since))
        .collect();
    for row in &ended {
        jobs.request_stop(&row.id);
    }
    Ok(ended)
}

/// `list_ai_jobs`: prune, then every row without its input and form.
pub(crate) fn list(db: &Db, jobs: &Jobs, now_ms: i64) -> Result<Vec<JobDto>, String> {
    db.job_prune(now_ms).map_err(|e| e.to_string())?;
    let rows = db.job_list().map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let progress = jobs.progress(&r.id);
            JobDto::from_row(r, progress)
        })
        .collect())
}

fn gone() -> String {
    "That AI job no longer exists.".into()
}

#[cfg(test)]
mod tests {
    //! The queue, driven by a fake executor on a temp database (Ruling R10:
    //! no test can build an `AppState`). The app's executor is pinned by
    //! source in `jobs_commands::tests`; it calls the `run_*` bodies, which
    //! hold the gates the refusals below come from.
    use super::*;
    use crate::db::JobRow;
    use crate::ingest::run::{IngestProgress, IngestStage};
    use crate::jobs::{needs_consent, JobInput};
    use crate::llm::budget::{self, Ledger, Settings};
    use crate::privacy::ai_scope::AiSource;
    use crate::test_support::{note, temp_db};
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    use tokio::sync::Semaphore;

    /// What the fake does for one run of a job.
    #[derive(Clone)]
    enum Act {
        /// Write the job's note, finishing the job in its transaction, as a
        /// `run_*` that succeeds does.
        Note,
        /// Fail with this text.
        Err(String),
        /// Register the request like `run_*`, then wait for it to be
        /// cancelled (Stop, or `invalidate_ai`) and return "cancelled".
        UntilCancelled,
        /// Like `UntilCancelled`, but register only once `gate` opens: a Stop
        /// can land before `run_*` has registered its token.
        RegisterAfter(Arc<Semaphore>),
        /// Wait for `gate`, then write the note.
        Hold(Arc<Semaphore>),
        /// Report progress this many times, then write the note.
        Progress(usize),
        /// Go through admission on `ledger` first; the "provider" counts calls.
        Admit(Arc<Mutex<Ledger>>, Arc<AtomicUsize>),
        /// Return `Ok` without writing anything.
        Nothing,
        /// Panic inside the run.
        Panic,
    }

    struct Fake {
        db: Arc<Db>,
        max_concurrent: AtomicUsize,
        /// Per job label: what each run does, in order; `Note` once empty.
        acts: Mutex<HashMap<String, VecDeque<Act>>>,
        /// (label, request id, input json) of every run, in order.
        calls: Mutex<Vec<(String, String, String)>>,
        events: Mutex<Vec<JobEvent>>,
        /// Stands in for `in_flight_extracts`.
        in_flight: Mutex<HashMap<String, CancellationToken>>,
        /// How many times the queue said it was empty.
        empties: AtomicUsize,
        /// How many times a finished job asked for the system notice.
        ready_notices: AtomicUsize,
        /// Holds on idle sleep: taken in all, and held now.
        awake_taken: AtomicUsize,
        awake_held: Arc<AtomicUsize>,
    }

    impl Fake {
        fn new(db: Arc<Db>, max_concurrent: usize) -> Arc<Fake> {
            Arc::new(Fake {
                db,
                max_concurrent: AtomicUsize::new(max_concurrent),
                acts: Mutex::default(),
                calls: Mutex::default(),
                events: Mutex::default(),
                in_flight: Mutex::default(),
                empties: AtomicUsize::new(0),
                ready_notices: AtomicUsize::new(0),
                awake_taken: AtomicUsize::new(0),
                awake_held: Arc::new(AtomicUsize::new(0)),
            })
        }
        fn script(&self, label: &str, acts: impl IntoIterator<Item = Act>) {
            self.acts.lock().unwrap().insert(label.into(), acts.into_iter().collect());
        }
        fn labels_called(&self) -> Vec<String> {
            self.calls.lock().unwrap().iter().map(|c| c.0.clone()).collect()
        }
        fn registered(&self, request_id: &str) -> bool {
            self.in_flight.lock().unwrap().contains_key(request_id)
        }
        /// What `invalidate_ai` does to every in-flight request.
        fn invalidate_ai(&self) {
            for t in self.in_flight.lock().unwrap().values() {
                t.cancel();
            }
        }
        fn register(&self, request_id: &str) -> CancellationToken {
            let t = CancellationToken::new();
            self.in_flight.lock().unwrap().insert(request_id.into(), t.clone());
            t
        }
        fn write_note(&self, input: &JobInput, run: &Run) -> Result<(), String> {
            let uuid = format!("note-{}", run.job.job_id);
            let n = note(input.account_id(), &uuid).label("Notes").title("Made").build();
            self.db
                .insert_local_new_for_job(&n, &crate::provenance::Actor::test(), Some(&run.job.done(&uuid, "Notes")))
                .map_err(|e| format!("insert: {e}"))
        }
    }

    impl Executor for Fake {
        fn execute(&self, input: JobInput, run: Run) -> RunFuture<'_> {
            Box::pin(async move {
                let label = self.db.job_get(&run.job.job_id).unwrap().map(|r| r.label).unwrap_or_default();
                self.calls.lock().unwrap().push((label.clone(), run.request_id.clone(), serde_json::to_string(&input).unwrap()));
                let act = self.acts.lock().unwrap().get_mut(&label).and_then(|q| q.pop_front()).unwrap_or(Act::Note);
                let work = async {
                    match act {
                        Act::Note => self.write_note(&input, &run),
                        Act::Err(m) => Err(m),
                        Act::UntilCancelled => {
                            self.register(&run.request_id).cancelled().await;
                            Err("cancelled".into())
                        }
                        Act::RegisterAfter(gate) => {
                            let _ = gate.acquire().await.unwrap();
                            self.register(&run.request_id).cancelled().await;
                            Err("cancelled".into())
                        }
                        Act::Hold(gate) => {
                            let _ = gate.acquire().await.unwrap();
                            self.write_note(&input, &run)
                        }
                        Act::Progress(n) => {
                            for i in 0..n {
                                (run.progress)(Progress::Ingest(IngestProgress { stage: IngestStage::Fetching, index: i + 1, total: n, url_host: None }));
                            }
                            self.write_note(&input, &run)
                        }
                        Act::Nothing => Ok(()),
                        Act::Panic => panic!("a fault inside the run"),
                        Act::Admit(ledger, provider_calls) => {
                            budget::run_in(ledger, &run.request_id, None, async {
                                provider_calls.fetch_add(1, Ordering::SeqCst);
                                self.write_note(&input, &run)
                            })
                            .await
                        }
                    }
                };
                // As `AppExecutor`'s `follow_stop`: a Stop cancels the run's
                // request, once it is registered.
                let follow = async {
                    run.stop.cancelled().await;
                    loop {
                        if let Some(t) = self.in_flight.lock().unwrap().remove(&run.request_id) {
                            t.cancel();
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                };
                tokio::select! {
                    r = work => r,
                    () = follow => Err("cancelled".into()),
                }
            })
        }
        fn max_concurrent(&self) -> usize {
            self.max_concurrent.load(Ordering::SeqCst)
        }
        fn changed(&self, event: JobEvent) {
            self.events.lock().unwrap().push(event);
        }
        fn queue_empty(&self) {
            self.empties.fetch_add(1, Ordering::SeqCst);
        }
        fn note_ready(&self) {
            self.ready_notices.fetch_add(1, Ordering::SeqCst);
        }
        fn keep_awake(&self) -> crate::jobs::awake::Awake {
            self.awake_taken.fetch_add(1, Ordering::SeqCst);
            self.awake_held.fetch_add(1, Ordering::SeqCst);
            let held = self.awake_held.clone();
            crate::jobs::awake::Awake::with_release(move || {
                held.fetch_sub(1, Ordering::SeqCst);
            })
        }
    }

    struct Harness {
        db: Arc<Db>,
        jobs: Jobs,
        fake: Arc<Fake>,
        runner: Arc<Runner<Fake>>,
    }

    impl Harness {
        fn new(max_concurrent: usize) -> Harness {
            Harness::with(max_concurrent, Duration::from_millis(10), Duration::from_secs(30))
        }
        fn with(max_concurrent: usize, requeue_after: Duration, idle_wake: Duration) -> Harness {
            let db = Arc::new(temp_db());
            let jobs = Jobs::default();
            let fake = Fake::new(db.clone(), max_concurrent);
            let runner = Arc::new(Runner { db: db.clone(), jobs: jobs.clone(), exec: fake.clone(), requeue_after, idle_wake });
            Harness { db, jobs, fake, runner }
        }
        fn go(&self) {
            tokio::spawn(self.runner.clone().run());
        }
        /// Start a job labelled `label` (the fake's script key).
        fn start(&self, label: &str, input: JobInput) -> String {
            start(&self.db, &self.jobs, &input, "{\"form\":1}".into(), label.into(), false).unwrap().id
        }
        fn row(&self, id: &str) -> JobRow {
            self.db.job_get(id).unwrap().expect("the job row")
        }
        fn state(&self, id: &str) -> JobState {
            self.row(id).state
        }
        async fn until(&self, what: &str, cond: impl Fn(&Harness) -> bool) {
            for _ in 0..1000 {
                if cond(self) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("timed out waiting for: {what}");
        }
        async fn until_state(&self, id: &str, state: JobState) {
            self.until(&format!("{id} to be {state:?}"), |h| h.db.job_get(id).unwrap().is_some_and(|r| r.state == state)).await;
        }
        fn notes(&self, account: &str) -> usize {
            self.db.list_notes(account).unwrap().len()
        }
    }

    fn extract(account: &str, text: &str) -> JobInput {
        JobInput::Extract(crate::ai_commands::ExtractArgs {
            account_id: account.into(),
            source_text: text.into(),
            source: AiSource::Pasted,
            title_override: None,
        })
    }

    fn ingest(account: &str, urls: &[&str], rendered: Option<&[&str]>) -> JobInput {
        JobInput::Ingest(crate::ingest_commands::IngestArgs {
            account_id: account.into(),
            urls: urls.iter().map(|u| u.to_string()).collect(),
            context_text: String::new(),
            title_override: None,
            mode: None,
            source: AiSource::Pasted,
            transcribe_audio: None,
            followed: None,
            pasted: None,
            rendered: rendered.map(|r| r.iter().map(|u| u.to_string()).collect()),
            without_ai: false,
        })
    }

    #[tokio::test]
    async fn jobs_run_first_in_first_out_one_at_a_time_at_the_default_limit() {
        let h = Harness::new(Settings::default().max_concurrent);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("first", [Act::Hold(gate.clone())]);
        let first = h.start("first", extract("a", "one"));
        let second = h.start("second", extract("a", "two"));
        h.go();
        h.until_state(&first, JobState::Running).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(h.state(&second), JobState::Queued, "one job at a time leaves Ask its slot");
        assert_eq!(h.jobs.running(), 1);
        gate.add_permits(1);
        h.until_state(&second, JobState::Done).await;
        assert_eq!(h.state(&first), JobState::Done);
        assert_eq!(h.fake.labels_called(), ["first", "second"]);
        h.until("the running count to drop", |h| h.jobs.running() == 0).await;
    }

    #[tokio::test]
    async fn only_a_job_that_reaches_done_asks_for_the_system_notice() {
        let h = Harness::new(3);
        h.fake.script("bad", [Act::Err("The provider refused.".into())]);
        let (bad, good) = (h.start("bad", extract("a", "1")), h.start("good", extract("a", "2")));
        h.go();
        h.until_state(&bad, JobState::Failed).await;
        h.until_state(&good, JobState::Done).await;
        h.until("the queue to settle", |h| h.jobs.running() == 0).await;
        assert_eq!(h.fake.ready_notices.load(Ordering::SeqCst), 1, "one notice, for the job that finished");
    }

    #[test]
    fn the_queue_leaves_one_slot_for_ask() {
        assert_eq!([1, 2, 3, 8].map(crate::jobs::queue_width), [1, 1, 2, 7]);
    }

    #[tokio::test]
    async fn a_wider_limit_runs_more_jobs_at_once() {
        let h = Harness::new(3);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("a", [Act::Hold(gate.clone())]);
        h.fake.script("b", [Act::Hold(gate.clone())]);
        let (a, b, c) = (h.start("a", extract("a", "1")), h.start("b", extract("a", "2")), h.start("c", extract("a", "3")));
        h.go();
        h.until_state(&b, JobState::Running).await;
        assert_eq!(h.state(&a), JobState::Running);
        assert_eq!(h.state(&c), JobState::Queued);
        gate.add_permits(2);
        h.until_state(&c, JobState::Done).await;
    }

    #[tokio::test]
    async fn user_stop_is_stopped_and_a_settings_change_is_failed() {
        let h = Harness::new(2);
        h.fake.script("stopped", [Act::UntilCancelled]);
        h.fake.script("settings", [Act::UntilCancelled]);
        let stopped = h.start("stopped", extract("a", "x"));
        let settings = h.start("settings", extract("a", "y"));
        h.go();
        let req = h.row(&stopped).request_id;
        h.until("the run to register", |h| h.fake.registered(&req)).await;
        assert_eq!(stop(&h.db, &h.jobs, &stopped).unwrap(), Stopped::Running { request_id: req.clone() });
        h.until_state(&stopped, JobState::Stopped).await;
        assert_eq!(h.row(&stopped).message.as_deref(), Some("Stopped"));

        let req = h.row(&settings).request_id;
        h.until("the second run to register", |h| h.fake.registered(&req)).await;
        h.fake.invalidate_ai();
        h.until_state(&settings, JobState::Failed).await;
        assert_eq!(h.row(&settings).message.as_deref(), Some("Stopped because AI or account settings changed"));
        assert_eq!(h.notes("a"), 0, "neither writes a note");
        assert!(h.row(&settings).input_json.is_some(), "the input stays for Try again");
    }

    #[tokio::test]
    async fn a_stop_before_the_run_registers_still_stops_it() {
        let h = Harness::new(2);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("late", [Act::RegisterAfter(gate.clone())]);
        let id = h.start("late", extract("a", "x"));
        h.go();
        h.until_state(&id, JobState::Running).await;
        assert!(matches!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::Running { .. }));
        gate.add_permits(1);
        h.until_state(&id, JobState::Stopped).await;
        assert_eq!(h.notes("a"), 0);
    }

    #[tokio::test]
    async fn a_queued_job_stops_without_running() {
        let h = Harness::new(2);
        let id = h.start("waiting", extract("a", "x"));
        assert_eq!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::BeforeStart);
        h.go();
        h.until_state(&id, JobState::Stopped).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(h.fake.labels_called().is_empty(), "it never ran");
        assert_eq!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::Nothing);
    }

    #[tokio::test]
    async fn retry_runs_the_same_input_with_a_new_request_id() {
        // Once after a stop.
        let h = Harness::new(2);
        h.fake.script("job", [Act::UntilCancelled, Act::Note]);
        let id = h.start("job", extract("a", "the same words"));
        h.go();
        let first = h.row(&id).request_id;
        h.until("the run to register", |h| h.fake.registered(&first)).await;
        stop(&h.db, &h.jobs, &id).unwrap();
        h.until_state(&id, JobState::Stopped).await;
        let again = retry(&h.db, &h.jobs, &id).unwrap();
        assert_ne!(again.request_id, first);
        h.until_state(&id, JobState::Done).await;
        let calls = h.fake.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].1.as_str(), calls[1].1.as_str()), (first.as_str(), again.request_id.as_str()));
        assert_eq!(calls[0].2, calls[1].2, "the same input");

        // Once after `job_interrupt_unfinished`.
        let h = Harness::new(2);
        let id = h.start("job", extract("a", "kept across a quit"));
        let first = h.row(&id).request_id;
        h.db.job_interrupt_unfinished().unwrap();
        assert_eq!(h.state(&id), JobState::Interrupted);
        h.go();
        let again = retry(&h.db, &h.jobs, &id).unwrap();
        assert_ne!(again.request_id, first);
        h.until_state(&id, JobState::Done).await;
        let calls = h.fake.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, again.request_id);
        assert_eq!(calls[0].2, serde_json::to_string(&extract("a", "kept across a quit")).unwrap());
    }

    #[tokio::test]
    async fn only_an_ended_job_can_be_tried_again() {
        let h = Harness::new(2);
        let id = h.start("job", extract("a", "x"));
        assert!(retry(&h.db, &h.jobs, &id).is_err(), "queued");
        h.go();
        h.until_state(&id, JobState::Done).await;
        assert!(retry(&h.db, &h.jobs, &id).is_err(), "done");
        assert!(retry(&h.db, &h.jobs, "missing").is_err());
    }

    /// The refusal comes from `run_*`'s scope gate; the real executor goes
    /// through `run_*` (pinned in `jobs_commands::tests`). Here: whatever the
    /// retry is refused with ends the job with that text, and nothing is written.
    #[tokio::test]
    async fn a_hidden_folder_is_refused_on_retry() {
        let hidden = "This note's folder is hidden from AI. Unhide it in Settings → Agent workspace to use AI on it.";
        let h = Harness::new(2);
        h.fake.script("job", [Act::UntilCancelled, Act::Err(hidden.into())]);
        let input = JobInput::Extract(crate::ai_commands::ExtractArgs {
            account_id: "a".into(),
            source_text: "<p>note body</p>".into(),
            source: AiSource::Note { uuid: "src".into() },
            title_override: None,
        });
        let id = h.start("job", input);
        h.go();
        let req = h.row(&id).request_id;
        h.until("the run to register", |h| h.fake.registered(&req)).await;
        stop(&h.db, &h.jobs, &id).unwrap();
        h.until_state(&id, JobState::Stopped).await;
        // The source folder is hidden now; Try again.
        retry(&h.db, &h.jobs, &id).unwrap();
        h.until("the retry to end", |h| h.state(&id) == JobState::Failed).await;
        assert_eq!(h.row(&id).message.as_deref(), Some(hidden));
        assert_eq!(h.notes("a"), 0);
    }

    #[tokio::test]
    async fn retry_on_a_signed_out_account_ends_with_its_refusal() {
        // What `checked_account_provider` says for an account that is not
        // usable (signed out, inactive, removed).
        let refusal = crate::llm::policy::require_account(&[], "a").unwrap_err().to_string();
        let h = Harness::new(2);
        h.fake.script("job", [Act::UntilCancelled, Act::Err(refusal.clone())]);
        let id = h.start("job", extract("a", "x"));
        h.go();
        let req = h.row(&id).request_id;
        h.until("the run to register", |h| h.fake.registered(&req)).await;
        stop(&h.db, &h.jobs, &id).unwrap();
        h.until_state(&id, JobState::Stopped).await;
        retry(&h.db, &h.jobs, &id).unwrap();
        h.until("the retry to end", |h| !matches!(h.state(&id), JobState::Queued | JobState::Running)).await;
        let row = h.row(&id);
        assert!(matches!(row.state, JobState::Failed | JobState::NeedsUser), "{:?}", row.state);
        assert_eq!(row.message.as_deref(), Some(refusal.as_str()));
        assert_eq!(h.notes("a"), 0);
    }

    fn low_confidence_error(account: &str) -> (String, crate::ai_commands::LowConfidencePreviewDto) {
        let preview = crate::ai_commands::LowConfidencePreviewDto {
            mode: "new".into(),
            account_id: account.into(),
            target_uuid: None,
            destination_label: None,
            title: "Unsure".into(),
            tags: vec!["t".into()],
            lessons_markdown: "- maybe".into(),
            meta_lessons_markdown: None,
            confidence: Some("low".into()),
            source_text: "pasted".into(),
            title_override: None,
        };
        (format!("LOW_CONFIDENCE_PREVIEW:{}", serde_json::to_string(&preview).unwrap()), preview)
    }

    #[tokio::test]
    async fn low_confidence_is_needs_user_with_the_preview() {
        let h = Harness::new(2);
        let (err, preview) = low_confidence_error("a");
        h.fake.script("job", [Act::Err(err)]);
        let id = h.start("job", extract("a", "pasted"));
        h.go();
        h.until_state(&id, JobState::NeedsUser).await;
        let row = h.row(&id);
        assert_eq!(row.message.as_deref(), Some("Check this before saving"));
        let stored: crate::ai_commands::LowConfidencePreviewDto = serde_json::from_str(row.result_json.as_deref().unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&stored).unwrap(), serde_json::to_value(&preview).unwrap());
        assert_eq!(h.notes("a"), 0);

        // `confirm_extract_preview(preview, job_id)`: its job check, then the
        // writer it calls with the job (pinned by
        // `confirm_extract_preview_refuses_an_inactive_account_before_sqlite`).
        assert!(crate::jobs::check_preview_job(&h.db, &id, "b").is_err(), "another account's preview");
        // Two confirms that both passed the check: the second one's note
        // rolls back with its finish.
        let job = crate::jobs::check_preview_job(&h.db, &id, "a").unwrap();
        let twice = crate::jobs::check_preview_job(&h.db, &id, "a").unwrap();
        let n = note("a", "saved").label("Notes").build();
        h.db.insert_local_new_for_job(&n, &crate::provenance::Actor::test(), Some(&job.done("saved", "Notes"))).unwrap();
        let again = note("a", "saved-again").label("Notes").build();
        assert!(h.db.insert_local_new_for_job(&again, &crate::provenance::Actor::test(), Some(&twice.done("saved-again", "Notes"))).is_err());
        assert_eq!(h.notes("a"), 1, "a double confirm writes one note");
        crate::jobs::test_support::assert_done(&h.db, &id, "saved", "Notes");
        assert!(crate::jobs::check_preview_job(&h.db, &id, "a").is_err(), "a done job is not waiting");
        assert!(crate::jobs::check_preview_job(&h.db, "missing", "a").is_err());
    }

    #[tokio::test]
    async fn a_consent_refusal_is_needs_user() {
        // Exactly what `checked_account_provider` returns, as `run_*` passes it on.
        let refusal = crate::llm::provider::ExtractError::NotConfigured(crate::llm::policy::AI_CONSENT_NEEDED.into()).to_string();
        let h = Harness::new(2);
        h.fake.script("job", [Act::Err(refusal.clone())]);
        let id = h.start("job", extract("a", "x"));
        h.go();
        h.until_state(&id, JobState::NeedsUser).await;
        assert_eq!(h.row(&id).message.as_deref(), Some(refusal.as_str()));
    }

    #[tokio::test]
    async fn retry_accepts_needs_user_except_a_preview() {
        let refusal = crate::llm::provider::ExtractError::NotConfigured(crate::llm::policy::AI_CONSENT_NEEDED.into()).to_string();
        let h = Harness::new(2);
        let (err, _) = low_confidence_error("a");
        h.fake.script("consent", [Act::Err(refusal), Act::Note]);
        h.fake.script("preview", [Act::Err(err)]);
        let consent = h.start("consent", extract("a", "x"));
        let preview = h.start("preview", extract("a", "y"));
        h.go();
        h.until_state(&consent, JobState::NeedsUser).await;
        h.until_state(&preview, JobState::NeedsUser).await;
        assert!(retry(&h.db, &h.jobs, &preview).is_err(), "a preview is confirmed or removed");
        assert_eq!(h.state(&preview), JobState::NeedsUser);
        let why = |id: &str| retry(&h.db, &h.jobs, id).unwrap_err();
        assert_eq!(why(&preview), "Review the preview to save it.");
        retry(&h.db, &h.jobs, &consent).unwrap();
        h.until_state(&consent, JobState::Done).await;
    }

    /// Ported from `src/lib/aiConsent.test.ts` (`isConsentRefusal`).
    #[test]
    fn the_consent_matcher_reads_the_refusal_as_the_frontend_does() {
        let refusal = format!("provider not configured: {}", crate::llm::policy::AI_CONSENT_NEEDED);
        assert!(needs_consent(&refusal));
        assert!(needs_consent(&format!("Error: {refusal}")));
        assert!(!needs_consent("provider not configured: AI data access is disabled or this account is unavailable."));
        assert!(!needs_consent("No accounts allow AI data access. Review Settings › Privacy & Data."));
        assert!(!needs_consent("cancelled"));
        assert!(!needs_consent(""));
    }

    #[tokio::test]
    async fn a_lost_reader_page_is_needs_user_and_never_fetched() {
        let url = "https://reader-test.example/lost-page-4d1f";
        let h = Harness::new(2);
        let id = h.start("job", ingest("a", &[url], Some(&[url])));
        h.go();
        h.until_state(&id, JobState::NeedsUser).await;
        assert_eq!(h.row(&id).message.as_deref(), Some("Open this page again to read it"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(h.fake.labels_called().is_empty(), "nothing was fetched or sent");
        // A run with no reader page goes ahead.
        let plain = h.start("plain", ingest("a", &[url], None));
        h.until_state(&plain, JobState::Done).await;
    }

    #[test]
    fn a_reader_page_outside_the_run_is_not_asked_for() {
        let JobInput::Ingest(a) = ingest("a", &["https://in-run.example/x"], Some(&["https://elsewhere.example/y"])) else { unreachable!() };
        assert!(!crate::jobs::lost_reader_page(&a));
        let JobInput::Ingest(a) = ingest("a", &["https://in-run.example/x"], Some(&[])) else { unreachable!() };
        assert!(!crate::jobs::lost_reader_page(&a));
        let JobInput::Ingest(a) = ingest("a", &["https://in-run.example/x"], Some(&["https://in-run.example/x"])) else { unreachable!() };
        assert!(crate::jobs::lost_reader_page(&a));
    }

    /// Review Focus 1.
    #[tokio::test]
    async fn an_account_removed_mid_queue_writes_nothing() {
        let h = Harness::new(2);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("a-running", [Act::Hold(gate.clone())]);
        let running = h.start("a-running", extract("a", "1"));
        let queued = h.start("a-queued", extract("a", "2"));
        let other = h.start("b", extract("b", "3"));
        h.go();
        h.until_state(&running, JobState::Running).await;
        h.db.delete_account("a").unwrap();
        assert!(h.db.job_get(&running).unwrap().is_none());
        assert!(h.db.job_get(&queued).unwrap().is_none());
        gate.add_permits(1); // the running job now tries to write its note
        h.until_state(&other, JobState::Done).await;
        assert!(h.db.job_get(&running).unwrap().is_none(), "not brought back by its ending");
        assert_eq!(h.notes("a"), 0, "no note for a removed account's job");
        assert_eq!(h.notes("b"), 1);
        assert_eq!(h.fake.labels_called(), ["a-running", "b"], "the queued job never ran");
    }

    /// Review Focus 4: progress is memory and events, never a write.
    #[tokio::test]
    async fn progress_is_never_written() {
        async fn changes_for(progress_calls: usize) -> (i64, Vec<JobEvent>, Option<Progress>) {
            let h = Harness::new(2);
            h.fake.script("job", [Act::Progress(progress_calls)]);
            let before = h.db.change_counter().unwrap().0;
            let id = h.start("job", ingest("a", &["https://progress.example/a"], None));
            h.go();
            h.until_state(&id, JobState::Done).await;
            h.until("the job to be let go", |h| h.jobs.running() == 0).await;
            let after = h.db.change_counter().unwrap().0;
            let events = h.fake.events.lock().unwrap().clone();
            (after - before, events, h.jobs.progress(&id))
        }
        let (quiet, _, _) = changes_for(0).await;
        let (busy, events, left) = changes_for(5).await;
        assert_eq!(busy, quiet, "5 progress updates wrote nothing");
        let with_progress: Vec<&JobEvent> = events.iter().filter(|e| e.progress.is_some()).collect();
        assert_eq!(with_progress.len(), 5);
        assert!(with_progress.iter().all(|e| e.state == JobState::Running));
        assert_eq!(left, None, "progress is forgotten when the job ends");
    }

    #[tokio::test]
    async fn a_concurrency_refusal_goes_back_to_the_queue_without_spending() {
        let h = Harness::new(2);
        let ledger = Arc::new(Mutex::new(Ledger::memory(Settings { max_concurrent: 1, ..Settings::default() })));
        let provider = Arc::new(AtomicUsize::new(0));
        h.fake.script("job", std::iter::repeat_n(Act::Admit(ledger.clone(), provider.clone()), 1000));
        let (held_tx, held) = tokio::sync::oneshot::channel();
        let (release, release_rx) = tokio::sync::oneshot::channel::<()>();
        // The slot is taken outside the queue.
        let ask = tokio::spawn(budget::run_in(ledger.clone(), "ask", None, async move {
            let _ = held_tx.send(());
            let _ = release_rx.await;
            Ok(())
        }));
        held.await.unwrap();
        let id = h.start("job", extract("a", "x"));
        let request_id = h.row(&id).request_id;
        h.go();
        h.until("two refused tries", |h| h.fake.calls.lock().unwrap().len() >= 2).await;
        assert_eq!(provider.load(Ordering::SeqCst), 0, "the provider was never called");
        assert_eq!(h.row(&id).request_id, request_id, "the same request id");
        assert!(h.fake.calls.lock().unwrap().iter().all(|c| c.1 == request_id));
        assert!(
            h.fake.events.lock().unwrap().iter().any(|e| e.id == id && e.state == JobState::Queued),
            "it went back to queued"
        );
        release.send(()).unwrap();
        ask.await.unwrap().unwrap();
        h.until_state(&id, JobState::Done).await;
        assert_eq!(provider.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn errors_settle_as_the_spec_says() {
        assert_eq!(settle_error("cancelled"), Settle::to(JobState::Failed, SETTINGS_CHANGED));
        assert_eq!(settle_error("ingest: cancelled"), Settle::to(JobState::Failed, SETTINGS_CHANGED));
        assert_eq!(settle_error(crate::llm::budget::CONCURRENCY_REFUSAL), Settle::Requeue);
        assert_eq!(settle_error("upstream error: 500"), Settle::to(JobState::Failed, "upstream error: 500"));
        assert_eq!(settle_error("LOW_CONFIDENCE_PREVIEW:not json"), Settle::to(JobState::Failed, "LOW_CONFIDENCE_PREVIEW:not json"));
    }

    #[tokio::test]
    async fn remove_refuses_a_running_job_and_deletes_the_rest() {
        let h = Harness::new(2);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("running", [Act::Hold(gate.clone())]);
        let running = h.start("running", extract("a", "1"));
        let queued = h.start("queued", extract("a", "2"));
        h.go();
        h.until_state(&running, JobState::Running).await;
        assert_eq!(remove(&h.db, &running).unwrap_err(), "This job is running. Stop it before removing it.");
        let gone = remove(&h.db, &queued).unwrap().expect("the removed row, for its event");
        assert_eq!((gone.id.as_str(), gone.state), (queued.as_str(), JobState::Queued));
        assert!(h.db.job_get(&queued).unwrap().is_none());
        assert!(remove(&h.db, &queued).unwrap().is_none(), "nothing left to tell the screen");
        gate.add_permits(1);
        h.until_state(&running, JobState::Done).await;
        assert_eq!(h.fake.labels_called(), ["running"]);
    }

    #[tokio::test]
    async fn the_list_holds_no_input_and_knows_the_users_text() {
        let h = Harness::new(2);
        let pasted = h.start("pasted", extract("a", "secret pasted words"));
        let studio = h.start(
            "studio",
            JobInput::Studio(crate::studio_commands::StudioArgs {
                account_id: "a".into(),
                label: "Notes/R".into(),
                output: serde_json::from_str("\"briefing\"").unwrap(),
                focus: String::new(),
                uuids: vec![],
            }),
        );
        let mut old = h.row(&pasted);
        old.id = "old".into();
        old.state = JobState::Done;
        old.finished_at = Some(1);
        h.db.job_insert(&old).unwrap();
        let listed = list(&h.db, &h.jobs, crate::db::now_ms()).unwrap();
        assert!(listed.iter().all(|j| j.id != "old"), "pruned first");
        let json = serde_json::to_string(&listed).unwrap();
        assert!(!json.contains("secret pasted words") && !json.contains("input_json") && !json.contains("form_json"), "{json}");
        let by_id = |id: &str| listed.iter().find(|j| j.id == id).unwrap().clone();
        assert!(by_id(&pasted).has_user_text);
        assert!(!by_id(&studio).has_user_text);
        assert_eq!(by_id(&pasted).kind, "extract");
        assert_eq!(by_id(&studio).kind, "studio");
    }

    #[tokio::test]
    async fn a_run_that_ends_without_its_note_is_failed_and_the_queue_moves_on() {
        let h = Harness::new(2);
        h.fake.script("empty", [Act::Nothing]);
        let empty = h.start("empty", extract("a", "1"));
        let next = h.start("next", extract("a", "2"));
        h.go();
        h.until_state(&next, JobState::Done).await;
        let row = h.row(&empty);
        assert_eq!((row.state, row.message.as_deref()), (JobState::Failed, Some(NO_NOTE)));
        assert!(row.finished_at.is_some());
        h.until("the running count to drop", |h| h.jobs.running() == 0).await;
    }

    #[test]
    fn run_one_never_fails_a_settled_row_and_releases_before_settling() {
        let src = include_str!("runner.rs");
        let body = &src[src.find("async fn run_one(").unwrap()..];
        let body = &body[..body.find("fn fail_if_running").unwrap()];
        assert!(body.contains("if unsettled && !guard.keep_stop"), "NO_NOTE only when the run settled nothing");
        let release = body.find("guard.release();").unwrap();
        let settle = body.find("job_set_state_if(&id, JobState::Running, state").unwrap();
        assert!(release < settle, "the run's memory goes before the row can be re-claimed");
    }

    #[tokio::test]
    async fn a_panicking_run_is_failed_and_releases_its_slot() {
        let h = Harness::new(2);
        h.fake.script("boom", [Act::Panic]);
        let boom = h.start("boom", extract("a", "1"));
        let next = h.start("next", extract("a", "2"));
        h.go();
        h.until_state(&next, JobState::Done).await;
        assert_eq!(h.row(&boom).message.as_deref(), Some(RAN_ABNORMALLY));
        assert_eq!(h.state(&boom), JobState::Failed);
        h.until("the running count to drop", |h| h.jobs.running() == 0).await;
    }

    #[tokio::test]
    async fn the_computer_stays_awake_while_jobs_run_and_sleeps_after_every_ending() {
        let h = Harness::new(3);
        let held = |h: &Harness| h.fake.awake_held.load(Ordering::SeqCst);
        let taken = |h: &Harness| h.fake.awake_taken.load(Ordering::SeqCst);
        h.go();

        // Two at once: one hold, taken when the first started. A gate each:
        // `Hold` hands its permit straight back.
        let (gate_a, gate_b) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
        h.fake.script("a", [Act::Hold(gate_a.clone())]);
        h.fake.script("b", [Act::Hold(gate_b.clone())]);
        let (a, b) = (h.start("a", extract("a", "1")), h.start("b", extract("a", "2")));
        h.until_state(&a, JobState::Running).await;
        h.until_state(&b, JobState::Running).await;
        assert_eq!((held(&h), taken(&h)), (1, 1));
        assert!(h.jobs.holding_awake());
        gate_a.add_permits(1);
        h.until("one to finish", |h| h.jobs.running() == 1).await;
        assert_eq!(held(&h), 1, "still held while one runs");
        gate_b.add_permits(1);
        h.until("both to finish", |h| h.jobs.running() == 0).await;
        assert_eq!(held(&h), 0, "done: let go");
        assert!(!h.jobs.holding_awake());

        // A panic.
        h.fake.script("boom", [Act::Panic]);
        let boom = h.start("boom", extract("a", "3"));
        h.until_state(&boom, JobState::Failed).await;
        h.until("the panic to let go", |h| h.jobs.running() == 0).await;
        assert_eq!((held(&h), taken(&h)), (0, 2));

        // The user's Stop.
        h.fake.script("stopped", [Act::UntilCancelled]);
        let stopped = h.start("stopped", extract("a", "4"));
        let req = h.row(&stopped).request_id;
        h.until("the run to register", |h| h.fake.registered(&req)).await;
        assert_eq!(held(&h), 1);
        stop(&h.db, &h.jobs, &stopped).unwrap();
        h.until_state(&stopped, JobState::Stopped).await;
        h.until("the stop to let go", |h| h.jobs.running() == 0).await;
        assert_eq!(held(&h), 0);

        // The account removed mid-run: its row goes, the run still lets go.
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("removed", [Act::Hold(gate.clone())]);
        let removed = h.start("removed", extract("gone", "5"));
        h.until_state(&removed, JobState::Running).await;
        assert_eq!(held(&h), 1);
        h.db.job_remove(&removed).unwrap();
        gate.add_permits(1);
        h.until("the removed run to let go", |h| h.jobs.running() == 0).await;
        assert_eq!((held(&h), taken(&h)), (0, 4));
    }

    #[tokio::test]
    async fn the_guard_releases_and_kicks_when_a_run_never_reaches_its_end() {
        let jobs = Jobs::default();
        let _token = jobs.begin("j");
        jobs.request_stop("j");
        {
            let _guard = Release { jobs: jobs.clone(), id: "j".into(), keep_stop: false, released: false };
        }
        assert_eq!(jobs.running(), 0);
        assert!(!jobs.stop_requested("j"));
        tokio::time::timeout(Duration::from_secs(1), jobs.kicked()).await.expect("the drop kicked the queue");
    }

    #[test]
    fn a_requeue_keeps_the_users_stop_for_the_next_try() {
        let jobs = Jobs::default();
        let _first = jobs.begin("j");
        // The Stop lands while the refused try waits to go back.
        jobs.request_stop("j");
        let mut guard = Release { jobs: jobs.clone(), id: "j".into(), keep_stop: true, released: false };
        guard.release();
        drop(guard);
        assert_eq!(jobs.running(), 0);
        assert!(jobs.stop_requested("j"));
        assert!(jobs.begin("j").is_cancelled(), "the next try starts stopped");
    }

    #[tokio::test]
    async fn a_stop_during_the_requeue_wait_ends_it_stopped() {
        let h = Harness::with(2, Duration::from_millis(150), Duration::from_secs(30));
        h.fake.script("job", [Act::Err(budget::CONCURRENCY_REFUSAL.into())]);
        let id = h.start("job", extract("a", "x"));
        h.go();
        h.until("the refused try", |h| h.fake.calls.lock().unwrap().len() == 1).await;
        assert_eq!(h.state(&id), JobState::Running, "still held while it waits");
        assert!(matches!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::Running { .. }));
        h.until_state(&id, JobState::Stopped).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(h.fake.calls.lock().unwrap().len(), 1, "never tried again");
        h.until("the running count to drop", |h| h.jobs.running() == 0).await;
    }

    #[tokio::test]
    async fn a_requeued_job_reclaimed_at_width_two_keeps_its_stop_token() {
        let h = Harness::new(3);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("job", [Act::Err(budget::CONCURRENCY_REFUSAL.into()), Act::UntilCancelled]);
        h.fake.script("other", [Act::Hold(gate.clone())]);
        let id = h.start("job", extract("a", "x"));
        let other = h.start("other", extract("a", "y"));
        h.go();
        h.until("the second try registered", |h| h.fake.calls.lock().unwrap().iter().filter(|c| c.0 == "job").count() == 2).await;
        h.until("its request registered", |h| h.fake.registered(&h.row(&id).request_id)).await;
        assert_eq!(h.state(&id), JobState::Running);
        assert_eq!(h.jobs.running(), 2, "the first try's end did not touch the second's count");
        assert!(matches!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::Running { .. }));
        h.until_state(&id, JobState::Stopped).await;
        gate.add_permits(1);
        h.until_state(&other, JobState::Done).await;
        h.until("the running count to drop", |h| h.jobs.running() == 0).await;
    }

    #[tokio::test]
    async fn a_retry_never_requeues_a_job_a_save_finished() {
        let h = Harness::new(2);
        h.fake.script("job", [Act::Err("upstream error: 500".into())]);
        let id = h.start("job", extract("a", "pasted words"));
        h.go();
        h.until_state(&id, JobState::Failed).await;
        // "Save the text without AI" lands between the retry's read and its write.
        let job = crate::jobs::JobCtx::ended(id.clone());
        let n = note("a", "saved").label("Notes").build();
        h.db.insert_local_new_for_job(&n, &crate::provenance::Actor::test(), Some(&job.done("saved", "Notes"))).unwrap();
        assert!(!h.db.job_requeue(&id, "late").unwrap(), "the retry's conditional write finds it done");
        assert!(retry(&h.db, &h.jobs, &id).is_err());
        assert_eq!(h.state(&id), JobState::Done);
        assert_eq!(h.notes("a"), 1);
    }

    #[test]
    fn an_account_removal_names_every_job_it_takes() {
        let db = temp_db();
        let jobs = Jobs::default();
        let a1 = start(&db, &jobs, &extract("a", "1"), String::new(), "one".into(), false).unwrap().id;
        let a2 = start(&db, &jobs, &extract("a", "2"), String::new(), "two".into(), false).unwrap().id;
        db.job_set_state_if(&a2, JobState::Queued, JobState::Failed, Some("x"), None).unwrap();
        let b = start(&db, &jobs, &extract("b", "3"), String::new(), "three".into(), false).unwrap().id;
        // `perform_account_removal`: collected before `delete_account`.
        let taken = db.job_states_for_account("a").unwrap();
        db.delete_account("a").unwrap();
        assert!(db.job_get(&a1).unwrap().is_none() && db.job_get(&a2).unwrap().is_none());
        assert!(db.job_get(&b).unwrap().is_some());
        let events = crate::jobs::removed_events("a", &taken);
        let got: Vec<(&str, &str, JobState, bool)> =
            events.iter().map(|e| (e.id.as_str(), e.account_id.as_str(), e.state, e.removed)).collect();
        assert_eq!(got, [(a1.as_str(), "a", JobState::Queued, true), (a2.as_str(), "a", JobState::Failed, true)]);
        assert!(events.iter().all(|e| e.progress.is_none()));
    }

    #[test]
    fn every_removal_path_tells_the_screen() {
        let acct = include_str!("../account_commands.rs");
        let at = acct.find("fn perform_account_removal(").unwrap() + 3;
        let body = enclosing_fn(acct, at);
        let collect = body.find("job_states_for_account(").expect("the account's jobs are collected");
        let delete = body.find(".delete_account(").expect("the cache wipe");
        let emit = body.find("crate::jobs::emit_removed(").expect("the removal is sent");
        assert!(collect < delete && delete < emit, "collect, delete, then tell the screen");
        // The worker's `pending_removal` completion goes through it too.
        let worker = include_str!("../sync_worker.rs");
        let queued = worker.find("for id in queued_for_removal").expect("the pending_removal completion");
        let tail = &worker[queued..queued + 2_000.min(worker.len() - queued)];
        assert!(tail.contains("perform_account_removal("), "pending_removal completes through perform_account_removal");
        let cmds = include_str!("../jobs_commands.rs");
        let remove_cmd = enclosing_fn(cmds, cmds.find("fn remove_ai_job(").unwrap() + 3);
        assert!(remove_cmd.contains("crate::jobs::emit_removed("), "remove_ai_job tells the screen");
    }

    #[tokio::test]
    async fn the_queue_says_when_it_empties_and_never_while_a_job_waits_or_runs() {
        let h = Harness::new(Settings::default().max_concurrent);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("first", [Act::Hold(gate.clone())]);
        let first = h.start("first", extract("a", "one"));
        let second = h.start("second", extract("a", "two"));
        h.go();
        h.until_state(&first, JobState::Running).await;
        h.jobs.kick();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(h.fake.empties.load(Ordering::SeqCst), 0, "one runs and one waits: not empty");
        gate.add_permits(1);
        h.until_state(&second, JobState::Done).await;
        h.until("the queue to say it is empty", |h| h.fake.empties.load(Ordering::SeqCst) > 0).await;
    }

    #[tokio::test]
    async fn a_job_between_its_wait_and_the_queue_is_not_empty() {
        // The requeue window: the run let go of its memory, the row is still
        // `running`. Stopping the Android service there would leave the job
        // to run without it.
        let h = Harness::new(2);
        let id = h.start("x", extract("a", "x"));
        assert!(h.db.job_set_state_if(&id, JobState::Queued, JobState::Running, None, None).unwrap());
        assert_eq!(h.runner.start_ready(), 0);
        assert_eq!(h.fake.empties.load(Ordering::SeqCst), 0);
        assert!(h.db.job_set_state_if(&id, JobState::Running, JobState::Failed, Some("m"), None).unwrap());
        h.runner.start_ready();
        assert_eq!(h.fake.empties.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn stopping_the_last_queued_job_empties_the_queue_at_once() {
        // An idle look far away: only a kick can say "empty" in time.
        let h = Harness::with(2, Duration::from_millis(10), Duration::from_secs(30));
        h.go();
        h.until("the first look at the empty queue", |h| h.fake.empties.load(Ordering::SeqCst) >= 1).await;
        let before = h.fake.empties.load(Ordering::SeqCst);
        // Recorded without a kick, so it stays queued.
        let id = start(&h.db, &Jobs::default(), &extract("a", "x"), String::new(), "waiting".into(), false).unwrap().id;
        assert_eq!(stop(&h.db, &h.jobs, &id).unwrap(), Stopped::BeforeStart);
        h.until("the queue to say it is empty", |h| h.fake.empties.load(Ordering::SeqCst) > before).await;
        assert!(h.fake.labels_called().is_empty());
    }

    #[tokio::test]
    async fn a_service_timeout_interrupts_every_unfinished_job_and_nothing_else() {
        let h = Harness::new(Settings::default().max_concurrent);
        let gate = Arc::new(Semaphore::new(0));
        h.fake.script("held", [Act::Hold(gate.clone())]);
        let ended = h.start("ended", extract("a", "0"));
        assert!(h.db.job_set_state_if(&ended, JobState::Queued, JobState::Failed, Some("m"), None).unwrap());
        let held = h.start("held", extract("a", "1"));
        let waiting = h.start("waiting", extract("a", "2"));
        h.go();
        h.until_state(&held, JobState::Running).await;

        let mut got: Vec<String> = interrupt(&h.db, &h.jobs).unwrap().into_iter().map(|r| r.id).collect();
        got.sort();
        let mut want = vec![held.clone(), waiting.clone()];
        want.sort();
        assert_eq!(got, want, "the rows it ended, for their events");
        assert_eq!(h.state(&held), JobState::Interrupted);
        assert_eq!(h.state(&waiting), JobState::Interrupted);
        assert_eq!(h.state(&ended), JobState::Failed, "an ended job is left alone");
        assert!(h.jobs.stop_requested(&held), "the run still going is told to stop");

        // The run that was going finishes late: its note does not land on a
        // row that already ended, and the waiting job never starts.
        gate.add_permits(1);
        h.until("the run to let go", |h| h.jobs.running() == 0).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(h.state(&held), JobState::Interrupted);
        assert_eq!(h.notes("a"), 0);
        assert_eq!(h.fake.labels_called(), ["held"]);
        assert!(h.row(&waiting).input_json.is_some(), "Try again still has the input");
    }

    #[tokio::test]
    async fn the_queue_looks_again_without_a_kick() {
        let h = Harness::with(2, Duration::from_millis(10), Duration::from_millis(30));
        h.go();
        tokio::time::sleep(Duration::from_millis(20)).await;
        // A row queued with no kick (as after a database error) still starts.
        let id = start(&h.db, &Jobs::default(), &extract("a", "x"), String::new(), "quiet".into(), false).unwrap().id;
        h.until_state(&id, JobState::Done).await;
    }

    #[test]
    fn changing_the_limits_kicks_the_queue() {
        let src = include_str!("../llm/budget.rs");
        let cmd = enclosing_fn(src, src.find("fn set_ai_limits(").unwrap() + 3);
        assert!(cmd.contains("state.jobs.kick()"), "a wider limit starts waiting jobs now");
        let exec = include_str!("../jobs_commands.rs");
        let max = enclosing_fn(exec, exec.find("fn max_concurrent(").unwrap() + 3);
        assert!(max.contains("Settings::default().max_concurrent") && !max.contains("unwrap_or(2)"));
    }

    #[test]
    fn the_event_carries_ids_and_state_only() {
        let e = JobEvent::changed("j", "a", JobState::Running, None);
        let v = serde_json::to_value(&e).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["accountId", "id", "progress", "removed", "state"]);
        assert_eq!(v["state"], "running");
        assert_eq!(v["removed"], false);
        let v = serde_json::to_value(JobEvent::removed("j", "a", JobState::Failed)).unwrap();
        assert_eq!((v["removed"].as_bool(), v["state"].as_str()), (Some(true), Some("failed")));
        let p = Progress::Ingest(IngestProgress { stage: IngestStage::Fetching, index: 2, total: 3, url_host: Some("youtube.com".into()) });
        let v = serde_json::to_value(JobEvent { progress: Some(p), ..e }).unwrap();
        assert_eq!(v["progress"]["kind"], "ingest");
        assert_eq!(v["progress"]["progress"]["index"], 2);
    }

    #[test]
    fn every_input_kind_is_the_specs_and_round_trips() {
        let inputs = [
            extract("a", "x"),
            ingest("a", &["https://x.example"], None),
            JobInput::Workflow(
                serde_json::from_value(serde_json::json!({
                    "account_id": "a", "workflow": "summarize", "source_text": "t",
                    "source": {"kind": "pasted"}, "title_override": null
                }))
                .unwrap(),
            ),
        ];
        for input in inputs {
            let v = serde_json::to_value(&input).unwrap();
            assert_eq!(v["kind"], input.kind());
            let back: JobInput = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(serde_json::to_value(&back).unwrap(), v);
        }
        let kinds = ["extract", "workflow", "append_extract", "append_workflow", "ingest", "studio"];
        let src = include_str!("mod.rs");
        for k in kinds {
            assert!(src.contains(&format!("=> \"{k}\",")), "kind {k}");
        }
    }

    /// Spec §7.2: a frozen job must end. Every way Jodd reaches an AI has a
    /// time limit, and a new one without one fails here.
    #[test]
    fn every_ai_call_has_a_time_limit() {
        // Every file under llm/ that starts an AI call (builds an HTTP
        // client, spawns a process, opens an ssh session or sends an MCP
        // request) holds a real time limit in its production code. A bare
        // `timeout(` is not one: it matches `connect_timeout(`.
        const STARTS: [&str; 5] = ["Client::builder()", "Command::new(", ".spawn()", "channel_open_session", ".call_tool("];
        const LIMITS: [&str; 2] = ["tokio::time::timeout(", ".timeout("];
        // Files allowed to start a call without a limit of their own. Empty:
        // the MCP `infer` path (llm/remote/mcp.rs, channel.rs) is bounded by
        // its caller, pinned below. A new file without a limit fails.
        const ALLOWED: [&str; 0] = [];
        let llm = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/llm");
        let mut starters = Vec::new();
        for entry in walkdir::WalkDir::new(&llm) {
            let entry = entry.unwrap();
            if entry.path().extension().map_or(true, |e| e != "rs") {
                continue;
            }
            let name = entry.path().strip_prefix(&llm).unwrap().to_string_lossy().replace('\\', "/");
            let src = std::fs::read_to_string(entry.path()).unwrap();
            let code = production(&src);
            let Some(start) = STARTS.iter().find(|m| code.contains(*m)) else { continue };
            starters.push(name.clone());
            if ALLOWED.contains(&name.as_str()) {
                continue;
            }
            assert!(
                LIMITS.iter().any(|l| code.contains(l)),
                "llm/{name} starts an AI call (`{start}`) with no time limit"
            );
        }
        for must in ["http.rs", "agent_cli.rs", "remote/exec.rs", "remote/mcp.rs"] {
            assert!(starters.iter().any(|s| s == must), "the scan missed llm/{must} ({starters:?}): it is broken, not the code");
        }
        let http = production(include_str!("../llm/http.rs"));
        assert!(http.contains(".read_timeout(") && http.contains(".timeout("), "the HTTP client has both limits");
        let cli = production(include_str!("../llm/agent_cli.rs"));
        let spawn = enclosing_fn(cli, cli.find(".spawn()").unwrap());
        assert!(spawn.contains("tokio::time::timeout("), "the agent CLI's wait is bounded");
        // The MCP `infer` call is unbounded in mcp.rs by design ("the
        // caller's to bound"); its caller races it against the deadline and
        // tells the host the same limit.
        let within = enclosing_fn(cli, cli.find("fn run_mcp_within(").unwrap() + 3);
        assert!(within.contains("tokio::time::sleep(deadline)"), "the MCP run is raced against its deadline");
        let attempt = enclosing_fn(cli, cli.find("fn mcp_attempt(").unwrap() + 3);
        assert!(attempt.contains("timeout_secs: Some("), "the host is told the run's limit");
    }

    /// `src` up to its first test-only item.
    fn production(src: &str) -> &str {
        let cut = ["#[cfg(test", "#[cfg(all(test"].iter().filter_map(|m| src.find(m)).min();
        &src[..cut.unwrap_or(src.len())]
    }

    /// The text of the function around byte `at`: from the last `fn ` before
    /// it to the next item at the same indentation.
    fn enclosing_fn(code: &str, at: usize) -> &str {
        let start = code[..at].rfind("fn ").unwrap_or(0);
        let line_start = code[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let indent = &code[line_start..start];
        let indent: String = indent.chars().take_while(|c| c.is_whitespace()).collect();
        let close = format!("\n{indent}}}");
        let end = code[at..].find(&close).map(|i| at + i).unwrap_or(code.len());
        &code[start..end]
    }

    /// Spec §6.1: job input stays in this database. Nothing that leaves the
    /// device reads the jobs table, and no log line names what a job holds.
    #[test]
    fn no_job_input_leaves_the_device() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut outward: Vec<std::path::PathBuf> = vec![
            root.join("src/db/backup.rs"),
            root.join("src/backup_commands.rs"),
            root.join("src/agent_files_commands.rs"),
            root.join("src/llm/receipts.rs"),
        ];
        for dir in ["../jodd-mcp/src", "src/agent_files", "src/agent_memory", "src/backup"] {
            for e in walkdir::WalkDir::new(root.join(dir)).into_iter().filter_map(Result::ok) {
                if e.path().extension().is_some_and(|x| x == "rs") {
                    outward.push(e.path().to_path_buf());
                }
            }
        }
        assert!(outward.len() > 10, "the scan found only {} files", outward.len());
        for p in &outward {
            let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            assert!(!text.contains("ai_jobs") && !text.contains("job_"), "{} reaches the jobs table", p.display());
        }
        let mut ours = vec![root.join("src/jobs_commands.rs")];
        for e in walkdir::WalkDir::new(root.join("src/jobs")).into_iter().filter_map(Result::ok) {
            if e.path().extension().is_some_and(|x| x == "rs") {
                ours.push(e.path().to_path_buf());
            }
        }
        let mut lines = 0;
        for p in &ours {
            let text = std::fs::read_to_string(p).unwrap();
            let text = production(&text);
            let mut from = 0;
            while let Some(at) = text[from..].find("log!(").map(|i| i + from) {
                let end = text[at..].find(");").map(|i| at + i).unwrap_or(text.len());
                let call = &text[at..end];
                from = end;
                lines += 1;
                for word in ["input", "form", "source_text"] {
                    assert!(!call.contains(word), "{}: a log line names `{word}`: {call}", p.display());
                }
            }
        }
        assert!(lines >= 5, "found only {lines} log lines — the scan is broken");
        // Receipts see only the request id the run was admitted under.
        assert!(!include_str!("../llm/receipts.rs").contains("jobs::"));
    }
}
