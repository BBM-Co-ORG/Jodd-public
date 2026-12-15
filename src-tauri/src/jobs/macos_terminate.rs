//! macOS: let ⌘Q and Dock › Quit be held while AI jobs are left (spec
//! 2026-12-14 §7.1, §8.1). tao's app delegate has no
//! `applicationShouldTerminate:`, so a quit ends the app with `RunEvent::Exit`
//! and never sends `ExitRequested`; nothing in Tauri can hold it. Jodd adds
//! the method to the delegate's class at startup, as the Phase 0 probe did
//! (measured to work on Tauri 2.13, tao 0.38, macOS 27.2.1).
//!
//! The method answers `NSTerminateNow` when no jobs are left, when Jodd is
//! already leaving, and always for a log out, restart or shut down (read from
//! the quit Apple event's `keyAEQuitReason`): a "cancel" there would stop the
//! Mac from logging out. Otherwise it asks the page (`quit-requested`) and
//! answers `NSTerminateCancel`. The decision is `quit::terminate_now`.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
use std::sync::OnceLock;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Add `applicationShouldTerminate:` to the app delegate's class. Called once
/// from `.setup()`, on the main thread, after the main window is built.
pub(crate) fn install(app: &tauri::App) {
    if APP.set(app.handle().clone()).is_err() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        crate::log!("quit: not on the main thread; ⌘Q will not ask about AI jobs");
        return;
    };
    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
        crate::log!("quit: the app has no delegate; ⌘Q will not ask about AI jobs");
        return;
    };
    let obj: *const AnyObject = Retained::as_ptr(&delegate).cast();
    // SAFETY: `obj` is a live object (the retained delegate); its class is
    // the one tao registered. Adding a method that the class lacks is what
    // `class_addMethod` is for; it refuses (returns NO) if the class
    // already has one, and the existing method is then left alone.
    let added = unsafe {
        let cls = objc2::ffi::object_getClass(obj) as *mut AnyClass;
        let imp: Imp = std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
            Imp,
        >(should_terminate);
        // NSApplicationTerminateReply is an NSUInteger ('Q'); self, _cmd, sender.
        objc2::ffi::class_addMethod(cls, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr())
    };
    if added.as_bool() {
        crate::log!("quit: ⌘Q asks while AI jobs are left");
    } else {
        crate::log!("quit: the app delegate already answers applicationShouldTerminate:; left as it is");
    }
}

/// `-[delegate applicationShouldTerminate:]`. Never unwinds into AppKit: a
/// panic answers "now", which is what the app did before this method existed.
unsafe extern "C-unwind" fn should_terminate(_this: *mut AnyObject, _cmd: Sel, _sender: *mut AnyObject) -> usize {
    let now = NSApplicationTerminateReply::TerminateNow.0;
    let cancel = NSApplicationTerminateReply::TerminateCancel.0;
    let Some(app) = APP.get() else { return now };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::quit::terminate_now(app, quit_reason()))) {
        Ok(true) | Err(_) => now,
        Ok(false) => cancel,
    }
}

/// The reason in the quit Apple event being handled, if any. ⌘Q and Dock ›
/// Quit carry none; a log out, restart or shut down carries one.
fn quit_reason() -> Option<u32> {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    // By message: the generated method sits behind a feature that would add
    // `objc2-core-services` to the lockfile. AEKeyword is a FourCharCode.
    // SAFETY: `attributeDescriptorForKeyword:` takes an AEKeyword (UInt32)
    // and returns an autoreleased descriptor or nil.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, attributeDescriptorForKeyword: super::quit::KEY_AE_QUIT_REASON] };
    let reason = reason?;
    // Apple's own reading is `typeCodeValue`; an enum-typed descriptor
    // answers 0 there, so `enumCodeValue` is the fallback. A log out,
    // restart or shut down must never be held.
    super::quit::quit_reason_code(reason.typeCodeValue(), reason.enumCodeValue())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_method_is_installed_after_the_main_window_is_built() {
        let lib = include_str!("../lib.rs");
        let build = lib.find("main_builder.build()?;").expect("setup builds the main window");
        let install = lib.find("jobs::macos_terminate::install(app)").expect("setup installs the method");
        assert!(build < install);
    }

    #[test]
    fn the_replies_are_apples() {
        use objc2_app_kit::NSApplicationTerminateReply as R;
        assert_eq!((R::TerminateCancel.0, R::TerminateNow.0), (0, 1));
    }
}
