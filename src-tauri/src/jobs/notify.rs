//! The system notice when a background job finishes (spec 2026-12-14 §7.1).
//! Desktop only: Android's "ready" notice is driven from the page
//! (the `ai_jobs_notify_ready` command), so here it is a no-op.
//!
//! The notice is the title "Jodd" and the body `BODY`, always. It never
//! carries a note title, a folder or any part of a job's input: a notification
//! centre can sync and log what it is given.
//!
//! A refusal (macOS answers `UNErrorDomain` 1 for an app that is not in an
//! Applications folder) is logged once and ignored. The runner never waits on
//! this and a failure here never touches the job.

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) const TITLE: &str = "Jodd";
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) const BODY: &str = "Your note is ready";

/// Whether the person is looking at Jodd. `None` when there is no `main`
/// window at all, which is also "not looking".
#[cfg_attr(not(desktop), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowState {
    pub visible: bool,
    pub minimized: bool,
    pub focused: bool,
}

/// Post only when the person is not already looking at Jodd: the window is
/// missing, hidden, minimized or not focused.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn should_notify(window: Option<WindowState>) -> bool {
    match window {
        None => true,
        Some(w) => !w.visible || w.minimized || !w.focused,
    }
}

/// A refusal is logged the first time only.
#[cfg_attr(not(desktop), allow(dead_code))]
static REFUSAL_LOGGED: AtomicBool = AtomicBool::new(false);

#[cfg_attr(not(desktop), allow(dead_code))]
fn log_refusal_once(why: &str) {
    if !REFUSAL_LOGGED.swap(true, Ordering::Relaxed) {
        crate::log!("ai jobs: the system notice was not posted ({why}); the toast and the badge still show");
    }
}

/// A job reached `done`: tell the person, if Jodd is behind. Never blocks,
/// never fails the job.
pub(crate) fn ready(app: &tauri::AppHandle) {
    #[cfg(desktop)]
    {
        if !should_notify(main_window_state(app)) {
            return;
        }
        if let Err(why) = post(app) {
            log_refusal_once(&why);
        }
    }
    // Android's notice comes from the page, once, with the same "not in front"
    // test; posting from here as well would show two.
    #[cfg(not(desktop))]
    let _ = app;
}

#[cfg(desktop)]
fn main_window_state(app: &tauri::AppHandle) -> Option<WindowState> {
    use tauri::Manager;
    let w = app.get_webview_window("main")?;
    // An unreadable state counts as "not looking": better one notice too many.
    Some(WindowState {
        visible: w.is_visible().unwrap_or(false),
        minimized: w.is_minimized().unwrap_or(true),
        focused: w.is_focused().unwrap_or(false),
    })
}

#[cfg(target_os = "macos")]
fn post(_app: &tauri::AppHandle) -> Result<(), String> {
    macos::post(TITLE, BODY)
}

#[cfg(target_os = "windows")]
fn post(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification().builder().title(TITLE).body(BODY).show().map_err(|e| e.to_string())
}

#[cfg(all(desktop, not(any(target_os = "macos", target_os = "windows"))))]
fn post(_app: &tauri::AppHandle) -> Result<(), String> {
    Err("no system notice on this platform".into())
}

#[cfg(target_os = "macos")]
mod macos {
    //! `UNUserNotificationCenter`, as the Phase 0 probe used it. The center
    //! raises an Objective-C exception (an abort) for a process that is not
    //! inside an `.app`, so that is checked first: `tauri dev` and the tests
    //! are refused here, quietly, before the OS is asked.
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter,
    };

    pub(super) fn post(title: &str, body: &str) -> Result<(), String> {
        let bundle = NSBundle::mainBundle();
        let in_app = bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app");
        if !in_app {
            return Err("not running from an app bundle".into());
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let (title, body) = (NSString::from_str(title), NSString::from_str(body));
        let center_for_add = center.clone();
        let granted = RcBlock::new(move |ok: Bool, err: *mut NSError| {
            if !ok.as_bool() {
                // Denied or refused (UNErrorDomain 1): once, then quiet.
                let why = if err.is_null() { "not allowed".to_string() } else { unsafe { (*err).localizedDescription().to_string() } };
                super::log_refusal_once(&why);
                return;
            }
            let content = UNMutableNotificationContent::new();
            content.setTitle(&title);
            content.setBody(&body);
            let id = NSString::from_str(&format!("jodd-job-ready-{}", crate::db::now_ms()));
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
            center_for_add.addNotificationRequest_withCompletionHandler(&request, None);
        });
        center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &granted);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("notify.rs");

    /// The part of this file before its tests: what the app ships.
    fn shipped() -> &'static str {
        SOURCE.split("#[cfg(test)]").next().unwrap()
    }

    #[test]
    fn ready_never_includes_a_title() {
        assert_eq!(TITLE, "Jodd");
        assert_eq!(BODY, "Your note is ready");
        let code = shipped();
        // Every place the OS is handed text takes the two literals, by name.
        assert!(code.contains("macos::post(TITLE, BODY)"));
        assert!(code.contains(".title(TITLE).body(BODY)"));
        // Nothing here can read a note: no database, no job row, no input.
        for word in ["job_get", "JobRow", "JobDto", "input_json", "result_label", "result_uuid", "crate::db"] {
            // The one `crate::db` use is the clock for the request id.
            let code = code.replace("crate::db::now_ms()", "");
            assert!(!code.contains(word), "notify.rs must not touch `{word}`");
        }
        // The body literal appears once, as the constant.
        assert_eq!(code.matches("\"Your note is ready\"").count(), 1);
    }

    #[test]
    fn ready_is_not_posted_on_android_from_here() {
        assert!(!shipped().contains("android::notify_ready"), "the page already drives Android's notice");
    }

    #[test]
    fn a_notice_only_when_jodd_is_behind() {
        let w = |visible, minimized, focused| Some(WindowState { visible, minimized, focused });
        assert!(!should_notify(w(true, false, true)), "in front: no notice");
        assert!(should_notify(w(true, false, false)), "behind another app");
        assert!(should_notify(w(false, false, true)), "hidden");
        assert!(should_notify(w(true, true, true)), "minimized");
        assert!(should_notify(None), "no main window");
    }
}
