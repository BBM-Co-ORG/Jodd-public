//! Background AI jobs (spec 2026-12-14-background-ai-jobs-design 6.1).

use super::*;

/// Stored as snake_case text in `ai_jobs.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    NeedsUser,
    Done,
    Failed,
    Stopped,
    Interrupted,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::NeedsUser => "needs_user",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Stopped => "stopped",
            JobState::Interrupted => "interrupted",
        }
    }

    fn parse(s: &str) -> Option<JobState> {
        Some(match s {
            "queued" => JobState::Queued,
            "running" => JobState::Running,
            "needs_user" => JobState::NeedsUser,
            "done" => JobState::Done,
            "failed" => JobState::Failed,
            "stopped" => JobState::Stopped,
            "interrupted" => JobState::Interrupted,
            _ => return None,
        })
    }

    /// Every state but queued/running stamps `finished_at`; `needs_user`
    /// starts its 7-day retention clock there too.
    fn stamps_finish(self) -> bool {
        !matches!(self, JobState::Queued | JobState::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRow {
    pub id: String,
    pub request_id: String,
    pub account_id: String,
    pub kind: String,
    pub state: JobState,
    pub label: String,
    pub input_json: Option<String>,
    pub form_json: Option<String>,
    pub result_uuid: Option<String>,
    pub result_label: Option<String>,
    pub result_json: Option<String>,
    pub message: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    /// The dialog's "link after extract" tick: what Open runs when the job
    /// finishes with no dialog open. Survives done and a restart.
    pub suggest_links: bool,
}

/// Where each path finishes a job from (`JobDone::from`).
pub const FROM_RUN: &[JobState] = &[JobState::Running];
pub const FROM_PREVIEW: &[JobState] = &[JobState::NeedsUser];
pub const FROM_ENDED: &[JobState] = &[JobState::Failed, JobState::Stopped, JobState::Interrupted];

pub struct JobDone<'a> {
    pub job_id: &'a str,
    pub result_uuid: &'a str,
    pub result_label: &'a str,
    /// What the screen needs beyond the note itself (an ingest's saved source
    /// copies, as JSON). Written with the note; `None` clears the column,
    /// which for a confirmed preview drops the preview.
    pub result_json: Option<&'a str>,
    /// The states this path may finish the job from: `running` for a run,
    /// `needs_user` for a confirmed preview, an ended state for "Save the text
    /// without AI". Anything else (a second confirm, a retry that raced) is an
    /// error, and the note rolls back.
    pub from: &'a [JobState],
}

/// `'a','b'` for an `IN (..)`: the states' fixed names, never user text.
fn states_sql(states: &[JobState]) -> String {
    if states.is_empty() {
        return "NULL".into();
    }
    states.iter().map(|s| format!("'{}'", s.as_str())).collect::<Vec<_>>().join(",")
}

const DONE_WINDOW_MS: i64 = 86_400_000;
const OTHER_WINDOW_MS: i64 = 604_800_000;

const COLS: &str = "id, request_id, account_id, kind, state, label, input_json, form_json, \
                    result_uuid, result_label, result_json, message, created_at, finished_at, \
                    suggest_links";

fn row_to_job(r: &rusqlite::Row<'_>) -> SqlResult<JobRow> {
    let state: String = r.get(4)?;
    Ok(JobRow {
        id: r.get(0)?,
        request_id: r.get(1)?,
        account_id: r.get(2)?,
        kind: r.get(3)?,
        state: JobState::parse(&state).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                format!("unknown job state {state:?}").into(),
            )
        })?,
        label: r.get(5)?,
        input_json: r.get(6)?,
        form_json: r.get(7)?,
        result_uuid: r.get(8)?,
        result_label: r.get(9)?,
        result_json: r.get(10)?,
        message: r.get(11)?,
        created_at: r.get(12)?,
        finished_at: r.get(13)?,
        suggest_links: r.get::<_, i64>(14)? != 0,
    })
}

/// Mark a job done inside the caller's transaction (the note writers commit
/// the note and the job together). Clears the input: pasted text must not
/// outlive the run.
///
/// A job that no longer exists (its account was removed mid-run), or is not
/// in one of `done.from` (finished already, or requeued), is an error
/// (`QueryReturnedNoRows`): the caller's transaction rolls back, so no note is
/// written twice, or for a job the user removed.
pub(super) fn job_finish_tx(
    tx: &rusqlite::Transaction<'_>,
    done: &JobDone<'_>,
    now_ms: i64,
) -> SqlResult<()> {
    let n = tx.execute(
        &format!(
            "UPDATE ai_jobs SET state = 'done', result_uuid = ?2, result_label = ?3, \
             finished_at = ?4, result_json = ?5, input_json = NULL, form_json = NULL WHERE id = ?1 AND state IN ({})",
            states_sql(done.from)
        ),
        params![done.job_id, done.result_uuid, done.result_label, now_ms, done.result_json],
    )?;
    if n == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Test-only: make `finish_in_tx` fail, standing in for a kill between the
    /// note write and the job's `done` write. Per thread, so parallel tests
    /// cannot trip each other.
    pub(super) static FAIL_AFTER_NOTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The note writers' one call: finish the job (if any) inside their
/// transaction, just before it commits.
pub(super) fn finish_in_tx(tx: &rusqlite::Transaction<'_>, done: Option<&JobDone<'_>>) -> SqlResult<()> {
    let Some(done) = done else { return Ok(()) };
    #[cfg(test)]
    if FAIL_AFTER_NOTE.with(|f| f.get()) {
        return Err(rusqlite::Error::ExecuteReturnedResults);
    }
    job_finish_tx(tx, done, now_ms())
}

impl Db {
    pub fn job_insert(&self, row: &JobRow) -> SqlResult<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            &format!("INSERT INTO ai_jobs ({COLS}, queued_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)"),
            params![
                row.id,
                row.request_id,
                row.account_id,
                row.kind,
                row.state.as_str(),
                row.label,
                row.input_json,
                row.form_json,
                row.result_uuid,
                row.result_label,
                row.result_json,
                row.message,
                row.created_at,
                row.finished_at,
                row.suggest_links as i64,
                // Joins the queue when it is made: `start` stamps `created_at` now.
                row.created_at
            ],
        )?;
        Ok(())
    }

    pub fn job_get(&self, id: &str) -> SqlResult<Option<JobRow>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {COLS} FROM ai_jobs WHERE id = ?1"),
            params![id],
            row_to_job,
        )
        .optional()
    }

    /// Newest first.
    pub fn job_list(&self) -> SqlResult<Vec<JobRow>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM ai_jobs ORDER BY created_at DESC, id"
        ))?;
        let rows = stmt.query_map([], row_to_job)?.collect::<SqlResult<Vec<_>>>()?;
        Ok(rows)
    }

    /// Returns whether a row changed. A terminal state (and `needs_user`)
    /// stamps `finished_at`; `Done` also clears the input, as `job_finish_tx` does.
    pub fn job_set_state(
        &self,
        id: &str,
        state: JobState,
        message: Option<&str>,
        result_json: Option<&str>,
    ) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let finished = state.stamps_finish().then(now_ms);
        let n = conn.execute(
            "UPDATE ai_jobs SET state = ?2, message = ?3, result_json = ?4, finished_at = ?5, \
             input_json = CASE WHEN ?2 = 'done' THEN NULL ELSE input_json END, \
             form_json = CASE WHEN ?2 = 'done' THEN NULL ELSE form_json END WHERE id = ?1",
            params![id, state.as_str(), message, result_json, finished],
        )?;
        Ok(n > 0)
    }

    /// Try again: new request id, back to queued at the back of the queue,
    /// outcome cleared. The input stays, because that is what the retry runs.
    /// Only from an ended state: never `done` (a raced save or confirm already
    /// made its note) and never `running`. A `needs_user` row counts as ended
    /// unless `result_json` holds a low-confidence preview: that one exits
    /// through confirm or remove (ruling R15).
    pub fn job_requeue(&self, id: &str, new_request_id: &str) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE ai_jobs SET request_id = ?2, state = 'queued', message = NULL, \
             result_json = NULL, finished_at = NULL, \
             queued_at = MAX(?3, (SELECT COALESCE(MAX(queued_at), 0) + 1 FROM ai_jobs)) \
             WHERE id = ?1 AND (state IN ('failed', 'stopped', 'interrupted') \
                 OR (state = 'needs_user' AND result_json IS NULL))",
            params![id, new_request_id, now_ms()],
        )?;
        Ok(n > 0)
    }

    /// The runner's claim: the oldest `queued` row becomes `running`, in one
    /// step under the connection lock, so a Stop or Remove that lands at the
    /// same moment sees one state or the other, never both.
    pub fn job_start_next(&self) -> SqlResult<Option<JobRow>> {
        let conn = self.conn.lock().unwrap();
        let row = conn
            .query_row(
                &format!(
                    "SELECT {COLS} FROM ai_jobs WHERE state = 'queued' \
                     ORDER BY queued_at, rowid LIMIT 1"
                ),
                [],
                row_to_job,
            )
            .optional()?;
        let Some(mut row) = row else { return Ok(None) };
        conn.execute("UPDATE ai_jobs SET state = 'running' WHERE id = ?1", params![row.id])?;
        row.state = JobState::Running;
        Ok(Some(row))
    }

    /// `job_set_state`, only while the row is still in `from`. `false` when it
    /// is not (moved on, or gone).
    pub fn job_set_state_if(
        &self,
        id: &str,
        from: JobState,
        state: JobState,
        message: Option<&str>,
        result_json: Option<&str>,
    ) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        let finished = state.stamps_finish().then(now_ms);
        let n = conn.execute(
            "UPDATE ai_jobs SET state = ?2, message = ?3, result_json = ?4, finished_at = ?5, \
             input_json = CASE WHEN ?2 = 'done' THEN NULL ELSE input_json END, \
             form_json = CASE WHEN ?2 = 'done' THEN NULL ELSE form_json END \
             WHERE id = ?1 AND state = ?6",
            params![id, state.as_str(), message, result_json, finished, from.as_str()],
        )?;
        Ok(n > 0)
    }

    /// Remove a row that is not running. `false` when it is running or gone.
    pub fn job_remove_unless_running(&self, id: &str) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM ai_jobs WHERE id = ?1 AND state != 'running'", params![id])? > 0)
    }

    /// Every job of `account_id`, with its state: what an account removal
    /// takes with it, collected before `delete_account`.
    pub fn job_states_for_account(&self, account_id: &str) -> SqlResult<Vec<(String, JobState)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, state FROM ai_jobs WHERE account_id = ?1 ORDER BY rowid")?;
        let rows = stmt
            .query_map(params![account_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<SqlResult<Vec<_>>>()?;
        Ok(rows.into_iter().map(|(id, s)| (id, JobState::parse(&s).unwrap_or(JobState::Interrupted))).collect())
    }

    /// Whether any job waits to run.
    pub fn job_has_queued(&self) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT EXISTS(SELECT 1 FROM ai_jobs WHERE state = 'queued')", [], |r| r.get(0))
    }

    /// Whether any job waits or runs, by its row.
    pub fn job_has_unfinished(&self) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT EXISTS(SELECT 1 FROM ai_jobs WHERE state IN ('queued', 'running'))", [], |r| r.get(0))
    }

    /// The ids of every job that waits or runs, by its row (Stop and quit).
    pub fn job_unfinished_ids(&self) -> SqlResult<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id FROM ai_jobs WHERE state IN ('queued', 'running') ORDER BY rowid")?;
        let ids = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<SqlResult<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn job_remove(&self, id: &str) -> SqlResult<bool> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM ai_jobs WHERE id = ?1", params![id])? > 0)
    }

    /// At launch nothing is running: queued and running rows become interrupted.
    pub fn job_interrupt_unfinished(&self) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE ai_jobs SET state = 'interrupted', finished_at = ?1 \
             WHERE state IN ('queued', 'running')",
            params![now_ms()],
        )
    }

    /// Done rows go after 24 h; stopped, failed, interrupted and needs_user
    /// after 7 days. Queued and running are never touched.
    pub fn job_prune(&self, now_ms: i64) -> SqlResult<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM ai_jobs WHERE \
             (state = 'done' AND COALESCE(finished_at, created_at) < ?1) OR \
             (state IN ('stopped','failed','interrupted','needs_user') \
              AND COALESCE(finished_at, created_at) < ?2)",
            params![now_ms - DONE_WINDOW_MS, now_ms - OTHER_WINDOW_MS],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_db;

    fn job(id: &str, account: &str, state: JobState) -> JobRow {
        JobRow {
            id: id.into(),
            request_id: format!("req-{id}"),
            account_id: account.into(),
            kind: "extract".into(),
            state,
            label: "3 links".into(),
            input_json: Some("{\"text\":\"pasted\"}".into()),
            form_json: Some("{\"title\":\"t\"}".into()),
            result_uuid: Some("u1".into()),
            result_label: Some("Notes/x".into()),
            result_json: Some("{}".into()),
            message: Some("m".into()),
            created_at: 1_000,
            finished_at: Some(2_000),
            suggest_links: false,
        }
    }

    fn with_finish(mut j: JobRow, at: i64) -> JobRow {
        j.finished_at = Some(at);
        j
    }

    #[test]
    fn a_job_round_trips() {
        let db = temp_db();
        let j = job("j1", "a", JobState::NeedsUser);
        db.job_insert(&j).unwrap();
        assert_eq!(db.job_get("j1").unwrap(), Some(j.clone()));
        assert_eq!(db.job_list().unwrap(), vec![j]);
        assert_eq!(db.job_get("nope").unwrap(), None);
    }

    #[test]
    fn finishing_clears_the_input() {
        let db = temp_db();
        db.job_insert(&job("j1", "a", JobState::Running)).unwrap();
        {
            let mut conn = db.conn.lock().unwrap();
            let tx = conn.transaction().unwrap();
            job_finish_tx(&tx, &JobDone { job_id: "j1", result_uuid: "n1", result_label: "Notes", result_json: None, from: FROM_RUN }, 5_000).unwrap();
            tx.commit().unwrap();
        }
        let got = db.job_get("j1").unwrap().unwrap();
        assert_eq!(got.state, JobState::Done);
        assert_eq!(got.input_json, None);
        assert_eq!(got.form_json, None);
        assert_eq!(got.result_uuid.as_deref(), Some("n1"));
        assert_eq!(got.result_label.as_deref(), Some("Notes"));
        assert_eq!(got.finished_at, Some(5_000));
    }

    #[test]
    fn launch_marks_running_and_queued_interrupted() {
        let db = temp_db();
        db.job_insert(&job("q", "a", JobState::Queued)).unwrap();
        db.job_insert(&job("r", "a", JobState::Running)).unwrap();
        db.job_insert(&job("d", "a", JobState::Done)).unwrap();
        assert_eq!(db.job_interrupt_unfinished().unwrap(), 2);
        assert_eq!(db.job_get("q").unwrap().unwrap().state, JobState::Interrupted);
        assert_eq!(db.job_get("r").unwrap().unwrap().state, JobState::Interrupted);
        assert_eq!(db.job_get("d").unwrap().unwrap(), job("d", "a", JobState::Done));
    }

    #[test]
    fn prune_keeps_the_promised_windows() {
        let db = temp_db();
        let now = 10_000_000_000i64;
        let h = 3_600_000i64;
        let d = 24 * h;
        db.job_insert(&with_finish(job("done_old", "a", JobState::Done), now - 24 * h - 1)).unwrap();
        db.job_insert(&with_finish(job("done_new", "a", JobState::Done), now - 23 * h)).unwrap();
        db.job_insert(&with_finish(job("fail_old", "a", JobState::Failed), now - 7 * d - 1)).unwrap();
        db.job_insert(&with_finish(job("fail_new", "a", JobState::Failed), now - 6 * d)).unwrap();
        let mut run = job("run", "a", JobState::Running);
        run.created_at = 1;
        run.finished_at = None;
        db.job_insert(&run).unwrap();
        let mut que = job("que", "a", JobState::Queued);
        que.created_at = 1;
        que.finished_at = None;
        db.job_insert(&que).unwrap();
        assert_eq!(db.job_prune(now).unwrap(), 2);
        assert!(db.job_get("done_old").unwrap().is_none());
        assert!(db.job_get("fail_old").unwrap().is_none());
        for id in ["done_new", "fail_new", "run", "que"] {
            assert!(db.job_get(id).unwrap().is_some(), "{id} must stay");
        }
    }

    #[test]
    fn requeue_sets_a_new_request_id_and_queued() {
        let db = temp_db();
        db.job_insert(&job("j", "a", JobState::Failed)).unwrap();
        assert!(db.job_requeue("j", "req-new").unwrap());
        let got = db.job_get("j").unwrap().unwrap();
        assert_eq!(got.request_id, "req-new");
        assert_eq!(got.state, JobState::Queued);
        assert_eq!(got.message, None);
        assert_eq!(got.result_json, None);
        assert_eq!(got.finished_at, None);
        assert_eq!(got.input_json.as_deref(), Some("{\"text\":\"pasted\"}"));
        assert!(!db.job_requeue("missing", "x").unwrap());
    }

    #[test]
    fn set_state_stamps_finish_and_remove_works() {
        let db = temp_db();
        db.job_insert(&job("j", "a", JobState::Queued)).unwrap();
        assert!(db.job_set_state("j", JobState::Running, None, None).unwrap());
        assert_eq!(db.job_get("j").unwrap().unwrap().finished_at, None);
        assert!(db.job_set_state("j", JobState::NeedsUser, Some("m"), Some("{}")).unwrap());
        assert!(db.job_get("j").unwrap().unwrap().finished_at.is_some());
        assert!(!db.job_set_state("nope", JobState::Done, None, None).unwrap());
        assert!(db.job_remove("j").unwrap());
        assert!(!db.job_remove("j").unwrap());
    }

    #[test]
    fn removing_an_account_removes_its_jobs() {
        let db = temp_db();
        db.job_insert(&job("ja", "a", JobState::Done)).unwrap();
        db.job_insert(&job("jb", "b", JobState::Done)).unwrap();
        db.delete_account("a").unwrap();
        assert!(db.job_get("ja").unwrap().is_none());
        assert!(db.job_get("jb").unwrap().is_some());
    }

    #[test]
    fn the_runner_claims_the_oldest_queued_row_once() {
        let db = temp_db();
        let mut later = job("later", "a", JobState::Queued);
        later.created_at = 2_000;
        db.job_insert(&later).unwrap();
        // Same millisecond: insertion order decides.
        db.job_insert(&job("first", "a", JobState::Queued)).unwrap();
        db.job_insert(&job("second", "a", JobState::Queued)).unwrap();
        db.job_insert(&job("done", "a", JobState::Done)).unwrap();
        assert!(db.job_has_queued().unwrap());
        let ids: Vec<String> = std::iter::from_fn(|| db.job_start_next().unwrap()).map(|r| {
            assert_eq!(r.state, JobState::Running);
            r.id
        }).collect();
        assert_eq!(ids, ["first", "second", "later"]);
        assert!(!db.job_has_queued().unwrap());
        assert_eq!(db.job_get("first").unwrap().unwrap().state, JobState::Running);
    }

    #[test]
    fn try_again_goes_to_the_back_of_the_queue_and_only_from_an_end() {
        let db = temp_db();
        let mut old = job("old", "a", JobState::Failed);
        old.created_at = 1_000;
        db.job_insert(&old).unwrap();
        let mut queued = job("queued", "a", JobState::Queued);
        queued.created_at = i64::MAX / 2;
        db.job_insert(&queued).unwrap();
        assert!(db.job_requeue("old", "r2").unwrap());
        let ids: Vec<String> = std::iter::from_fn(|| db.job_start_next().unwrap()).map(|r| r.id).collect();
        assert_eq!(ids, ["queued", "old"], "a retried job waits behind the queue it rejoined");
        // Running now: never requeued; nor once done.
        assert!(!db.job_requeue("old", "r3").unwrap());
        assert_eq!(db.job_get("old").unwrap().unwrap().request_id, "r2");
        db.job_insert(&job("done", "a", JobState::Done)).unwrap();
        assert!(!db.job_requeue("done", "r4").unwrap());
        assert_eq!(db.job_get("done").unwrap().unwrap().state, JobState::Done);
    }

    #[test]
    fn a_needs_user_job_requeues_unless_it_holds_a_preview() {
        let db = temp_db();
        let mut consent = job("consent", "a", JobState::NeedsUser);
        consent.result_json = None;
        db.job_insert(&consent).unwrap();
        db.job_insert(&job("preview", "a", JobState::NeedsUser)).unwrap(); // result_json = Some
        assert!(db.job_requeue("consent", "r1").unwrap());
        assert_eq!(db.job_get("consent").unwrap().unwrap().state, JobState::Queued);
        assert!(!db.job_requeue("preview", "r2").unwrap(), "a preview exits via confirm or remove");
        assert_eq!(db.job_get("preview").unwrap().unwrap().state, JobState::NeedsUser);
    }

    #[test]
    fn a_finish_writes_the_result_json_and_a_row_keeps_its_link_intent() {
        let db = temp_db();
        let mut j = job("j", "a", JobState::Running);
        j.result_json = None;
        j.suggest_links = true;
        db.job_insert(&j).unwrap();
        assert!(db.job_get("j").unwrap().unwrap().suggest_links);
        {
            let mut conn = db.conn.lock().unwrap();
            let tx = conn.transaction().unwrap();
            let done = JobDone { job_id: "j", result_uuid: "n", result_label: "Notes", result_json: Some("{\"copies\":[]}"), from: FROM_RUN };
            job_finish_tx(&tx, &done, 5_000).unwrap();
            tx.commit().unwrap();
        }
        let row = db.job_get("j").unwrap().unwrap();
        assert_eq!(row.result_json.as_deref(), Some("{\"copies\":[]}"));
        assert!(row.suggest_links, "the tick survives done");
    }

    #[test]
    fn a_finish_needs_the_state_its_path_finishes_from() {
        let db = temp_db();
        db.job_insert(&job("j", "a", JobState::NeedsUser)).unwrap();
        let finish = |from| {
            let mut conn = db.conn.lock().unwrap();
            let tx = conn.transaction().unwrap();
            let r = job_finish_tx(&tx, &JobDone { job_id: "j", result_uuid: "n", result_label: "Notes", result_json: None, from }, 5_000);
            if r.is_ok() {
                tx.commit().unwrap();
            }
            r.is_ok()
        };
        assert!(!finish(FROM_RUN), "a run cannot finish a job waiting on the user");
        assert!(!finish(FROM_ENDED));
        assert!(finish(FROM_PREVIEW));
        assert!(!finish(FROM_PREVIEW), "a second confirm finds it done");
        assert_eq!(db.job_get("j").unwrap().unwrap().state, JobState::Done);
    }

    #[test]
    fn a_conditional_change_needs_the_expected_state() {
        let db = temp_db();
        db.job_insert(&job("j", "a", JobState::Running)).unwrap();
        assert!(!db.job_set_state_if("j", JobState::Queued, JobState::Stopped, None, None).unwrap());
        assert_eq!(db.job_get("j").unwrap().unwrap().state, JobState::Running);
        assert!(!db.job_remove_unless_running("j").unwrap(), "a running job stays");
        assert!(db.job_set_state_if("j", JobState::Running, JobState::Failed, Some("m"), None).unwrap());
        let got = db.job_get("j").unwrap().unwrap();
        assert_eq!((got.state, got.message.as_deref()), (JobState::Failed, Some("m")));
        assert!(got.finished_at.is_some());
        assert!(db.job_remove_unless_running("j").unwrap());
        assert!(!db.job_set_state_if("j", JobState::Failed, JobState::Stopped, None, None).unwrap(), "gone");
    }

    #[test]
    fn set_state_done_clears_the_input() {
        let db = temp_db();
        db.job_insert(&job("j", "a", JobState::Running)).unwrap();
        assert!(db.job_set_state("j", JobState::Done, None, None).unwrap());
        let got = db.job_get("j").unwrap().unwrap();
        assert_eq!(got.input_json, None);
        assert_eq!(got.form_json, None);
        // Other states keep the input: a retry runs it.
        db.job_insert(&job("k", "a", JobState::Running)).unwrap();
        assert!(db.job_set_state("k", JobState::Failed, Some("m"), None).unwrap());
        assert!(db.job_get("k").unwrap().unwrap().input_json.is_some());
    }

    fn running_job(db: &Db, id: &str) {
        let mut j = job(id, "a", JobState::Running);
        j.result_uuid = None;
        j.result_label = None;
        j.finished_at = None;
        db.job_insert(&j).unwrap();
    }

    fn done_for<'a>(job_id: &'a str, uuid: &'a str) -> JobDone<'a> {
        JobDone { job_id, result_uuid: uuid, result_label: "Notes", result_json: None, from: FROM_RUN }
    }

    fn assert_finished(db: &Db, job_id: &str, uuid: &str) {
        let got = db.job_get(job_id).unwrap().unwrap();
        assert_eq!(got.state, JobState::Done);
        assert_eq!(got.result_uuid.as_deref(), Some(uuid));
        assert_eq!(got.input_json, None);
    }

    fn assert_untouched(db: &Db, job_id: &str) {
        let got = db.job_get(job_id).unwrap().unwrap();
        assert_eq!(got.state, JobState::Running);
        assert!(got.input_json.is_some());
    }

    fn actor() -> crate::provenance::Actor {
        crate::provenance::Actor::test()
    }

    #[test]
    fn a_note_and_its_job_commit_together() {
        // insert_local_new_for_job
        let db = temp_db();
        running_job(&db, "j1");
        let n = crate::test_support::note("a", "n1").build();
        db.insert_local_new_for_job(&n, &actor(), Some(&done_for("j1", "n1"))).unwrap();
        assert!(db.get("n1", "a").unwrap().is_some());
        assert_finished(&db, "j1", "n1");

        // write_ingest_for_job
        running_job(&db, "j2");
        let derived = crate::test_support::note("a", "n2").build();
        let skipped = db
            .write_ingest_for_job(&[], &[], &derived, &actor(), Some(&done_for("j2", "n2")))
            .unwrap();
        assert!(skipped.is_empty());
        assert!(db.get("n2", "a").unwrap().is_some());
        assert_finished(&db, "j2", "n2");

        // apply_local_edit_versioned_for_job
        running_job(&db, "j3");
        let v = db.get("n1", "a").unwrap().unwrap().local_version;
        let ok = db
            .apply_local_edit_versioned_for_job("n1", "a", "T", "<div>T</div>", "Notes", v, &actor(), Some(&done_for("j3", "n1")))
            .unwrap();
        assert!(ok);
        assert_eq!(db.get("n1", "a").unwrap().unwrap().title, "T");
        assert_finished(&db, "j3", "n1");
    }

    #[test]
    fn a_failed_write_leaves_the_job_running() {
        let db = temp_db();
        crate::test_support::note("a", "dup").insert(&db);
        running_job(&db, "j1");
        let n = crate::test_support::note("a", "dup").build();
        assert!(db.insert_local_new_for_job(&n, &actor(), Some(&done_for("j1", "dup"))).is_err());
        assert_untouched(&db, "j1");

        running_job(&db, "j2");
        let derived = crate::test_support::note("a", "dup").build();
        assert!(db.write_ingest_for_job(&[], &[], &derived, &actor(), Some(&done_for("j2", "dup"))).is_err());
        assert_untouched(&db, "j2");

        // A refused versioned edit (stale version) is Ok(false) and leaves the job.
        running_job(&db, "j3");
        let v = db.get("dup", "a").unwrap().unwrap().local_version;
        let ok = db
            .apply_local_edit_versioned_for_job("dup", "a", "T", "<div>T</div>", "Notes", v + 9, &actor(), Some(&done_for("j3", "dup")))
            .unwrap();
        assert!(!ok);
        assert_untouched(&db, "j3");
    }

    #[test]
    fn a_kill_between_the_writes_cannot_split_them() {
        let db = temp_db();
        crate::test_support::note("a", "old").insert(&db);
        running_job(&db, "j1");
        running_job(&db, "j2");
        running_job(&db, "j3");
        FAIL_AFTER_NOTE.with(|f| f.set(true));
        let n = crate::test_support::note("a", "n1").build();
        let r1 = db.insert_local_new_for_job(&n, &actor(), Some(&done_for("j1", "n1")));
        let derived = crate::test_support::note("a", "n2").build();
        let r2 = db.write_ingest_for_job(&[], &[], &derived, &actor(), Some(&done_for("j2", "n2")));
        let v = db.get("old", "a").unwrap().unwrap().local_version;
        let r3 = db.apply_local_edit_versioned_for_job("old", "a", "T", "<div>T</div>", "Notes", v, &actor(), Some(&done_for("j3", "old")));
        FAIL_AFTER_NOTE.with(|f| f.set(false));
        assert!(r1.is_err() && r2.is_err() && r3.is_err());
        assert!(db.get("n1", "a").unwrap().is_none());
        assert!(db.get("n2", "a").unwrap().is_none());
        assert_ne!(db.get("old", "a").unwrap().unwrap().title, "T");
        for id in ["j1", "j2", "j3"] {
            assert_untouched(&db, id);
        }
    }

    #[test]
    fn a_missing_job_rolls_back_the_note() {
        let db = temp_db();
        crate::test_support::note("a", "old").insert(&db);
        let n = crate::test_support::note("a", "n1").build();
        assert!(db.insert_local_new_for_job(&n, &actor(), Some(&done_for("ghost", "n1"))).is_err());
        assert!(db.get("n1", "a").unwrap().is_none());

        let derived = crate::test_support::note("a", "n2").build();
        assert!(db.write_ingest_for_job(&[], &[], &derived, &actor(), Some(&done_for("ghost", "n2"))).is_err());
        assert!(db.get("n2", "a").unwrap().is_none());

        let v = db.get("old", "a").unwrap().unwrap().local_version;
        assert!(db
            .apply_local_edit_versioned_for_job("old", "a", "T", "<div>T</div>", "Notes", v, &actor(), Some(&done_for("ghost", "old")))
            .is_err());
        assert_ne!(db.get("old", "a").unwrap().unwrap().title, "T");
    }
}
