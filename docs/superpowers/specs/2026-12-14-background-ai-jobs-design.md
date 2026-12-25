# Background AI jobs — design (2026-12-14)

**Status:** approved 2026-12-14; Phase 0 measured 2026-12-14/15 (§8.1). Phase 1
plan: [2026-12-15-background-ai-jobs-phase1.md](../plans/2026-12-15-background-ai-jobs-phase1.md).

## 1. Intent

The maintainer asked whether long work in Jodd still has to be waited for, and
it does: *"งานที่ทำงานยาวต้องรอจนเสร็จ"*. They then asked for this design, and
for it to cover **every platform**: macOS, Windows, Android phone and tablet.

What they should get: start a long AI run, go back to writing, and be told when
the note is ready. No run is ever lost without Jodd saying so.

Everything marked **(call)** is the author's decision, not something the
maintainer said.

## 2. How it works today

Read from the code on 2026-12-14; not exercised in the app.

| Work | On closing its window mid-run |
|---|---|
| Make note / ingest links (`LessonExtractModal.beforeClose`) | first close cancels and keeps the dialog, second closes |
| Research Studio (`StudioModal.beforeClose`) | the same |
| Ask Jodd, dialog (`AskJoddModal.beforeClose`) | cancels |
| Ask Jodd, right pane (`AskDockedPanel.onDestroy`) | closing the pane or switching to Context cancels |
| Organize scan (`CurateReview`) | keeps running; results are stored, nobody is told |

The work itself already runs in Rust on tokio. What ties it to the window is:

1. the dialog calls `cancel_extraction` when it closes;
2. the dialog owns the result: errors, the low-confidence preview, opening the
   note, and the suggestions after it;
3. nothing outside the dialog knows a run exists. `in_flight_extracts` is a map
   of cancel tokens, not a list of jobs.

Nine more facts shape the design:

- **Changing settings stops every run, on every account.** `invalidate_ai`
  cancels all in-flight work, and `CheckedProvider` also stops a run whenever
  `ai_stamp` changes. The stamp covers *every* account's status, AI settings and
  `blocked_reason`. The dialog then shows nothing, because a policy stop and the
  user's own Stop are both the string `cancelled`.
- **AI admission refuses, it does not wait.** `Ledger::admit` returns "AI
  concurrency limit reached" at `max_concurrent` (default 2). Two background runs
  would make Ask Jodd fail.
- **A failed pasted-text run writes a fallback note** (`preserve_failed_source`)
  so the source is not lost. Each retry would write another.
- **Closing the main window quits the desktop app.** The `Destroyed` handler in
  `lib.rs` closes Jodd's hidden windows for exactly that purpose.
- **Android has no foreground service.** On the Tab S7, Samsung's Freecess froze
  a backgrounded Jodd about 70 s after it left the screen (measured 2026-11-07).
  Its effect on a long ingest is unmeasured. Swiping Jodd away in Recents ends
  the process (gotcha #31).
- **A shared item waits behind the dialog.** `CaptureSheet` shows whenever a
  capture is pending and the dialog is closed, and the capture is retired only
  after the note is made. Closing mid-run would offer the same item again.
- **Pages opened in the private reader live in memory only**: 8 pages, 30
  minutes (`ingest/render.rs`). Without them the run quietly fetches the page it
  could not read before.
- **The run's arguments are not what the dialog showed.** Ingest sends links and
  the text with the links taken out, so the dialog cannot be refilled from them.
- **A ticked "Link into wiki" looks refused at default settings.** Suggestions
  are sent as children of the run, and `Ledger::admit` refuses every child while
  `automatic_enrichment` is off, which is the default. Only a console warning is
  left. Read from the code, not exercised.

## 3. Goals, non-goals, anti-goals

**Goals**

- G1. Make note, ingest and Studio keep running after their dialog closes, on
  all platforms.
- G2. One place shows what is running, waiting, finished or failed, with Stop,
  Open and Try again.
- G3. A finished run never takes the user away from what they are doing.
- G4. A run cut off by a quit, crash, freeze or kill is shown as interrupted on
  the next launch, with its input intact.
- G5. Ask Jodd stays usable while a background job runs.

**Non-goals**

- Resuming a run halfway. Try again starts it over.
- Running after the user quits Jodd, or after Recents swipe-away.
- Jobs moving between devices. A job belongs to the device that started it.
- Sync, backup and account transfer. They are not AI runs and have their own
  progress.

**Anti-goals**

- Spending AI quota without a tap. Nothing restarts itself.
- Two notes from one run.
- Weakening the AI permission, hidden-folder or masking gates to keep a run
  alive.
- An Android build that Play Protect blocks again (v0.46.0).

## 4. Approaches considered

1. **Keep the promise in the frontend.** Move the `invoke` from the dialog into
   an app-level store and drop the cancel on close. Smallest change. It loses
   everything when the webview or process goes away, so it cannot meet G4, and
   Android is where that happens most.
2. **A job list in Rust, recorded in SQLite** (chosen). Rust owns the run, the
   result and the state; the UI only displays it. It costs a migration and
   moving the existing commands behind one entry point. The same mechanism
   serves all platforms, and each platform adds only its own "stay alive" part.
3. **Hand the work to the OS** (Android WorkManager, a desktop helper process).
   Survives more kills. But the work needs Jodd's Rust state, its open encrypted
   database and the in-process AI gate, and a second desktop process would be a
   second writer on one SQLite file, which the single-instance plugin is there
   to prevent.

The maintainer approved drafting along approach 2 ("a central job list"); this
document is where that choice gets confirmed.

## 5. What the user sees

### 5.1 In the dialog

```
┌ Make a note with AI ────────────────────────────┐
│ Fetching 2 of 3 · youtube.com                   │
│ Condensing 1 of 3                               │
│                                                 │
│  [Stop]              [Keep going in background] │
└─────────────────────────────────────────────────┘
```

- **Closing a running dialog now means "keep going"** (call): ✕, Esc, backdrop
  and Android Back all close at once, and a toast says "Still working. Find it
  under AI jobs." Stop is the only thing that stops a run. The "unsaved text"
  question is not asked while a run holds that text.
- **From Share to Jodd:** the shared item counts as handled when the job is
  recorded (call). The job then holds it on disk, which is safer than today's
  in-memory queue, and the share sheet does not come back.
- If the user stays, nothing changes: the note opens when it is ready, as today.
- **Action items is the exception in phase 1.** It ends in a preview that must be
  reviewed, so closing keeps today's behaviour and no background button shows.

### 5.2 The AI jobs list

```
AI jobs
  ◐ 3 links → Gmail · Inbox       Condensing 2 of 3   [Stop]
  ○ Briefing: EV research         Waiting             [Remove]
  ✓ "Battery supply notes"        2 min ago           [Open]
  ! Meeting transcript            Interrupted         [Try again] [Remove]
```

- Entry point: an **AI jobs** row in the AI ✦ menu (`AiMenu`), which already
  serves the desktop footer, tablet, and the phone sheet. The ✦ button carries a
  small badge while something runs or needs attention. (call)
- It opens as `Modal` with `phone="page"`, like Organize, so Back works the same.
- Finished rows leave the list after 24 h. Stopped, failed, interrupted and
  needs-you rows stay 7 days, then go with their input. Removing a row deletes
  its input at once, and asks first when the input is text the user pasted or
  shared. (call)

### 5.3 When a run finishes

| Where the user is | What happens |
|---|---|
| The dialog is still open | the note opens, as today |
| Elsewhere in Jodd | toast: "Note ready: *title*" with **Open**. No navigation, no change of selected note |
| Jodd is not in front | system notification: "Your note is ready". Tapping brings Jodd forward; the toast and list row are there |

The system notification carries **no note title** (call): it can appear on a lock
screen. `ToastMessage` has no action today and gains an optional one.

### 5.4 When it needs the user

| State | Text | Action |
|---|---|---|
| Low confidence | "Check this before saving" | Open: the existing `LowConfidencePreview` |
| AI not allowed for this account | the existing refusal text | Open: the dialog, prefilled, with Allow |
| A page needs the private reader, or its opened copy is gone | "Open this page again to read it" | Open: the dialog, prefilled |
| Stopped by the user | "Stopped" | Try again |
| Settings changed mid-run | "Stopped because AI or account settings changed" | Try again |
| Failed | the provider's message and diagnosis | Try again · Save the text without AI |
| Interrupted | "Jodd closed before this finished" | Try again |

## 6. Design

### 6.1 The job record

A migration (42 at the time of writing) adds `ai_jobs`:

| Column | Notes |
|---|---|
| `id` | the job; stable across Try again |
| `request_id` | the current run's id, new for each try, so receipts, admission and `cancel_extraction` still match |
| `account_id` | deleted with the account, in the same block as `note_embeddings` |
| `kind` | `extract`, `workflow`, `append_extract`, `append_workflow`, `ingest`, `studio` |
| `state` | `queued`, `running`, `needs_user`, `done`, `failed`, `stopped`, `interrupted` |
| `label` | what the list shows, e.g. "3 links" |
| `input_json` | the command's arguments; cleared on `done` |
| `form_json` | what the dialog showed: source text, title, workflow, destination, chosen links, suggestion tick; cleared with `input_json` |
| `result_uuid`, `result_label`, `result_json` | the note, or the low-confidence preview |
| `message` | error or stop reason |
| `created_at`, `finished_at` | |

Progress is **not** stored; it lives in memory and is sent as events.

Both inputs can hold pasted text. They sit in the same database as the notes,
so they have the same protection. They must not be reachable through `jodd-mcp`, the
agent mirror, backups, logs or receipts, and a test pins each.

### 6.2 The runner

New module `src-tauri/src/jobs/`, with `jobs_commands.rs`:

- `start_ai_job(kind, args) -> job_id` records the row and returns immediately.
- `list_ai_jobs`, `stop_ai_job`, `retry_ai_job`, `remove_ai_job`.
- One event, `ai-jobs-changed`, carrying ids, state and progress, never content.

The existing command bodies (`extract_note_into`, `run_workflow_note_into`, the
two appends, `run_ingest_command`, `generate_studio_note`) become functions both
the old commands and the runner call. They are moved, not rewritten: every gate
in them stays where it is, in the same order.

**Queue.** Jobs run first in, first out, `max(1, max_concurrent − 1)` at a time
(call). With the default of 2 that is one job, with a slot left for Ask. With the
limit set to 1, Ask has to wait; its refusal then says a background job is
running. A queued job has made no provider and spent nothing. If admission still
refuses because something else took the slot, the job goes back to `queued`.

**Two agent CLIs at once** is safe for claude and codex on the Mac (measured
2026-12-14, §8.1), so Ask keeps its own slot beside a job there. For a CLI that
has not been measured, the same rule applies, and a failed run offers Try again
(call).

**Private reader pages** are not stored in the job (call): one can be 4 million
characters. If a page the user opened is no longer in memory when the job starts,
the job goes to `needs_user` instead of fetching it the ordinary way.

**Refilling the dialog** restores `form_json` in one step. Today any change to
the source text clears the chosen links, so a plain prefill would lose them.

### 6.3 Finishing exactly once

The note and the job's `done` state are written in **one SQLite transaction**:
`insert_local_new`, `write_ingest` and the append's `apply_local_edit` each take
an optional job id. Without this, a kill between the two writes would show a
finished run as interrupted, and Try again would make a second note.

On launch, after the cache has opened and only if it is not locked (gotcha #44),
every `running` or `queued` row becomes `interrupted`. Nothing is restarted.

The job holds note uuids for a long time, and a backend that assigns identity at
create changes them at first push (gotcha #16). Both `result_uuid` and an
append's target go through `note_uuid_aliases` **when used**. The two append
commands look up the raw uuid today, so a waiting job would report a live Outlook
note as deleted. If the result was deleted meanwhile, the row says so.

### 6.4 Stopping

Only `stop_ai_job` marks a job `stopped`. Any other cancellation is recorded as
`failed` with the reason "settings changed", because the stamp monitor can win
the race against `invalidate_ai`. No note is written after either:
`mutation_guard` stays the last check before the write.

Phase 1 keeps the rule that any settings change stops all runs. It is a privacy
gate, and a wrong narrowing would send text after permission was withdrawn. But
an unrelated account becoming blocked also counts, and that will be felt more
once runs are long. Narrowing the stamp to the job's own account is a separate,
separately reviewed change (§9).

### 6.5 Failure and the fallback note

A job keeps its input, so job runs do **not** write the fallback note. "Save the
text without AI" offers the same result as a choice. Commands outside the job
list keep today's behaviour. If the target of an append was deleted, the job
fails with that reason and keeps its input.

### 6.6 Reaching the screen (gotcha #6)

A job's note appears in SQLite with nothing on screen having asked for it. On
`done` the frontend must, for the job's account and not the current one:

1. repaint the result's folder, and any folder named in `copies`
   (`paintCreatedFolder` already does this);
2. refresh tags, the note index and the unreviewed markers;
3. leave `selectedFolder` alone, and never select a different note.

`openCreatedNote` does 1 and 2 *and* navigates, so it is split in two.

**Appending into a note the user is typing in** becomes possible: until now the
dialog covered the editor for the whole run. The editor must take the append as
a change from elsewhere and merge it (gotcha #41), never as its own save echo. It
sees such changes only through the selection, so when the target is the open note
the job path calls `refreshSelection`, as other refreshes do. A test covers it.

### 6.7 Suggestions after a run

Folder and link suggestions can open a dialog, so they never run on their own for
a background job. They run when the user presses **Open**:

- **ticked "Link into wiki":** as a request of its own (call). The tick and the
  Open are both the user's tap, and today's route refuses it at default settings;
- **not ticked:** only if automatic enrichment is on and the run's reservation is
  still open, as today.

## 7. Per platform

The job list, queue, record, recovery and in-app toast are the same everywhere.
Only staying alive and the system notification differ.

| | macOS | Windows | Android phone and tablet |
|---|---|---|---|
| Jodd in the background | keeps running; App Nap may slow it | keeps running | frozen after ~70 s on Samsung without a service |
| Stay alive by | an activity assertion while jobs run | `SetThreadExecutionState` while jobs run | a `dataSync` foreground service while jobs run |
| Closing the window | asks, §7.1 | asks, §7.1 | Back backgrounds Jodd already |
| Forced quit, kill | interrupted | interrupted | interrupted, incl. Recents swipe |
| System notification | Notification Center | toast | the service's notification, then "ready" |

### 7.1 Desktop

**Closing or quitting with jobs left** asks:

```
1 AI job is still running.
[Finish, then quit]   [Stop and quit]   [Cancel]
```

*Finish, then quit* hides the window, finishes the jobs, shows the system
notification and exits. Opening Jodd again meanwhile shows the window: through
`focus_main_window` on Windows, and the Dock reopen event on macOS, which Jodd
does not handle today. With no jobs, closing quits exactly as now.

**⌘Q can be held, with one addition** (measured 2026-12-14, §8.1). As it stands,
⌘Q and Dock › Quit end the app with `RunEvent::Exit` and never send
`ExitRequested`, because tao's app delegate has no `applicationShouldTerminate:`.
Jodd adds that method to the delegate at startup. It answers "cancel" and shows
the question while jobs remain, and "now" otherwise. When the jobs finish, Jodd
calls `app.exit(0)`. Logging out or shutting down uses the same method, so a
"cancel" there would probably stop the Mac from logging out: for those, Jodd must
answer "now" and let the jobs become interrupted. That case is not measured.

**Sleep.** While a job runs, Jodd asks the OS not to idle-sleep. It does not fight
a closed lid or a manual sleep. After waking, a dropped request fails normally
and offers Try again.

**App updates** (Windows installs and exits): `appUpdate.ts` checks the job list
first and offers "Update when the AI jobs finish".

**System notifications work without a Developer ID** (measured 2026-12-14, §8.1),
as long as the app is in `/Applications` or `~/Applications`. The same app run
from a temporary folder was refused with `UNErrorDomain` code 1. So a refusal is
handled quietly: the toast and the AI jobs badge still show the result.

### 7.2 Android

A `dataSync` foreground service, started by the user's tap and stopped when the
queue is empty.

- **Why this type.** `shortService` stops after about 3 minutes. User-initiated
  data transfer jobs need API 34 (Jodd supports 24) and are described for file
  transfers.
- **Limits**, from Android's documentation: 6 hours per 24 for apps targeting
  API 35+, then `onTimeout` with a few seconds to stop. Jodd marks its jobs
  interrupted there. An app may not start such a service from the background
  (API 31+), so it starts on the tap that starts the job and covers the queue
  behind it. If the start is refused, the job runs on without it.
- **Permissions:** `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`,
  `POST_NOTIFICATIONS`, `WAKE_LOCK`.
- **Asking.** `POST_NOTIFICATIONS` is requested the first time a run goes to the
  background, never at launch. Refusing it does not stop the service; Android
  then lists Jodd in its Task Manager instead.
- **The notification** says "Jodd is working on a note" and opens Jodd. Stop stays
  inside the app in phase 1 (call).
- **Code:** `JobsPlugin.kt` and `JobsService.kt`, registered like `StoragePlugin`.
  The service does no work and is `START_NOT_STICKY`: revived without Jodd's Rust
  side it would be an empty shell. Check it in a **release** build, where R8 has
  removed methods that debug builds kept (gotcha #31).

**The service is not enough on battery** (Tab S7, measured 2026-12-14 and -15,
§8.1). It holds on USB power. Unplugged with the screen off, Samsung's Freecess
froze the app, service and all, once the tablet entered light Doze: 3 min 18 s
after the screen went off, and 2 min 1 s in the second run. The app was not killed
and went on after the thaw, but its open requests failed. Battery with the screen
on is still owed.

**A wake lock does not prevent it.** It kept the processor awake until the freeze;
then Freecess froze the app and switched the wake lock off with it
(`disabled: freecess` in the system log).

**With the app also exempt from battery optimization, it holds.** Service, wake lock
and exemption together ran 14 minutes unplugged with the screen off: no gap over
1 s, two 5-minute requests finished, and Freecess left the app alone through light
Doze.

**On the S23 FE the service and wake lock were enough without the exemption**
(Android 16, 2026-12-15): 15 minutes unplugged with the screen off, light Doze
from the second minute, no gap over 1 s, three 5-minute requests finished, and no
freeze in the system log. Phones differ, so the battery-page offer stays.

So on Android Jodd (approved by the owner 2026-12-15):

- holds a partial wake lock while jobs run, released with the last job and given
  its own time limit;
- the first time a run goes to the background without the exemption, says that
  it may pause with the screen off, and offers to open the system's battery page.
  Opening the page needs no permission. The direct prompt needs
  `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, one more thing for Play Protect to
  judge, so it is not used;
- works without the exemption too: a job that was frozen restarts or ends as
  interrupted when Jodd wakes.

Not measured: the exemption set by hand in Samsung's Settings (the run set it over
adb), the exemption without the wake lock, a run long enough to reach deep Doze,
battery with the screen on, and Android devices other than these two Samsungs. Without a service, a request
left open across the freeze gave neither an answer nor an error; the probe set no
time limit. Jodd's HTTP calls already have one (`llm/http.rs`). Check that every
other AI path has one too, so that a job frozen for lack of a service ends as
failed instead of running forever.

**Play Protect is the main release risk.** v0.46.0 was blocked over one
permission. Before release, a signed dry-run APK with these permissions is
installed on the S23 FE and Tab S7 and its verdict is compared with the published
APK's, as was done for v0.46.1. If it is blocked, the service is taken out and
Android keeps the job list and recovery, with text telling the user to keep Jodd
open.

## 8. Phases

**Phase 0 — measure, throwaway code.** Five items: ⌘Q, macOS notifications,
Freecess with a service, Play Protect, and two agent CLIs at once. The first four
can change §7; the last can change the queue rule in §6.2.

Plan: [2026-12-14-background-ai-jobs-phase0.md](../plans/2026-12-14-background-ai-jobs-phase0.md).

### 8.1 Phase 0 results

| Question | Result | Not covered |
|---|---|---|
| Two agent CLIs at once | **Safe.** 9 of 9 overlapping rounds: claude + claude, codex + codex, claude + codex, three each, with Jodd's own arguments. Every run exited 0 with its own answer. claude 2.1.346, codex 0.177.0. | A sign-in token refresh during the overlap; other CLIs; the AI host over SSH. Codex pairs took 15–40 s against 15 s alone (one run), so Ask may be slower beside a job. |
| Holding ⌘Q | **Works** with `applicationShouldTerminate:` added. The probe survived the ⌘Q menu item and an outside quit request, then quit normally. Tauri 2.13.0, tao 0.38.0, macOS 27.2.1. | Log out, restart, shut down; a build with Jodd's own plugins. |
| macOS notifications, ad-hoc signed | **Work** from `/Applications` and `~/Applications`; refused from `/private/tmp`. Permission was kept after the app was signed again. | The visible banner and the Allow prompt: the probe used quiet (provisional) permission. |
| Freecess with a service | **Works on the Tab S7** (SM-T875, Android 13, probe app targeting API 36). Without a service, Freecess froze the app 70 s after Home and kept it frozen until it was reopened 7 minutes later; the request it had open never returned an answer or an error. With a `dataSync` service, 8 minutes with the screen on and 8 with it off had no gap over 1 s, and a 5-minute request finished both times. No wake lock was used. These runs were on USB power. | S23 FE (Android 16). Screen off without a service. |
| No service, S23 FE (SM-S711B, Android 16) | **Frozen about 70 s after Home**, as on the Tab S7 (USB power, screen on, 2026-12-15). Play Protect let the debug-signed probe install with verdict 0; that says little about Jodd, which is another app with another key. | Every run with a service. |
| Service alone, unplugged, screen off | **Not enough.** Tab S7 on battery, 2026-12-15, a 27-minute run. The processor was awake 112 s in all. The system log shows Samsung freezing the probe at 01:20:59 (until 01:24:35) and 01:25:36 (until the tablet was unlocked at 01:44:02), both lifted with reason `DeviceIdleOFF`. Both 5-minute requests failed with `Software caused connection abort`. | S23 FE. |
| Service + wake lock, unplugged, screen off | **Not enough.** Tab S7, 2026-12-15. No gap until 01:49:38, 2 min 1 s after the screen went off; then Freecess froze the probe and disabled its wake lock until the screen came on at 02:02:17. The open request failed the same way. | S23 FE. |
| Service + wake lock + battery exemption, unplugged, screen off | **Works.** Tab S7, 2026-12-15, 14 minutes with the screen off: worst gap 1.0 s, two 5-minute requests finished, no freeze recorded although light Doze began after 2 minutes. The battery reading stayed at 84 %. | The exemption set in Settings (adb set it here); without the wake lock; deep Doze; S23 FE. |
| Service + wake lock, unplugged, screen off, S23 FE | **Works without the exemption.** 2026-12-15, 15 min 39 s with the screen off: worst gap 1.0 s, three 5-minute requests finished, light Doze from 08:32 with no freeze. Battery read 100 % throughout. | Deep Doze; a phone that is not full. |
| Play Protect | Moved to Phase 1's release (owner, 2026-12-15): the signed dry run of the Phase 1 PR is installed over the released Jodd on both devices before release. | |

### 8.2a Phase 1 status (2026-12-15)

**Phase 1 built, not yet device-passed.** All four changes in §8.2 are on branch
`claude/background-ai-jobs-phase1` (2026-12-15). Automated checks are in §10's
first list; none of the device cells below has been run, so none is marked passed.

| §10 device row | Mac | Windows | S23 FE | Tab S7 |
|---|---|---|---|---|
| 10-minute ingest, dialog closed, keep writing | owed | owed | owed | owed |
| The same with Jodd in the background | owed | owed | owed | owed |
| The same with the screen off | — | — | owed | owed |
| Finish, then quit | owed | owed | — | — |
| Force quit → Interrupted → Try again makes one note | owed | owed | owed | owed |
| Swipe away in Recents → Interrupted | — | — | owed | owed |
| Notifications refused | owed | owed | owed | owed |
| Play Protect verdict on the signed APK | — | — | owed | owed |

Owner decision 2026-12-15: `ai_jobs.label` never holds pasted text (a pasted-text job is labelled "Pasted text", a link job "N links"); the pasted text lives only in `input_json`/`form_json`, which go when the job finishes or after 7 days.

Also owed: Mac log out / restart with a job left, Windows compile, the Android
compile and R8/dex check, `privacy.html`. List: ROADMAP #23.

### 8.2 What gets built

**Phase 1 — one release, all three platforms.** Four changes in order, none
released alone:

1. Job record, runner, queue, recovery, dialog changes, AI jobs list, toast with
   Open.
2. Android foreground service, wake lock, notification, and the battery-page
   offer (§7.2).
3. Desktop close and quit, keep-awake, update check.
4. System notifications on macOS and Windows.

**Phase 2.** Redo key points, Organize (with Stop and a "done" notice), Action
items through `needs_user`, and Ask Jodd's answer surviving a closed pane.

## 9. Follow-ups, not part of this work

- Narrow `ai_stamp` to the job's account (§6.4).
- A Stop button on the Android notification.
- The ticked "Link into wiki" refusal (§2) also affects runs that stay in the
  dialog. Confirmed by a failing test and fixed in BBM-Co-ORG/Jodd#465 (merged
  2026-12-14; a live check with a real AI provider is owed). Job runs reuse
  its rule: a ticked link shares the run while enrichment is on, and is a request
  of its own otherwise; "Save the text without AI" starts no AI call.
- **Sync requests have no time limit** (read from the code 2026-12-15, not
  tested): the Gmail, Microsoft and iCloud clients are plain
  `reqwest::Client::new()`. One left open across a freeze could hold its
  account's sync until Jodd restarts. Reproduce it before changing anything;
  `docs/SYNC-SCHEDULING.md` says why no limit was added.

## 10. Proving it

**Automated**

- A kill between any two steps leaves either one note and `done`, or no note and
  `interrupted`. One test per writer, with a mutation check that splitting the
  transaction makes it fail.
- Permission withdrawn mid-run: no note, reason "settings changed".
- A hidden folder is still refused on Try again, not only on first start.
- Finishing while another account and note are selected changes neither.
- An append while the target is open with unsaved typing keeps both.
- With one job running at the default limit, Ask is admitted.
- A failed job writes no fallback note.
- Stop, then Try again, runs with the same input; so does Try again after a kill.
- Closing a run that came from a share does not bring the share sheet back.
- A lost reader page gives `needs_user`, never an ordinary fetch.
- An append whose target was rekeyed while the job waited reaches that note.
- Closing a running dialog never asks about unsaved text and never cancels, for
  each place that cancels today: the `open` effect, `onDestroy`, Studio's request
  change.
- Removing the account removes its jobs. No job input in MCP, mirror, backup, logs.

**On devices, before release**

| | Mac | Windows | S23 FE | Tab S7 |
|---|---|---|---|---|
| 10-minute ingest, dialog closed, keep writing | ✓ | ✓ | ✓ | ✓ |
| The same with Jodd in the background | ✓ | ✓ | ✓ | ✓ |
| The same with the screen off | — | — | ✓ | ✓ |
| Finish, then quit | ✓ | ✓ | — | — |
| Force quit → Interrupted → Try again makes one note | ✓ | ✓ | ✓ | ✓ |
| Swipe away in Recents → Interrupted | — | — | ✓ | ✓ |
| Notifications refused | ✓ | ✓ | ✓ | ✓ |
| Play Protect verdict on the signed APK | — | — | ✓ | ✓ |

On release: CHANGELOG, `ARCHITECTURE.md` key files, a gotcha for "a run outlives
its dialog", and the website's `privacy.html`, because pasted text is now kept on
the device until a job finishes, is removed, or is 7 days old.

## 11. Left to the builder

Module layout inside `jobs/`, the exact event shape, the desktop crates for
keep-awake and notifications, badge styling within `DESIGN.md`, and final wording
within the copy rules.
