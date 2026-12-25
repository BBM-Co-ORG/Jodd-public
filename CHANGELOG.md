# Changelog

All notable changes to Jodd are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/); versions follow the app version.

## [0.58.1] - 2026-12-25
### Changed
- **AI host setup defaults to running a command on the server.** Connecting, changing, or reinstalling an AI host now selects **Run a command on the host** first (with **Password** as the second choice), so servers with SSH password login disabled work without switching methods first.

### Fixed
- **Wiki link suggestions skip machine-managed notes and verbatim source blocks.** Auto-linking no longer suggests source notes or notes under `__Sources__`, `__Views__`, or `__Templates__` as link or append targets, and strips verbatim source blocks before building candidate snippets. Legacy `__Extracts__` and agent folders remain eligible.
- **Tags stay visible when Views & Properties is turned off, and refresh after syncing.** Turning off **Views & Properties** in **Settings › Workspace** no longer hides the tag cloud on desktop or the **Tags** row on phones, and tags now reload from SQLite right after folder and account listing pulls.

### Security
- **Updated the HTML sanitizer (`ammonia` 4.2.7) and HTML parser (`parse5` 8.1.1).** Fixes an XSS sanitization issue on `<set>` tags (`RUSTSEC-2026-0716`) and a high-severity denial-of-service issue in `parse5` (`GHSA-wp8c-jm64-5g84`).

### Verification scope
- **Autolink exclusion and snippet sanitization (PR #471):** Rust unit tests (`cargo test --lib autolink --locked`, 20/20) and full CI (`cargo test`, `AI host contract`, `test · typecheck · build`).
- **Tags refresh and visibility (PR #472):** Frontend tests (`Sidebar`, `sidebarPhone`, `sidebarPhoneSheets`, 122/122), `svelte-check`, and full CI. **Not yet checked on a phone or tablet.**
- **AI host default authorization method (PR #473):** Frontend tests (`aiHostPanel`, `LlmProviderSettings`, 88/88), `svelte-check`, and full CI. **Not yet checked in a live app session.**

## [0.58.0] - 2026-12-15
### Added
- **Make note and Research Studio keep running when you close their window.** Start one, close the dialog and carry on: the note is made in the background and a toast says **Note ready** with **Open**. Pasted text stays on this device until the job finishes, you remove it, or it is 7 days old. A job that was running when Jodd quit shows as **Interrupted**, and **Try again** makes one note.
- **An AI jobs list.** A badge in the header opens every job with what it is doing: working, waiting, needs you, ready, stopped, interrupted, or couldn't make the note. Stop a running job, try it again, open its note, or remove it.
- **A system notice when a note is ready** on Mac and Windows when Jodd is behind other windows. It says "Your note is ready" and never shows the note's title.
- **Android keeps a running job alive with the screen off.** While a job runs, Jodd shows a notification and keeps working; on Android you are offered the battery page once, because some phones stop background work to save power. On Android the "ready" notice comes when Jodd is not in front.
- **Closing or quitting Jodd with a job still running asks first** on Mac and Windows: **Finish, then quit**, **Stop and quit**, or **Cancel**. Log out, restart and shut down are never held up. The computer stays awake while a job runs, and an app update waits until the jobs have finished.

### Verification scope
- **Background AI jobs:** Rust and frontend tests cover the job record, the single finishing transaction, the queue, recovery, the list, the toast and the quit question. Not yet run on a device: Mac quit, Reopen and log out, the system notice on Mac and Windows, Windows, and Android on the Galaxy S23 FE and Tab S7 (service, screen off, battery offer, Play Protect check on the signed APK).

## [0.57.0] - 2026-12-10
### Added
- **Pin a folder to the top of the Sidebar.** Right-click a folder (long-press on a phone) and choose **Pin folder**: it shows under **Pinned** at the top of its account, on desktop and on the phone's Folders screen, and stays in its place in the tree too. **Unpin folder** takes it off. On Gmail, SSH and a Local Folder the pin follows you to your other devices, and a renamed folder keeps it. On iCloud and Outlook there is nowhere to keep it, so the menu says **Pin folder on this device**. Apple Notes never sees a folder pin. The root Notes folder can't be pinned.
- **Pinned notes in the Sidebar's Pinned section.** An account's Pinned section now lists its pinned notes after its pinned folders; tap one to open it. The section folds with its header (folded, it shows how many it hides), each account on its own, and stays folded. A **Folders** label now marks where the folder tree starts, and on the Midnight Line look the pinned rows are no longer drawn as stops on the account's line.

### Security
- **Updated a cryptography library used by SSH accounts.** The P-521 signing code in Jodd's built-in SSH client (used on Android) is now version 0.14.1, which fixes an advisory (RUSTSEC-2026-0662) that could leak a P-521 private key through one of its signing paths.

### Verification scope
- **Folder pins:** Rust tests cover SQLite (a pin lands and queues its push; a push clears the queue only for the value it pushed; a rename carries the pin; a listing pins by Gmail label id or by path, unpins what it no longer names, never overrides a change made here in the last 10 minutes or one still waiting to be pushed, and stays inside its account), the worker's choice per backend and folder state, and the Local Folder and SSH stores (round trip, and an unreadable SSH pin fails the listing instead of unpinning). Frontend tests check that Pin and Unpin change the Sidebar at once, that a refused pin is taken back with a message, that a pin already in SQLite shows on desktop and phone, and that the root has no Pin item. Frontend tests also check that a pinned note shows in Pinned and opens on desktop and phone, that the section folds and stays folded, and that the Folders label appears only when something is pinned. Folder pins **synced across two Android devices on Gmail and SSH** (S23 FE → Tab S7, 2026-12-10, picked up by the 10-minute poll). The Pinned-notes section, its fold and the Midnight Line change shipped **without a dry run, at the maintainer's call**, and are not yet seen on a device. **Not yet seen on a Mac or Windows, on Local Folder, or for an unpin crossing devices.**

## [0.56.0] - 2026-12-10
### Added
- **A folder's note list has an AI button, on every platform.** Open a folder, then ✦ at the top of its note list (beside ⟳ on Mac, Windows and tablets; at the top of the screen on a phone): **Ask Jodd about this folder** and **Generate with Studio…** open on that folder, and on Mac and Windows **Publish as Claude Code skill…** too. Before, these were only in the folder's right-click or long-press menu in the folder list. The button shows only when the list shows a folder, not All, a tag or a Smart Folder, and not when AI is turned off in Settings › Workspace. On a folder hidden from AI, every item is greyed out and the menu says why.

### Fixed
- **Ask Jodd's folder box fits the phone's screen.** With "A folder and below" chosen, the folder box grew as wide as the longest folder path in the list and ran past the right edge of the screen.

### Verification scope
- **AI button on a folder's note list (PRs #455, #456):** frontend tests on the phone and desktop layouts check that the button opens Ask Jodd scoped to the folder, Studio and (desktop only) the Claude Code skill on it; that it is absent on All, on a tag and with AI turned off; that the skill is not offered on Android or for the root Notes folder; that a folder hidden from AI disables every item; and that an account which cannot take notes has no Studio. Mutation checks showed each of those twelve guards fails its test when removed. **Seen on the S23 FE in dry run 58 (2026-12-10):** the phone ✦ opens Ask Jodd scoped to Notes and Studio on Notes, with no skill row. **Seen on a Mac in dry run 58:** ✦ on the note list of a Gmail folder (Agent) and an SSH folder (Tech), and on Tech the menu lists Ask Jodd about this folder, Generate with Studio… and Publish as Claude Code skill…. **Seen on a tablet after release (Galaxy Tab S7, published 0.56.0, 2026-12-10):** ✦ beside ⟳ opens a menu with Ask Jodd about this folder and Generate with Studio… on both the root Notes folder and a Gmail subfolder (`_me.Reload_/Tech`); Ask Jodd opens scoped to Notes and subfolders, Studio opens on Notes, and there is no skill row, as on every Android device. **Not yet seen on Windows.**
- **Ask Jodd's folder box (PR #457):** the overflow was seen on the S23 FE (dry run 58) and reproduced in headless Chrome with the same CSS in a 360 px column: the box ended at 551 px before the fix and at 344 px after. jsdom does no layout, so the test pins the two CSS declarations; a mutation check showed each fails its test when removed. **Released without a dry run, at the maintainer's call: the fixed box was not seen on a phone before 0.56.0 shipped.** **Seen on the S23 FE after release (published 0.56.0, 2026-12-10):** with A folder and below chosen, the folder box ends inside the screen with its right edge and arrow showing.

## [0.55.0] - 2026-12-09
### Added
- **A shared YouTube video keeps its description and details.** A note made from a YouTube link now carries the video's description (its chapters and links) along with the channel, publish date, length and views, ahead of the transcript. With a YouTube API key saved in **Settings › Links**, it also shows likes, the comment count and the channel's subscribers.
- **A note made from links says how it was made.** A line under Sources reads, for example, "Made by Jodd · Key points · claude-sonnet-5-5 · 2026-12-09 14:30". It says **no AI** when no AI wrote any of the note, such as a plain transcript. The line is part of the note, so every device and Apple Notes see it.

### Changed
- **The Shared to Jodd sheet asks for the account first.** The Account picker now sits at the top, next to "Saves to … in …". It used to sit below the choices and the shared text, so on a phone it was easy to tap Make note without seeing it, and the share went to whichever account was open.
- **The Shared to Jodd sheet names each account with its kind.** The Account picker and the "Saves to … in …" line read, for example, `name · Gmail` or `name · SSH`, so an SSH account named like an email address no longer looks like a Gmail one.
- **Updated libraries:** Tauri 2.13 (from 2.12.7), including the window (tao 0.38) and webview (wry 0.58) libraries under it. Jodd's own webview fix that iCloud on Android depends on carries over to the new version.
- **When the AI can't run, Make a note with AI says why and offers to save the text without it.** It used to make a note that said only "Summarizing failed for every source", which looked like a problem with the link. Now nothing is saved. The window says the AI could not run and gives the cause when Jodd recognizes it, for example "Claude Code's sign-in has expired", with what to do and the account on the AI host to do it on. **Save the text without AI** then saves what Jodd read from the links, such as a YouTube video's captions, with no AI involved. If at least one link was summarized, the note is made as before, and the links that failed are named under Sources.
- **Transcript with Clean no longer saves raw text when every AI call failed.** It used to save the text uncleaned, under a notice that looked like success. Now it stops with the same message and the same offer to save without AI.
- **Make a note with AI and What's on my TV ask which account.** With more than one account that can take a note, the window has an Account picker under the "Saves to … in …" line, named the same way as on the Shared to Jodd sheet. Picking an account switches Jodd to it, so the note, the link check and "Existing note…" all use that account. Before, the note went to whichever account was open.
- **Ask Jodd and Studio can work on any folder.** Ask Jodd's scope is now "A folder and below", with a folder picker beside it that starts at the folder you have open. Studio has a **Notes from** picker at the top, and opens from the AI ✦ menu even when no folder is open, such as on the phone's Folders screen; before, Ask could not use a folder there and Studio was greyed out. Changing Studio's folder keeps the output and Focus you chose. A folder hidden from AI is listed but cannot be picked.

### Fixed
- **Save anyway on a Make a note preview no longer files into an account you turned off.** If the account was turned off while the preview was open, the note was saved but never synced. Jodd now asks you to turn the account back on.

### Verification scope
- **Account picker at the top of the Shared to Jodd sheet, and Save anyway on a turned-off account (PR #444):** frontend tests check that the picker comes before the choices and the shared text, and that an AI choice runs in the account picked on the sheet; Rust tests check that only an active account takes a confirmed preview, and that the check runs before anything is written. **Seen on a phone:** on an S23 FE with the 0.55.0 dry-run build, the picker is at the top of the sheet.
- **Account kind on the Shared to Jodd sheet (PR #445):** a frontend test with two accounts of the same name, one Gmail and one SSH, checks that the picker shows both kinds and that the "Saves to" line follows the account picked; it fails on the old sheet. A test added in PR #437 checks that a turned-off account is neither offered nor preselected. **The kind labels were not looked at specifically on a phone.**
- **YouTube description, details and the made-by line (PR #438):** Rust tests against recorded and mocked YouTube responses, covering the layout, views without a key, likes and subscribers with a key, a hidden count, Transcript mode leaving the description out, and the made-by line's mode, model and "no AI". **Not run against real YouTube:** whether YouTube's own response carries the view count is unconfirmed; if it doesn't, the Views line is simply missing.
- **Tauri 2.13 (PR #446):** all CI merge gates, including the Android at-rest encryption proof on an emulator. The lockfile uses Jodd's webview fork at wry 0.58.2. **Installed on an Android device:** the 0.55.0 dry-run APK, signed with the release key, installed over 0.54.0 on an S23 FE without an uninstall, launched and opened the notes list with no crash (the check every change to the window library needs, gotcha #45). Not checked: iCloud sign-in on Android, the startup reply probe (gotcha #32), the macOS closed-window probe, or Windows.
- **AI failure message and Save the text without AI (PR #450):** Rust tests check that nothing is written, and the cause is named, when every AI call fails in Key points, Summarize, or Transcript with Clean. They also check that one failure among two links still makes the note. The two "Failed to authenticate" messages the test uses were copied from a real expired Claude sign-in. A frontend test checks that the button appears only for this error and saves as Transcript without Clean. A mutation check showed that test fails when the button sends the wrong mode. **Not yet tried in the app** with a signed-out AI host.
- **Account picker in Make a note with AI and What's on my TV (PR #452):** frontend tests check the accounts offered and their names, that picking one switches the account and the "Saves to" line follows, that the note is made in the picked account, that the link check runs again for it, that the picker is there when What's on my TV opens the window, that it is hidden with one account, and that a read-only open account is not shown as chosen. A mutation check showed the link-check test fails without the re-run. **Not yet seen on a phone.**
- **Folder pickers in Ask Jodd and Studio (PR #453):** frontend tests check that Ask with no folder open offers a folder and sends nothing until one is picked (never the whole account), that it starts at the open folder, that a folder hidden from AI cannot be picked, and that switching account drops the old folder; and that Studio with no folder plans nothing until one is picked and keeps the output and Focus when the folder changes. Mutation checks showed each of those three guards fails its test when removed. **Not yet seen on a phone.**

## [0.54.0] - 2026-11-30
### Added
- **Command Palette (`Cmd/Ctrl+K` or `Cmd/Ctrl+P`).** Jump to any note, saved view, folder, tag, or quick action across accounts in under a second, with `>`, `/`, and `#` prefixes and recent notes. Insert Link moves to `Cmd/Ctrl+Shift+K`, and `Cmd/Ctrl+\` toggles the sidebar.
- **Interactive Task Pane and cross-account Today view.** **Today** in the sidebar gathers overdue tasks, tasks due today, notes due today, upcoming tasks, and completed items across every active account. Tick tasks off or reschedule them (`Today`, `Tomorrow`, `Next week`, pick a date, or clear) directly from Today or any `Show: tasks` view without opening each note.
- **Daily Notes, Templates, and Desktop Global Quick Capture.** Notes in `Notes/__Templates__` work as reusable templates with `{{date}}`, `{{time}}`, `{{weekday}}`, and `{{title}}` placeholders. Open or create today's Daily Note in one click or from the Command Palette, and configure an optional OS-wide Quick Capture shortcut in **Settings › Workspace**.
- **Collapsible Right Context Pane (`Cmd/Ctrl+Shift+\`) and Workspace modules.** View a note's **Outline**, **Connections**, **Sources**, and **Related** notes—or ask **Ask Jodd** in a docked side panel—without covering the editor. **Settings › Workspace** lets you show or hide individual workspace modules (`Daily & Tasks`, `Views & Properties`, `Right Context Pane`, `AI & Agents`).
- **Local Hybrid Search (opt-in) and Related notes.** Enable an optional local OpenAI-compatible `/v1/embeddings` server (e.g. Ollama `bge-m3`) in **Settings › AI › Local embeddings** to fuse semantic similarity with FTS5 search via Reciprocal Rank Fusion (migration 40), boost Ask Jodd recall, and surface related notes locally in the Right Context Pane. Falls back seamlessly to FTS5 when disabled or offline.
- **Insert attachments and ingest PDFs.** Paste, drag-drop, or click **Attach file** in the editor toolbar on Gmail, Local Folder, and SSH accounts (SSH stores binaries under `_attachments/<uuid>/`). Import selectable-text PDFs from **Make a note with AI › Import PDF…** or via PDF URLs. Microsoft and iCloud accounts keep attachment writes disabled with an honest message.
- **Extract input router and per-account label configuration.** **Make a note with AI** now classifies pasted input locally before calling an LLM, warns on very short or low-confidence input with a **Save without AI** / preview gate, and adds a per-account **Wiki linking after Extract** policy (`Ask each time`, unchecked by default). New Gmail accounts prompt for their initial `Notes` label before first sync, and changing the `Metadata label` safely re-dirties pin sidecars.
- **Expanded `jodd-mcp` tools.** Added `today_summary`, `set_task_due`, `list_templates`, and `open_or_create_daily_note`, cross-account support in `list_tasks` and `query_notes`, and hybrid search support in `search_notes`.

### Changed
- **Properties, dated tasks, and saved views polish.** Standardized due-date hover hints and view preview strips to English-only copy, painted completed task due dates in muted ink (`due-done`), added `Alt+Enter` keyboard fix-it with 2-digit Buddhist Era year conversion (`25/11/69` → `2026-11-25`), added **Add property** and **Due date** buttons to the phone format bar, flagged capped saved views (`200+`), and guarded `run_view` against notes moved out of `__Views__`.
- **Internal modularization.** Split `NoteEditor.svelte`, `LessonExtractModal.svelte`, `Sidebar.svelte`, and `src-tauri/src/db.rs` into focused submodules with zero user-facing behavior changes.

### Fixed
- **macOS WebKit CSS Custom Highlights.** Shifted highlight priorities to non-negative values (`0..3`) so wavy underlines render reliably in WKWebView, and declared all `-gone` `::highlight()` rules before active rules so highlights no longer blank out on alternate repaints.
- **Line-number gutter alignment in WebKit.** Keyed `LineGutter` to editor re-renders so switching notes while toggling the Right Context Pane never leaves stale line numbers overlapping wrapped titles, and anchored multi-line `<br>` paragraphs (such as SSH Markdown notes) to their first screen line instead of vertical center.
- **Views notice spacing and duplicate Sources heading.** Removed an unwanted ~250px flex gap beneath the `Showing first 200+ notes.` view notice, aligned `ViewPreview` horizontally with the title/body, and removed the duplicate `Sources` label inside the Right Context Pane.

### Verification scope
- **All 5 CI merge gates green:** `gen-changelog` (79 entries), `npm run test` (301 files / 4,411 tests), `npx svelte-check --threshold error` (0 errors), `npm run build`, and `cargo test --workspace --locked` (3,675 passed, 0 failed, 7 ignored).
- **Mac dev-build live passes & `jodd-mcp` live JSON-RPC:** Verified Command Palette, Interactive Task Pane & Today view, Daily Spine & macOS global shortcut registration, Right Context Pane (`Context` + `Ask`) & Progressive Disclosure, `Settings › AI › Local embeddings`, `Attach file` capability gating across Gmail/LocalFS/SSH, `Make a note with AI` (`Import PDF…`, 0b pre-flight router strip, `NoteSearchPicker`), `SidebarMenus`, `LineGutter` WebKit fixes, 48 KB verbatim source note scroll performance, and all 20 `jodd-mcp` tools over stdio JSON-RPC.
- **Not verified on hardware / external accounts in this release:** Live Ollama `bge-m3` embedding indexing (no model pulled locally), live binary file upload + SSH `_attachments/` wire round-trip over a real server, Windows Global Quick Capture hotkey, Apple Notes iPhone Gmail/iCloud delayed reconciliation (`>20 min`), and Android phone/tablet UI passes (including phone bottom sheets and FormatBar property/due buttons). Adds SQLite migration 40 (`note_embeddings`).

## [0.53.1] - 2026-11-22
### Changed
- **When Jodd refuses to save an edit that would empty most of a note, it names the note.** The message reads "Jodd didn't save your edit to “Shopping”: …". If you were leaving the note, it adds that the note is back as it was last saved.
- **Updated libraries:** Tauri 2.12.7 (from 2.12.5) and the SSH library Jodd uses on Android (russh 0.65.2), with minor updates to Svelte and a few others.

### Fixed
- **Organize opens on a tablet held upright.** In 0.53.0, ✦ AI › Organize… in the folder drawer closed the drawer and opened nothing.
- **Turning a tablet sideways no longer closes the extra Gmail copies review.** If you opened Review from the folder drawer and then turned the tablet to landscape, the review closed and anything you had ticked was lost.
- **A note deleted on another device disappears on the next refresh on SSH and Local Folder accounts.** It could stay visible for 10–20 minutes however often you refreshed, and a deleted folder could stay in the sidebar until a second refresh.
- **A note deleted after another device moved it stays deleted on SSH and Local Folder accounts.** The delete looked for the file where it used to be, found nothing, and the note came back on the next refresh. Jodd now finds the file by the note's identity, and never deletes a different note that took over the old file name.
- **Renaming an SSH folder to a name already on the server stops retrying.** The folder shows as blocked, with the reason, and its notes no longer wait on it, so the account can be removed.
- **An SSH listing that could not read everything no longer removes notes.** When a folder or file on the server could not be read, Jodd treated what it did read as the whole list. The files were still on the server and came back later.
- **On a tablet, dialogs stay above Samsung's taskbar and the keyboard.** In landscape the Shared to Jodd sheet's Discard and Save sat partly under the taskbar. With the keyboard open, a folder search could leave the match, and the buttons, under it.
- **A phone no longer says "No notes in" a folder that has notes.** After the open note was deleted on another device, the phone could say the folder was empty; going Back showed all its notes.
- **A note's Sources panel no longer repeats the count** shown on the line that opens it.
- **Transcript Clean no longer splits a sentence between two parts.** A long transcript is cleaned a part at a time. In a note, Jodd cut those parts at the last space it found, so on a Thai transcript every cut fell mid-line. Parts now end at a paragraph, else at a line.

### Verification scope
- **Organize from the tablet drawer, and the review across a rotation (PR #422):** frontend tests that open each from the portrait drawer, rotate to landscape with the review open, and check that one Back closes it; each fails on 0.53.0's code. **Not yet checked on a tablet or phone.**
- **SSH and Local Folder deletes, renames and listings (PRs #423, #426):** Rust tests, each failing before its fix; the rename and a stale-path delete run against a real local `sh` vault. **No live pass across two devices** (delete on the Mac, one refresh on the Tab S7; a move-then-delete race; a rename onto an existing folder; an unreadable server folder).
- **Tablet dialogs above the taskbar and keyboard (PRs #427, #431):** stylesheet guards, each failing on the old rule. **Not yet checked on the Tab S7** in portrait or landscape, with or without the keyboard.
- **The refused-save message (PR #425), the phone's empty folder message (PR #432) and the Sources label (PR #433):** frontend tests, the last two failing on 0.53.0's code. **Not seen in a running app or on a phone.**
- **A test fix only (PR #434):** an editor closed in one test could still change the next test's highlights. In the app, the same timing could have reset a newly opened note's find or link highlights; not measured.
- **Transcript Clean's cuts (PR #424):** Rust tests, each failing on the old cut; measured on a real 45,558-character Thai transcript (0 of 13 cuts mid-line, before 11 of 11), and one live Clean run on a Mac debug build.
- **Library updates (PRs #429, #430):** the full test suites on each update. The window and webview libraries Android launch depends on (tao, wry) did not change. **Not run on a phone**, so Managed SSH accounts on Android, which use the updated SSH library, are unchecked.
- **This release skipped the release dry run and the phone and tablet checks.**

## [0.53.0] - 2026-11-21
### Added
- **Give a note properties.** Lines such as `Status: active` or `Client: ACME` in the block right under a note's title are read as the note's properties. **Add property** in the editor's toolbar starts one and suggests the keys and values you already use. They stay plain text, so the note reads the same in Apple Notes.
- **Give a checklist row a due date.** Add `📅 2026-11-30` to a checklist row, or use **Due date** in the toolbar to pick one. Jodd colours the date by whether it is overdue, due today or still to come, and offers a fix when a date is mistyped.
- **Saved views.** A view is a note in the `__Views__` folder whose property lines are the question, for example `Show: tasks`, `Due: <= today`, `Folder: Work`. Views are listed under **Views** in the sidebar, on a phone too; click one to see the notes it matches. **New view** starts one. While you edit a view, a line under it shows how many notes it matches, or what is wrong with it. Outlook accounts cannot hold views, because Jodd cannot create folders there.
- **Organize on phones and tablets.** The ✦ AI menu now offers **Organize** on Android too. On a phone it opens as a full page.
- **Cmd/Ctrl+Shift+J opens Ask Jodd.** The AI menu and the Keyboard shortcuts list show it.
- **Agents can read your saved views.** jodd-mcp gains `list_views` and `query_notes`, which return the same notes as the view in the app. Agents see them after jodd-mcp is rebuilt and reinstalled.

### Changed
- **The AI menu is in three groups:** Ask Jodd; then the ways to make something (Make a note with AI, your TV, Studio); then Organize. Each row has its own icon, and the same action has the same icon wherever it appears.
- **Studio names its folder on its own line** ("from Work") instead of in the shortcut column, where a folder name read like a shortcut. A long name is cut short; hover to see all of it.
- **With no TV linked, the TV row says Link a TV…** and opens Settings › Share to Jodd, where you link one.
- **Make a note with AI describes every option before you pick one,** such as "A section for each main point, with its details" for Key points and "A short overview in a few lines" for Summarize. The Shared to Jodd sheet shows the same lines, and warns that Action items works on pasted text only when what you shared is a link.
- **Look-alike features have names that tell them apart.** Gmail's own leftovers are now **extra Gmail copies** (Review moves them to Trash; no AI). Organize's AI findings are **Overlapping notes** (different notes that say the same thing) and **Folder suggestions**. **Publish as Claude Code skill…** drops the ✦ mark, because it runs none of Jodd's AI.

### Fixed
- **The open folder list on the Shared to Jodd sheet no longer covers Add to.** In 0.52.0 it drew over Add to and the New note / Existing note buttons on a phone.
- **Keyboard shortcuts work with a Thai keyboard layout.** With a Thai layout on, Cmd/Ctrl+Shift+L (Make a note) and Cmd/Ctrl+N (New note) could do nothing; Jodd now goes by the key you press, not the letter it types.
- **Shortcuts no longer open Ask or Make a note over the sign-in screen.**
- **"Extra Gmail copies" shows only on Gmail accounts.** An SSH account holding two files of the same note showed the notice, and Review then found nothing.

### Verification scope
- **Properties, dated tasks and views (PR #410):** Rust and frontend tests, with shared fixtures so the two parsers agree; the whole Rust suite (3619) and frontend suite pass. **No live pass on any device:** a dated checklist round trip through Gmail and an iPhone, a property block typed on an iPhone (Gmail and iCloud, re-checked past 20 minutes), painting on a long ingested note (Mac and Android), the sidebar Views fold and the view strip in a running app, and `query_notes` against the app's view are all owed. Known: a link or bold text on an agent-written first `Key: value` line shows as plain text; a typed date left without Enter is not written; a view moved out of `__Views__` says it was deleted. Adds database migration 39, which runs on first launch.
- **AI menu (PR #399):** frontend tests for the row order and separators, Studio's folder line and tooltip, and both TV labels. Icons checked in a headless render only. **Not seen in a running app or on a phone.**
- **Organize on Android and the Ask shortcut (PR #400):** frontend tests, including a Thai `key` with its physical key and the sign-in screen blocking all three shortcuts; a mutation check. **No Android device pass** (Organize from the phone sheet and the tablet menu, a scan with and without an AI provider, Back). The shortcut was not pressed in a running app on any platform. Windows debug builds bind Ctrl+Shift+J to WebView2 DevTools; release builds do not.
- **Names that tell features apart (PRs #401, #418):** frontend tests for each changed string and for where the Gmail-copies notice shows; every new option line checked against the AI prompt it describes. **Not seen in a running app.**
- **Share sheet folder list (PR #416):** a style guard that fails on the 0.52.0 rule and two earlier ones. **Not checked on a device.**

## [0.52.0] - 2026-11-21
### Added
- **Choose what to make right on the Shared to Jodd sheet.** Under **What to make**, pick **As it is**, **Key points**, **Summarize**, **Action items**, **Expand bullets** or **Transcript**. As it is saves what you shared with **Save**; any other choice turns the button into **Make note**, which opens Make a note with AI with that choice already picked. Jodd remembers your last choice for the next share.

### Changed
- **The Shared to Jodd sheet reads like Make a note with AI.** A line at the top says where the note will go ("Saves to Inbox in …", or "Adds to …" for an existing note), then come What to make, what you shared, and the options, with **Add to** (New note or Existing note) last. On a phone, the AI choices are now near the top instead of under the whole form.
- **The folder list on the Shared to Jodd sheet stays out of the way.** It opens only when you tap **Change** and closes again when you pick a folder or tap **Done**. While it is open, swiping on it scrolls the whole sheet, so nothing below it is out of reach.

### Fixed
- **A social post's author is no longer shown twice.** A caption-only Instagram post from an account with no display name read like "@name · @name" on its card; it now shows the name once. A card made before this version keeps the doubled name until you Redo key points.

### Verification scope
- **Share sheet (PRs #411, #413):** frontend tests for the order, the remembered choice and the hand-off. **Device pass on an S23 FE (2026-11-21, dry run of #413):** top line and What to make visible without scrolling; folder list folded until Change and folded again on a pick or Done, with the top line following the pick; Key points → Make note opened Make a note with AI with Key points and the link in under a second; the choice was remembered on the next share; As it is → Save filed the note in the folder shown; Existing note switched to note search; Android Back left the **Shared to Jodd · 1** pill. One check failed there: with the folder list open, a swipe that started on the list scrolled only the list.
- **Folder list scroll (PR #414):** the fix for that one failure, with a frontend guard and a mutation check. **Not re-checked on a device.** Known: in an AI mode the top line names the default folder even after another folder was picked; in Make a note with AI the row of choices runs past the right edge on a phone. Tablet layout not checked.
- **Author shown twice (PR #412):** a Rust test that failed before the fix. **Not re-checked live** on the reel from the report.

## [0.51.0] - 2026-11-19
### Added
- **A link's text is saved once, in its own note.** When you make a note from a link, Jodd keeps what it read from that link as one note per link in a `__Sources__` folder, instead of copying the whole text into every note made from it. Each note made from the link ends with a line that names its source note and the day the copy was made. Notes made before this version keep their copied text and work as before.
- **Making another note from the same link reuses the saved copy.** Jodd first does a quick check that the page has not changed. If it has, Jodd reads it again and updates the saved copy. After each run Jodd tells you, for each link, whether the copy was unchanged, updated, or used as saved.
- **Check saved links for changes before reusing them** in Settings › Links, on by default. Turn it off and Jodd uses the copy it saved without going online.
- **Redo key points reads the saved copy.** On a note made from a link, Redo uses the link's source note and does not fetch the page again.
- **A social post with only a short caption becomes a card, without AI.** An Instagram, TikTok, Facebook or X post with no transcript and a caption of up to 400 characters is saved with the caption as its title and quote, the post's own hashtags as tags, and a link to the author's profile. Jodd no longer pads such a post into AI-written sections that guess what it is about.

### Changed
- **AI no longer writes into a folder hidden from AI.** Making a note from a link, or Redo key points, into a folder you have hidden from AI is refused before anything is fetched or sent.
- **For a short or partial page, the AI writes about the content, not the fetch.** It no longer guesses what a page "likely" covers, and no longer adds tags such as `#incomplete-source`.

### Fixed
- **A note you just made no longer disappears from its folder.** Opening a folder right after Jodd sent a new note could remove the note from the list for a few minutes. It was never lost; it came back on the next refresh. It now stays in the list. (Gmail.)
- **Jodd says why a Gmail folder name cannot sync.** Gmail treats `/` and `-` in folder names as the same character, so a folder such as `AI/VDO` beside an existing `AI-VDO` could never reach Gmail and showed Gmail's raw error. Jodd now refuses such a name when you create, rename or move a folder, and names the folder it clashes with. A folder that already has this problem needs a new name. (Gmail.)

### Verification scope
- **Source notes (PR #405):** Rust and frontend tests for the source note's format, finding it by link, the quick check, a copy changed while a run was going, Redo, agent `read_note` following the source line, and the iCloud and SSH round trips of the visible text. **Gmail live pass passed 2026-11-19:** one link ingested in three modes gave one source note; the quick check found it unchanged; with checking off it made no request; Redo made no check or fetch. **iCloud live pass not done** (including Notes.app re-checked after 20 minutes). Known limits: iCloud drops a source note's leading spaces when read back; on Outlook the source-note link does not open on a second device, but Redo still finds the source. Pasted text still keeps its copied block.
- **Folder prune (PR #408):** two Rust tests that a note synced within the last 10 minutes survives a folder listing that lacks it, with a mutation check. The bug was found live in the source-notes pass (2 of 4 notes vanished); **the fix was not re-run live.**
- **Caption card (PR #406):** Rust tests for the card's title, tags (Thai and emoji included), profile link and escaping, and that no AI call is made. **Not live-checked:** the two reels from the report, and a long caption-only post through the real model.
- **Gmail `/` vs `-` (PR #407):** measured on a live Gmail account (`probe-a` synced, `probe/a` refused with 409); Rust tests that the refusal runs before anything is written, with a mutation check. **Not live-checked on a build of this release.**

## [0.50.1] - 2026-11-19
### Fixed
- **Typing no longer stutters while Jodd syncs.** Jodd could make each keystroke wait while it checked which notes still needed sending. That check now runs in the background, and saving a note no longer searches the whole search index first. The first launch of this version spends a moment updating the search index once.
- **Find no longer freezes Jodd on a long note.** Searching a long note, such as a saved video transcript, could keep Jodd busy for over a minute. Find now highlights only the matches on screen and updates them as you scroll; the count and ‹ › still cover every match. If highlighting ever makes a note slow, Jodd turns it off for that note and says so, and Find keeps working.
- **A moved note stays in its new folder.** After you moved a note, it could appear in the new folder, vanish, and come back a few seconds later. It now stays put while Jodd sends the move. (Gmail.)
- **An edit you just made is no longer pulled back to an older version.** If a refresh started just before Jodd sent your edit, the refresh could put the older text back, and your next keystroke then turned your own edit into a conflict copy. (Gmail.)
- **Text style changes each line you selected.** Picking a Text style (or ⌘⌥1/2/3) for several lines turned them into one block; each line now keeps its own style, and picking a style on lines that were merged this way splits them again.
- **Pasting from Apple Notes no longer spaces lines apart.** Lines pasted from Notes.app or another Mac app came in as paragraphs, which show a gap between them in Jodd, Gmail and Notes.app. They now paste as ordinary lines. Joining two lines with Delete also no longer leaves Jodd's own formatting inside the note.
- **Review duplicates lists every duplicate.** When Gmail slowed Jodd down mid-scan, some duplicates were left out of the list without a word, so they could not be removed. Jodd now waits and tries again, and anything that still did not load is counted with a **Try again** button. (Gmail.)
- **Agents reading a note see its saved sources line by line.** The source block of a note made from a link came back to agents as one long line; its line breaks are now kept.

### Verification scope
- **Typing lag (PR #402):** a 45 s sample of the debug app while typing on the real database: main-thread lock waits fell from 4,471 samples to 0 on a long note. Rust tests pin that the polled commands run off the main thread, that every queue query uses an index (`EXPLAIN QUERY PLAN`, migration 37), the blocked-note count, and the search-row map (migration 38) including its repair after an older writer. The whole Rust suite passes. **No Android device pass (first launch runs migration 38 — not timed on a device), no Windows run.** The remaining main-thread time while typing a new note is macOS's spell checker, not Jodd.
- **Find on a long note (PR #397):** debug bundle on the real database, the same note and steps that froze: the webview averaged 1.9% CPU over 150 s against 99% before, and the user reported it smooth. Frontend tests for the on-screen slice, the safety switch and the painters, with mutation checks. **Windows and Android not checked.**
- **Moved note (PR #396):** Rust tests that a listing takes the folder from the cache, keeps an unsent move in its new folder, and does not add back a note deleted remotely; a frontend test for a listing already in flight. **No live move on a Gmail account yet.**
- **Older version pulled back (PR #395):** a Rust test replays the 2026-11-17 log timeline (pull, edit, push, stale pull) and failed before the fix. **No live pass — it needs an edit pushed while a full refresh runs.**
- **Text style per line (PR #403):** a headless WKWebView probe running the bundled module on divs, `<p>` lines, a merged block and the live note's shape; 13 frontend tests with a mutation check. **Undo after a multi-line style was not checked in a running app.** Blockquote and code block still apply to the whole selection on purpose.
- **Paste from Apple Notes (PR #394):** a headless WKWebView probe of the exact paste + Delete + Enter sequence saves plain lines; frontend tests including a mount test of what is saved. **No live paste from Notes.app in a bundled app.** Notes that already hold paragraphs are not changed.
- **Review duplicates (PR #393):** Rust tests for building a group whose messages did not load; frontend tests for the notice and counts. **Not run against a rate-limited account.**
- **Agent `read_note` (PR #398):** a Rust test for `<pre>` line breaks and spacing; the jodd-mcp suite passes. **Agents see it only after jodd-mcp is rebuilt and reinstalled.**
- **Release tooling (PR #392):** the sync no longer copies `.github/dependabot.yml` to Jodd-public, and the sign step's snapshot check compares `.github` one level down. Checked locally against three built snapshots; **this release's sign step is the first real run.** Also `prost` 0.14.5 → 0.14.6 (PR #391).

## [0.50.0] - 2026-11-16
### Added
- **Copy a note to another account.** **Copy to** sits beside **Move to** in the note list's menu, on the phone's note sheet and in the editor's ⋯ menu. It makes a new note in the account and folder you pick, the note's own account included, and leaves the original where it is.
- **Move a note to another account.** **Move to** now lists every account; one that cannot take notes is greyed out and says why. Jodd removes the original only after the copy has reached the other account. If that account refuses the copy, or the original is changed elsewhere first, the move is called off: the original comes back, the copy stays, and Jodd tells you. Moving a note out of Outlook always asks first, because Outlook deletes it for good. There is no Undo yet.
- **Jodd asks before a copy or move would lose something.** If the other account cannot hold part of the note, such as an attachment on Outlook or iCloud, Jodd says so first and leaves a placeholder in its place. On iCloud, the note's tags become a `Keywords:` line.
- **A "Shared to Jodd" pill brings back what is waiting.** If you put the Shared to Jodd sheet away without saving or discarding, a **Shared to Jodd · N** pill stays at the bottom right while shared items wait. Tap it to open the sheet again.
- **Pick which shared item to deal with first.** When more than one item is waiting, **1 of N** at the top of the sheet opens the list; tap any item to work on it next. Jodd keeps your pick until you save or discard it.

### Fixed
- **A Gmail note with more than one Notes label no longer jumps between folders.** If a note carried two sub-labels, Jodd could show it in one folder and, after a refresh, in the other. It now always picks the same one, the sub-label that comes first by name. (Gmail.)
- **Buttons are readable in Dark.** Some buttons showed light text on a light face. Buttons now take the colours of the look you chose, and disabled ones are dimmed.
- **The Shared to Jodd sheet no longer pops up over the note you are reading.** After you closed it, it came back every time you returned to Jodd, such as turning the screen back on or switching apps. It now comes back only when something new is shared, or when you open Jodd again. Shared items still wait until you save or discard them, and waiting items are still lost if Jodd is closed completely.
- **A refreshed sign-in that could not be saved now leaves a line in the log.** If that later signs the account out, the log says why.
- **"Remove account?" fits a phone again.** Opened from Settings on a phone, it filled the whole screen; it is a small card again.
- **A server's fingerprint wraps** on the SSH setup and AI host screens instead of running off the edge, and the SSH setup screen's title fits a phone.
- **Changing the AI host to the server it already uses no longer says "First time connecting".** Jodd now says the server's identity matches, or warns you if the same address has a different identity.

### Security
- **Signing in to Google or Microsoft on a computer listens only on that computer.** While Jodd waited for the browser to come back, another device on the same network could reach the waiting sign-in and make it fail. It could not read the sign-in itself. Jodd now accepts the browser's reply from the same computer only.
- **A note's text is no longer written to the log when Gmail sends a reply Jodd cannot read.** The log file is not encrypted. That one error used to copy the start of the note into it; it now records the error and the message's id only. (Gmail.)
- **Pasting a link that would run a script keeps the words and drops the link.** Ordinary web, mail and app links paste as before.
- **Four iCloud test commands are switched off in the released app.** They were only ever run by hand during development, and three of them could write to the account.
- **Web images in a note no longer load.** A note written outside Jodd could carry an image on a web server, and opening the note told that server it had been read. Such an image now shows as a broken image; the note itself is not changed. Pictures you attached are not affected. There is not yet a way to load them for one note.
- **A note can no longer send the Jodd window to a web page.** Markup in a note written elsewhere could replace the app with a site of its author's choosing. The window now stays on Jodd.
- **Email addresses are masked in the log file.** The log is not encrypted and is what you attach to a bug report. It now keeps the first two characters and the domain, for example `al***@example.com`. Lines already in the file are not rewritten; **Clear log** in Settings › Advanced removes them.
- **The built-in database is updated** to SQLCipher 4.20.0 on SQLite 3.54.1, which fixes a known SQLite vulnerability. Notes stay encrypted the same way and existing caches open as before.
- **Updated libraries with known security fixes,** including the one that cleans up HTML written by AI actions, the networking libraries, and the built-in list of trusted certificate authorities.

### Verification scope
- **Copy and move to another account (PR #356):** 13 Rust tests covering the copy's content, attachments, pin and history, Outlook and iCloud targets, every refusal, the single-transaction first step, the held deletion, the call-offs (refused copy, account removed, original changed) and a copy whose id changes on create; frontend tests for the menus and the transfer controller; the whole frontend suite, `svelte-check` and the build pass. **No live pass yet: Gmail → iCloud, iCloud → Gmail and Gmail → Outlook, with Notes.app re-checked after 20 minutes, are owed. Dragging a note to another account is not built.**
- **Android setup screens (PR #359):** a stylesheet guard that fails on a dialog rule that would reach a nested dialog, and a Rust test for comparing the offered server key with the saved one; checked at phone width in a browser with a faked Android bridge. **Not yet seen on a device — the S23 FE re-check needs this release's signed APK.**
- **Sign-in, log, paste and iCloud test commands (PR #360):** Rust tests that the sign-in listener's address is this computer only and that an unreadable Gmail reply produces an error without the note's text; frontend tests for which pasted links keep their address. The whole Rust and frontend test suites pass. **No sign-in was run on a built app, and the switched-off commands were not tried in a released build.**
- **Web images, the window guard and the content policy (PR #369):** Rust tests for which addresses the window may load and for the content policy's rules. **Jodd was not started with this change on any platform — the first launch on macOS, Windows and Android is the test — and no note carrying such markup was opened in the app.**
- **Masked log (PR #368):** Rust tests for one and several addresses on a line, Thai mailbox names, and lines that must pass unchanged. **Not checked in a running app.**
- **Database update (PR #366):** a test opens a cache written by the previous version and reads, searches and writes it; the whole Rust suite passes on macOS. **Not run on Windows, and a real install's cache was not opened; Android is covered by the encryption proof on GitHub.**
- **Updated libraries (PR #362):** the whole Rust test suite passes on the new versions, and the new dependency check passes on GitHub. **Jodd was not run as an app on them.**
- **Gmail sub-label choice (PR #354):** Rust tests for a note with the root label and a sub-label, two sub-labels in either order, and labels outside Notes. **Not yet seen live.**
- **Buttons in Dark (PR #355):** frontend guard tests that the theme switches declare their colour scheme and that bare and disabled buttons use the theme colours. **Not yet seen on a device.**
- **Shared to Jodd sheet and pill (PR #357):** frontend tests that closing the sheet and returning to the foreground leaves it closed, that a new share opens it again, that the pill reopens it, and that an item picked from the list stays first after the queue is read again; the whole frontend test suite and `svelte-check` pass. **Not yet seen on a device, and the pill's position on a phone is not checked.**
- **Large files split, no change in behaviour (PRs #370–#387):** `lib.rs` 12,901 → 4,849 lines (commands moved into `*_commands.rs` modules, tests beside their code; #370–#379); `db.rs` 13,193 → 6,851 (`src-tauri/src/db/*.rs`; #380, #381); `NoteEditor.svelte` 6,147 → 5,801 (find/replace logic to `editor/findReplace.ts`, then `FindBar`, `LinkPrompt` and `LinkPicker` components; #382–#385); `Sidebar.svelte` 3,469 → 2,883 (`sidebar/AccountPanel` and `sidebar/TagCloud`; #386, #387). Each PR passed the whole Rust and frontend suites, `svelte-check` and the build. Two source-reading guard tests could pass on an empty match after a move; both now check that they find what they test first. **The find bar was checked in a running app on macOS; the ⌘K link prompt, the `[[` picker, the account panel and the Tags section were not, and none of the new components' touch sizes were checked on Android.**

## [0.49.0] - 2026-11-13
### Added
- **The folder list is the same on a phone as on a computer.** On every device it reads **Views**, **Tags**, then your accounts, with the same names. On a phone, **Views** opens in place, each view says what it holds, and an account folds away from its header like on a computer. Agent folders are back in the phone's folder list.
- **Recently Deleted sits inside each account.** It is the last row of an account's folders, and only accounts with a trash have one, so Outlook has none.
- **Choose which account Views and Tags show.** With more than one account, **For** above Views and Tags names the account they show; pick another there and the open note stays put. Pick **All accounts** to see Views and Tags across every account at once: the same tag in two accounts is one tag, and each note in the list says which account it is in.
- **Filter a long tag list.** With 20 or more tags, a **Filter** field sits above them, on a computer and on a phone. Thai tags match on any part.
- **The tablet's folder button says when an account needs you.** With the folders hidden, a small red dot on the folder button means an account is signed out, blocked, or has changes the server refused. The button's name says which account.

### Changed
- **The most-used tags come first.** Tags are listed by how many notes use them, then A to Z.
- **A long tag cloud no longer pushes your folders off the screen.** On a computer it shows about six lines and scrolls.
- **Folder buttons and fold toggles are easier to click** on a computer.
- **The tablet's folder button is an icon** instead of a "☰" character.

### Fixed
- **Typing right after an edit arrives from another device no longer replaces it.** If Jodd had just pulled an edit made in Apple Notes and you typed within a second, your typing could overwrite that edit. Jodd now merges the two or keeps both copies. (Gmail.)
- **A note you moved, then edited in Apple Notes before the move synced, stays where it is.** It no longer jumps between folders or briefly shows the older text, and deleting it now removes it from every folder it was in. (Gmail.)
- **Line numbers no longer count invisible lines,** and pasting no longer leaves empty lines behind.
- **Paragraphs in a note keep their spacing,** as Gmail shows them.
- **Local Folder accounts get their colour** in the Field Instrument and Midnight Line looks.

### Verification scope
- **Folder list, Recently Deleted per account, For picker, tag filter (PR #344):** frontend tests, and the screens rendered in a browser at computer, tablet and phone widths, light and dark. **Not yet seen on a device.**
- **All accounts (PR #352):** frontend tests, Rust tests that All accounts means every active account (Draining and Inactive left out), CI `cargo test`, and the picker rendered in a browser. **Not yet seen on a device.**
- **Tablet folder button dot and icon (PRs #348, #349):** frontend tests, including the 5-second check that runs only while the folders are hidden; rendered at tablet width. **Not yet seen on a tablet.**
- **Most-used tags first (PR #350):** frontend tests; the editor's # suggestions keep A to Z. **Not yet seen on a device.**
- **Typing after a pulled edit (PR #346):** Rust tests for the bug, the control and the no-change case; the bug was measured live in Notes/_test_ before the fix. **The fix is not yet seen live.**
- **Moved notes in Gmail (PR #347):** Rust tests, including the move-then-Apple-edit flow; the defects were measured live in Notes/_test_. **The fix is not yet seen live.**
- **Line numbers and paste (PR #345):** frontend tests, and the live note's exported body (156 to 155 lines). **Not yet seen in the running app.**
- **Paragraph spacing (PR #351):** a guard test on the editor's styles. Display only: the saved note is unchanged. **Not checked against Notes.app.**
- Still owed from 0.48.1 and earlier: as listed under 0.48.1.

## [0.48.1] - 2026-11-12
### Changed
- **About & updates has its own place in Settings.** **Check for updates** and **About Jodd** now sit under **Settings › About & updates**, at the end of the list, instead of at the bottom of General.
- **General is now called Appearance.** It holds the look, light or dark, and date display. The light or dark choice inside it is now titled **Light or dark**.

### Fixed
- **A pin made on another device shows when you refresh.** Pinning a note on one device, then pressing ⟳ on another, could leave it unpinned on screen although the pin had arrived. This was most likely when the note had also been edited on the other device.
- **Views fold on a phone too.** Tap **Views** in the folder list to open or close it, as on a computer. It starts closed, and Jodd remembers your choice.

### Verification scope
- **Pin after ⟳ (PR #342):** a Rust test that the listing returns the note's saved pin rather than the one read from Gmail; the pin, listing and overlay tests pass, and CI ran the full `cargo test`. Found from an S23 FE report (pinned on a Mac, ⟳ on the phone). **Not yet seen on a device.**
- **Views fold on a phone (PR #342):** frontend tests that Views start closed, open and close on a tap, and keep the choice. **Not yet seen on a phone.**
- **About & updates, Appearance:** frontend tests that the new section shows Check for updates and About Jodd, that Appearance shows neither, and that the old General link still opens Appearance. **Not yet seen in the running app.**
- Still owed from 0.48.0 and earlier: as listed under 0.48.0.

## [0.48.0] - 2026-11-12
### Added
- **Add an SSH server without typing a password.** In **Add SSH Server**, choose **Run a command on the server**: Jodd shows a one-line command, you run it on the server as that user, and press **I've run it**. This works on Android too, and on servers that accept only keys. The command adds Jodd's key and nothing else, and refuses to run as the wrong user.
- **Set up an AI host without unlocking it.** In the AI host setup, **Reinstall helper** and **Change server**, choose **Run a command on the host** and run the `sudo jodd-ai-host add-key '…'` line Jodd shows (or the Docker one). The host can stay locked for good. This needs AI host kit **1.1.0** or later.
- **Note details in the date tooltip.** Hover the date above a note to see when it was created, its words, characters and lines (Thai text is counted as words, not as one block), and how much space it takes on this device, attachments included.
- **Line numbers in the editor.** ⋯ › **Show line numbers** adds a number beside each paragraph, list item or heading. It is off by default and remembered on this device.
- **Guides for SSH accounts.** A new guide covers what the server needs, the three ways to add one, and looking after it later: another device, a lost device, a rebuilt server. The AI host guide now lists every upkeep job with the way that needs no `unlock`.

### Changed
- **Key files no longer stay in Jodd.** When you add an SSH server with **Key file** on a computer, Jodd uses your key once to add its own, and keeps no copy. RSA keys now work with current servers.
- **Jodd's key on your notes server is more limited.** New SSH notes accounts get a key that can't forward ports, agents or X11, and can't open a terminal.
- **Remove an account at once.** After **Remove**, the account leaves the list immediately instead of waiting for the server; if removing fails, it comes back as it was.
- **Shorter titles for saved Ask Jodd answers.** **Save as note** now uses the first 40 characters of your question. Answers you saved before are shortened the same way, unless you renamed them.
- **The update button says Check for updates**, instead of Check now.

### Fixed
- **A note changed on another device no longer turns into a conflict copy when you type.** With **All** selected, or with the keyboard up on a phone, Jodd now re-reads the open note's folder, so your typing lands on the latest version.
- **Pins stay put.** A new device, or one that hadn't pulled every note yet, could unpin notes on all your devices. It no longer can, and a pin is not cleared when Gmail fails to answer for one of them.
- **A link shared while Settings was open no longer hides the new note.** Settings closes first, unless it has unsaved changes.

### Verification scope
- **SSH and AI host keys (PR #339):** `cargo test --workspace` (3,260 lib tests, including an RSA key file signing with SHA-2 against a real OpenSSH server), vitest 3,756, svelte-check, build. **Not yet seen on a device:** the S23 FE pass (Run a command on the server, leaving Jodd while running it, an AI host Reinstall by command); nothing ran on Windows. The AI host command needs kit 1.1.0, released alongside this version.
- **Guides (PR #340):** docs only; labels checked against the code.
- **Note details and line numbers (PRs #334, #335):** frontend tests; seen on a Mac in a live pass on 2026-11-12. Android and Windows not checked.
- **Remove an account at once (PR #330), delete_note (PR #332):** frontend and Rust tests; not clicked through in the running app.
- **Ask Jodd titles (PRs #331, #333):** Rust tests, including that an edited title is left alone; not seen in the running app.
- **Conflict copies from the editor (PR #338), pins (PR #337):** Rust and frontend tests written from the S23 FE reports; the fixes themselves not yet seen on a device.
- **Share over Settings (PR #336):** frontend tests; Tab S7 check owed.
- **Android update folder (PR #328), button label (PR #329):** tests. #328 moves the in-app APK download to a folder Jodd owns; Android self-install stays off (since 0.46.1), so no user reaches it yet. Not run on a device.
- Still owed from 0.47.0 and earlier: as listed under 0.47.0.

## [0.47.0] - 2026-11-11
### Added
- **Save link keeps the video's details.** When you press **Save link** (or **Add link**) in **Make a note with AI**, for example on a video from **What's on my TV**, the note now also keeps the video's **Title**, **Channel**, **Length**, the date it was **Published** and the first lines of its **Description**, under the link. The dialog lists them under "Save link also keeps" before you save. No AI is used and Jodd sends no extra request: these come from the same lookup that already finds the video's title. A detail is added only when the site gave it, and a line already in the Source box is not repeated.

### Changed
- **Save link is easier to find on a phone.** In **Make a note with AI**, **Save link** now sits at the top beside **Make note**, instead of at the very bottom of the page. On a computer or tablet it stays beside **Make note** at the bottom of the window, as before.
- **Views fold away, like Tags.** Click **Views** in the sidebar to open or close it. It starts closed, so your folders sit nearer the top, and Jodd remembers whether you left it open.

### Verification scope
- **Video details (PR #323):** Rust tests for reading the length and date from YouTube's answer and for building the detail lines, and frontend tests that the dialog lists them and saves them under the link without duplicating a line. **Not yet seen on a real TV or link:** which details YouTube actually returns to Jodd — the **Published** date in particular may often be missing, because the kind of request Jodd makes may not include it.
- **Save link at the top on a phone, and folding Views (PR #325):** frontend tests that Save link is in the header on a phone page and in the footer elsewhere (seen failing with the header placement removed), and that Views start closed, open on a click and stay open after a restart. **Not yet seen in the running app** on a phone or on the desktop.
- Still owed from 0.46.1 and earlier: as listed under 0.46.1.

## [0.46.1] - 2026-11-11
### Fixed
- **Android no longer warns that Jodd is a harmful app.** Google Play Protect blocked the 0.46.0 Android file as a "harmful app", because that version could install apps to update itself. Jodd no longer has that ability, and Play Protect's scan now finds it safe.

### Changed
- **Updates on Android open the release page.** Jodd still checks once a day and tells you when a new version is out. **Download** now opens its release page, where you install the Android file as you did before 0.46.0. Jodd no longer asks you to allow it under **Install unknown apps**. Windows and the Mac are unchanged.

### Verification scope
- **Android updates (PR #321):** Rust and frontend tests, including one that fails if Jodd's Android build asks for the install permission while self-install is off. The signed Android file was checked: it no longer asks for the permission and is signed with the same key as 0.45.0. On a Galaxy Tab S7, Play Protect warned about the 0.46.0 file every time and scanned this build as safe; it then installed over USB. **Not yet seen:** the install from the browser on a phone, and **Download** opening the release page on a device.
- Still owed from 0.46.0 and earlier: as listed under 0.46.0.

## [0.46.0] - 2026-11-11
### Added
- **Jodd updates itself.** Settings › General › **Updates** checks once a day for a new version (you can turn this off) and has **Check now**. When one is out, a calm banner at the bottom of the window says so; **Later** hides that version until a newer one arrives. The check asks GitHub for Jodd's latest release; your notes and accounts are not sent.
- **Updates on Android.** **Install** downloads the new version, checks it against the fingerprint GitHub publishes for it, and opens Android's own installer, which asks you before anything changes. The first time, Android asks you to allow Jodd under **Install unknown apps**. This avoids the Files app that failed to install 0.45.0 on some tablets.
- **Updates on Windows.** **Install** downloads the installer and checks that it was signed by Jodd's release key. Then Jodd saves the note you have open, waits for changes still being sent to finish, and closes and reinstalls itself. While the update installs, notes can't be edited, so nothing you type is lost. Install this version by hand once; later versions arrive in the app.
- **Updates on the Mac.** Jodd tells you when a new version is out, and you install it from the release page as before. Installing it in place would trigger a Keychain prompt this version can't skip.
- **Ask Jodd about the notes you pick.** Select several notes in the list, right-click (or press and hold on a phone) and choose **Ask Jodd about these 3 notes** (it counts them for you). Jodd reads only those notes and shares its reading fairly between them, so one long note can't crowd out the rest. Notes hidden from AI are left out, and the answer says so.
- **Save an Ask Jodd answer as a note.** Every answer has **Save as note**. The note is filed where Make a note with AI files its notes, titled "Ask Jodd — your question", with the question, the answer and the notes it came from. **Open note** takes you to it.
- **Settings › Privacy & Data.** One page for where your data goes and what AI may read. **Set here:** which accounts Jodd's AI may read (moved from each account's settings), the AI limits (moved from Settings › AI), and the records kept on this device: AI receipts, Ask Jodd history and app logs. **Set on other pages:** an overview of every way data can leave this device, such as your AI provider, speech to text, links, TVs, backups and notes on disk, each with a link to the page that changes it. Nothing about your data is tucked behind **Learn more** any more: facts such as "Backups are plain files" and "the copy is not encrypted" are on screen.
- **When this device's data began.** Settings › Advanced › Diagnostics shows the date Jodd started keeping data on this device ("or earlier" on an existing install). If a setting goes missing and the date has moved, the app's data was wiped, for example by an uninstall; if the date hasn't moved, tell us.

### Fixed
- **AI settings no longer vanish silently.** If Jodd couldn't read its saved AI settings, it acted as if none were set, and the next Save overwrote them. Now it keeps the unreadable file aside, and Settings › AI says what went wrong until you save again.

### Verification scope
- **In-app updates on Windows and macOS (PR #318):** Rust and frontend tests, including the order download → lock editors → save the open note → close, a refusal while a backup or restore is running, and the update file's signature and address checks. The release pipeline's signing and `latest.json` steps run for the first time with this release. **Not run on a real Windows machine:** the download, the installer in passive mode, the reopen, and the wait for unsent changes. **Not seen on a Mac either:** the notify-only banner against a published release. Both depend on this release being published first.
- **In-app updates on Android (PR #315):** Rust, Kotlin compile and frontend tests; the version and download checks were run against the real 0.45.0 release. Not yet run end to end on a device with a signed build.
- **Ask Jodd about picked notes, Save as note (PR #311):** Rust and frontend tests. Not yet clicked through in the app.
- **Privacy & Data (PRs #317, #319):** frontend tests, including one that fails if any data fact sits inside a collapsed section, on desktop and Android layouts. The page was seen in a running dev build on the Mac, where the naming and the split were reviewed. Not yet seen on Android.
- **Data-began date, unreadable AI settings (PR #316):** Rust and frontend tests. Not yet seen on a device.
- Still owed from 0.45.0 and earlier: as listed under 0.45.0.

## [0.45.0] - 2026-11-10
### Changed
- **A new look across Jodd.** Jodd now looks like one calm, warm desk: paper that gets lighter from the sidebar to the editor, and one amber lamp that marks where you are. The open folder and the open note each carry a short amber mark. Pane titles are larger, **New note** is the one highlighted button above the list, and corners, icons and buttons match everywhere. Thai in bold, such as note titles and headings, now uses Jodd's own typeface on every device instead of the system's. With **Reduce motion** turned on, spinners show a still busy sign instead of freezing mid-turn.
- **Dark theme, warmed up.** Dark mode had a cool, bluish cast and felt like a different app. It is now the same warm desk at night, with the same amber lamp and text just as easy to read. The light theme is unchanged.
- **A new sign-in screen.** Jodd's name written in Thai replaces the emoji logo, with a soft lamp that comes on as the screen opens. iCloud comes first, then Google, then Microsoft, and the words now fit every account: your notes stay in your account, and Jodd keeps a copy on this device. The screen scrolls on a short window or a phone turned sideways. After your first sign-in, one line tells you what Jodd found, such as "773 notes found in iCloud. They stay where they are."
- **The sidebar, simpler.** **Views** and **Tags** now appear once, at the top, for the account you are in; with several accounts, the label names it. Click an account's name to see all its notes. Each account shows its state on its own line: a red dot when it is signed out or can't sync (with **Sign in again** right there for Gmail and Microsoft), a ring while changes wait to sync, and a lock on read-only folders. Accounts get short names such as "kai · iCloud". Removing an account now says where its notes stay and which unsent edits would be lost, and **Delete** on a folder that still has folders inside is greyed out with the reason. A folder that can't sync, and an account whose folders can't be changed from Jodd, say why in their menu (right-click, or press and hold on a tablet), not only in a tooltip. A Local Folder is shown by the name you gave it, and on phones **Smart folders** is now called **Smart views**.
- **The editor tells you where a note stands, in one place.** Once saved, the word beside the toolbar says **Synced**, **Sync pending**, **On this device** or, for a Local Folder, **Saved to folder**. When a note can't sync, one notice under the note says why in plain words and what to do: **Try again**, **Move to Notes** for an Outlook folder Jodd can't write, or **Copy to a new note**; the server's own message is behind **Details**. The notice stays put while you type, and the line you are typing on doesn't move when a notice comes or goes. Amber in the editor now means another device or an agent changed this note; red is kept for failures.
- **A clearer format toolbar and ⋯ menu.** The toolbar is grouped into text, blocks and link, and a button looks pressed when that format applies where your cursor is. **Aa** opens Title, Heading, Subheading and Body, as on the phone. On a note you can't edit, the formatting buttons are hidden, and they no longer jump around while the note saves. The ⋯ menu is grouped (organise, find and navigate, AI, other), every row has its own icon, and **Mark reviewed** comes first when an agent's change waits for you. Find now fits the smallest window, and a match in the title is highlighted.
- **Messages say what didn't happen.** Being offline is no longer shown as a red error: "Can't reach Gmail right now. Your notes are safe on this device and will sync when you're back online." A failure reads like "Couldn't delete 3 notes.", with the technical details smaller underneath. The message bar is solid, so note text no longer shows through it, and a menu opened near the bottom of the window now sits above it. Errors that used to pop up a dialog appear there too. The views **Orphaned** and **Stale** are now called **Not linked** and **Untouched**.
- **Work from the keyboard.** In the sidebar and the note list, Tab moves past the whole column in one press, and the arrow keys move between rows; → and ← open and close folders. Shift+F10 or the menu key opens a folder's or a note's menu, menus follow the arrow keys, **Move to** opens with Enter or →, and Esc takes you back to the row. In a note, Tab still indents; press Esc and then Tab to leave the note. The formatting toolbar is one Tab stop with arrow keys, and screen readers now hear every button's name.
- **Easier to tap on Android.** On tablets, the editor toolbar, the find bar, the link box, the `[[` link list, the buttons in notices and the sidebar's rows are all at least 48 points tall. On phones, the bar above the keyboard keeps **Aa** at the left and **Hide keyboard** at the right while the buttons between them scroll.
- **Faster typing in big lists.** Typing in a note no longer redraws every row of the note list: in a test with 3,000 notes, each keystroke went from about 350 ms of work to 7 ms. On a phone, going back from a note returns you to the list exactly where you left it, with the same scroll position and tag filter.

### Added
- **Save a link without AI.** **Make a note with AI** has a **Save link** button (**Save without AI** when there is no link): it keeps what is in the Source box as a note, such as the video from **What's on my TV**, titled with the video's own title. With **Add to › Existing note…**, **Add link** adds it to a note you choose, such as a watch list. The **Find links** button no longer shows as a blank white box in dark mode on Android.

### Fixed
- **A lost sign-in no longer removes the account.** If Jodd couldn't read an account's sign-in, for example after a Mac keychain prompt was denied or left unanswered, it removed the account from this device, together with its notes and any edits not yet sent. Now the account stays, its notes stay readable and editable, and the sidebar shows it as signed out. Signing in again with the same address reconnects it and sends your edits. Jodd doesn't ask the keychain again until the next launch.
- **Editing a note that another device is changing is safe, and says so.** The editor always kept your edits, but showed a bare **Reload** button that could throw away typing not yet saved. Now a notice reads "Edited on another device. Your edits here will be kept." **See the other version** shows the other text first, and **Use other version** asks before discarding anything you typed. Either answer leaves your cursor where it was. When your edits are kept as a separate copy, Jodd says so instead of showing an error.
- **Local Folder:** typing in a note no longer erases a change another device just made to the same file, for example through Syncthing; Jodd merges them or keeps both. A folder Jodd can't write to (read-only or missing) now shows one "Not synced" notice instead of an error message and a stream of conflict copies.
- **For agents connected to Jodd:** `start_project` now puts a note whose title matches the project first, instead of ranking it below long saved transcripts that only mention the same words.

### Verification scope
- **Editor redesign (PRs #282, #284–#297):** covered by automated tests, many mounting the editor, with every new check seen failing against a deliberate break; the toolbar overflow, find bar, collision and refused-push notices, caret position and keyboard paths were also run in headless Chromium against the dev server or the `package-c` test page at widths from 350 to 1200 px. Critique score rose from 23/40 to 28–29/40 across re-runs; the last fixes (#291–#297) were not re-scored. **Not checked in the running app** on any platform: the collision notice between two real devices, refused pushes on real Outlook and locked iCloud notes (Move to Notes, Copy to a new note), the 48 px tablet toolbar on the Tab S7, the phone format bar on the S23 FE, and VoiceOver or NVDA.
- **Design system and fonts (PRs #279–#281, #283, #290, #309):** docs, design tokens and design guards, covered by automated tests. Thai at 700 was worked out from the font files, not seen on a device. The squarer chips, drawn icons and menus above the error bar have not been checked in the running app.
- **Foundation (PRs #302–#304):** automated tests, including mounted sidebar and note-list keyboard tests and a phone Back test. The list speed-up was measured with a 3,000-note probe in Node on an M-series Mac, not on an Android device. Keyboard on Mac and Windows, the phone list on the S23 FE, the error bar and macOS Reduce Motion are owed a live check.
- **Lamp, sign-in screen, error copy, warm dark (PRs #305, #307, #308, #310):** automated tests, including contrast measured in both themes. The sign-in screen, About and the error bar were rendered in a browser with Tauri calls faked (light, dark, 375 px); warm dark was compared in a three-pane mock built on the real `tokens.css`. None of these was seen in the running app: the lamp rail, multi-select checkboxes, the lamp glow under reduced motion, the first-sign-in arrival line and its count against the sidebar, offline messages, and dark theme on Mac, Windows and Android.
- **Sidebar (PR #312):** automated tests and `cargo test --workspace`; the desktop sidebar was checked only in a browser against a throwaway fake backend, in light and dark (headers and marks, signed-out notice, folder menu, Move to from the keyboard, the account panel). **Not seen on a device:** the phone and tablet layouts, including the tablet's 48 px rows, on the Tab S7 and S23 FE.
- **Lost sign-in (PR #301):** Rust and frontend tests, including a guard that nothing on the sign-in-loss path removes the account; found by reading the code, not reproduced. Owed on the Mac: remove an account's keychain item with an unsent edit pending, relaunch, check the account, notes and edit survive with no repeated prompt, then sign in again and check the edit syncs with no duplicate account. Windows and Android share the code; one device check is worth doing.
- **Local Folder (PRs #299, #300):** Rust tests; both were reproduced and the fix re-run on a Linux build. Not run on Mac, Windows or Android.
- **Save link and Add link (PRs #298, #306):** Rust and frontend tests. Not yet run on a device.
- **`start_project` ranking (PR #278):** three new Rust tests, one per cause; re-run live with a release `jodd-mcp` against the real knowledge base, where the note titled for the brief moved from sixth to first.
- Still owed from 0.44.0 and earlier: as listed under 0.44.0.

## [0.44.0] - 2026-11-06
### Added
- **Your notes, ready for Claude Code (Mac and Windows).** In Settings › AI › **Notes on disk for Claude Code**, Jodd can keep a read-only copy of the accounts you choose as Markdown files, by default in a folder called "Jodd for agents", so Claude Code can browse and search them like any folder. Folders you hide from AI are left out, passwords and API keys are replaced by a mask, and turning it off removes the copy. Settings shows the hook and permission to paste into Claude Code's settings.
- **Publish a folder as a Claude Code skill.** From a folder's menu, choose **Publish as Claude Code skill…**: Claude Code then follows that folder's notes on its own when a task matches, such as a brand guide when it makes slides or a playbook when it starts a project. The note named like the folder becomes the skill's main page, and its first line says when to use it. Attachments and an optional folder of brand files (fonts, logos, templates) go with it. When an agent or Jodd's AI changes one of its notes, Claude Code keeps the version you last saw until you choose **Mark reviewed**. Settings › AI › **Skills for Claude Code** lists each skill and what waits for review.
- **Kept up to date while Jodd is open.** The copy and the skills follow your edits, from this device or your iPhone, within a minute or two.
- **For agents connected to Jodd:** `start_project` gathers what a new project needs from your notes in one step (methods, templates, past work, the project's skills and your preferences), and `find_terms` tells an agent which words your notes actually use, in Thai and English. A project's page can name the skills it uses with a line such as `- [skill] jodd-brand — slides and video`.

### Fixed
- Editing the same note on two devices no longer leaves two copies when the edits touch different lines: Jodd merges them.
- Sharing to Jodd after the app sat in the background now reads the latest version of the note you add to first.
- Opening a folder no longer hides another account's notes that sit in a folder with the same name.
- A YouTube video whose only captions are in the wrong language (for example, English auto-captions on a Thai video) now makes a note from its title and description, and says why, instead of from the wrong captions.

### Changed
- Linked TVs moved from Settings › Links to Settings › Share to Jodd. "What's on my TV" with no TV linked opens that page.

### Verification scope
- **Claude Code bridge (PR #271):** covered by automated tests only — the mirror (hidden folders, masking, the manifest-only delete rule, holding back large deletions, attachments), skills (the trust gate, defusing `` !`command` ``, agent-writable and hidden folders), the live sync's timing and its route to Settings, `start_project` ranking and `find_terms`. **Not tried on a real machine:** a real encrypted database and keychain, Claude Code reading the copy through the hook, Claude Code using and reloading a `jodd-*` skill with its brand files, an iPhone edit reaching an open Claude Code session, `start_project` on a real knowledge base, the cost of the background sync on an account of about 800 notes, and Windows paths.
- **Fixes (PRs #270, #272–#275):** automated tests; the merge fix (#272) and the share fix (#273) were traced from a real fork on a Tab S7, not re-run on the device.
- Still owed from 0.43.0 and earlier: as listed under 0.43.0.

## [0.43.0] - 2026-11-04
### Added
- **What's on my TV.** Watching YouTube on your TV? Open the AI menu and choose **What's on my TV**: Make a note with AI opens with the video already filled in, at the point you have reached, plus a line such as "Watched on TV up to 12:34". Check it and make the note as usual; nothing goes to your AI provider until you do. Your phone does not need to be on the TV's Wi-Fi. It works with the YouTube app on TVs whose YouTube settings offer **Link with TV code**.
- **Link a TV once, in Settings › Links › TVs.** On the TV, open YouTube → Settings → Link with TV code, then type the 12-digit code into **TV code** and choose **Link**. The code changes every few minutes and Jodd does not keep it. Up to 5 TVs: give each a name, choose a **Default** that is asked first, **Refresh** to check one, **Re-pair** one with a new code if it was unlinked on the TV, or **Unpair** it. When more than one TV is playing, Jodd asks which one you meant. Each phone, tablet or computer links on its own.
- Jodd only asks the TV what it is playing. It never controls it. The link to each TV is kept in your device's secure storage, never in your notes.

### Verification scope
- **What's on my TV (PR #268):** live pass on 2026-11-04 with a Hisense Google TV (Android 9) and the 0.42.0 release dry run installed over the existing app on a Galaxy S23 FE and a Galaxy Tab S7: linking worked and the video came in with its time. Covered by automated tests: the TV protocol against recorded answers, choosing between TVs, the TV list, and stopping or closing mid-way. Not tried: mobile data, the Mac and Windows, more than one TV, a TV unlinked from its side (Re-pair), and how quickly a TV answers on a slow connection.
- Still owed from 0.42.0 and earlier: as listed under 0.42.0.

## [0.42.0] - 2026-11-01
### Changed
- **AI host: Jodd now talks to hosts with the AI host kit, shows the host's version and which CLIs its administrator turned on, and still works with hosts set up before.** The server panel reads, for example, "AI host 1.0.0 on box.local", with a tick or a cross for Claude Code and Codex CLI; a cross says why, such as "Ask its administrator to run `sudo jodd-ai-host enable codex`". Test connection now also refreshes this list. A host set up by an older Jodd keeps working, and Jodd says how to upgrade it. **Setting up a new host now needs the AI host kit** ([BBM-Co-ORG/jodd-ai-host](https://github.com/BBM-Co-ORG/jodd-ai-host#install)); without it, Setup stops before changing anything. After Setup, Jodd reminds you to run `sudo jodd-ai-host lock`.

### Fixed
- **A folder's subfolders show right under it.** With folders such as `AI` and `AI-VDO` side by side, opening `AI` listed its subfolders after `AI-VDO`, as if they belonged to it. The sidebar, the phone's Folders list and the Move to list now put each folder's subfolders straight under it.

### Verification scope
- **AI host (PR #266):** live pass on 2026-11-01 on the Mac and a Galaxy S23 FE, against a host set up by an older Jodd, a Docker host and a server running the AI host kit 1.0.0. Test connection worked on each. The older host showed the upgrade notice and kept working; the kit hosts showed their version and which CLIs are turned on. Remove took the key off the host. 0.41.1 also kept working with a kit 1.0.0 host. Not tried in the app: stopping a run part-way (an automated test on the Android emulator covers it), and Windows.
- **Subfolder order (PR #265):** covered by automated tests, including one built from the reported folder tree. Not checked in the running app.
- Still owed from 0.41.1 and earlier: as listed under 0.41.1.

## [0.41.1] - 2026-10-30
### Fixed
- **Jodd opens again on Android.** Version 0.41.0 closed itself a moment after you opened it, every time, on every Android phone and tablet. Installing 0.41.1 over it fixes this. Your notes, accounts and settings were never touched, and are all there once it opens. Mac and Windows were not affected.

### Verification scope
- **Android launch (PR #263):** found on a Galaxy S23 FE by installing the published 0.41.0 over 0.40.0. The Tauri 2.12 update in 0.41.0 now sets something up when the app starts that Jodd also set up, and doing it twice stopped the app. Jodd no longer does it, and a new automated test fails if the update ever stops doing it. Checked that the Android build compiles and that all automated tests pass. The 0.41.1 release itself is installed over 0.41.0 on the S23 FE and opened before it is published.
- Still owed from 0.41.0 and earlier: as listed under 0.41.0, including an iCloud sign-in on Android and the Mac, and Windows.

## [0.41.0] - 2026-10-29
### Added
- **Make a note with AI can follow the links on a page.** Under **Sources from links**, each page has a **Find links** button. Jodd reads that page for the links in its article, leaves out ones never worth reading (share buttons, tag and search pages, sign-in, shops, ads, files, home pages), and ticks up to 5 of the best. Change the ticks, then make the note: each ticked page is read too, and the note's Sources lists it as "followed from" the page it came from. Jodd skips a page whose site asks robots not to read it, and one that is too thin, behind a wall or a copy of another.
- **Let AI choose.** Under each list of links, **Let AI choose** asks the account's AI provider to tick the links worth reading, and says why. It sees only the links and the words around them, with the same privacy rules as every AI action.
- **Follow the best links automatically.** Settings › Links has this for each account, off by default. When it is on, Jodd finds the links on the pages you add and ticks the strongest, up to 3 a page. You still see the list before the note is made.
- **Comments are read along with the post.** For a Bluesky or Mastodon post, a Hacker News story, a Discourse topic, or a blog with a comment feed, the note also covers what people said: the author's own replies first, then the best few, up to 30. Commenters are never named in your notes. For YouTube, save a free YouTube Data API key in Settings › Links. Facebook, Instagram, TikTok, X and Reddit show comments only to signed-in users, so for those use **Add what's in the comments** to paste them in. The note's Sources says whether comments were read.
- **A private reader for pages that need JavaScript.** When Jodd cannot read a page because the page builds its text in JavaScript, Make a note with AI offers **Open in a private reader**. A hidden window opens the page without any of your sign-ins, cannot reach the rest of Jodd, and closes once it has read the page (within 15 seconds). The note's Sources says "rendered in a private reader". On Mac and Windows; on Android the button is greyed out for now.

### Fixed
- **You can edit notes made with AI again.** Typing in a note made with AI whose saved source was much longer than its summary showed "Autosave blocked: would shrink note…" and did not save until you opened another note. Your edits now save as you type.
- **The check that stops a note from being wiped now works.** It is meant to refuse a save that would delete most of a note, but it measured your edit against itself, so it never caught one, and opening another note skipped it entirely. Both now refuse such a save, and opening another note puts the note back the way it was last saved.

### Verification scope
- **Follow links and read discussions (PR #251, fixes from the live pass in #256):** macOS live pass on 2026-10-29, written up in the spec's §19. Pre-ticked links were right 84 % of the time over 18 real pages after the #256 fixes (76 % before). Bluesky, Mastodon on three servers, Hacker News, Discourse and WordPress comments were read without signing in. Let AI choose picked well on an English and a Thai page; automatic following kept to 3 links a page. Not tried: Windows, Android, YouTube comments (needs a key), the paste box on Facebook, Instagram, TikTok, X and Reddit, and two more pages to reach the 20 the spec asks for.
- **Private reader (PR #251, window fix in #257):** on the Mac it read pages in 6.0 s, 3.1 s and 2.7 s; nothing showed in the Dock; it rendered icloud.com signed out while the iCloud webview was signed in, and left the iCloud store unchanged; quitting mid-read quit in about 1 s. Each closed reader window is now freed (`reader_window_probe`: 0 windows left in 4 runs). Not tried on Windows (WebView2's per-read data folder) or Linux.
- **Tauri 2.11 → 2.12.5 (PR #259):** the tao fork is gone (tao 0.37.2 has both of its fixes) and the wry fork moves to 0.57.1. Mac smoke test on 2026-10-29 with a debug build on real data: unlock, Gmail sync, typing and saving a note pushed to an SSH account, the share link, the private reader and quitting all worked. Not tried: Android startup without the tao fork (gotcha #32's forced-delay check), an iCloud sign-in on Android or the Mac, and Windows (WebView2 0.38 → 0.39).
- **Autosave guard (PR #260):** found in the Tauri 2.12 smoke test on a link-followed note (79,670 characters stored, 12,620 visible). Covered by automated tests (12 new, including the editor's switch-note save). Not tried in the app.
- Still owed from 0.40.0 and earlier: as listed under 0.40.0.

## [0.40.0] - 2026-10-28
### Changed
- **One AI menu.** The ✦ button at the bottom of the sidebar opens **Ask Jodd**, **Make a note with AI**, **Studio** and **Organize**. On a phone, the ✦ in the Folders bar shows the same list. Studio works on the folder you are viewing and names it. The 💡 button on each account and the chat button in the sidebar footer are gone, and Organize moved out of the Views list into this menu. To make a note in a different account, right-click its name (on a phone, press and hold it) and choose **Make a note with AI in this account…**.
- **Each AI action has one name, everywhere.** Extract is now **Make a note with AI**. "Generate from this folder…" is **Generate with Studio…**, Re-extract is **Redo key points**, Link into wiki is **Find related notes**, and Suggest folder is **Suggest a folder**. Settings says **AI provider** instead of "LLM provider", and Settings › Privacy's "Hidden from agents" is **Hidden from AI**, since the same list also keeps notes from Jodd's own AI. The Extracts view is now **Made with AI**. Every consent button now names the account, for example "Allow AI for you@gmail.com".
- **Make a note with AI asks one thing at a time.** Its first line says where the note will be saved, for example "Saves to Inbox in you@gmail.com.". Then choose what to make, paste text or links, or choose **Use an existing note instead**. **Add to** (New note or Existing note…) comes last, and is hidden while links are ticked, because links always make a new note. The button says what it will do: Make note, Append, or Make note from 2 links. While it runs, **Stop** cancels.
- **"Workflows" in the sidebar is now "Agents".** It lists the folders AI agents write to, such as the agent workspace and Claude's folder. Notes you make with AI have gone to Inbox, not here, since September. The old Extracts folder and other leftovers now list with your other folders, where you can rename or delete them. An agent folder's menu now says why it can't be renamed or moved: agents write there.
- **The editor's ⋯ menu has the same AI actions as the right-click menu:** Ask Jodd about this note, Find related notes, Suggest a folder and, for a note made with AI, Redo key points. On a phone too.
- **A greyed-out AI action says why on screen,** for example "This folder is hidden from AI. Unhide it in Settings → Privacy.", instead of only in a tooltip that touch screens never show.
- **The keyboard shortcuts list includes Make a note with AI** (Cmd+Shift+L on a Mac, Ctrl+Shift+L elsewhere).

### Fixed
- **Studio is no longer offered on a folder hidden from AI.** It opened and then refused to run; it is now greyed out with the reason.
- **Make a note with AI is no longer offered on an account that cannot add notes.**
- **A folder can no longer be moved into an agent folder.** Agents can write to everything inside their folders, so the move would have opened your folder to them without saying so. A single note can still be moved into one, and the Move to list marks those folders "Agents".
- **Choosing an existing note as the source no longer fills the box with the note's code.** The note is picked by search, and the text box goes away until you switch back to pasting.
- **Greyed-out items look greyed out** in the folder menu and in every menu on a phone. Before, they looked like they could be tapped.
- **Signing in with Google or Microsoft can take up to 5 minutes, not 2.** Choosing an account and passing two-step verification on a phone can take longer than 2 minutes. Jodd then said "Sign-in did not complete" even though the sign-in went on to work, and the message stayed on screen after you were signed in. A sign-in that finishes late now clears it.

### Verification scope
- **AI actions and agent folders (PR #252):** covered by automated tests (2,433 frontend tests, about 60 of them new, including a test that compares the AI actions in the right-click menu and the editor's ⋯ for the same note) and CI on the merged branch. Checked in a browser with the app's backend stubbed out: the desktop AI menu, Studio greyed out on a hidden folder, the folder and account menus, the Agents group, the phone AI sheet and the three states of the Make a note with AI window. Not yet tried in the app. Owed on the Mac: every AI menu item by keyboard alone; Make a note with AI from a second account's menu files in that account's Inbox; Find related notes from the editor's ⋯ opens its review; a folder's Move to lists no agent folders. Owed on the Galaxy S23 FE: the ✦ sheet and each item, with Back at each step; the editor's ⋯ › Find related notes. Owed on the Tab S7 in portrait: the ✦ menu from the folder drawer closes the drawer before the window opens.
- **Sign-in wait (PR #254):** found on the Galaxy S23 FE, where a Google sign-in took 2 min 27 s and left the message behind. Covered by automated tests (5 new, including that exact timing). Not yet tried on a phone: a sign-in that takes longer than 2 minutes, with no message left afterwards.
- Still owed from 0.39.1 and earlier: as listed under 0.39.1.

## [0.39.1] - 2026-10-28
### Fixed
- **SSH connections are harder for a misbehaving server to disrupt.** Jodd's built-in SSH client, used for SSH accounts on Android and for running AI on your own server, is updated. A server can no longer make Jodd use more and more memory, or stall a connection by announcing that it accepts no data. Before signing in, an idle connection no longer keeps a processor core busy. Nothing changes in how you set up or use an SSH account.

### Verification scope
- **russh 0.63.3 → 0.65.0 and undici 7.30.0 → 7.30.1 (PR #248):** clears the five Dependabot alerts on Jodd-public. Those five advisories are in russh's SSH server and ssh-agent code, which Jodd does not ship, and in a test-only dependency (undici, via jsdom). The fixes listed above come with the same russh update. Covered by automated tests (199 SSH tests, including host-key pinning); no code in the shipped client changed. Not tried in the app: an SSH account round trip on an Android phone, and running AI on your own server (which uses this client on the Mac too).
- Still owed from 0.39.0 and earlier: as listed under 0.39.0.

## [0.39.0] - 2026-10-27
### Added
- **Studio can draft a slide deck, a course module, a podcast script or a video script.** "Generate from this folder…" now offers eight outputs in two groups: **Understand the notes** (Briefing, FAQ, Timeline, Study guide) and **Draft a deliverable** (the four new ones). A slide deck has a title slide and 6–12 slides, each with a headline, a few bullets and 🗣 speaker notes. A course module has learning objectives, lessons in order, exercises and a quiz with the answers at the end. A podcast script is a conversation between two hosts. A video script is a list of scenes, each with a 🎬 on-screen line and a 🎙 narration line. Each one is saved as a note with links back to the notes it used, like the other outputs. Use the Focus box to set the audience, length or tone. Turning a draft into slides, audio or video is not built yet.
- **Studio suggests related notes from your other folders.** The "Generate from this folder…" dialog now has a **From other folders** section with up to 20 notes from the same account, each with the reason it was suggested: it links to or from the folder's notes, it shares a tag, or it mentions a word from your Focus or the folder's titles. None are ticked. Tick the ones you want and they are used and cited like the folder's own notes. Jodd finds these on your device without AI, and only the notes you tick are sent to your AI provider. Hidden folders are never suggested. The new note's first line says how many notes came from other folders.

### Fixed
- **Link suggestions work for Thai notes.** Before a link suggestion asks AI, Jodd picks a few keywords from the new note. Thai has no spaces between words, so a Thai-only note produced no keywords and got no suggestions at all. Jodd now splits Thai into words first. English notes are unchanged. This adds about 4 MB to the app.
- **Jodd no longer opens with an empty notes list when it cannot unlock your notes.** On macOS, if the keychain prompt at startup went unanswered or was denied, Jodd used to start with a blank, temporary copy of its data and show your accounts with 0 notes, and removing an account there removed it for real. Jodd now shows "Couldn't unlock your notes" with a **Try again** button, and changes nothing until it can open your notes.

### Verification scope
- **Studio deliverables (PR #246) and related notes (PR #242):** covered by automated tests; not yet tried in the app on any device. Owed: one of each new output on a Thai folder and an English folder, the related-notes checklist in PR #242, and the dialog on an Android phone. `privacy.html` should say that ticked notes from other folders are sent to the AI provider.
- **Thai link keywords (PR #241):** automated tests, including a Thai note finding a related Thai note through search. Not tried in the app, and not yet built for Android outside CI.
- **Locked notes cache (PR #245):** checked on the Mac on 2026-10-26 with a separate test build whose keychain read fails: the lock screen showed, **Try again** relaunched twice, and the real `accounts.json` was untouched.
- **Release pipeline (PR #244):** this is the first release built on Jodd-public's runners and signed in the private repository.
- Still owed from 0.38.0 and earlier: as listed under 0.38.0.

## [0.38.0] - 2026-10-25
### Added
- **Change your AI server without starting over.** In Settings › AI, when Jodd runs AI on your own server, the new **Change server** button opens the setup form filled in with the current address, port and username. Change what is different and set it up as before. Your current server keeps working until the new one is ready, and your choice of Claude Code or Codex is kept. Jodd then removes its old key from the old server and switches over straight away, without pressing Save. Use it when your server's address changes, for example when your router gives the computer a new one.
- **AI receipts show when each run started.** Settings › Privacy › Execution receipts now opens each run with the date and time it started, so you can match a failed run to what you were doing. The newest run is at the top. Export redacted metadata includes the same time.

### Changed
- **"Use app default" says what an account inherits.** On an account's page in Settings › Accounts, the option now names the provider it uses, for example "Use app default · Codex CLI on your server". If that means no AI at all, because Settings › AI has no provider or does not share it with accounts, or because the account's "Allow this account's data…" box is off, the page says so and how to change it. In Settings › AI, the box that shares the provider now reads "Also use for accounts set to “Use app default”".
- **"Update" is now "Reinstall helper".** The button on your AI server reinstalls the small helper Jodd keeps there. It never changed the server's address; use Change server for that.

### Fixed
- **A link import says when your AI server could not be reached.** If the server was off or at a different address, the note said its sections "could not be cleaned without losing content", which pointed at the video rather than the server. It now says the AI call failed and why, for example "Couldn't reach AI host …". The transcript is still saved as-is.
- **Asking AI about a note that fails no longer copies the note.** When you picked an existing note as the source and the AI could not answer, Jodd made a new "Source (extraction failed)" note holding a copy of it. Your note was never at risk, so Jodd now leaves it alone and makes no copy. A transcript note is also sent once instead of twice, so it costs about half as much.

### Verification scope
- **Change server, Reinstall helper and receipt times (PR #239):** tried in the app on the Mac on 2026-10-25 against the local AI host container: Reinstall helper; Change server to the container's LAN address and back to 127.0.0.1 (form filled in, fingerprint matched, the old key removed from the server each time, saved without pressing Save, Codex kept, Test passed both times); receipt start times on screen and in the export. Not tried in the app: the link-import message with the server unreachable, and a failed AI run on a picked note (covered by automated tests only). Devices on 0.37.0 still show "Update" while the server guides now say "Reinstall helper".
- **"Use app default" (PR #237, #238):** #237 checked on the Mac on 2026-10-25; the three follow-ups in #238 are covered by automated tests, and their two-minute re-check in the app is owed.
- Still owed from 0.37.0: restoring a backup into Gmail, Microsoft or iCloud; the Studio re-checks; the Ask Jodd phone sheet; the links checklist in PR #229; `privacy.html` for Studio and backups. Older items as listed under 0.37.0.

## [0.37.0] - 2026-10-24
### Added
- **Back up an account, and restore notes into any account.** Settings › Backup (or an account's own page) saves an account to a folder you choose. Each backup is one zip of readable Markdown files, one per note, with attachments beside them. **Browse backups…** lets you tick notes or folders and restore them into any account, including a different kind: a Gmail backup can go into Outlook, iCloud or a Local Folder. Before anything changes, Jodd lists what the target account cannot hold, such as folders on Outlook or attachments outside Gmail. Restoring the same notes twice adds nothing the second time. If you choose Replace, Jodd first saves a backup of the notes it is about to replace. Backups are not encrypted, so keep them somewhere private. iCloud notes that Jodd cannot fully read are backed up as Jodd shows them and marked partial.
- **Start without signing in.** The first screen now offers "Start with a Local Folder" and "Start with an SSH server", so a new device can restore a backup without a Google, Microsoft or iCloud account.
- **Studio: turn a folder into a Briefing, FAQ, Timeline or Study guide.** In a folder's menu, choose "Generate from this folder…", tick the notes to use, and Jodd writes a new note with links back to each source. Jodd checks every citation against your notes and removes any it cannot match. It shows the cost before it starts, and you can cancel at any time. Headings are written in the same language as the rest of the note. Studio uses your AI provider, with the same masking and hidden-folder rules as Ask Jodd.
- **Ask Jodd about one note.** Right-click a note, or use ⋯ in the editor, and choose "Ask Jodd about this note". You can include the notes it links to and notes with the same tag, up to three steps away. Jodd shows how many notes that adds before anything is sent. Folders and accounts have the same menu item. On a phone, press and hold the account name. Answers no longer cite the note you are asking about, so the notes they draw on stand out.

### Changed
- **Every link in a note works the same way.** Links, web addresses typed as plain text, `[[wikilinks]]` and the links Action Items adds to point back at a passage all look like links now. Click one to see where it goes, with Open and Copy, plus Edit link and Remove link in notes you can edit. Clicking a link does not move your cursor out of the note. ⌘+click (Ctrl+click on Windows and Android) or ⌘/Ctrl+Enter opens it straight away. On Android, tap the link and then tap Open. Your notes are not changed.

### Fixed
- **Copy buttons copy.** Several Copy buttons, including Copy wiki link and the Share to Jodd snippets, did nothing on some devices. They now copy, and if copying fails they say so instead of showing "Copied".
- **Links between Outlook notes open.** A `[[link]]` or citation to a note in an Outlook account did not open, and the linked note was listed as Orphaned. Links made from now on open the right note. Links made before this release still do not open; ask again or re-make the link.
- **Web addresses with brackets are kept whole.** An address such as `…/wiki/Foo_(bar)` was cut short in Sources and the graph. The first start after updating takes a moment longer while Jodd re-reads every note's links.

### Verification scope
- **Backup and restore (PR #234):** tried in the app on macOS with real Gmail, SSH and Local Folder accounts: a 438-note Gmail backup, an SSH backup restored into a new Local Folder account, and re-runs that added nothing. Tried on an Infinix ZERO 20 (debug build): start with a Local Folder, back up, restore the Mac's backup, re-run. Seven defects that pass found are fixed in the PR. Not tried: restoring into Gmail, Microsoft or iCloud (the loss list for those is unit-tested only), a backup on Windows, timing an iCloud scan with the partial check, an SSH account started from the first screen.
- **Studio (PR #231, #233):** a Briefing was made on the Mac from Thai notes on 2026-10-24; that pass found the English headings fixed in #233. Still owed: the Thai-headings re-check, the Timeline, too-large-folder and cancel checks, citations on a Microsoft account, and one run on Android.
- **Ask Jodd about one note (PR #232, #235):** checked on the Mac on 2026-10-24. Still owed: the phone sheet (long-press the account name, and ⋯ › Ask Jodd).
- **Links (PR #229):** covered by automated tests, including a shared link-rule fixture run by both Rust and vitest. Not yet tried in the app; the 13-item checklist in PR #229 is owed on the Mac and an Android phone. jodd-mcp must be rebuilt and reinstalled, or MCP-created notes record links under the old rules.
- **Copy buttons (PR #230):** automated tests only.
- `privacy.html` does not yet name Studio or backups. Still owed from 0.36.4: sign-in and a Gmail sync on one device; from 0.36.3: the Mac-restart count check; from 0.36.0: the Outlook typing check and the Tab S7 re-check in PR #216.

## [0.36.4] - 2026-10-22
### Fixed
- **Jodd's secure connections use an updated security library.** Every connection Jodd makes to Gmail, Outlook and iCloud is encrypted by a library called rustls. This release moves to the version that fixes a reported weakness in how it handles the start of an encrypted connection. Nothing changes in how Jodd looks or works.
- **Updated developer tools.** The tools used to build and test Jodd were updated to fix reported issues. They are not part of the app you install.

### Verification scope
- rustls 0.23.42 → 0.23.46 and rustls-webpki 0.103.13 → 0.103.16 (a lockfile-only, semver-compatible bump), plus the dev-only vite 6.4.5, vitest 4.1.12 and source-map-js 1.2.2 (PR #227). Covered by the full Rust and frontend test suites and the Android at-rest encryption proof on the PR. Not yet tried in the app; still owed: confirm sign-in and a Gmail sync still work on one device. Three russh alerts on Jodd-public are deliberately not addressed: they concern russh's SSH server, which Jodd compiles only for tests. Still owed from 0.36.3: the Mac-restart count check; from 0.36.0: the Outlook typing check and the Tab S7 re-check in PR #216.

## [0.36.3] - 2026-10-22
### Fixed
- **A note no longer disappears from the list after a brief network drop.** If the connection dropped while a refresh was reading one of your Gmail folders, that folder's notes vanished from the list until the next refresh, even though Jodd still had them. They now stay in the list, and Jodd tries the folder again before giving up.
- **A Gmail account's note count is right as soon as Jodd opens.** Right after Jodd started, the count could include old duplicate copies that Gmail still holds, so it began a few notes too high and then dropped as folders loaded. Jodd now leaves out duplicates it has already seen. On a device signing in for the first time, the count may still start a little high until the first sync finishes.

### Verification scope
- Covered by automated tests (Rust and frontend). Not yet tried in the app. Still owed: after one complete refresh, restart Jodd on the Mac and expect the account count to start at the right number, with `left out N known duplicate message(s)` in the log; and a refresh during a network drop keeps the count unchanged. Also still owed from 0.36.0: on Outlook, type in one note for about a minute and expect no conflict copy; and the Tab S7 re-check steps in PR #216.

## [0.36.2] - 2026-10-22
### Fixed
- **A Gmail account's first sync finishes in one go.** When you signed in on a new device, Gmail sometimes asked Jodd to slow down partway through, and Jodd skipped those notes instead of waiting. Some folders showed too few notes until you refreshed two or three more times. Jodd now waits and asks again, so the first sync brings in every note.
- **A slow-down from Gmail no longer hides notes on a device that already has them.** When Gmail held some notes back during a refresh, Jodd could treat them as deleted and remove them from this device until a later refresh brought them back. Jodd now leaves its copy alone until a refresh has read every note. A note you delete on another device may take one extra refresh to disappear here.

### Verification scope
- Covered by automated tests (Rust and frontend). Not yet tried in the app. Still owed: remove the Gmail account on an Android phone, sign in again, and expect the full note count after one refresh, with `returning N notes (skipped 0)` in the log and no `JSON parse FAILED` line. Also still owed from 0.36.0 and 0.36.1: on Outlook, type in one note for about a minute and expect no conflict copy; and the Tab S7 re-check steps in PR #216.

## [0.36.1] - 2026-10-22
### Changed
- **Phones show how many notes an account has.** On the Folders screen, the account name at the top (for example "alex · Gmail") now shows its note count, the same number as the "All" row on desktop and tablets.

### Fixed
- **A busy Gmail account no longer shows a false "auth" error.** When a phone downloaded a large Gmail account for the first time, Gmail asked Jodd to slow down, and Jodd showed a red "auth" bar as if signing in had failed. It now says the account is rate limited, and your sign-in is not affected.
- **Signing in on a new device no longer makes "(conflict copy …)" notes from old copies.** On the first sync after signing in, Jodd turned old leftover copies that Gmail still held into conflict copies, even though every other device had already passed over them. It now leaves them alone. Copies already made stay in your notes; delete any you don't need.

### Verification scope
- Tried in the app on 2026-10-22 with Jodd on a Mac and on an Infinix ZERO 20, checked in Apple Notes: the three Gmail checks owed from 0.36.0 passed. A link shared from the phone into a note open on the Mac was merged with no banner or copy; a line edited on the phone while the Mac added a line kept both as one copy; and an edit on the Mac right after opening it, on a note the phone had changed while the Mac was closed, made exactly one copy. That pass is where the two fixes above were found.
- The two fixes and the account count are covered by automated tests only. Still owed in the app: a fresh sign-in on Android shows no red "auth" bar while Gmail throttles it and makes no new conflict copies, and the account count on a phone. Also still owed from 0.36.0: on Outlook, type in one note for about a minute and expect no conflict copy; and the Tab S7 re-check steps in PR #216.

## [0.36.0] - 2026-10-21
### Changed
- **Text another device adds at the end of a note is merged in.** When your phone added to the end of a note, for example a link shared with Share to Jodd, while another device also had changes waiting for the same note, Jodd used to keep both versions and make a "(conflict …)" copy. It now adds the new text to the end of your version. If the note is open, the text appears at the end of the editor without a banner, and your cursor and undo stay where they were. Any other change made on both devices, such as a line edited on each or a rename, still keeps both versions as before.
- **Long note titles wrap on tablets and desktop too,** as they already did on phones. Enter in the title moves to the note's text, and a pasted line break becomes a space.
- **Jodd opens the first note when it starts** on desktop and tablets, instead of showing "Select a note".
- **"Notes" appears once on a tablet.** The top bar keeps the name; the list header keeps only ⟳ and ＋.
- **On a wide tablet, ☰ is the only button that shows and hides the folder column,** and the column's header now lines up with the top bar.

### Fixed
- **An edit from an out-of-date copy can no longer erase another device's change.** On Gmail, Outlook and Local Folder accounts, a device that had not yet seen another device's latest edit could save over it, and that edit was lost without any sign. Jodd now checks that the note has not changed elsewhere before saving. If it has, Jodd keeps both versions instead of saving over the other one.
- **Text that only one copy of a Gmail note has is no longer dropped.** When Gmail ended up with two copies of one note, Jodd showed the newer one and ignored the other, even when the other held lines the newer one lacked. That copy is now kept as a "(conflict copy …)" note.
- **The list header names the tag you picked.** On a tablet, after picking a tag, the header still showed the folder you were in before.
- **The note banner is in plain words.** When the open note is not in the folder or tag you are viewing, the banner now reads, for example, "This note is in Inbox. You're viewing #ai-agents.", with Close note. It no longer appears for every note in the All view, or for a note that carries the tag you are viewing.
- **What's New shows `code` as code,** and leaves out the testing notes meant for the people building Jodd.

### Verification scope
- These changes are covered by automated tests (Rust and frontend). None of them has been tried in the app yet. Still owed: on Gmail, edit a note on the phone while the Mac app is closed, then edit it on the Mac within seconds of opening it, and expect one conflict copy and no lost text; Share to Jodd a link from the phone into a note open on the Mac, and expect it at the end of the editor with no banner or copy; on Outlook, type in one note for about a minute and expect no conflict copy; and the Tab S7 re-check steps in PR #216. jsdom cannot measure layout, so the title wrap and the tablet header alignment are checked only through their code.

## [0.35.2] - 2026-10-21
### Fixed
- **What's New no longer leaves a phone stuck after an update.** On the first launch after an update, Back could not close What's New and sent Jodd to the background instead. Once it was closed, the list's ‹ Folders button did nothing and Back left Jodd, so the only way out was to force-stop the app. Back now closes What's New, and the list and Folders work as usual afterwards.
- **Back works after the phone turns while Jodd is in the background.** If the layout changed while Jodd was away (Samsung's home screen only shows upright), the first Back after reopening left Jodd instead of going back to the list.
- **The formatting bar goes away with the keyboard.** Hiding the keyboard with Back while still in a note left the bar at the bottom of the screen, under Android's navigation buttons.
- **What's New shows bold text as bold.** The release notes showed `**` marks around their first sentence instead.
- **Long note titles wrap on a phone.** A long title was cut off at the edge of the screen with no sign that more followed.
- **The note's date is shorter and is no longer cut off.** The line above the title now reads "Today 00:58", "Yesterday 14:20", the weekday within the week, or "21 Oct 2569 · 00:58", without "BE" or a comma. A status badge such as "jodd-ingest" no longer squeezes the date to "00:5". The full date and time are still in the line's tooltip. September is "Sep" like every other month.
- **The folder path above a note starts below Notes.** It read "…tes › Inbox" in landscape; it now reads "Inbox".
- **Refresh moved into the phone list's header.** The ⟳ button had a row of its own under the search field; it now sits next to 🔍, and the list starts one row higher.
- **Tag suggestions list the closest matches first.** Typing "l" now offers tags that start with "l" before tags that only contain it.
- **The note you came back from is fully visible in the list.** After Back from a note on a phone, its row could sit half under the search field.

### Verification scope
- These fixes are covered by automated tests. jsdom cannot measure layout or run Android's Back, so the What's New, Back, formatting-bar, title-wrap and date-width fixes still need a check on a phone. The What's New fix can only be checked on the first launch after installing this update.

## [0.35.1] - 2026-10-21
### Fixed
- **Turning a phone sideways no longer breaks Back.** In landscape a phone uses the tablet layout. With a note open, Back then did nothing twice before leaving Jodd, and after turning back to portrait the note had no Back button and Back left Jodd at once. Now Back in landscape closes an open sheet or drawer, otherwise leaves Jodd, and in portrait it goes back through the list and Folders as before.
- **The note header keeps "Saved" and ⋯ after the phone rotates.** Both disappeared after turning the phone to landscape and back, until you reopened the note. The list's New note button could stop working the same way.
- **Nothing sits under Android's navigation bar any more.** The Sources and Links line at the bottom of a note was under the bar and could not be tapped. In landscape, the ⋯ and tags buttons were cut off at the side.
- **Tag suggestions are no longer hidden by the keyboard.** In the phone's tags sheet they now open above the "Add a tag" field.
- **Typing a new note's title replaces "New Note".** Tapping the title of a new note selects "New Note", so what you type replaces it instead of being added after it.
- **Tag changes in the phone's tags sheet are kept when the phone rotates.** Rotating closes the sheet; the tags you had added or removed there are now applied to the note instead of being lost.
- **An edit made just before leaving a note can no longer land in another note.** If you typed and then, within about a second and a half, pressed Back from a note on a phone (or rotated it) and opened another note, Jodd could save the first note's text into the second. It now saves your last typing to the note you typed it in, the moment you leave it.
- **A video link that stalls is tried again.** If Instagram, TikTok, Facebook or X was slow to send a clip for speech-to-text, Jodd gave up after one try. It now tries once more, and if that also times out it says so.
- **Transcript mode no longer makes a note with no transcript in it.** When a clip had no transcript, Transcript mode saved a note holding only the clip's details (platform, author, caption). It now makes no note and says there was no transcript; Key points still summarises the caption.

### Verification scope
- These fixes are covered by automated tests. The rotation, navigation-bar and keyboard fixes still need a check on a phone, which follows this release. The video-link fixes have not been tried in the app yet.

## [0.35.0] - 2026-10-20
### Added
- **Turn TikTok, Instagram, Facebook and X links into notes.** Paste or share a link to a clip or post, and Extract and the other AI actions read its caption and author, plus TikTok's own transcript where it has one. Before, these links were read as ordinary web pages and came out nearly empty. Jodd fetches the post without your account on that platform.
  - **Speech-to-text, if you set it up.** When a clip has no transcript Jodd can use, Jodd can send the clip's audio track (never the video) to a speech-to-text service you choose under **Settings → Speech to text**: OpenAI, Groq or your own server. Jodd shows you the service's address and asks you to confirm it before any audio is sent, and asks again if the address changes. The Extract window says where audio will go before each run, and the note's Sources line records which service transcribed it. Without speech-to-text, the note is made from the caption, and Jodd says so. Clips longer than 30 minutes are not transcribed.
  - **Transcribe the audio myself** in Extract ignores the platform's own transcript for one run, for when TikTok's transcript mishears names.
  - **Share to Jodd titles a shared clip** `caption — author` instead of "instagram.com", while you are still deciding. It never replaces a title you typed. Tracking parts of share links (`igsh`, `is_from_webapp` and similar) are removed from the link the note keeps.
- **Ask Jodd keeps your conversations.** Every answered question is saved on this device, encrypted like your notes. A history list lets you look back, continue a conversation where you left off, rename, archive or delete it. On a phone, **History** shows the list full-screen. Before an old conversation continues, Jodd checks again that its notes are still allowed for AI and not in a hidden folder, and asks you to confirm if the AI provider changed since. To stop saving, turn off **Keep Ask Jodd history** in Settings; Jodd then offers to delete what it has.
- **Search the folder list when sharing to a new note.** The Folder dropdown in Share to Jodd is now a search box. Type part of a folder's name, in any order, Thai included, and press Enter to take the first match. The sheet always says where the note will be saved.
- **Guides for setting up an AI host.** The AI host panel links to a page explaining how to prepare a server for **Runs on → A server**: a Docker image, and installers for Linux and macOS, in English and Thai.

### Changed
- **Phones and tablets have new navigation, dialogs and a single Settings.**
  - App Settings and Account Settings are now one **Settings** with sections: General, Accounts, AI, Privacy, Speech to text, Share to Jodd and Advanced. Each page has one Save, and Jodd asks before you leave a page with unsaved changes.
  - On a phone, dialogs open full-screen, as a bottom sheet or as an alert, and long-press menus open as bottom sheets. Android's Back button closes the dialog that is open instead of leaving Jodd.
  - Phone screens have titles, and Back says where it goes. The phone's Folders screen is simpler, with bars at the bottom for New folder, AI ✦ and New note.
  - A tablet in landscape keeps the folder list open. In portrait, the drawer closes when you pick a folder.
  - On desktop and tablet, picking a folder, tag or Smart Folder opens its first note, and deleting a note opens the next one.
  - Hidden folders can now be set on Android too, under **Settings → Privacy**.
- **The editor header is one line on every platform:** the folder, the date and the sync state, with a ⋯ menu for note actions and a popover for tags. Sources, links and backlinks fold into one line you can open. The formatting toolbar no longer wraps; what does not fit goes under **More formatting**. On a phone, a formatting bar sits above the keyboard, and typing `#` suggests your existing tags, except on iCloud accounts.
- **Dates follow your language settings,** with a **Date display** option under Settings → General. Thai keeps the Buddhist-era year.
- **Note-list rows are two lines again,** as in Apple Notes: the title, then date and preview. Tags are still in the sidebar and the tags popover.
- **The account chip's dot shows the real sync state.** It was always green. It now shows signed out, a blocked account, changes waiting to sync or refused by the server, or synced. If Jodd cannot tell, the dot is grey, never green.
- **Adding a Gmail or Outlook account switches to it.**
- **The Android app is now for 64-bit ARM devices only (arm64-v8a).** That covers nearly every phone and tablet from the last several years. Phones that run only 32-bit Android cannot install this version. The file still downloads as `…android-universal.apk`.

### Fixed
- **YouTube links to auto-dubbed videos use the original language.** For a video YouTube has dubbed into many languages, Jodd could build the note from a dub's transcript, for example Bangla for an English video. It now uses the captions of the original audio.
- **A note shared on Android no longer appears twice in Gmail.** If Android paused Jodd just after Gmail saved a new note but before Jodd heard back, the next sync saved it again. Jodd now records the attempt first and reuses the copy that already arrived. Existing duplicates can still be cleaned up with **Review duplicates**.
- **A note created in Jodd keeps its creation date.** Every edit gave a note made in Jodd a new creation time, so it jumped to the top of Apple Notes' list each time. Notes that already moved keep the date of their next save.
- **Ask Jodd says plainly when an account has not allowed AI,** with one clear button to allow it. Before, it showed a technical error and a small link above a question box that looked usable.
- **Ask Jodd shows formatted answers.** Bold text, lists and code in an answer showed as raw `**` and `1.` marks. Citation chips work inside them.
- **A follow-up question in Ask Jodd scrolls into view.** After a long answer, a new question was added below the visible area, and it looked as if nothing had happened.
- **Account settings show Gmail's label fields only on Gmail accounts.** iCloud, Outlook and SSH accounts were offered two labels they never use.
- **The note-list search box shows a focus ring** when you use the keyboard.

### Verification scope
- Speech-to-text and the four new platforms were checked against real links with a probe on 2026-10-18 (captions, TikTok transcripts, and audio extracted from real downloads), and by automated tests. The full flow in the app, with a real speech-to-text service, has not been tried yet on macOS or Android. The OpenAI and Groq presets are marked untested in Settings until it has.
- Ask Jodd history passed live checks on macOS and on a Galaxy S23 FE on 2026-10-15.
- The new phone and tablet navigation, dialogs, Settings and editor header are covered by automated tests and a simulated-phone browser, not yet by a device: the keyboard, Back with dialogs open, and rotation still need a check on a phone and a tablet.
- The Android duplicate fix, the creation-date fix, the folder search, the YouTube dub fix, the account dot and the other Ask Jodd fixes are covered by automated tests. The Ask Jodd Markdown and scroll fixes were also checked on macOS. None of the others has had a live check yet.
- The arm64-only Android build was checked by building it and inspecting the APK, not yet by installing it on a device.

## [0.34.0] - 2026-10-14
### Added
- **Use your Claude or ChatGPT subscription from Jodd, on Android too, by running the AI on your own server.** Under AI settings → **Agent CLI** → **Runs on**, choose **A server**, enter the server, your username and password, and confirm its fingerprint. Jodd uses the password once and does not keep it. It installs its own key, and that key can only run Claude Code or Codex on that server, not open a shell. Extract, Ask Jodd and the other AI actions then run there and use the subscription you signed in with, not paid API credits. On desktop, **This computer** still works as before. On Android, a server is the only way to use these two tools.
  - Sign in to the tools on the server yourself first, over normal SSH: run `claude`, and `codex login --device-auth` (choose **Sign in with ChatGPT**). Jodd never sees those logins.
  - Codex can read any file the server account can, and its answers come back to Jodd. Use a separate account on the server for this.
  - **Stop** ends the run on the server within seconds, so a stopped question does not keep using your quota.
  - **Update** reinstalls Jodd's part on the server, for example after you install one of the tools later. **Remove** takes effect at once: Jodd deletes its key on the server and stops using it.

### Fixed
- **Cancel in Ask Jodd stops one question, not the whole conversation.** Cancelling a follow-up used to wipe the earlier answers and their sources. They now stay, and you can ask again straight away. Closing the window while a question runs now cancels the question first. A second click closes it.
- **Links in a note look like links, and Cmd+click (Ctrl+click on Windows) opens them.** Links, such as the ones Share to Jodd saves, showed in the default blue and did nothing when clicked. They now use the accent colour, and a plain click still places the cursor so you can edit the text.
- **Removing an SSH account no longer removes other people's keys from the server.** On a server where another key's line in `~/.ssh/authorized_keys` contained a non-UTF-8 character (for example an accented name in an older encoding), removing Jodd's key could also drop that line, and other keys after it, without any error. Only Jodd's own line is removed now.

### Verification scope
- Running the AI on a server was tried live on 2026-10-14, from desktop Ask Jodd against a Docker container acting as the server, with the real Claude Code and Codex installed. Server security (the key can run nothing else, no terminal) and Stop were checked against real OpenSSH in Docker with stand-in tools: Stop ended the run in under 0.1 s, and in about 5 s for a tool that ignores the first stop signal. Not tried yet on Android or on a real VPS.
- The Ask Jodd cancel fix was found during that live run. It is covered by automated tests.
- The link and SSH-key fixes are covered by automated tests. The SSH-key fix was also reproduced and checked on Ubuntu's `grep`, where the problem occurs. macOS `grep` does not have it.

## [0.33.2] - 2026-10-12
### Fixed
- **On iCloud, a tag you delete in Apple Notes is gone from Jodd too.** Apple's **Delete Tag** and **Convert to Text** leave the word `#tag` in the note as plain text, and Jodd kept counting it as a tag. On iCloud accounts Jodd now counts only Apple's real tags, so its tags match Apple's Tag Browser. Typing `#word` is not a tag on iCloud, in Apple Notes or in Jodd. On iCloud notes the tag chips are display-only for now, because Jodd can't create Apple tags yet. Gmail, Outlook, Local Folder and SSH accounts are unchanged.
- **On iCloud, tags suggested by AI are saved as a Keywords line.** Extract, the other AI actions and URL import used to add a `#tag #tag` line that looked like tags but wasn't one to Apple. On iCloud they now add a line like `Keywords: sync, offline-first`, and Extract says so. Other accounts still get `#tag` lines, which are tags there. Lines added before this version are left as they are.
- **Deleting a tag keeps the word.** Removing a tag (from the sidebar or the chip's ×) now leaves the word in the note without its `#`, as Apple's own Delete Tag does.
- **On iCloud, an Extract appended to an existing note keeps its headings and bullets.** With **Append to existing note**, the headings, bullet lists and numbered lists reached Apple Notes as plain lines, and Jodd showed them plain after the next sync.
- **On iCloud, editing a note you just created no longer makes a "(conflict from Mac …)" copy.** Apple updates a new note's version marker by itself a minute or so after it's created. If you edited the note in that window, Jodd took it for a change made elsewhere and kept both. Jodd now checks whether the content actually changed.
- **On iCloud, an edit made on another device is no longer overwritten by a Jodd save that hadn't seen it.** If Jodd had fetched the other device's change but not yet applied it, your next save in Jodd could replace it without keeping both. Jodd now applies what it fetched before saving, and keeps both when they differ.
- **Agents reading a note no longer see neighbouring words glued together.** Text such as two tags side by side (`#a #b`) reached connected agents as `#a#b`. Update `jodd-mcp` from this release to get the fix.
- **A clearer message if a copy of Jodd was built without its sign-in ids.** It now says to update Jodd or report it, instead of telling you to edit a settings file. Release builds now refuse to build without the ids, so this should not reach a downloaded copy again.

### Note
- If you also use Jodd v0.33.1 or older on another computer, it still counts `#word` text as a tag on iCloud and will add those tags back on its next sync. Update every copy.

### Verification scope
- The iCloud tag, Keywords line and appended-Extract fixes were tried live on an iCloud account, and the Extract append was checked in Apple Notes again 23 minutes after the write, past Apple's delayed merge.
- The conflict-copy fix and the other-device fix are covered by automated tests that replay the sequence seen live on 2026-10-12. They have not been tried live yet.
- The agent text fix and the sign-in message are covered by automated tests only.

## [0.33.1] - 2026-10-11
### Fixed
- **Adding an Outlook / Microsoft account works in the downloaded app.** Every release since Microsoft sign-in was added was built without Jodd's Microsoft app id, so **Add account → Microsoft** stopped at "MS_CLIENT_ID is not set, so this build cannot start a sign-in". Builds you made yourself from source were not affected. Work and school accounts may still need an administrator to approve Jodd for the organisation, as before.
- **"Copy command for Raycast / Shortcuts" says its sample text is a placeholder.** The copied `jodd://capture` link used to carry "Hello from Raycast". It now says "Replace this text with yours (URL-encoded)" (PowerToys on Windows too), so running it unchanged shows what to do.

### Verification scope
- The Microsoft fix is a build-configuration change only: the missing app id was added to the release build settings on 2026-10-11. The code is unchanged. Signing in to a Microsoft account with the downloaded v0.33.1 has not been tried yet.
- The Raycast/Shortcuts text change is covered by automated tests and was not tried live.

## [0.33.0] - 2026-10-10
### Added
- **Jodd's own AI no longer sees folders you hid from agents.** Folders ticked under Settings → Agent workspace → **Hidden from agents** are now also kept from Ask Jodd, Extract, Re-extract, Link into wiki, Suggest folder and Organize. Nothing from them reaches an AI provider: no title, text, tag or folder name. On a note in a hidden folder, those actions are turned off and show "This folder is hidden from AI. Unhide it in Settings → Agent workspace." Asking Ask Jodd about a hidden folder is refused.
- **Passwords, keys and personal details are masked before any AI sees them.** Before text goes to an AI provider, Jodd replaces passwords, PINs, tokens, API keys and private keys (including ones labelled in Thai) with placeholders like `⟦PASSWORD_1⟧`. It does the same for e-mail addresses, phone numbers, Thai national ID numbers, card numbers, and bank account or passport numbers that are labelled as such. The real values are put back on your device, so the note or answer you get still contains them. Names and addresses are not masked.
- **New accounts start with AI turned off.** An account you add from this version on sends nothing to any AI until you allow it. To allow it, tick **Allow this account’s data in Jodd-managed AI** in the account's settings, or click **Allow AI for this account** where Extract, the right-click menu, Ask Jodd or Organize refuses. Accounts you already have keep their current setting. Organize now says the account doesn't allow AI, so only secrets were checked. It used to say no AI provider was set up.
- **A warning when an AI tool can read your files or sees your text on its command line.** In the **LLM provider** settings, picking an agent command-line tool shows a warning when that tool can read files on your computer by itself (for example Codex), when it receives your (masked) text on the command line, or both (thClaws, Custom).
- **See which notes changed without you, and mark them reviewed.** When an agent, Jodd's AI or another device changes a note, the line above the note shows who did it, with a **Mark reviewed** button. Notes waiting for review are listed in a new **Unreviewed** view under Views in the sidebar. The agent workspace folder is left out. Agents connected to Jodd are told to prefer notes you wrote or reviewed. **Mark reviewed** works only once the latest text is on screen, so you never approve text you haven't seen. This history is kept on this device only, starting with this version.
- **Search finds notes by their folder name.** Searching for a folder's name now also finds the notes inside it, in the search box, in Ask Jodd and for connected agents. Notes whose title or text match still come first. Outlook notes have no folders to match.
- **Share to Jodd can add to an existing note, or file a new one in the folder you choose.** In the share sheet, **New note** now has a **Folder** list (Inbox stays the default). **Add to existing note** lets you search for a note and appends the shared text and link to it under a date and time line, without changing its title or folder.

### Fixed
- **The bottom Save in Account settings no longer loses a change to the AI setting.** If you changed **Allow this account’s data in Jodd-managed AI** and pressed the window's bottom **Save**, the window closed and the change was lost. The bottom Save now saves it too. If that save fails, the window stays open and says why.
- **Text added by an agent or by Jodd's AI is no longer hidden, or deleted by your next edit.** On a note you had edited in Jodd, text added later by Extract, action items, an agent, Link into wiki or an Organize merge didn't show in the editor, and your next edit deleted it. Notes this already happened to now show the missing text.
- **On macOS, Jodd no longer opens to a blank white window after a long keychain prompt.** If the keychain prompt at startup (which macOS repeats after each update) went unanswered for hours, the window could stay white until Jodd was quit.
- **A folder change the server refuses now says so, instead of being retried forever.** When the server permanently refused a folder create, rename or delete, or a pin, Jodd retried every few seconds forever. An account you were removing could never finish removing. Now the folder gets a **!** in the sidebar with the reason in its tooltip, and opening it shows "This folder hasn't synced" with the reason and **Try again**. A refused pin turns red and the note shows "Pin not synced" with **Try again**. A refused rename keeps your new name. Notes inside it wait rather than being filed into another folder that already has that name. Renaming the folder back to its old name works.
- **Deleting a folder can no longer delete another folder's notes.** After a refused rename, the sidebar could show the old name with your notes and the new name with 0 notes. Deleting the "empty" one removed the real folder and every note in it (permanently, on a Local Folder account). Jodd now refuses to delete either one, and says to press **Try again** or rename the folder back.
- **Renaming a folder with `_` or `%` in its name no longer renames similar folders.** Renaming a folder like `A_b` also renamed sibling folders such as `AXb` or `a_b`, or failed with an error.
- **A folder name that differs from an existing one only in capital letters is refused.** Creating or renaming a folder to, say, `work` next to `Work` now says so up front, instead of failing later on Gmail.
- **Moving a note to a Gmail folder whose label was deleted no longer drops it in Notes.** Jodd recreates the folder and files the note there.
- **Renaming the folder of the note you have open no longer files the note back under the old name.** The sidebar used to show the old folder holding the note next to the renamed, empty one, and on Gmail and Apple Notes the note could end up in Notes. Notes already misfiled this way are not moved back; use **Move to**.
- **A deleted folder no longer stays in the sidebar at 0 notes.**
- **New notes from Extract, Share to Jodd and Re-extract no longer go into a folder that can't sync.** If the Inbox can't sync, they go to Notes until it can. **Suggest folder** no longer offers such folders. When it has nothing to offer for that reason, it names the folders marked Not synced (!). It also no longer says that no LLM provider is configured when there was nothing to ask the AI anyway, for example when the account has no folders.
- **Smart Folders show their own name.** With Orphaned, Stale, Extracts or Unreviewed open, the list header showed the previous folder's name, the empty editor said `[object Object]`, and the sidebar also highlighted the folder underneath.
- **New notes and folder links land where you can see them.** From a Smart Folder or a tag filter, **+** / ⌘N used to file the new note in whatever folder was hidden underneath, sometimes in another account. The note now goes to Notes and opens there (the button says "New note in Notes"). **New note here**, **New sub-folder**, **Reveal folder**, Extract, **Re-extract** and Share to Jodd now leave the Smart Folder or tag filter and show the folder. Before, nothing changed on screen. Re-extract opens the new note, switching account if needed. On a phone, **Reveal folder** goes to the note list. Switching account no longer carries a tag filter over.
- **An open note that hasn't synced yet now shows changes made to it**, such as a note an agent just created. Before, it kept its old text until you opened it again.
- **The agent Inbox no longer claims something sorts it.** Nothing does, since Organize skips the agent workspace. A new Inbox page, and the instructions agents receive, now say to move entries yourself. An Inbox page created earlier keeps its old wording until you edit it.

### Verification scope
- The AI privacy changes were tried live on macOS in a debug build against a real Gmail account, recording exactly what was sent to the `claude` command-line tool. A hidden folder's notes, tags and folder name never appeared. Passwords, e-mail addresses, a test Thai ID and a test card number were sent only as placeholders, in Extract and in a two-turn Ask Jodd, and the answers showed the real values. AI consent was tried with a test Local Folder account across Settings, Organize, Ask Jodd, the right-click menu and the Extract window, along with the command-line warnings. None of this was tried on Windows, Android, iCloud or Outlook.
- The Account settings Save fix was tried live on macOS in a debug build against a Gmail account on 2026-10-10. Unticking and re-ticking **Allow this account’s data in Jodd-managed AI**, then pressing the window's bottom **Save**, kept the change in both directions.
- Share to Jodd's **Add to existing note** and **Folder** list were tried live on macOS. Saving to the default folder on an Outlook account was not tried.
- The open-note folder rename fix and the deleted-folder fix were tried live on macOS in a debug build against a Gmail account. Folder-name search was checked on a copy of a real Gmail library (273 notes), not on iCloud or SSH.
- Note review was tried live against a Gmail account. That pass found the hidden-text bug and the review problems fixed above. Those fixes are covered by automated tests and were not tried again live.
- The white-window fix was reproduced and confirmed with a forced test in a debug build on macOS. It changes startup on every platform but has not been run on an Android device.
- The refused-folder handling (the **!** badge, the banners, **Try again**, refusing to delete a folder, the case-only name check, and filing around blocked folders), the Gmail missing-label fix and the Smart Folder and navigation fixes are covered by automated tests only. None was seen in the running app; making a real refusal needs a live Gmail error, and no live Gmail writes were made for these.

## [0.32.0] - 2026-10-06
### Added
- **Share to Jodd: send a link or text from another app into Jodd.** On Android, tap **Share** in any app (Chrome, YouTube, …) and pick **Jodd**. On a Mac, select text and right-click → **Services → Share to Jodd**, or use the bookmarklet; add both in Settings → **Share to Jodd**. Jodd opens a sheet showing what was shared and saves nothing until you choose: **Save** files it as-is in Inbox, or pick **Key points**, **Summarize**, **Action items**, **Expand bullets** or **Transcript** to make a note with AI.
- **Organize: Jodd finds duplicate notes, unfiled notes and passwords in plain text, and fixes what you approve.** Open **Organize** under Views in the sidebar (desktop) and choose **Find problems**. Jodd's AI suggests keeping the best of a set of duplicate notes or merging them, moving a note left in Notes or Inbox to the folder it belongs in, and moving a note with a password or key into a folder hidden from agents. Each suggestion shows why, previews exactly what will change, and does nothing until you approve it. A note removed this way goes to the trash, where you can restore it.
- **Agent workspace: a shared memory for the AI agents you connect to Jodd.** Turn it on in Settings → Agent workspace and pick an account. Agents (Claude Code and others, through Jodd's MCP server) then save decisions, lessons and your preferences as pages in one folder, `__Agent__`, and Claude Code can start every session with what was saved for that project. Your own folders are never rewritten by agents.
- **Hide folders from agents.** In the same section, tick the folders agents must never see. Hidden notes are left out of every search, link list, task list and briefing an agent gets.

### Fixed
- **A note or folder you just created no longer disappears for a few minutes.** If Jodd was in the middle of a full refresh when you created it, the refresh could remove it from the app until the next one brought it back.
- **Tags no longer drop off a note that has not synced yet** when the account refreshes.
- **Key points now cover a long video or page in full.** Key points used to send only the first 60,000 characters of a source to the AI, about the first hour of a talk, and the note gave no sign of it. On a 6-hour course it summarized only the opening lessons. A long source is now summarized in parts, which are then combined into one note. It takes more AI calls (about 8 for a 6-hour video); if your AI limits don't allow that many, Jodd says so before calling the AI at all.
- **A note says when part of its source was not read.** If the AI limit runs out partway through, if Summarize or Expand bullets read only the start of a long source, or if a re-extract works from a saved copy that holds only the start, the note says so at the top and names how much was covered.
- **"Needs more AI calls" messages name the setting you can actually find.** They told you to raise 'Max attempts', but the field in Settings → AI limits is called **Attempts per workflow**.

### Verification scope
- **Share to Jodd** was tried live on macOS: Jodd opening from a shared link while closed and while running, and Services → Share to Jodd from selected text, which showed the text and link in the sheet. On Android, a release build was installed over the previous one and sharing from YouTube worked. On Windows the app was only built, not tried. Safari's Share button was set up but not clicked.
- Organize, Agent workspace and the Key points and editor fixes are covered by automated tests; see #122–#125 for what each was tried on.

## [0.31.2] - 2026-10-03
### Fixed
- **Typing in a long note no longer makes the text jump.** In a note with sources (links), the text moved a moment after you stopped typing, and then moved back. Each save briefly replaced the **Sources** list under the note with a "Loading sources…" line, so the editor above it changed size. The list now stays on screen while it refreshes.
- **A note no longer scrolls back to the top by itself.** After a save, a Gmail note could reload and jump back to its first line while you were reading or typing near the bottom. It now stays where you were. Opening a different note still starts at the top.

### Verification scope
- Both fixes are covered by automated tests, including one that mounts the real editor. The text jump was measured in a debug build on macOS against a live Gmail note (the editor's visible height changed by 131 px on each save), and the fixed build was tried there with no jump. Not tried on Windows, Android, or with iCloud or Outlook notes.

## [0.31.1] - 2026-10-01
### Fixed
- **A note Jodd can't save to iCloud now says why, and is locked instead of letting you keep typing.** Some iCloud notes can't be written back safely by Jodd (for example, ones holding a table or an attachment, or stored in a format Jodd can't reproduce exactly). Before, the only explanation, "open it in Apple Notes to edit", was hidden in a tooltip on **Sync blocked**, which Android has no way to show, and you could keep editing a note that would never sync. Such a note now shows the reason in a banner and can't be edited in Jodd; your text stays visible and can be copied. It unlocks by itself once the note is changed in Apple Notes.
- **Any note that can't sync shows the reason as text.** For other accounts, the reason now appears in a **Not synced** banner above the note instead of only in a tooltip. The note stays editable, since changing or moving it may be what fixes it.
- **A note that was brought back in sync no longer keeps saying "Sync blocked".** After Jodd saved your unsynced text as a conflict copy and took the other device's version, the original note could still show the old block.
- **"Try again" retries only the note you're looking at.** It used to retry every blocked note in the account at once.
- **Undo removes one paste at a time.** Pasting plain text twice, for example a link copied from a browser's address bar, and then pressing Cmd+Z removed both pastes, and typing followed by a paste undid together. Each paste is now its own undo step.
- **"Edited on another device" no longer appears for your own save.** The banner could show up with only one copy of Jodd running and nobody else editing, when a refresh read the note in the moment between your save and its confirmation. When the banner does appear, Jodd now records why in its log.
- **Gmail notes are sent from your plain email address.** Notes and pins Jodd saved to Gmail carried a sender like `gmail:you@example.com`, which is not a valid address. Notes already in Gmail keep the old sender until they are next saved.

### Changed
- **Closed the development-tool security alerts** reported for `vitest` (arbitrary file read through its mocker), `undici` and `devalue`. All three are used only to build and test Jodd, not in the app itself. `npm audit` is clean.

### Verification scope
- The sync-blocked banner, the editor lock, the conflict-copy fix and the per-note "Try again" are covered by automated tests, including tests that mount the real editor. None has been tried in the installed app, against a live iCloud note or on Android.
- The paste-undo fix was measured with a real Cmd+V in a WebKit test harness and tried in a debug build on macOS. It has not been tried on Windows or Android.
- The "Edited on another device" fix is covered by automated tests. It has not been confirmed live; if the banner shows up again, Jodd's log now says why.
- The Gmail sender fix is covered by an automated test of the message Jodd builds. It was not checked against a live Gmail account or Apple Notes, though Apple Notes does not appear to use the sender.

## [0.31.0] - 2026-09-29
### Added
- **Set up an SSH server with just a password or a key file — no terminal needed.** **Add SSH Server** now offers a **Managed** setup alongside the existing **Advanced** one. Enter the host, your username and a password (or the key file your provider gave you); Jodd shows the server's fingerprint for you to confirm, then installs a key of its own and uses only that key from then on. Your password is used once, for that setup, and is never saved. When you remove the account, Jodd offers to remove its key from the server; it never offers to remove a key file you brought yourself, since that is your own login to the server. The Advanced setup, using your own `ssh` configuration, works as before.
- **SSH accounts on Android.** **Add SSH Server** now works on Android phones and tablets, using the Managed setup: enter the host, your username and password, confirm the server's fingerprint, and Jodd sets up and uses a key of its own. On Android, setup takes a password only; key files and the Advanced setup (your own `ssh` configuration) remain desktop-only.
- **Several notes folders on one SSH server.** The Managed setup now asks which folder on the server holds your notes. It starts at `~/Jodd-Notes` and is created if it doesn't exist. To use several folders on one server, add each one as its own account. Each account gets its own key, so adding a second folder asks for your password again, and removing one account never cuts off another. Adding a folder that is already an account is refused, in both the Managed and Advanced setups. Before this, running the Managed setup twice against one server gave two accounts sharing the same `~/Jodd-Notes`.
- **Local Folder on Android.** **Add Local Folder** now works on Android. Jodd asks for All files access, then opens Android's own folder picker; choose a folder on the device's internal storage (an SD card is refused, with a message saying so). If access is turned off later, your notes stay listed and Jodd says how to turn it back on, instead of emptying the list. On Samsung devices the access setting opens on the full list of apps, so you need to find Jodd in it.

### Fixed
- **On an Android tablet, the search box is no longer hidden under the status bar.** In the two-pane tablet layout, the note list's **Search this account…** box sat on the same row as the clock, with the ☰ Folders button covering its left edge. The ☰ Folders button now sits in its own bar below the status bar, and the note list, search box and editor all start underneath it.
- **Long AI requests no longer fail while the provider is still answering.** Summarizing a long source through OpenRouter, such as an hour-long YouTube transcript, could fail after 3 minutes with "error decoding response body: operation timed out", even though the model was still working; the fetched text was kept, but the summary was lost. Jodd now gives up only after 3 minutes with nothing received at all, with a 15-minute limit on the whole request.
- **The Remove account dialog names the account the way the sidebar does.** It used to show an internal id such as `localfs:6B04…` or `ssh:5f6a…`, so two Local Folder or SSH accounts could not be told apart.
- **An account that fails to list keeps its notes in the All view, and says why.** If one account could not be read (for example a Local Folder that had lost access), its notes silently disappeared from the All view. They now stay, and the red error bar gives the reason. The message goes away by itself once that account lists again.
- **On Android, the red error bar sits above the taskbar.** On a tablet it used to sit behind the taskbar, where its message and its **×** could not be reached.
- **Long error messages wrap in the SSH setup dialogs.** A message naming a long server path used to run past the edge of the dialog.
- **SSH note file names are cut between words.** A long note title used to be cut at a fixed number of characters, wherever that landed, sometimes in the middle of a word or a date. It is now cut at the last word boundary. Only new files are named this way; existing files keep their names.

### Verification scope
- On desktop, Managed SSH setup is covered by automated tests, and its key install, host-key check and key removal were run against a real `sshd` on the development machine. It has not been tried in the installed app against a real remote server, or on Windows.
- On Android, SSH setup, several folders on one server, the duplicate-folder refusal and removing an account with key removal on were tried on a Galaxy Tab S7; removing it with key removal off was not. The server was a test SSH server on the development Mac, reached over USB, not a real remote server; sleeping the device and switching networks mid-sync were not tried, and neither was a phone.
- Local Folder on Android was tried on a Galaxy Tab S7 (Android 13): adding a folder, turning access off and back on, refusing an SD card, closing Jodd mid-setup, and opening a folder that already held notes. Syncing a folder between devices (for example with Syncthing) has not been tried, and neither has a phone.
- The error bar, Remove dialog and tablet top bar fixes were checked on the Galaxy Tab S7. The fix for wrapping long error messages was checked in a desktop browser, not on a device.
- The AI timeout fix is covered by automated tests that simulate a provider sending keep-alive data; it has not been re-run live against OpenRouter.

## [0.30.0] - 2026-09-28
### Added
- **Keep notes on a server you own, over SSH.** A new account type, **Add SSH Server** (desktop only), stores notes as Markdown files in a folder on your own server, reached with your system `ssh` and its keys — Jodd stores no password or key. Formatting Markdown can't hold (underline, colour, images) is saved as `.html` instead, so nothing is lost. Files you create or move on the server yourself are picked up. Deleting moves notes and folders into a trash folder on the server; nothing is erased outright. These notes belong to Jodd alone: they do not sync with Apple Notes.
- **Transcript workflow — full text from a video or page, optionally cleaned by AI without dropping content.** Choose Transcript alongside Key points, Summarize and Expand bullets when ingesting a URL (Action items stays paste-only). Raw pulls the full text as-is with no AI calls; Clean rewrites it for readability in the source language, keeping everything — nothing is summarized, omitted or reordered. Clean also works on pasted text.

### Fixed
- **Choosing Summarize or Expand bullets now applies to links.** Ingesting a URL with one of those workflows selected previously ran Key points silently instead; the note now reflects whichever workflow was actually picked.
- **Summarize answers in the source's language.** A Thai video or article used to come back summarized in English, title included. The summary and its title are now written in the same language as the source.
- **Undo stays inside the note you're editing.** After switching notes, pressing Cmd+Z could undo one step too many and bring back a line deleted earlier in a *different* note. Each note now gets its own undo history.
- **Text you're typing is never saved over a note that changed elsewhere.** If a note changed on another device while you were typing in it, Jodd showed "Edited on another device" but could still save your text over the other change. Your text now goes into a conflict copy next to the note, and you keep typing where you were; nothing is overwritten. In rare cases you may see two copies.
- **Fewer phantom Gmail duplicates.** Saving a note while its previous save to Gmail was still uploading could leave an older copy of it behind in Gmail. That could show up as a "dup" badge, or as "Edited on another device" when no other device was involved. Jodd now always keeps track of the newest copy. Copies left over from before this release can still be removed with **Review duplicates**.

### Verification scope
- Transcript and Summarize were tried live in a release build against one Thai YouTube talk: Transcript without Clean, Transcript with Clean (4 sections, none fell back to raw text) and Summarize all produced the expected note, and Summarize now answers in Thai. Not yet tried against an English source.
- The SSH backend, the undo fix and the conflict-copy fix are covered by automated tests (the undo fix also in a real WebKit test harness), but have not been exercised in the installed app. The Gmail duplicate fix is covered by a test built from the logged failure, but has not been reproduced live.

## [0.29.1] - 2026-09-22
### Fixed
- **Deleting a Gmail note makes it stay deleted.** When an earlier save had left an extra copy of a note behind in Gmail, deleting the note removed only one copy, and a few minutes later it came back — sometimes showing an older version of its text. Jodd now removes every copy of the note in its folder before it treats the delete as done. If it can't finish, the note stays hidden and Jodd tries again, instead of reporting a delete that didn't happen. A stray copy left in a *different* folder by an earlier move isn't reached; deleting it from that folder removes it.
- **No more "Folder not found: \_\_TRASH\_\_" error.** Opening **Recently Deleted** shortly after viewing another folder could show this red error bar. Nothing was wrong with your notes; Jodd was asking Gmail for a folder that doesn't exist.
- **Error messages show up where they happen, and you can close them.** The red error bar used to appear only while a note was open. An error that happened in Recently Deleted or on the sign-in screen showed up later, under whichever note you opened next, looking like that note had failed. It now shows up straight away, whatever screen you're on, and has a **×** to close it. It no longer disappears on its own, so a message you need to act on, like needing to sign in again, stays visible until you close it.
- **Opening Settings no longer triggers macOS keychain password prompts.** Settings now reads only what it displays, and leaves saved secrets untouched unless you change them.
- **The Review duplicates window no longer mentions "the last 24 hours".** It already checked every note; only the message was out of date.

### Verification scope
- Automated tests cover these fixes. The Gmail delete fix has not yet been tried end to end in the installed app against a real duplicated note.

## [0.29.0] - 2026-09-20
### Added
- **Review meeting actions before saving.** Action Items now previews decisions, actions, owners, dates and missing information with links to the full source passages. Save a separate draft or explicitly confirm an append. If the target changed after preview, generate a new draft. Missing facts stay unspecified; quotation checks do not prove intent or ownership, so human review remains necessary.
- **Execution receipts make AI work inspectable.** Expand local metadata for stages, attempts, configured model and reported, estimated or unknown usage. App Settings includes retention, deletion and redacted export. Raw note text, prompts and answers are not stored in receipts by default.
- **Workflow-wide AI limits and optional enrichment.** Configure concurrency, attempts and planning/output allowances, including retries and follow-ups. Automatic folder/link suggestions are off by default. Planning units are not money; CLI usage and provider enforcement can remain unknown, and there is no automatic provider/model fallback.
- **A synthetic teaching lab and UI acceptance cases are available in the source checkout.** They replay exact-search, review, missing-information and refusal flows without real AI or private notes. They are development fixtures, not an installed-app mode or evidence of model quality.

### Changed
- **Account AI permission applies across Jodd-managed workflows.** Disabled accounts' data and metadata are excluded; Ask discloses destination/scope and restarts conversation eligibility when scope or policy changes. This does not replace external MCP permissions or recall data already sent.
- **Sync work is scheduled per account with bounded concurrency.** Two remote account rounds can progress independently, while LocalFS has its own slot. Same-account writes remain serialized. Two stalled remote rounds can still occupy both remote slots; this is not an unconditional latency guarantee.
- **Long source lists start collapsed.** Readable host/path labels, source counts, expansion, keyboard access and loading/error feedback keep evidence accessible. Browsing another folder now explains why the current editor remains open, with an explicit Close note action.

### Fixed
- **Enter on Cancel really cancels.** Confirmation dialogs use native button activation, safe initial focus, contained keyboard navigation and focus restoration.
- **Search results follow the latest query and scope.** Late replies no longer overwrite newer results; loading, empty, error and retry states are explicit. Exact-folder search remains exact.
- **Note identity and save feedback are account-qualified.** Duplicate UUIDs across accounts no longer collide in selection/mutations. The editor distinguishes unsaved, saved on this device, pending, blocked and synced states, including backend-assigned identities.
- **Newer unsaved drafts survive late saves and navigation.** An older save can advance the note's identity/version without replacing a newer closed draft if its queued save fails. Old sources also clear immediately when switching notes.
- **Recursive Ask/DB/MCP scope agrees on literal folder boundaries.** Case and literal wildcard characters no longer broaden recursive SQLite reads; exact navigation and MCP deny-by-default are preserved.

### Verification scope
- Host tests and synthetic Chrome fixtures cover these changes. They do not establish live provider quality/cost, human time savings, complete native platform smoke coverage or delayed Apple Notes reconciliation. Android remains a Developer Preview; release publication is gated by its on-device encryption test.

## [0.28.3] - 2026-09-16
### Fixed
- **On Android, a newly added iCloud account shows up in the sidebar straight away.** After signing in, the account was saved and its notes were already loaded, but the account list kept showing only the old accounts until Jodd was closed and reopened. Jodd now re-reads the account list the moment its own screen is back in front of you.

## [0.28.2] - 2026-09-16
### Fixed
- **On Android, Jodd comes back on screen by itself after an iCloud sign-in.** Apple's page used to stay in front of everything once the sign-in had finished — the account was already added and the notes were already loading behind it, but the only way back to Jodd was to close the app from the app switcher and reopen it. Jodd now puts its own screen back as soon as the sign-in is done.

## [0.28.1] - 2026-09-16
### Fixed
- **On Android, signing in to iCloud no longer closes Jodd instantly.** The released build of 0.28.0 was missing a piece the app needs to read its own sign-in session, so tapping **Add iCloud account** and completing sign-in shut the app down every time. Gmail and Outlook accounts were never affected, nothing on your account or in your notes was harmed, and the test builds this was developed against never showed it.

## [0.28.0] - 2026-09-16
### Added
- **New extracts go to an Inbox folder, and Jodd suggests where to file each one.** An extract now lands in a folder named Inbox — which shows as Inbox on your iPhone too — instead of a Jodd-only Extracts folder. After extracting, Jodd asks your AI provider which of your existing folders the note belongs in and shows the answer above the note: **Move** files it there, **Keep here** leaves it in the Inbox. It only ever suggests folders you already have. Right-click any note and choose **Suggest folder** to ask again, including for notes extracted before this change.
- **An Extracts view lists every extracted note, wherever it is filed.**
- **Extract can read the pages and videos behind links.** Paste text that contains links — or pick an existing note full of them — and the Extract window lists each one as a Page, a Video or Skipped. Tick up to eight and Jodd fetches each page's readable text or each YouTube video's transcript (Thai included), condenses each one, and combines them into one new note that lists every source at the end. Jodd does the fetching itself; your AI provider only ever sees the text. A link it cannot read is skipped with the reason — a playlist or channel, a PDF, a page that is only JavaScript, a private or age-restricted video — and the other sources still go through. Links to addresses on your own network are never fetched.

### Changed
- **The old Extracts folder is now an ordinary folder.** Nothing is moved out of it automatically; rename it, delete it, or file its notes with **Suggest folder**.
- **Re-extract puts the new note beside the note it came from** rather than in the Extracts folder.

### Fixed
- **On Android, Jodd no longer opens to the sign-in screen when you are already signed in.** At launch the app could miss the answer to its very first request and stay on the sign-in page — without the iCloud button — for minutes, until something else woke it. Your account and notes were never affected, and signing in again was never needed. Found on a Samsung Galaxy running Android 16.
- **Outlook accounts can use Extract.** Extract used to refuse every Outlook account because it needed to create a folder, which Outlook's Apple Notes folders do not allow. Extracts on Outlook go to the top level of Notes, or to an Inbox folder you have already made.
- **A dropped connection no longer stops a Gmail note from syncing.** On a Gmail account, a network blip while Jodd was sending a note, a deletion or a move was treated as a refusal that could never succeed: the note stopped syncing until you edited it again, the banner read "permanent: error sending request", and a folder created during the blip could disappear. Jodd now simply tries again on the next sync. A note already stuck this way syncs again after you edit it, or when you press **Try again** in the editor.

## [0.27.3] - 2026-09-15
### Changed
- **The checklist button turns the line you are on into a task.** It used to insert a new, empty task line wherever the cursor was, sometimes in the middle of a line. Now ⌘⇧9 (Ctrl+Shift+9 on Windows) or the toolbar button puts a checkbox at the start of the current line — and leaves a line that is already a task as it is.
- **A tag added from the tag field goes on a line of tags at the end of the note.** It used to be stuck onto the end of whatever came last. Now it joins the trailing line of tags if the note has one, and otherwise starts a new line after the last list, quote, code block or checklist rather than inside it.
- **An empty line in the middle of a quote no longer ends the quote.** Pressing Enter on an empty line still leaves a quote or heading when that line is its last.

### Fixed
- **Undo and redo now work after Replace, adding or removing a tag, picking a [[link]], leaving a quote or heading with Enter, and Backspace on an empty line above a heading.** These changed the note in a way the editor's undo history never saw: after a Replace, Cmd+Z stopped working entirely, even for text typed before it; a tag added from the tag field could never be undone; and redo after leaving a quote put the quote back in the wrong place. One Cmd+Z now takes back a replace, a tag removal or a link pick together with what you typed just before it.
- **Find and Replace no longer go wrong after a character that changes length when lower-cased, such as `İ`.** On such a line Replace could change the wrong characters, or fail outright.

## [0.27.2] - 2026-09-14
### Added
- **A Disable thinking option for local AI servers running reasoning models.** A local llama.cpp serving a Qwen3-style model thinks at length before it answers, and on a consumer GPU that can run past Jodd's time limit — so it looked like a broken provider rather than a slow one. Tick **Disable thinking** under the Custom endpoint fields and Jodd asks the server to skip that step: measured against a real server, 66 seconds with thinking and 27 without. Jodd also now waits up to three minutes, rather than ninety seconds, for an AI provider to answer. Requests to hosted providers such as Anthropic and OpenAI are sent exactly as before.

### Changed
- **On macOS, editor shortcuts use ⌘ only.** Ctrl keeps its usual Mac text-editing meaning again — Ctrl+A jumps to the start of the line, Ctrl+E to the end — instead of applying formatting, and Ctrl+⌘+Z no longer undoes. On Windows the shortcuts use Ctrl, and Ctrl+Y still redoes. The shortcut sheet (ⓘ) now shows the keys for the computer you are on.
- **Pressing Enter on an empty, indented checklist line keeps the line at that indent** instead of moving it back to the left edge.

### Fixed
- **"Edited on another device" no longer appears when nobody else touched the note.** If you kept typing — or pressed Cmd+Z — just after Jodd saved, a background refresh could hand the editor the copy Jodd had saved on this computer but not yet sent, and the editor mistook its own save for someone else's edit. It now recognises both the copy the server confirmed and the one the editor last saved. Found on a Gmail account with a single Jodd running; the same check covers every account type.
- **Undo and redo now step correctly through markdown shortcuts and checklists.** Typing `# `, `- `, `1. ` or `> ` turns a line into a heading, list or quote, but undo could not turn it back, redo could lose what you had typed after it, and Enter on a checklist line left an empty checkbox row that no undo removed. Now Cmd+Z after `# Title` gives back the literal `# `, then an empty line, and redo walks back up the same steps. Measured with real keystrokes in the same web engine Jodd uses on macOS.
- **Pasting text that starts with `# `, `- ` or `> ` no longer reformats the line.** Those shortcuts fire only as you type, as the shortcut sheet has always said; a paste now stays exactly as pasted.

## [0.27.1] - 2026-09-10
### Fixed
- **Jodd no longer closes on its own when you leave it with the Back gesture on Android.** This is the known issue 0.27.0 shipped with. The cause was in a third-party component Jodd builds on: Android removes an app's screen from its own bookkeeping the moment you leave it, while the app itself keeps running, and a lookup made in that window aborted the whole process instead of simply finding nothing. Said plainly, because it is worth being plain about: the fault is understood and the cause is gone, but the crash was intermittent and could never be triggered on demand, so this is "the cause we identified has been removed" rather than "we watched it stop happening". Android only, and only with an iCloud account signed in.

### Known issue
- **After signing in to iCloud on Android, Apple's page stays on screen and Jodd appears stuck behind it.** Closing that page is one call, Jodd makes it, and the component underneath reports success while leaving the page where it is — the same class of problem as the crash above, in the same place. Nothing is wrong with your account: the sign-in has already completed by then, and your notes are there. Close Jodd from the app switcher and reopen it, and you will find the account signed in and your notes listed. On the same screen you may also see Apple's page drawn slightly under the phone's clock and battery row; that is cosmetic and has the same cause. Android only.

## [0.27.0] - 2026-09-10
### Added
- **iCloud notes now work on the Android Developer Preview.** Until now Android could reach Apple Notes only through a Gmail or Outlook account attached to Notes — a door most Apple Notes users have never opened. An iCloud account now signs in on the phone and reads and writes the same notes the desktop apps do. On the account this was tested against, Jodd showed all **778 notes and 103 folders**, matching Apple Notes exactly, and a note written on the phone appeared in Apple Notes within a minute and was still intact twenty minutes later.
- **Two things work differently on Android from the desktop, both deliberate.** Your iCloud session lives in the phone's own cookie store rather than inside a hidden window, so it survives Jodd being closed or even killed — but when it eventually expires, Jodd cannot renew it quietly in the background the way the desktop apps do. You press **Reconnect** in Account Settings instead. Ticking **Keep me signed in** on Apple's page is what decides how often that happens.

### Known issue
- **With an iCloud account signed in on Android, leaving Jodd with the Back gesture can occasionally close the app.** It is intermittent rather than every time, and **nothing is lost** — your notes are on the phone and on Apple's servers, and reopening Jodd carries straight on. The cause is a one-line defect in a third-party component Jodd builds on, in the same file as a defect already fixed for this release; the fix is written and tested but is not in this build. Android only, and only with iCloud — Gmail and Outlook accounts are unaffected, as are all desktop platforms.

## [0.26.1] - 2026-09-09
### Fixed
- **The Android build compiles again.** Recent iCloud-on-Windows work left two constants marked desktop-only while the code using them was not, so the Android target failed to build — invisible to the desktop test runs, caught only by the release's Android encryption check. No effect on the desktop apps; this restores the Android Developer Preview build.
- **A title that starts with an invisible character no longer looks empty in Jodd while showing a stray mark on your iPhone.** Some characters — a lone Thai vowel with no letter under it, for example — are drawn by Windows with nothing visible, yet they are really there and sync to Apple Notes, which shows them as a small dotted circle. Jodd now shows that same dotted circle in the note list and the title, so a note that looked blank reveals what it actually holds, and the editor offers a one-click **Remove it** to clear a character you could not see before. iCloud accounts.
- **An edit made right after creating an iCloud note now reaches Apple immediately, instead of after up to ten minutes.** Apple changes a brand-new note's internal version the instant it is created, which left Jodd's very next save pointing at the old one and being refused; Jodd then retried the same rejected save every few seconds until a full refresh happened to catch up. In the meantime your iPhone kept showing the note as it was before that edit — so a character you had just deleted looked like it was still there. Jodd now refreshes and retries at once. iCloud accounts.

## [0.26.0] - 2026-09-06
### Added
- **thClaws can now be your AI tool for Extract, auto-link and Ask Jodd**, by either of the two routes it offers. Pick **thClaws** under Agent CLI and Jodd runs it directly — nothing to keep running, and thClaws decides which model to use, so changing the model there changes it here with nothing to configure in Jodd. Or run `thclaws --serve` and point Jodd's custom endpoint at it. Every flag Jodd sends was measured against the real tool rather than read off its help text.

### Fixed
- **A note whose first line repeats its title no longer loses that line.** Apple stores the title inside the body as well as beside it, so Jodd adds that line when saving and removes it when loading. When your own first line happened to match the title — a note called `Shopping` that opens with the word `Shopping` — the removal ran twice and took your line with it, on the first edit, with the editor still showing "Saved". Nothing was lost on the server; the copy Jodd kept was the damaged one. Gmail and local-folder accounts.
- **"Edited on another device" no longer appears on notes nobody else has touched.** 0.25.3 fixed one cause of this; a second remained and was the more common one. On opening a note, the editor briefly compared it against the body of the note you were looking at *before* — never a match, so it announced a conflict that did not exist, and the notice stayed up until you switched notes or reloaded.
- **Extract and auto-link no longer throw away good answers from local AI servers.** Ollama, LM Studio, llama.cpp and thClaws' own server all accept Jodd's request for plain JSON and then wrap the answer in a code fence anyway. Jodd was discarding those answers as malformed. It now reads them the same way it has always read the command-line tools' output. Answers that are genuinely unusable still fail as before.
- **A connection test that cannot reach your endpoint now says why.** "Connection refused — nothing is listening there; check the Base URL and that the server is running" instead of one sentence that read the same for a wrong port, a stopped server and a bad address.
- **The app icon renders correctly again** — full-bleed on macOS 26, which had been adding its own plate around it, and inset into the safe zone on Android so the launcher stops cropping it.

### Changed
- **Fewer keychain prompts at startup.** The OAuth client secret is read once per run instead of on every check that needed it.


## [0.25.3] - 2026-08-31
### Fixed
- **"Edited on another device" no longer appears on a note only you edited.** Between saving a note and Jodd pushing it, the editor compared what came back against the copy it had just written locally rather than the copy the server had actually accepted — so a refresh landing in that window looked like someone else's edit, and the notice latched until you switched notes. The worker now hands the editor a receipt naming the bytes the backend confirmed.
- **A failing AI CLI now explains itself.** When Extract, auto-link or Ask Jodd cannot reach the AI tool you configured, Jodd names the likely cause and one thing you can do — the tool is signed out, the model refused the request, the model in your config has no credential — instead of showing a bare exit code. When nothing recognises the failure, the tool's own words are shown in full rather than hidden.

### Changed
- **Test connection now runs a real extraction.** It used to send a one-line greeting, which every model answers easily — so it reported success on setups that failed the moment real work arrived. It now runs the same kind of workload Extract does and only reports success if the result is usable. That takes about 10–20 seconds and uses your AI tool's quota, which the button now says.
- **Diagnostic logs record every credential read**, and the startup line says how many of your accounts are actually active rather than only how many exist. Both make it possible to answer "why did it ask for my password again" from the log.

## [0.25.2] - 2026-08-30
### Fixed
- **Extract and auto-link work again on Claude Code accounts.** v0.25.1 asked Claude Code to return its answer in a strictly-defined shape. Against the short prompt it was tested with that worked; against the real extraction prompt it did not, and every extraction on a Claude Code account failed — silently on some models, and with a content refusal on others. Jodd no longer asks for that, which is how it worked before v0.25.1. Codex CLI is unaffected and keeps the stricter contract, which was verified against the real prompt.
- **A failing AI CLI now tells you what went wrong.** When one of these tools fails, some of them explain themselves on a channel Jodd was ignoring — so a real failure could arrive as "exit status: 1:" and nothing else, which is what made the problem above so hard to place. Jodd now reads both channels and shows the tool's own words.

## [0.25.1] - 2026-08-30
### Fixed
- **Extract and auto-link no longer fail outright on Codex CLI accounts.** When Jodd asks Codex to return a strictly-shaped answer, Codex applies OpenAI's strict structured-output rules and rejects anything looser before the model even runs — returning nothing at all, with no error you could act on. Jodd's request now satisfies those rules. Measured against the real Codex CLI, both before and after.

### Changed
- **Headless AI CLIs start faster and no longer inherit your personal setup.** When Jodd runs Claude Code, Codex or opencode for Extract, auto-link or Ask Jodd, it now asks each one to skip the configuration it would otherwise load first — your hooks, skills, plugins, saved settings and connected MCP servers — and to leave its file-reading tools switched off. Jodd already hands over everything the request needs, so none of that work was doing anything except delaying the answer, and a startup of roughly three seconds was being paid before a single word reached the model. Your sign-in for each CLI is untouched: nothing here changes how any of them authenticates.
- **Codex runs no longer leave session files behind on your disk.**

## [0.25.0] - 2026-08-29
### Added
- **iCloud accounts — Apple Notes directly, with no Gmail or Outlook account in the middle.** Every earlier Jodd backend needed you to have attached a non-Apple account to Apple Notes first; most people never have, so most Apple Notes users were unreachable by construction. This one talks to CloudKit the way `icloud.com` does. Read your notes and your real nested folder tree, edit note text, apply formatting, move notes between folders, create and rename and delete folders, delete and restore. Verified live against a real 773-note / 101-folder account, agreeing with Notes.app note for note and folder for folder, with edits confirmed on the Mac, on icloud.com and on an iPhone.

  **Sign-in is macOS-only, and that is an operating-system limit rather than a policy.** There is no OAuth on this backend at all — the credential is a live Apple browser session held in a per-webview data store, which is a macOS 14+ API with no counterpart on Windows or Android. Windows and Android iCloud support are not scheduled.

  **Not every note is editable, and the ones that are not say so on the note.** Measured on that live account: **593 of 773 notes (76.7%) accept edits**. An iCloud note is not HTML or email — it is Apple's own document format, carrying per-character identity and formatting Jodd does not fully interpret. Rather than rebuild the note from the text it can read, which would silently destroy formatting on Apple's servers, Jodd preserves what it cannot read and refuses the write when it cannot prove it did so. The refusals, with counts: 95 notes Jodd cannot re-encode byte for byte, 50 containing an attachment, table or inline tag, 35 whose formatting layers do not round-trip, plus password-protected notes.

  **Also on this backend:** pins are Apple's own and are shown but not editable (they live on a separate record Apple owns); a restore asks which folder to restore into, because a trashed note's original folder is overwritten by the Trash's; password-protected notes appear with their real title, folder and dates and a placeholder body; adding a `#hashtag` from Jodd is not supported yet, though existing ones display and index; **an account with Advanced Data Protection turned on cannot work** — note bodies are then genuinely end-to-end encrypted, and Jodd detects this at sign-in and refuses before creating anything; and one Apple ID per install, because macOS gives the app a single app-wide session store.

- **Rich text written in Jodd now reaches Apple Notes on iCloud.** Bold, italic, underline, strikethrough, headings, bulleted and numbered lists, and checklists all round-trip, live-verified past the delayed-merge window where Apple reconciles a third-party write.

- **A capability and limitation matrix**, at [docs/PLATFORM-MATRIX.md](docs/PLATFORM-MATRIX.md) and on the homepage: which account types each platform can add, and exactly what each account type can and cannot do, derived from the same code the app reads to decide what to show you.

- **Reauthenticate for a broken iCloud session.** Apple sessions expire in hours; the account now offers to re-establish one instead of going quiet.

### Fixed
- **An edit made in Apple Notes could sit unseen in Jodd for up to ten minutes.** The change detector noticed within a minute and dropped its cache, but nothing told the interface to look again, so the screen kept showing stale content until the next long poll. The sync worker now signals the frontend directly.
- **An edit arriving while your cursor was in the editor could leave the note list and the editor pane showing different versions of the same note**, with a banner that never cleared. Moving focus out of the editor now resolves it.
- **Notes created in Jodd on iCloud came back empty in Apple Notes**, and an in-place edit could merge as a duplicated note — the whole note appearing twice, once old and once new, hours after the write looked clean. Root-caused to the order in which Apple's clients serialize their own edit history; both are fixed and confirmed by live passes that survived the delayed-merge window.
- **A note Jodd cannot write is now refused once, not retried forever.** A locked note's delete no longer produces a retry storm.
- **A pasted note is never "corrected".** A list pasted from Apple Notes and a paragraph that merely begins with a bullet character are identical at the character level; stripping the glyph would break the real case to fix an imaginary one.

- **Microsoft sign-in now works in a downloaded build.** Release binaries embed a Microsoft OAuth client the same way they already embedded the Google one, so signing in to an `@outlook.com`/`@live.com` or Microsoft 365 account no longer requires registering your own application and supplying `MS_CLIENT_ID` yourself. Setting that variable still works and still wins, for anyone who prefers their own registration. **This does not change what a corporate Microsoft 365 account can do:** measured against an outside tenant, an ordinary (non-admin) work account is refused by Microsoft with *"Need admin approval"* — organisations control whether staff may consent to third-party apps, and read/write mailbox access is not a permission most allow without an administrator. Personal Microsoft accounts are unaffected and consent normally.

### Changed
- **The iCloud folder placement rule follows Apple's own convention.** Apple Notes offers no way to create a folder inside `Notes` itself, so a folder Jodd creates is placed as a sibling — matching where Apple's own client would put it, rather than somewhere CloudKit accepts but no Apple client has ever produced.

## [0.24.1] - 2026-08-16
### Added
- **Microsoft/Outlook accounts.** Jodd now talks to Apple Notes over the same Exchange-backed sync `@outlook.com`/`@live.com`/Microsoft 365 accounts use, alongside Gmail. Sign in, read, and see your existing notes and folders — measured end-to-end against a live account. Creating, editing, moving, and deleting notes round-trips to Apple Notes and the iPhone with no duplicates: this backend does a real in-place `PATCH` update rather than Gmail's insert-new-and-trash-old dance. Pinning a note round-trips too, stored in a named property on the note itself rather than a second sidecar message the way Gmail's pin sidecar works. **Folder creation, rename, and delete do not work on this backend, and this is permanent** — two independent Graph API creation paths were tried and both were traced to an immutable container-class property that Graph silently refuses to set, so no folder Jodd creates can ever be recognized as part of Apple's Notes tree. Attachments are also unavailable here — Apple itself refuses them on Exchange accounts.
- **Local data is now encrypted at rest.** `jodd.sqlite3` is protected with SQLCipher; existing installs migrate automatically on first launch after updating, with a recovery path if the encryption key can't be read back.
- **jodd-mcp can pin and unpin notes**, mirroring the in-app pin toggle, gated by the same per-account write allowlist as its other write tools.
- **Every permanent delete now asks first.** Previously only the sidebar's right-click delete confirmed before deleting — the editor's trash icon and multi-select batch delete (the most destructive of the three, capable of destroying many notes in one click) went straight through with no warning.
- **jodd-mcp binaries are now built and attached to every release**, for macOS (arm64) and Windows, instead of requiring a local build from source.

### Fixed
- **A folder actually named "Notes" anywhere in the tree could hijack the real Notes root**, re-nesting it under itself and scattering notes that belonged at the top level. Now exactly one "Notes" — the genuine root — stays unsuffixed; any other folder sharing that name is disambiguated like an ordinary collision.
- **A folder-only change could go unnoticed in the sidebar until the app restarted.** The folder tree only re-read on note changes, so a folder created or renamed directly by `jodd-mcp` — or one created empty — stayed invisible until something else happened to trigger a refresh.
- **A pin toggle or a note move could produce a spurious conflict on the next sync**, because both discarded the server's response instead of updating the cached remote version Jodd uses to tell a real conflict from its own recent write.
- Search results and note previews now decode HTML character references (e.g. `&amp;`) instead of showing them literally.
- Closed a further set of correctness issues found in a full review of the Microsoft backend: a Microsoft account's orphan-note cleanup could reach a Gmail-only endpoint with a Graph token, an embedded apostrophe in a note's identity could break the server-side lookup that finds it, and a stale cached folder id could surface a hard error instead of an empty folder on a routine poll.

### Removed
- **The unused tag-sidecar mechanism** (Gmail's `Notes-Meta` tag label and LocalFs's `.tags.json` file) — tags have round-tripped via inline `#hashtags` in the note body for a while now, and the read side of the sidecar had been dead for longer than that. It was pure write overhead with nothing on the other end to read it.

## [0.23.1] - 2026-08-12
### Fixed
- **Closed 12 open dependency security alerts** (1 critical, 4 high, 7 medium), verified against `Jodd-public`'s Dependabot alerts and an independent `npm audit` pass. `vitest` 2→3.2.6 closes the critical Vitest UI arbitrary file read/execute CVE and, by widening vitest's own `vite` peer range, also dedupes away a vulnerable nested `vite`/`esbuild` copy vitest 2.x had been installing alongside the already-patched top-level `vite`. `postcss`, `undici` (via `jsdom`), and `nanoid` are pinned to patched versions via `overrides`. All affected packages are dev/build-time only — no runtime or feature code changed. `npm audit` is now clean (0 vulnerabilities). A Rust `glib` medium-severity alert is tracked but not fixed here: it's pinned transitively by Tauri's own GTK-rs stack (not by anything in this repo), and Linux/GTK isn't a shipped release target.

## [0.23.0] - 2026-08-12
### Added
- **jodd-mcp can now write to your vault**, not just search it. Six new tools, gated by a per-account allowlist of folders you set yourself in `mcp_write_scope.json` (deny-by-default — an account with no entry gets no write access at all): `list_accounts` (the accounts and folders an agent may touch), `create_note`, `update_note` (append is the default and never touches existing bytes; a full replace is refused on any note holding a checklist or attachment unless you force it), `create_folder`, `list_tasks`, and `set_task_state` (ticks or unticks one checklist item without rewriting the rest of the note). An agent writes plain Markdown — never raw HTML — and Jodd converts and sanitizes it before it ever reaches a note body; GFM tasklists become real, tickable Jodd/Apple checklist rows, and `#hashtag`s in the text become tags the same way they already do everywhere else. Works identically for Gmail and local-vault (LocalFs) accounts. **Setup instructions — where `mcp_write_scope.json` goes, what a grant covers, and what it does not protect — are in [`jodd-mcp/README.md`](jodd-mcp/README.md).**

### Changed
- **Trust copy and platform status now match the implementation.** The app and current-state documentation identify Jodd as a BBMedia Developer Preview, disclose the local SQLite cache, list Android as available, and distinguish attachment display/round-trip from authoring new attachments.

### Fixed
- **Two data-loss windows closed for anything writing to `jodd.sqlite3` outside the app** — `jodd-mcp` surfaced both, but both apply to the app itself too. `mark_pushed` is now version-guarded, so a note edited while the sync worker is mid-push no longer has that edit silently reverted when the push completes. `Db::open` now sets `PRAGMA busy_timeout`, so a write racing another process's write waits briefly instead of failing immediately with `SQLITE_BUSY`.
- **MCP write operations now fail safely when their target is ambiguous or stale.** Agent responses and previews are bounded, note/folder inputs reject unsafe paths, and `set_task_state` requires the expected task text before it changes a checklist item, preventing an agent from ticking the wrong row after a concurrent edit.
- **Multi-word search is more forgiving.** If an exact phrase has no result, Jodd falls back to matching the individual terms; cross-account results also keep notes that share a UUID but belong to different accounts.
- **Apple Notes and Local Folder titles round-trip without disappearing or duplicating.** Title wrappers are now injected and stripped consistently at the storage boundary.
- **A second local writer editing the same note could silently discard the first writer's edit.** `Db::apply_local_edit` — used by the app's own editor, `jodd-mcp`'s write tools, Extract's re-ingest, and auto-link's appends — had no version guard, unlike `mark_pushed` above. `apply_local_edit_versioned` closes it: the four append-style callers now retry against freshly re-read state when they lose the race; the App's own full-body `save_note` can't safely retry (there's nothing to recompute), so it surfaces an explicit conflict error instead. Making that guard actually catch the real case (two *separate* saves, not just two writes inside one call) required threading the note's `local_version` from when the editor loaded it through to the save — re-deriving it inside `save_note` itself, which an earlier pass at this fix did, only protects against a sub-millisecond window and nothing else. Verified end-to-end against a running app: a genuine conflict now surfaces the error with no data lost on either side, and a subsequent save after reloading succeeds normally.

## [0.22.0] - 2026-08-03
### Added
- **Android mobile UI shell.** Jodd on Android now gets a real phone layout instead of the squeezed desktop three-pane view: a single-pane stack (folders → notes → editor) that follows the system back gesture the way any other Android app does, plus a two-pane tablet layout with the folder tree in a slide-out drawer. Long-press now opens the same move/delete/pin/refetch menus that right-click opens on desktop.

### Fixed
- **Android now shows Jodd's actual icon.** Every debug install since Android bring-up was showing Tauri's generic placeholder icon instead — the real one existed but was never copied into the generated Android project.
- **Android release builds are now 16 KB page-size compatible**, closing a Google Play requirement for apps targeting Android 15+ and removing the compatibility warning every install showed.
- **"Reveal log file" now does something on Android** — Android has no file-manager "reveal" surface for a sandboxed app's own private storage, so the button now copies the log's path to the clipboard instead of failing silently.
### Added
- **About**: the About dialog now states plainly that Jodd is an independent, unofficial project with no affiliation to Apple or Google, and links out to the privacy policy and terms.

## [0.21.0] - 2026-07-31
### Added
- **Deactivate an account**: an account you are not using can be switched off from Account Settings. It disappears from the sidebar, from search, from Ask Jodd and from background sync, but nothing is deleted — its notes, folders, tags and settings all stay, and reactivating brings them straight back with no re-download. Switching off is not abrupt: anything you edited that had not reached Gmail yet keeps sending in the background, and the account only goes fully quiet once nothing is left to send. Deactivated accounts live in an **Inactive** group at the bottom of the account list, where you can reactivate or remove them.
- **Ask Jodd**: a new 💬 Ask Jodd entry in the sidebar opens an in-app chat over your own notes — ask a question in plain language (Thai works too) and get an answer with clickable citations back to the notes it used. Nothing is saved: closing the chat discards it. Each answer shows how many notes were in scope, how many were actually considered, and how many were read, so a thin result is visible rather than a mystery. Scope can be the current folder (and everything under it), the current account, or all accounts.
- **App-level LLM provider**: LLM providers can now be configured once for the whole app, in Settings, instead of per account. Accounts that don't set their own provider adopt the app default automatically; accounts can still set their own provider to override it, or explicitly turn it off. Ask Jodd always uses the app-level provider.

## [0.20.1] - 2026-07-29
### Changed
- **A few icons have colour again.** Delete is red, pinned is amber, and tags are purple — the three places where colour says what the icon means faster than its shape does. The rest stay neutral and follow the theme: colouring everything would make colour stop meaning anything.

### Fixed
- **Highlighted text in a note is no longer stripped.** 0.20.0 removed the white background some notes carry from Apple Notes or a web page — but it removed *every* background, including a highlight you applied on purpose. Only near-white backgrounds are cleared now; your highlights stay. (No highlight was actually lost: no note in a real vault had one.)

## [0.20.0] - 2026-07-29
### Added
- **Dark mode**, with a System / Light / Dark setting under Settings → Appearance. "System" follows your OS and switches with it live, without a restart; picking Light or Dark explicitly overrides the OS in either direction and is remembered between launches.

### Changed
- **New typeface, and Thai finally renders properly.** Jodd now ships IBM Plex Sans Thai and IBM Plex Mono with the app instead of borrowing whatever the system had. The previous font stack named Segoe UI, which contains no Thai at all — so on Windows, Thai text fell back to whatever the system chose. Note titles, tags and folder names with stacked Thai vowels and tone marks now have room to render without clipping.
- **Note metadata reads as a message field.** Slugs, dates, note counts and account names are set in monospace with fixed-width figures, so a note list stops shifting sideways every time a number changes.
- **New icon set.** The emoji used throughout the sidebar, menus and editor are replaced with a single set of drawn icons. Emoji rendered as a completely different set on Windows, changed the app's look depending on which machine you opened it on, and could not follow a colour theme — which is what made dark mode possible here.
- **The interface is now all English.** A few screens — Recently Deleted, the search-scope selector, the connections empty state — were still in Thai, so an English button could open a Thai screen. Thai *notes* are unaffected: Thai content, Thai search and Thai tags all work exactly as before.
- **Text is easier to read throughout.** Muted, secondary, accent, danger and success text were all measured against the surfaces they actually sit on — including hovered and selected rows, where a translucent highlight changes the background under the text — and several were too faint to meet accessibility contrast standards. They are now slightly darker.
- **The connections graph legend is clearer.** Two of its four relation colours were nearly identical, so folder and tag links looked the same. Tags are now purple and the whole legend is easier to tell apart at a glance.
- **Every node in the connections graph is now clickable.** Previously only linked notes responded; folder and tag nodes did nothing. A folder node now takes you to that folder, and a tag node filters by that tag — landing you in exactly the same place the sidebar would. They can be reached by keyboard too.
- **Truncated text shows its full value on hover.** Long note titles, folder names, tags and account names are cut off to fit, and there was no way to see the rest — including the node labels in the connections graph, which cut at 16 characters.

### Fixed
- **Dark mode is readable.** Several places rendered dark text on a dark background: the settings section headings, the Clear and Cancel button labels, text typed into Client Secret, and the folder-name prompt. The interface never declared its own text colour, so anything that didn't set one fell back to the system default black — which looked correct in light mode purely by coincidence.
- **Notes that arrived with their own formatting are readable again.** Some notes — usually ones written in Apple Notes or pasted from a web page — carry a hardcoded font and white background inside them. Those notes previously ignored the app's typeface, and in dark mode they would have appeared as bright white blocks with near-black text. They now follow the app's appearance. Text you deliberately coloured yourself is left alone, and the note's own content is never rewritten.
- **Keyboard focus is visible in one consistent style.** Two different focus rings were in use for the same kind of input; there is now one, and it stays visible in dark mode.
- **Icon-only buttons are now labelled** for screen readers, including the settings, close, edit and editor toolbar buttons.

## [0.19.0] - 2026-07-28
### Added
- **Bring your own agent CLI**: Extract and auto-link can now be driven by any headless agent CLI you already have installed — Claude Code, Codex, Qwen, Gemini, OpenCode, Aider — or a custom command you define yourself. Pick one under the account's LLM settings; "Test connection" verifies the binary actually answers before you run an extract. Existing Claude Code setups keep working with no changes. (Claude and Codex verified end-to-end.)

### Fixed
- **Re-extract** failed instantly on every attempt, before it ever reached the LLM — the note was left untouched with no visible error. It now runs as intended.
- **Re-extract** no longer looks like it did nothing on success: the new note appears at the top of Extracts and the sidebar tags update right away, without a manual refresh.

## [0.18.2] - 2026-07-26
### Fixed
- **Deleting a blank new note** no longer flashes a "delete_note" error — an unsaved draft is now discarded instantly without a round-trip.
- **Opening a folder whose notes hadn't loaded yet** (e.g. right after launch) no longer shows an empty list beside a non-zero count with a misleading "No notes in this folder". The notes now fetch immediately instead of after a delay, and a brief "Loading notes…" is shown while they arrive.

## [0.18.1] - 2026-07-22
### Changed
- **Quieter background sync**: a note you're actively editing is now pushed to Gmail once you pause typing (with a periodic safety sync), instead of every few seconds. This sharply cuts duplicate-message churn in your mailbox and the Apple Notes sync stalls that churn can trigger.

## [0.18.0] - 2026-07-21
### Added
- **Sources panel**: notes now show a "📎 Sources" list of URLs cited in the body, with a heads-up in Extract if you're about to cite something you've already extracted from elsewhere.
- **Smart Folders**: two new per-account views in the sidebar — "🔍 Orphaned" (notes nothing links to) and "🕰 Stale" (untouched 30+ days) — for spotting notes that have drifted out of your wiki.
- **Auto-link ingest**: Extract can now pull its source text from an existing note (not just pasted text), and after extracting or linking, Jodd automatically links the result to related notes and offers to add a short reference in other notes it's connected to — you review and confirm before anything else gets edited.
- **Link into wiki**: a new "🕸 Link into wiki" action on any note's right-click menu — finds and links related notes without rewriting the note itself.
- **Ingest source button** moved from a single sidebar-wide button to a 💡 button on each account, so it's always clear which account you're ingesting into.
- **jodd-mcp**: an optional read-only MCP server exposing note search and the note graph to Claude Code sessions (see `jodd-mcp/README.md`).

### Fixed
- **Citations**: URLs containing `&` (e.g. links with query parameters) weren't matched correctly for duplicate-source detection — they're decoded properly now.

## [0.17.10] - 2026-07-10
### Fixed
- **Sidebar**: a folder deleted right after its only note (both created and deleted within a couple seconds) could keep showing up in the sidebar with a "0" count for the rest of the session, even though it was fully gone from Gmail. Caused by deleting a note through a context menu that was still holding an unsynced snapshot of it. Restarting the app cleared it (fresh session), but it's fixed properly now.

## [0.17.9] - 2026-07-10
### Fixed
- **Restore**: fixed the 0.17.8 orphan-folder restore fallback — it checked a display label that could already be a synthetic "Notes" placeholder (not the note's real prior folder), so it never actually caught the case it was meant to fix. A note whose folder was deleted then restored would come back with no folder at all and vanish from the app entirely. Restore now checks the message's actual current Gmail labels after untrash instead of trusting that string.

## [0.17.8] - 2026-07-08
### Fixed
- **Recently Deleted**: a note deleted from a folder that was later deleted itself used to vanish from Recently Deleted for good, even though the message was still sitting in Gmail's own Trash — trash lookup no longer depends on the folder's Gmail label still existing.
- **Restore**: restoring a note whose original folder had been deleted now lands it back in the root "Notes" folder instead of leaving it with no folder at all.
- **Recently Deleted**: list order no longer shuffles on refresh for notes with identical timestamps.
- **Delete folder dialog**: reworded so the always-shown "must be empty" reminder doesn't read like a failed check.

## [0.17.7] - 2026-07-03
### Fixed
- **About → What's New**: clicking "What's New" always opened an empty dialog ("No release notes for this version") once the automatic first-launch popup had already fired for the running version. The manual button now always shows the current version's own release notes, independent of the once-per-upgrade "seen" bookkeeping used by the automatic popup.

## [0.17.6] - 2026-07-03
### Added
- **App Settings → Diagnostics**: optional persistent file logging, on by default, so sync issues are diagnosable after the fact (the app window doesn't show its own log). Saved to `~/Library/Application Support/jodd/logs/jodd.log`, auto-trimmed past 20 MB, with a file-size display and a "Clear log" button to reset on demand.

### Fixed
- **Review duplicates**: the dedup-review modal (and Cleanup Orphans) no longer re-scans the entire mailbox once per note — that was thousands of sequential Gmail API calls on a normal-sized account and could make the modal appear to hang indefinitely. Now scans once and looks up each note's duplicates from the result.

## [0.17.5] - 2026-07-03
### Added
- **Recently Deleted**: clicking a trashed note now shows its content (read-only) instead of a blank pane.

## [0.17.4] - 2026-07-03
### Fixed
- **Editor**: pressing Enter at the very start of the first line in a note now correctly pushes the existing text down to a new line, instead of leaving it in place and inserting a stray blank line after it.
- **Editor**: pressing Backspace to remove a blank line directly above a heading no longer demotes the heading to plain text.
- **Editor**: fixed a race where editing the note title right after editing the body (while the body edit was still pending autosave) could let a background sync overwrite the unsaved body edit and silently reset undo history.

## [0.17.3] - 2026-06-18
### Fixed
- **Local Folder (LocalFS)**: folder rename now writes the new name to disk and propagates correctly across nested subfolders.
- **Local Folder (LocalFS)**: renamed folders no longer get stuck in a `dirty_renamed` loop after a transient ENOENT error during sync.
- **Local Folder (LocalFS)**: vault path is now shown in Account Settings so you can see where your notes are stored.
- **Local Folder (LocalFS)**: deleting a note no longer wipes the whole vault when `label_id` is empty.
- **Local Folder (LocalFS)**: notes are now written to disk synchronously on save, preventing data loss on fast quit.
- **Local Folder (LocalFS)**: cascade-deleting a note now also removes orphaned pin and tags sidecars from `.meta/`.

## [0.17.2] - 2026-06-17
### Added
- **App Settings** (⚙ gear in sidebar footer) — enter your own Google OAuth credentials so Gmail sync works from the pre-built binary without a source build.
- **What's New** — release notes shown automatically on first launch after a version upgrade, and accessible from the About dialog.
- **About dialog** — version number, build date, and link to What's New; opened by clicking the version label in the sidebar footer.
- Sidebar footer now shows the app version; clicking it opens About.

## [0.17.1] - 2026-06-16
### Added
- Links to a note now update their displayed text automatically when you rename that note.

## [0.16.6] - 2026-06-15
### Changed
- Internal stability improvements.
