//! Closing or quitting with AI jobs left (spec 2026-12-14 §7.1). Desktop
//! only: Android's Back already backgrounds Jodd, so nothing here asks there.
//!
//! Closing the main window, ⌘Q, Dock › Quit and an exit Jodd did not ask for
//! all go through one question while a job waits or runs:
//!
//! ```text
//! 1 AI job is still running.
//! [Finish, then quit]   [Stop and quit]   [Cancel]
//! ```
//!
//! The page shows it (`QuitWithJobs.svelte`) on `quit-requested` and answers
//! with `answer_quit`. "Finish, then quit" hides the window and leaves when
//! the queue empties (`on_queue_empty`); opening Jodd again meanwhile
//! (`focus_main_window`: the Dock's reopen, a second launch, a shortcut, a
//! shared link) cancels it. "Stop and quit" stops every job, waits for them
//! at most `STOP_WAIT`, and destroys the main window, which quits the way
//! closing it always has. With no jobs nothing is asked and closing quits as
//! before.
//!
//! "Jobs left" is the queue's own test (`jobs::queue_empty`): rows that are
//! queued or running. A job that needs the user, stopped or failed never
//! keeps Jodd from quitting.

use crate::AppState;
use std::sync::Mutex;
use std::time::Duration;

/// Sent to the page when it must ask; the payload is `{running: n}`.
pub(crate) const EVENT: &str = "quit-requested";

/// The longest "Stop and quit" waits for stopped jobs to settle before it
/// quits anyway (a job still running then is interrupted at the next launch).
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(5);

/// Between the last job's end and the exit, so the system notice the runner
/// just posted (asynchronously, on macOS) is delivered before the process goes.
pub(crate) const NOTICE_GRACE: Duration = Duration::from_secs(2);

/// The person's answer to the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitChoice {
    FinishThenQuit,
    StopAndQuit,
    Cancel,
}

/// Where a quit stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuitState {
    /// Nothing decided: a close or quit with jobs left asks.
    #[default]
    Idle,
    /// "Finish, then quit": the window is hidden, and Jodd leaves when the
    /// queue empties unless it is opened again first.
    Pending,
    /// Still pending: the queue emptied and Jodd waits `NOTICE_GRACE` for
    /// the last notice before it leaves. A reopen in that time cancels the
    /// quit; a job queued in that time sends it back to `Pending`.
    Finishing,
    /// Leaving now. Nothing holds a close, an exit or a terminate any more.
    Leaving,
}

/// What the app does after a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Stay,
    /// Hide the main window and wait for the queue to empty.
    HideAndWait,
    /// `app.exit(0)`.
    Exit,
    /// Wait `NOTICE_GRACE`, then ask `grace_over` whether to leave.
    Grace,
    /// Stop every job, wait at most `STOP_WAIT`, destroy the main window.
    StopAll,
}

impl QuitState {
    /// The person answered the question. `queue_empty`: nothing waits or
    /// runs now (the last job may have ended while the question was up).
    pub(crate) fn answer(self, choice: QuitChoice, queue_empty: bool) -> (QuitState, Step) {
        if self == QuitState::Leaving {
            return (self, Step::Stay);
        }
        match choice {
            QuitChoice::Cancel => (QuitState::Idle, Step::Stay),
            QuitChoice::FinishThenQuit if queue_empty => (QuitState::Leaving, Step::Exit),
            QuitChoice::FinishThenQuit => (QuitState::Pending, Step::HideAndWait),
            QuitChoice::StopAndQuit => (QuitState::Leaving, Step::StopAll),
        }
    }

    /// The queue emptied (said on every look at an empty queue): the grace
    /// starts once, and the quit is still pending through it.
    pub(crate) fn queue_emptied(self) -> (QuitState, Step) {
        match self {
            QuitState::Pending => (QuitState::Finishing, Step::Grace),
            other => (other, Step::Stay),
        }
    }

    /// The grace is over. Leave only if the quit is still pending and the
    /// queue is still empty; a job queued meanwhile is waited for again.
    pub(crate) fn grace_over(self, queue_empty: bool) -> (QuitState, Step) {
        match self {
            QuitState::Finishing if queue_empty => (QuitState::Leaving, Step::Exit),
            QuitState::Finishing => (QuitState::Pending, Step::Stay),
            other => (other, Step::Stay),
        }
    }

    /// The main window was opened again: a pending quit is cancelled, in
    /// its grace too. A quit already leaving is not called back.
    pub(crate) fn reopened(self) -> QuitState {
        match self {
            QuitState::Pending | QuitState::Finishing => QuitState::Idle,
            other => other,
        }
    }

    /// "Finish, then quit" is waiting (for the queue, or in its grace).
    pub(crate) fn is_pending(self) -> bool {
        matches!(self, QuitState::Pending | QuitState::Finishing)
    }

    /// Whether a close or quit must ask first, with `jobs_left` jobs.
    pub(crate) fn holds(self, jobs_left: usize) -> bool {
        self != QuitState::Leaving && jobs_left > 0
    }
}

/// Closing the main window asks only with a job running or waiting; with
/// none it quits exactly as it always has.
pub(crate) fn should_hold_close(running: usize, queued: usize) -> bool {
    running + queued > 0
}

/// macOS: `keyAEQuitReason`, and the reasons that mean log out, restart or
/// shut down (AERegistry.h). Those quits are never held: a "cancel" would
/// stop the Mac from logging out, so the jobs become interrupted instead.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const KEY_AE_QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
const SYSTEM_QUIT_REASONS: [[u8; 4]; 6] = [
    *b"logo", // kAELogOut
    *b"rlgo", // kAEReallyLogOut
    *b"rrst", // kAEShowRestartDialog
    *b"rsdn", // kAEShowShutdownDialog
    *b"rest", // kAERestart
    *b"shut", // kAEShutDown
];

/// The quit reason from the `keyAEQuitReason` descriptor: Apple reads it as
/// a type code (`typeCodeValue`); an enum-typed descriptor answers 0 there,
/// so its `enumCodeValue` is the fallback. 0 from both is no reason.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn quit_reason_code(type_code: u32, enum_code: u32) -> Option<u32> {
    [type_code, enum_code].into_iter().find(|&c| c != 0)
}

/// The quit is the system's own (log out, restart, shut down).
pub(crate) fn is_system_quit(reason: Option<u32>) -> bool {
    reason.is_some_and(|r| SYSTEM_QUIT_REASONS.iter().any(|code| u32::from_be_bytes(*code) == r))
}

/// The app's quit state. One per process, in `AppState`.
#[derive(Default)]
pub struct Quit(Mutex<QuitState>);

impl Quit {
    pub(crate) fn get(&self) -> QuitState {
        *self.0.lock().unwrap()
    }

    /// Apply `f` and return the step it chose.
    fn step(&self, f: impl FnOnce(QuitState) -> (QuitState, Step)) -> Step {
        let mut s = self.0.lock().unwrap();
        let (next, step) = f(*s);
        *s = next;
        step
    }
}

/// Jobs that wait or run: `(running, queued)`. Running by memory or by row,
/// whichever is more (a requeued job's row is `running` while its memory is
/// let go). A database error counts the rows as none: a quit is never held
/// on a database it cannot read.
fn jobs_left(state: &AppState) -> (usize, usize) {
    let running = state.jobs.running();
    let rows = state.db.job_unfinished_ids().map(|ids| ids.len()).unwrap_or(0);
    (running, rows.saturating_sub(running))
}

fn total_left(state: &AppState) -> usize {
    let (running, queued) = jobs_left(state);
    running + queued
}

/// A pending "Finish, then quit" is waiting for the queue or its grace.
pub(crate) fn quit_pending(state: &AppState) -> bool {
    state.quit.get().is_pending()
}

/// The main window was opened again (`focus_main_window`): a pending
/// "Finish, then quit" is cancelled.
pub(crate) fn cancel_pending_quit(state: &AppState) {
    if quit_pending(state) {
        crate::log!("ai jobs: Jodd was opened again; it will not quit when the jobs finish");
    }
    state.quit.step(|s| (s.reopened(), Step::Stay));
}

#[derive(Clone, serde::Serialize)]
struct Asked {
    running: usize,
}

/// Tell the page to ask, with how many jobs are left.
fn ask(app: &tauri::AppHandle, jobs_left: usize) {
    use tauri::Emitter;
    if let Err(e) = app.emit(EVENT, Asked { running: jobs_left }) {
        crate::log!("ai jobs: could not ask about quitting: {e}");
    }
}

/// `CloseRequested` on the main window: true when the close must be
/// prevented because the page is now asking.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn hold_close(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;
    let Some(state) = app.try_state::<AppState>() else { return false };
    let (running, queued) = jobs_left(&state);
    if state.quit.get() == QuitState::Leaving || !should_hold_close(running, queued) {
        return false;
    }
    ask(app, running + queued);
    true
}

/// `RunEvent::ExitRequested` with no code (the last window went, or an exit
/// Jodd did not ask for): true when the exit must be prevented because the
/// page is now asking. Never with no main window to ask in — that would
/// leave a process nobody can reach.
pub(crate) fn hold_exit(app: &tauri::AppHandle) -> bool {
    #[cfg(desktop)]
    {
        use tauri::Manager;
        let Some(state) = app.try_state::<AppState>() else { return false };
        let left = total_left(&state);
        if !state.quit.get().holds(left) || app.get_webview_window("main").is_none() {
            return false;
        }
        crate::capture_commands::focus_main_window(app);
        ask(app, left);
        true
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        false
    }
}

/// macOS `applicationShouldTerminate:` (⌘Q, Dock › Quit, a quit Apple
/// event): true for "terminate now". The system's own quits always go.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn terminate_now(app: &tauri::AppHandle, reason: Option<u32>) -> bool {
    use tauri::Manager;
    if is_system_quit(reason) {
        crate::log!("ai jobs: the system is logging out or shutting down; any job left is interrupted");
        return true;
    }
    let Some(state) = app.try_state::<AppState>() else { return true };
    let left = total_left(&state);
    if !state.quit.get().holds(left) {
        return true;
    }
    // Shown from a task, not from inside AppKit's terminate callback.
    let handle = app.clone();
    tauri::async_runtime::spawn(async move { crate::capture_commands::focus_main_window(&handle) });
    ask(app, left);
    false
}

/// The queue looked and found nothing waiting or running
/// (`AppExecutor::queue_empty`). A pending "Finish, then quit" leaves now.
///
/// The system notice for the last job was already posted by the runner
/// (`notify::ready`, via `note_ready`, before the queue looked again), and
/// the window is hidden so it was not skipped; posting here as well would
/// show it twice. The exit waits `NOTICE_GRACE` so that notice is delivered.
pub(crate) fn on_queue_empty(app: &tauri::AppHandle) {
    use tauri::Manager;
    let state = app.state::<AppState>();
    if state.quit.step(QuitState::queue_emptied) == Step::Grace {
        crate::log!("ai jobs: the last job finished; quitting as asked");
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(NOTICE_GRACE).await;
            let state = handle.state::<AppState>();
            // Opened again, or a new job queued, in the grace: stay.
            let empty = super::queue_empty(&state);
            if state.quit.step(|s| s.grace_over(empty)) == Step::Exit {
                handle.exit(0);
            }
        });
    }
}

/// The page's answer to `quit-requested`.
#[tauri::command]
pub async fn answer_quit(choice: QuitChoice, app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let empty = super::queue_empty(&state);
    match state.quit.step(|s| s.answer(choice, empty)) {
        // `answer` never starts a grace; only the queue emptying does.
        Step::Stay | Step::Grace => {}
        Step::HideAndWait => {
            crate::log!("ai jobs: finish, then quit: the window hides until the jobs finish");
            if let Some(main) = app.get_webview_window("main") {
                main.hide().map_err(|e| e.to_string())?;
            }
            // The last job may have ended between the look above and now; the
            // queue looks again at once rather than at its next idle wake.
            state.jobs.kick();
        }
        Step::Exit => app.exit(0),
        Step::StopAll => stop_and_quit(&app).await,
    }
    Ok(())
}

/// "Stop and quit": stop every job, as the jobs list's Stop does; wait for
/// them to settle at most `STOP_WAIT`; then destroy the main window, whose
/// `Destroyed` path quits as closing it always has.
async fn stop_and_quit(app: &tauri::AppHandle) {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let ids = state.db.job_unfinished_ids().unwrap_or_default();
    crate::log!("ai jobs: stop and quit: stopping {} job(s)", ids.len());
    for id in ids {
        if let Err(e) = crate::jobs_commands::stop_ai_job(id.clone(), state.clone()) {
            crate::log!("ai jobs: stop and quit could not stop {id}: {e}");
        }
    }
    let deadline = tokio::time::Instant::now() + STOP_WAIT;
    while !super::queue_empty(&state) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    match app.get_webview_window("main") {
        Some(main) => {
            if let Err(e) = main.destroy() {
                crate::log!("ai jobs: stop and quit could not close the window ({e}); exiting");
                app.exit(0);
            }
        }
        None => app.exit(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use QuitChoice::*;
    use QuitState::*;

    #[test]
    fn close_with_no_jobs_quits_as_today() {
        assert!(!should_hold_close(0, 0), "nothing left: close quits as it always has");
        assert!(should_hold_close(1, 0));
        assert!(should_hold_close(0, 1), "a waiting job counts");
        assert!(should_hold_close(2, 3));
        // The handler asks only through this test, and only on the main window.
        let lib = include_str!("../lib.rs");
        let close = lib.find("tauri::WindowEvent::CloseRequested { api, .. }").expect("lib.rs handles CloseRequested");
        let destroyed = lib.find("if !matches!(event, tauri::WindowEvent::Destroyed)").unwrap();
        assert!(close < destroyed, "CloseRequested is handled before the Destroyed logic");
        let arm = &lib[close..destroyed];
        assert!(arm.contains("window.label() == \"main\""));
        assert!(arm.contains("jobs::quit::hold_close(window.app_handle())"));
        assert!(arm.contains("api.prevent_close()"));
        let hold = crate::test_support::extract_fn_body(include_str!("quit.rs"), "pub(crate) fn hold_close(");
        assert!(hold.contains("should_hold_close(running, queued)"));
        assert!(hold.find("return false").unwrap() < hold.find("ask(app").unwrap());
    }

    #[test]
    fn finish_then_quit_hides_and_exits_when_empty() {
        // Jobs left: hide, wait.
        assert_eq!(Idle.answer(FinishThenQuit, false), (Pending, Step::HideAndWait));
        // The queue empties: still pending through the grace, then leave.
        assert_eq!(Pending.queue_emptied(), (Finishing, Step::Grace));
        assert!(Finishing.is_pending() && Pending.is_pending() && !Idle.is_pending() && !Leaving.is_pending());
        assert_eq!(Finishing.grace_over(true), (Leaving, Step::Exit));
        // It keeps being said; the grace starts once and nothing happens twice.
        assert_eq!(Finishing.queue_emptied(), (Finishing, Step::Stay));
        assert_eq!(Leaving.queue_emptied(), (Leaving, Step::Stay));
        assert_eq!(Idle.queue_emptied(), (Idle, Step::Stay), "no quit asked: an empty queue does nothing");
        // The last job ended while the question was up: leave at once.
        assert_eq!(Idle.answer(FinishThenQuit, true), (Leaving, Step::Exit));
        // Opening Jodd again cancels a pending quit; the queue emptying later does nothing.
        let s = Pending.reopened();
        assert_eq!(s, Idle);
        assert_eq!(s.queue_emptied(), (Idle, Step::Stay));
        assert_eq!(Leaving.reopened(), Leaving, "a quit already leaving is not called back");
        // Minor 3: a reopen in the grace cancels the exit; a job queued in the
        // grace is waited for again.
        let s = Finishing.reopened();
        assert_eq!(s, Idle);
        assert_eq!(s.grace_over(true), (Idle, Step::Stay), "reopened in the grace: no exit");
        assert_eq!(Finishing.grace_over(false), (Pending, Step::Stay), "a new job: wait for it");
        assert!(Finishing.holds(1), "a close in the grace with a new job still asks");
        let grace = crate::test_support::extract_fn_body(include_str!("quit.rs"), "pub(crate) fn on_queue_empty(");
        let sleep = grace.find("sleep(NOTICE_GRACE)").unwrap();
        let recheck = grace.find("s.grace_over(empty)").unwrap();
        let exit = grace.find("handle.exit(0)").unwrap();
        assert!(sleep < recheck && recheck < exit, "the exit re-checks after the grace");
        // Important 1: while a quit is pending main is hidden on purpose, so
        // a hidden reader window ending must not tear down the others. A real
        // quit (Leaving, not pending) still cleans up.
        let lib = include_str!("../lib.rs");
        let destroyed = lib.find("if !matches!(event, tauri::WindowEvent::Destroyed)").unwrap();
        let handler = &lib[destroyed..destroyed + lib[destroyed..].find(".plugin(").unwrap()];
        let pending = handler.find("jobs::quit::quit_pending(").expect("the Destroyed handler checks a pending quit");
        assert!(pending < handler.find("let any_visible").unwrap(), "before it decides the app is going away");
        assert!(pending < handler.find("SIGNIN_WINDOW").unwrap() && pending < handler.find("READER_LABEL_PREFIX").unwrap());
        assert!(!Leaving.is_pending(), "a real quit is not pending: the cleanup runs");
        // Cancel.
        assert_eq!(Idle.answer(Cancel, false), (Idle, Step::Stay));
        // Holds: only with jobs left, never once leaving.
        assert!(Idle.holds(1) && Pending.holds(1));
        assert!(!Idle.holds(0) && !Leaving.holds(3));
        // The wiring: the runner's empty queue reaches the state machine, and
        // reopening the window cancels.
        let cmds = include_str!("../jobs_commands.rs");
        let empty = crate::test_support::extract_fn_body(cmds, "fn queue_empty(");
        assert!(empty.contains("crate::jobs::quit::on_queue_empty(&self.app)"));
        let focus = crate::test_support::extract_fn_body(include_str!("../capture_commands.rs"), "pub fn focus_main_window(");
        assert!(focus.contains("crate::jobs::quit::cancel_pending_quit("));
        let answer = crate::test_support::extract_fn_body(include_str!("quit.rs"), "pub async fn answer_quit(");
        let hide = answer.find("main.hide()").unwrap();
        assert!(hide < answer.find("state.jobs.kick()").unwrap(), "after hiding, the queue looks again");
    }

    #[test]
    fn stop_and_quit_stops_every_job_then_destroys_main() {
        assert_eq!(Idle.answer(StopAndQuit, false), (Leaving, Step::StopAll));
        assert_eq!(Pending.answer(StopAndQuit, false), (Leaving, Step::StopAll));
        assert_eq!(Leaving.answer(StopAndQuit, false), (Leaving, Step::Stay), "answered once");
        let body = crate::test_support::extract_fn_body(include_str!("quit.rs"), "async fn stop_and_quit(");
        let ids = body.find("job_unfinished_ids()").unwrap();
        let stop = body.find("crate::jobs_commands::stop_ai_job(").unwrap();
        let wait = body.find("tokio::time::Instant::now() + STOP_WAIT").unwrap();
        let destroy = body.find("main.destroy()").unwrap();
        assert!(ids < stop && stop < wait && wait < destroy);
        assert_eq!(STOP_WAIT, Duration::from_secs(5));
        // Leaving: nothing holds the window's close or the exit that follows.
        assert!(!Leaving.holds(1));
    }

    #[test]
    fn the_systems_own_quits_are_never_held() {
        for code in [b"logo", b"rlgo", b"rrst", b"rsdn", b"rest", b"shut"] {
            assert!(is_system_quit(Some(u32::from_be_bytes(*code))), "{}", String::from_utf8_lossy(code));
        }
        assert!(!is_system_quit(None), "⌘Q and Dock › Quit carry no reason");
        // Read as Apple does (typeCodeValue), with enumCodeValue as the fallback.
        let logo = u32::from_be_bytes(*b"logo");
        assert!(is_system_quit(quit_reason_code(logo, 0)), "a type code");
        assert!(is_system_quit(quit_reason_code(0, logo)), "an enum code");
        assert_eq!(quit_reason_code(0, 0), None);
        let mac = include_str!("macos_terminate.rs");
        let read = crate::test_support::extract_fn_body(mac, "fn quit_reason(");
        assert!(read.contains("quit_reason_code(reason.typeCodeValue(), reason.enumCodeValue())"));
        assert!(!is_system_quit(Some(u32::from_be_bytes(*b"quia"))));
        assert_eq!(KEY_AE_QUIT_REASON, 0x7768_793f, "'why?'");
        let body = crate::test_support::extract_fn_body(include_str!("quit.rs"), "pub(crate) fn terminate_now(");
        assert!(body.find("is_system_quit(reason)").unwrap() < body.find("holds(left)").unwrap());
    }

    #[test]
    fn our_own_exit_always_proceeds() {
        let lib = include_str!("../lib.rs");
        let run = lib.find("app.run(|handle, event|").expect("lib.rs runs the app with an event handler");
        let tail = &lib[run..];
        let arm = tail.find("tauri::RunEvent::ExitRequested { code: None, api, .. }").expect("only code: None is held");
        assert!(tail[arm..].contains("jobs::quit::hold_exit(handle)"));
        assert!(!tail.contains("ExitRequested { code: Some"), "app.exit(0) is never held");
        let reopen = tail.find("tauri::RunEvent::Reopen").expect("macOS reopen is handled");
        assert!(tail[reopen..arm].contains("capture_commands::focus_main_window(handle)"));
        // No main window to ask in: never held.
        let hold = crate::test_support::extract_fn_body(include_str!("quit.rs"), "pub(crate) fn hold_exit(");
        assert!(hold.contains("app.get_webview_window(\"main\").is_none()"));
    }
}
