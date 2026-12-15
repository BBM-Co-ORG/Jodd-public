//! Android: what keeps a background AI job alive, and what tells the person
//! (spec 2026-12-14 §7.2). A `dataSync` foreground service started on the tap
//! that starts or retries a job and stopped when the queue empties; it holds a
//! partial wake lock with its own time limit. The "ready" notice, the battery
//! page and the notification permission go through the same Kotlin plugin
//! (`JobsPlugin.kt`, `JobsService.kt`), registered like `StoragePlugin`.
//!
//! Every function here is a no-op off Android. None of them waits on the
//! remote, and the ones the job commands call never block the caller: a sync
//! command runs on the main thread, and a blocking plugin call from there
//! would wait on the very thread that must answer it.
//!
//! Android's limit for the service (`onTimeout`, API 35) arrives as the
//! plugin event `serviceTimeout`. The webview cannot listen to it (an inline
//! plugin has no ACL entry for `registerListener`), so the Rust side listens,
//! on a channel it registers with the first service start — never during
//! `.setup()` (gotcha #32) — and interrupts the jobs itself
//! (`jobs_commands::interrupt_jobs`). The webview may not be running then.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

#[cfg(target_os = "android")]
pub(crate) struct JobsHandle<R: Runtime>(pub tauri::plugin::PluginHandle<R>);

/// Registers the Kotlin `JobsPlugin` on Android; a no-op plugin elsewhere.
/// Does no IPC during setup (gotcha #32).
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("jodd-jobs")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle = _api.register_android_plugin("co.bbmedia.jodd", "JobsPlugin")?;
                _app.manage(JobsHandle(handle));
            }
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
mod imp {
    use super::JobsHandle;
    use serde::Deserialize;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::Manager;

    use super::{OrderedService, ServiceRequest};
    use std::sync::OnceLock;

    /// The one ordered path to the service (see `OrderedService`).
    static SERVICE: OnceLock<OrderedService> = OnceLock::new();
    /// The `serviceTimeout` listener is registered (once per process).
    static LISTENING: AtomicBool = AtomicBool::new(false);

    #[derive(Deserialize)]
    struct Started {
        started: bool,
    }

    #[derive(Deserialize)]
    struct Exempt {
        exempt: bool,
    }

    #[derive(serde::Serialize)]
    struct Listener {
        event: &'static str,
        handler: tauri::ipc::Channel,
    }

    pub(super) fn handle(app: &tauri::AppHandle) -> Result<tauri::plugin::PluginHandle<tauri::Wry>, String> {
        app.try_state::<JobsHandle<tauri::Wry>>()
            .map(|h| h.0.clone())
            .ok_or_else(|| "the jobs plugin is not registered".to_string())
    }

    /// Fire and forget: a plugin call the caller must not wait on.
    fn spawn_call(app: &tauri::AppHandle, command: &'static str) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            match handle(&app) {
                Ok(h) => {
                    if let Err(e) = h.run_mobile_plugin_async::<serde_json::Value>(command, ()).await {
                        crate::log!("ai jobs: {command} failed: {e}");
                    }
                }
                Err(e) => crate::log!("ai jobs: {command}: {e}"),
            }
        });
    }

    async fn listen_for_timeout(app: &tauri::AppHandle, h: &tauri::plugin::PluginHandle<tauri::Wry>) {
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        let on_timeout = app.clone();
        let handler = tauri::ipc::Channel::new(move |_| {
            // Called on Android's main thread: the work goes elsewhere.
            let app = on_timeout.clone();
            tauri::async_runtime::spawn_blocking(move || crate::jobs_commands::interrupt_jobs(&app));
            Ok(())
        });
        let listener = Listener { event: "serviceTimeout", handler };
        if let Err(e) = h.run_mobile_plugin_async::<serde_json::Value>("registerListener", listener).await {
            LISTENING.store(false, Ordering::SeqCst);
            crate::log!("ai jobs: could not listen for the service's time limit: {e}");
        }
    }

    fn service(app: &tauri::AppHandle) -> &'static OrderedService {
        SERVICE.get_or_init(|| {
            let app = app.clone();
            OrderedService::spawn(move |request| {
                let app = app.clone();
                async move { apply(&app, request).await }
            })
        })
    }

    /// One request, awaited to its answer before the next is sent.
    async fn apply(app: &tauri::AppHandle, request: ServiceRequest) {
        let h = match handle(app) {
            Ok(h) => h,
            Err(e) => {
                crate::log!("ai jobs: {request:?}: {e}");
                return;
            }
        };
        match request {
            ServiceRequest::Start => {
                listen_for_timeout(app, &h).await;
                match h.run_mobile_plugin_async::<Started>("startService", ()).await {
                    Ok(s) if s.started => {}
                    // Refused from the background (API 31+): the job runs on without it.
                    Ok(_) => crate::log!("ai jobs: Android refused the service; the job runs without it"),
                    Err(e) => crate::log!("ai jobs: startService failed: {e}"),
                }
            }
            // Through the service itself (a STOP intent), so it never ends
            // before it has called startForeground.
            ServiceRequest::Stop => {
                if let Err(e) = h.run_mobile_plugin_async::<serde_json::Value>("stopService", ()).await {
                    crate::log!("ai jobs: stopService failed: {e}");
                }
            }
        }
    }

    pub(super) fn service_start(app: &tauri::AppHandle) {
        service(app).start();
    }

    pub(super) fn service_stop(app: &tauri::AppHandle) {
        service(app).stop();
    }

    pub(super) fn notify_ready(app: &tauri::AppHandle) {
        spawn_call(app, "notifyReady");
    }

    pub(super) async fn battery_exempt(app: &tauri::AppHandle) -> Result<bool, String> {
        let r = handle(app)?.run_mobile_plugin_async::<Exempt>("batteryExempt", ()).await.map_err(|e| e.to_string())?;
        Ok(r.exempt)
    }

    pub(super) async fn call(app: &tauri::AppHandle, command: &str) -> Result<(), String> {
        handle(app)?.run_mobile_plugin_async::<serde_json::Value>(command, ()).await.map(drop).map_err(|e| e.to_string())
    }
}

/// What the service is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServiceRequest {
    Start,
    Stop,
}

/// Start and stop go through ONE ordered path (ruling R31): a single task
/// applies the requests in the order they were made, each awaited to its
/// answer before the next. Two independent tasks let a stop overtake the
/// start it follows: the service then started with nothing left to stop it
/// (its notification and wake lock for up to an hour), and a stop that lands
/// before `startForeground` crashes the app on API 26+.
///
/// `on` is the last request, decided under the same lock that queues it, so a
/// stop is sent only after a start and the two can never be queued in the
/// opposite order to the flag. A stop with the service already off sends
/// nothing: the queue says "empty" on every idle look.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) struct OrderedService {
    on: std::sync::Mutex<bool>,
    tx: tokio::sync::mpsc::UnboundedSender<ServiceRequest>,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl OrderedService {
    /// `apply` performs one request; the next waits for it to finish.
    pub(crate) fn spawn<F, Fut>(apply: F) -> OrderedService
    where
        F: Fn(ServiceRequest) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tauri::async_runtime::spawn(async move {
            while let Some(request) = rx.recv().await {
                apply(request).await;
            }
        });
        OrderedService { on: std::sync::Mutex::new(false), tx }
    }

    /// Every tap asks again: a service Android stopped (its time limit) or
    /// refused comes back on the next one.
    pub(crate) fn start(&self) {
        let mut on = self.on.lock().unwrap();
        *on = true;
        let _ = self.tx.send(ServiceRequest::Start);
    }

    pub(crate) fn stop(&self) {
        let mut on = self.on.lock().unwrap();
        if *on {
            *on = false;
            let _ = self.tx.send(ServiceRequest::Stop);
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        *self.on.lock().unwrap()
    }
}

/// Start the foreground service, on the user's tap (Android forbids it from
/// the background, API 31+). Never blocks. If Android refuses, the job runs
/// on without it.
pub(crate) fn service_start(app: &tauri::AppHandle) {
    #[cfg(target_os = "android")]
    imp::service_start(app);
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

/// Stop the service: the queue is empty. Cheap when it is not running.
pub(crate) fn service_stop(app: &tauri::AppHandle) {
    #[cfg(target_os = "android")]
    imp::service_stop(app);
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

/// "Your note is ready" — never the note's title. The frontend calls it only
/// when Jodd is not in front.
pub(crate) fn notify_ready(app: &tauri::AppHandle) {
    #[cfg(target_os = "android")]
    imp::notify_ready(app);
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

/// Whether Jodd is exempt from battery optimization. Off Android there is
/// nothing to offer, so `true`.
pub(crate) async fn battery_exempt(app: &tauri::AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    return imp::battery_exempt(app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(true)
    }
}

/// The system's battery optimization list. Opening it needs no permission;
/// the direct prompt would need `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, which
/// Jodd does not declare (Play Protect, spec §7.2).
pub(crate) async fn open_battery_settings(app: &tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return imp::call(app, "openBatterySettings").await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

/// Ask for `POST_NOTIFICATIONS` (API 33+). Refusing it does not stop the
/// service. Asked the first time a run goes to the background, never at launch.
pub(crate) async fn request_notifications(app: &tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return imp::call(app, "requestNotifications").await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn ai_jobs_battery_exempt(app: tauri::AppHandle) -> Result<bool, String> {
    battery_exempt(&app).await
}

#[tauri::command]
pub(crate) async fn ai_jobs_open_battery_settings(app: tauri::AppHandle) -> Result<(), String> {
    open_battery_settings(&app).await
}

#[tauri::command]
pub(crate) async fn ai_jobs_request_notifications(app: tauri::AppHandle) -> Result<(), String> {
    request_notifications(&app).await
}

#[tauri::command]
pub(crate) fn ai_jobs_notify_ready(app: tauri::AppHandle) {
    notify_ready(&app);
}

#[cfg(test)]
mod tests {
    /// One function's text, by its signature, to its matching brace. The
    /// line must hold only indentation and `pub`/`async` before it, so the
    /// signatures quoted in this test never match.
    fn extract_fn_body(src: &str, signature: &str) -> String {
        let start = src
            .match_indices(signature)
            .map(|(i, _)| i)
            .find(|&i| {
                let line_start = src[..i].rfind('\n').map_or(0, |n| n + 1);
                src[line_start..i].split_whitespace().all(|t| matches!(t, "pub" | "pub(crate)" | "pub(super)" | "async"))
            })
            .unwrap_or_else(|| panic!("`{signature}` must be defined in this source"));
        let open = start + src[start..].find('{').expect("a body");
        let mut depth = 0;
        for (i, c) in src[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return src[start..open + i + 1].to_string();
                    }
                }
                _ => {}
            }
        }
        panic!("`{signature}`: the body is not closed")
    }

    /// The manifest without its comments: a comment that names a permission
    /// (the REQUEST_INSTALL_PACKAGES note) is not a declaration.
    fn manifest() -> String {
        let raw = include_str!("../../gen/android/app/src/main/AndroidManifest.xml");
        let mut out = String::new();
        let mut rest = raw;
        while let Some(i) = rest.find("<!--") {
            out.push_str(&rest[..i]);
            rest = &rest[i..];
            rest = rest.find("-->").map(|j| &rest[j + 3..]).unwrap_or("");
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn the_manifest_declares_the_jobs_service() {
        let m = manifest();
        for p in ["FOREGROUND_SERVICE", "FOREGROUND_SERVICE_DATA_SYNC", "POST_NOTIFICATIONS", "WAKE_LOCK"] {
            assert!(
                m.contains(&format!(r#"<uses-permission android:name="android.permission.{p}" />"#)),
                "the manifest declares {p}"
            );
        }
        assert!(
            m.contains(r#"<service android:name=".JobsService" android:foregroundServiceType="dataSync" android:exported="false""#),
            "the service is declared, dataSync, not exported"
        );
        // Play Protect blocked v0.46.0 over one permission: these two stay out.
        assert!(!m.contains("REQUEST_IGNORE_BATTERY_OPTIMIZATIONS"), "the battery page is opened, never prompted for");
        assert!(!m.contains("REQUEST_INSTALL_PACKAGES"));
    }

    #[test]
    fn the_runner_starts_the_service_on_the_tap_and_stops_it_when_empty() {
        let cmds = include_str!("../jobs_commands.rs");
        for f in ["pub fn start_ai_job(", "pub fn retry_ai_job("] {
            let body = extract_fn_body(cmds, f);
            let started = body.find("crate::jobs::android::service_start(").unwrap_or_else(|| panic!("{f} starts the service"));
            let recorded = body.find("runner::").expect("the queue half");
            assert!(recorded < started, "{f}: the service starts only once the job is queued");
        }
        let empty = extract_fn_body(cmds, "fn queue_empty(");
        assert!(empty.contains("crate::jobs::android::service_stop("), "the queue-empty branch stops the service");
        let runner = include_str!("runner.rs");
        let ready = extract_fn_body(runner, "pub(crate) fn start_ready(");
        assert!(ready.contains("self.exec.queue_empty()"), "the queue says when it is empty");
        // The time limit ends the service too.
        let interrupt = extract_fn_body(cmds, "pub(crate) fn interrupt_jobs(");
        assert!(interrupt.contains("crate::jobs::android::service_stop("));
    }

    #[test]
    fn the_plugin_is_registered_without_ipc_in_setup() {
        let lib = include_str!("../lib.rs");
        assert!(lib.contains(".plugin(jobs::android::init())"));
        let setup = extract_fn_body(include_str!("android.rs"), "pub fn init<R: Runtime>(");
        assert!(!setup.contains("run_mobile_plugin"), "no IPC during setup (gotcha #32)");
    }

    use super::{OrderedService, ServiceRequest};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::Semaphore;

    /// A stand-in service: `Start` waits for `gate` (a slow plugin call, the
    /// first one also registering the listener), and every step is logged as
    /// it begins and ends.
    fn fake(gate: Arc<Semaphore>) -> (OrderedService, Arc<Mutex<Vec<String>>>, Arc<Mutex<bool>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let running = Arc::new(Mutex::new(false));
        let (l, r) = (log.clone(), running.clone());
        let svc = OrderedService::spawn(move |req| {
            let (log, running, gate) = (l.clone(), r.clone(), gate.clone());
            async move {
                log.lock().unwrap().push(format!("{req:?} begins"));
                if req == ServiceRequest::Start {
                    let _ = gate.acquire().await.unwrap();
                }
                *running.lock().unwrap() = req == ServiceRequest::Start;
                log.lock().unwrap().push(format!("{req:?} ends"));
            }
        });
        (svc, log, running)
    }

    async fn settle(log: &Mutex<Vec<String>>, n: usize) {
        for _ in 0..400 {
            if log.lock().unwrap().len() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("timed out: {:?}", log.lock().unwrap());
    }

    #[tokio::test]
    async fn a_stop_during_a_pending_start_leaves_the_service_stopped() {
        let gate = Arc::new(Semaphore::new(0));
        let (svc, log, running) = fake(gate.clone());
        svc.start();
        settle(&log, 1).await; // the start is under way, not finished
        svc.stop();
        assert!(!svc.is_on(), "the flag is the last request");
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(*log.lock().unwrap(), ["Start begins"], "the stop waits for the start to finish");
        gate.add_permits(1);
        settle(&log, 4).await;
        assert_eq!(*log.lock().unwrap(), ["Start begins", "Start ends", "Stop begins", "Stop ends"]);
        assert!(!*running.lock().unwrap(), "a start followed at once by a stop ends stopped");
    }

    #[tokio::test]
    async fn a_stop_with_the_service_off_sends_nothing_and_every_tap_starts_again() {
        let gate = Arc::new(Semaphore::new(10));
        let (svc, log, running) = fake(gate);
        svc.stop();
        svc.start();
        svc.start();
        svc.stop();
        svc.stop();
        settle(&log, 6).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        let got: Vec<String> = log.lock().unwrap().iter().filter(|l| l.ends_with("begins")).cloned().collect();
        assert_eq!(got, ["Start begins", "Start begins", "Stop begins"]);
        assert!(!*running.lock().unwrap() && !svc.is_on());
    }

    #[test]
    fn stop_goes_through_the_service_which_always_calls_start_foreground_first() {
        let plugin = include_str!("../../gen/android/app/src/main/java/co/bbmedia/jodd/JobsPlugin.kt");
        let stop = extract_fn_body(plugin, "fun stopService(");
        assert!(stop.contains("JobsService.ACTION_STOP"), "the stop is an intent to the service");
        assert!(!plugin.contains(".stopService("), "never Context.stopService: it can land before startForeground");
        let service = include_str!("../../gen/android/app/src/main/java/co/bbmedia/jodd/JobsService.kt");
        let on_start = extract_fn_body(service, "override fun onStartCommand(");
        let foreground = on_start.find("ServiceCompat.startForeground(").expect("startForeground");
        let stop = on_start.find("ACTION_STOP").expect("the STOP action is handled");
        assert!(foreground < stop, "startForeground comes first, even for STOP");
        assert!(on_start[stop..].contains("stopSelf(startId)"), "a start sent after the stop is not undone");
        assert!(on_start.contains("START_NOT_STICKY"));
        assert!(extract_fn_body(service, "override fun onDestroy(").contains("release()"), "the wake lock goes with the service");
        // The ordered path is the only one: no direct plugin call for start or stop.
        let rust = include_str!("android.rs");
        assert_eq!(rust.matches("\"startService\"").count(), 1);
        assert_eq!(rust.matches("\"stopService\"").count(), 1);
        let apply = extract_fn_body(rust, "async fn apply(");
        assert!(apply.contains("\"startService\"") && apply.contains("\"stopService\""));
    }

    #[test]
    fn r8_keeps_the_service_and_the_plugin() {
        let rules = include_str!("../../gen/android/app/proguard-rules.pro");
        assert!(rules.contains("-keep class co.bbmedia.jodd.JobsService"));
        assert!(rules.contains("-keep class co.bbmedia.jodd.JobsPlugin"));
    }
}
