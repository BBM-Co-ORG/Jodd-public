//! Keep the computer from idle-sleeping while an AI job runs (spec
//! 2026-12-14 §7, §7.1 "Sleep"). Desktop only. It does not fight a closed lid
//! or a manual sleep: a request that drops while asleep fails normally and
//! offers Try again.
//!
//! The runner holds one `Awake` while at least one job runs (`Jobs::hold_awake`)
//! and lets it go when none does; `Drop` releases it, so every way a run ends
//! — done, stop, panic, account removal — lets the computer sleep again.

/// What the OS is told, where it asks for a reason (macOS `pmset -g assertions`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const REASON: &str = "Jodd is finishing an AI job";

/// A hold on the computer's idle sleep. Released when dropped.
pub(crate) struct Awake {
    release: Option<Box<dyn FnOnce() + Send>>,
}

impl Awake {
    /// Ask the OS not to idle-sleep until this is dropped. A refusal is
    /// logged and the job runs anyway.
    pub(crate) fn hold(app: &tauri::AppHandle) -> Awake {
        let _ = app;
        platform::hold()
    }

    /// No hold at all (Android, Linux, and the runner's tests by default).
    pub(crate) fn none() -> Awake {
        Awake { release: None }
    }

    /// A hold whose release is `release`.
    #[cfg_attr(not(any(test, target_os = "macos", target_os = "windows")), allow(dead_code))]
    pub(crate) fn with_release(release: impl FnOnce() + Send + 'static) -> Awake {
        Awake { release: Some(Box::new(release)) }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            release();
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    //! An activity assertion: `UserInitiated` includes
    //! `IdleSystemSleepDisabled`, and also keeps App Nap off the process.
    use super::{Awake, REASON};
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

    /// The activity token. It is opaque and only ever handed back to
    /// `NSProcessInfo`, which is thread-safe; the runner may drop the hold
    /// on any thread.
    struct Token(Retained<ProtocolObject<dyn NSObjectProtocol>>);
    // SAFETY: see above — the token is never messaged except by
    // `-[NSProcessInfo endActivity:]`, which Apple documents as thread-safe.
    unsafe impl Send for Token {}

    pub(super) fn hold() -> Awake {
        let token = Token(
            NSProcessInfo::processInfo()
                .beginActivityWithOptions_reason(NSActivityOptions::UserInitiated, &NSString::from_str(REASON)),
        );
        Awake::with_release(move || {
            let token = token;
            // SAFETY: `token` is the object `beginActivityWithOptions:reason:`
            // returned, ended exactly once.
            unsafe { NSProcessInfo::processInfo().endActivity(&token.0) };
        })
    }
}

#[cfg(target_os = "windows")]
mod platform {
    //! `SetThreadExecutionState` holds for the thread that called it, so the
    //! hold gets a thread of its own that lives exactly as long as the guard:
    //! it sets the state, waits for the guard to drop its sender, and clears
    //! it with `ES_CONTINUOUS` alone.
    use super::Awake;
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};

    pub(super) fn hold() -> Awake {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new().name("jodd-awake".into()).spawn(move || {
            // SAFETY: a plain Win32 call with valid flags; it touches only
            // this thread's execution state.
            if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) }.0 == 0 {
                crate::log!("ai jobs: Windows refused to keep the computer awake");
            }
            // Returns when the guard drops `tx`.
            let _ = rx.recv();
            // SAFETY: as above.
            let _ = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        match spawned {
            Ok(_) => Awake::with_release(move || drop(tx)),
            Err(e) => {
                crate::log!("ai jobs: could not keep the computer awake: {e}");
                Awake::none()
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::Awake;

    pub(super) fn hold() -> Awake {
        Awake::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn dropping_the_hold_releases_it_once() {
        let released = Arc::new(AtomicUsize::new(0));
        let r = released.clone();
        let awake = Awake::with_release(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(released.load(Ordering::SeqCst), 0);
        drop(awake);
        assert_eq!(released.load(Ordering::SeqCst), 1);
        drop(Awake::none());
    }

    const SOURCE: &str = include_str!("awake.rs");

    #[test]
    fn each_platform_asks_as_the_spec_says() {
        let code = SOURCE.split("#[cfg(test)]").next().unwrap();
        // macOS: an activity assertion that disables idle sleep, ended on release.
        assert!(code.contains("beginActivityWithOptions_reason(NSActivityOptions::UserInitiated"));
        assert!(code.contains(".endActivity(&token.0)"));
        // Windows: per thread, so on a thread of its own, cleared on release.
        let win = &code[code.find("#[cfg(target_os = \"windows\")]").unwrap()..];
        let set = win.find("SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)").unwrap();
        let wait = win.find("rx.recv()").unwrap();
        let clear = win.find("SetThreadExecutionState(ES_CONTINUOUS) }").unwrap();
        assert!(win.find("std::thread::Builder").unwrap() < set && set < wait && wait < clear);
        assert!(win.contains("Awake::with_release(move || drop(tx))"));
    }
}
