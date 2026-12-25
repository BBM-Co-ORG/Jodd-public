# Jodd IA Blueprint — Progressive Disclosure, Command Palette, Task Pane, Right Context Pane & P5 Contract (Phase 1)

Date: 2026-11-30 · Status: Approved 2026-11-30 · Owner: Kaiwan · Master Roadmap: [2026-11-29-master-roadmap.md](../plans/2026-11-29-master-roadmap.md)

> **Scope:** Design-only Information Architecture (IA) and cross-phase contract locking the UX, keyboard, layout, storage, CI-guard, and multi-backend rules for **Phase 2a** (Command Palette), **Phase 2b** (Interactive Task Pane + Cross-Account Today), **Phase 3** (P5 Templates + Daily Note + Global Quick Capture), and **Phase 4** (Collapsible Right Context Pane + Progressive Disclosure). No runtime code changes ship in Phase 1.

**Builds on / updates:**
- Extends [2026-11-12-sidebar-one-navigation-design.md](2026-11-12-sidebar-one-navigation-design.md) (unified Desktop/Tablet/Phone sidebar order) and [2026-11-13-all-accounts-scope-design.md](2026-11-13-all-accounts-scope-design.md) (`For ⌄` All accounts scope).
- Extends [2026-11-19-properties-tasks-views-design.md](2026-11-19-properties-tasks-views-design.md) (P1–P3: Properties, Dated tasks, Views), fulfilling its deferred task-row pane (§6.5), Today composite (§8.2), and P5 contract (§2).
- Updates the editor link shortcut in `src/lib/appHotkeys.ts` (originally recorded in `2026-10-28-ai-actions-and-agent-folders-ux-design.md` §15): `Mod+K` becomes Command Palette globally; Insert Link moves to `Mod+Shift+K`.
- Preserves every rule in [DESIGN.md](../../../DESIGN.md) and [PRODUCT.md](../../../PRODUCT.md) (noting two explicit `DESIGN.md` updates scheduled with their implementing phases: the `560px` Command Palette width exception in Phase 2a and the Views description at `DESIGN.md:394` in Phase 4).

---

## 1. Intent & Non-Negotiable Principles

Jodd has evolved from a cross-platform Apple Notes client into a personal knowledge workspace (PIM + Second Brain + AI/MCP). Adding **Command Palette**, **Interactive Task Pane / Today**, **Daily Notes & Templates**, and a **Right Context Pane** without an upfront IA blueprint would overload the sidebar, stack competing modals over the editor, and break the calm of **"The Lamplit Desk"**.

Every decision below is bound by five invariants:
1. **Round-trip fidelity first** (`PRODUCT.md` Principle 1): properties, dated tasks, daily notes, and templates are **plain text / standard HTML** in the note body. Jodd never rewrites user text silently on open, paint, or sync.
2. **Local-first, never waits** (`PRODUCT.md` Principle 2): opening Today, toggling a task, jumping via `Cmd+K`, opening Daily Note, or capturing to Inbox writes synchronously to local SQLite and updates UI immediately; remote sync stays in the background worker.
3. **Account-scoped identity & honest capabilities** (`backend/mod.rs`, Gotcha #18/#24): every row is keyed by `(account_id, uuid)`, never `uuid` alone. Backends that cannot create folders (Microsoft, permanently `writes.folders = false`) or notes locked by Apple/iCloud (`push_blocked_by_remote` or `render_loss`) degrade honestly in Rust and UI.
4. **One navigation across breakpoints** (`2026-11-12`): Desktop, Tablet (`700–1023px` / `>=1024px`), and Phone (`<700px`) share one section order, one vocabulary, and English-only UI copy (`DESIGN.md`).
5. **Lamplit Desk calm & CI guard parity**: Editor Paper (`--surface-editor`) remains the brightest surface on the desk; flat panes separate by tone and 1px borders without shadows; every new component complies with `designGuards.test.ts`, `lampGuards.test.ts`, `editorStatusColour.test.ts`, `motionGuards.test.ts`, `editorChromeGuards.test.ts`, `tokens.test.ts`, and Rust source-scan guards in `lib.rs` / `jodd-mcp/src/main.rs`.

---

## 2. Progressive Disclosure & Workspace Modules (Sidebar + Settings)

### 2.1 Four Independent Workspace Modules (Owner Ruling A2 — Wired in Phase 4)

Advanced workspace capabilities are controlled by **four independent boolean toggles** in **Settings › Workspace** (`workspace` route, positioned right after `appearance` in `SETTINGS_SECTIONS`). To avoid shipping inert switches, Phase 3 introduces `Settings › Workspace` with the active P5 settings (Daily Note & Global Quick Capture), and **Phase 4 adds the four Workspace Module toggles together with their Sidebar/Editor gating** (matching `master-roadmap.md`).

| Module key | Label in Settings | Controls (visible UI surfaces) | Default |
|---|---|---|---|
| `dailyTasks` | **Daily & Tasks** | Sidebar **Today** & **Daily Note** strip; `Today` & `Daily Note` commands in Command Palette | `true` |
| `viewsProperties` | **Views & Properties** | Sidebar **Views** fold (built-in 4 views + `__Views__` saved views); desktop `NoteEditor` **and** phone `FormatBar` `Add property` / `Due date` buttons, `<ViewPreview>`, and property authoring pickers; saved view commands in Command Palette | `true` |
| `rightPane` | **Right Context Pane** | Editor toolbar Context Pane toggle button, `Mod+Shift+\` shortcut, docked Right Context Pane (`Context` + `Ask` tabs). When **off**, Connections & Sources render in the existing bottom `ConnectionsDisclosure` and Ask Jodd opens in `AskJoddModal`. | `true` |
| `aiAgents` | **AI & Agents** | Sidebar footer `<Icon name="sparkle" /> AI` button (phone `<Icon name="sparkle" />` bottom-bar button), per-account **Agents** folder group in Sidebar, AI actions in Command Palette and context menus | `true` |

**Core rules & edge cases:**
- **TaskPane interaction with `dailyTasks` vs `viewsProperties`:** If `dailyTasks` is OFF while `viewsProperties` is ON, saved views with `Show: tasks` still open in `TaskPane` (so existing saved task views never break).
- **Module-disable fallback bounce:** Disabling `dailyTasks` while `Today` is selected, or disabling `viewsProperties` while a built-in/saved View is selected, automatically bounces selection to the current account's `Notes` folder (mirroring `Sidebar.svelte:439-446`'s `__TRASH__` bounce).
- **Hiding a module never deletes data or pauses sync.** Disabling `viewsProperties` does not delete `Notes/__Views__`, does not stop `note_props` / `task_items` derivation, and does not break `jodd-mcp`. Disabling `aiAgents` hides UI entry points without altering MCP permissions or deleting `Notes/__Agent__`.
- **Always-on core (Simple Notes mode):** Even if all four modules are turned off, Jodd stays a complete, calm Apple Notes client: `For ⌄` (when 2+ accounts), **Tags** fold, **Account folder trees**, **Recently Deleted** (where `has_trash`), **Search**, **Command Palette (`Cmd+K`)** (scoped to notes/folders/tags/core commands), and **Settings**.
- **Persistence:** Stored locally in `localStorage` (`jodd.workspace.modules` JSON object, parsed defensively with defaults in `src/lib/stores/workspaceModules.ts`). Toggles apply immediately with zero Save button (`AppearancePage.svelte` pattern); any text/path fields on `Settings › Workspace` (Phase 3 Daily Note folder / hotkey) use the standard `SectionForm` Save model (`Settings.svelte`).
- **Settings copy discipline:** Every `<p class="help">` on `Settings › Workspace` must stay `<= 110` characters; longer rationale goes inside `<details class="learn-more"><summary>Learn more</summary>...</details>` (`designGuards.test.ts` + `explicitRule.test.ts`).

### 2.2 Unified Sidebar Top-to-Bottom Order (Desktop, Tablet, Phone)

Preserves `2026-11-12` §1 and `2026-11-13` while integrating the new surfaces cleanly without pushing Account trees out of view:

1. **Pane Header**
   - Desktop / Wide Tablet: `JODD` wordmark + **Command Palette icon button** (`<Icon name="search" />`, `aria-label="Command palette"`, title `"Command palette (Cmd+K)"`) + `+` New folder + `‹` Collapse (hidden in `tabletFrame === 'column'`).
   - Phone (`<PaneHeader title="Folders">`): Command Palette / Jump icon button + Settings gear (with `.pane-dot` for duplicates).
2. **`For ⌄` Scope Picker** (`sidebar/ScopePicker.svelte`) — shown **only when 2+ active accounts** exist. Behavior unchanged (`2026-11-12` §3, `2026-11-13` §3.1): governs **Views** and **Tags** only; changing it never hijacks the open list, open note, or `$currentAccount`.
3. **Daily & Tasks Strip** (`sidebar/WorkspaceStrip.svelte`, shown when `dailyTasks` is ON) — compact 2-row block, no extra chrome header needed:
   - **Today** (`<Icon name="checkbox" />`, or a new `'calendar'` icon added to `Icon.svelte` in Phase 2b): selectable row (carries the Lamp Mark rail when active) opening the cross-account Today composite in `TaskPane` (§4). Shows an opaque count badge (`--surface-badge`) of open overdue + due-today tasks when `> 0` (`--danger` text only when overdue count `> 0`, else `--text-muted`; `tokens.test.ts` `PAIRS` extended to verify `--danger` on `--surface-badge` and `--surface-list` across all 4 looks in light & dark).
   - **Daily Note** (`<Icon name="note-plus" />` or `<Icon name="pencil" />` — existing `Icon.svelte` names): **one-shot action button** (never carries `.active` / Lamp Mark rail; clicking it opens/creates today's `YYYY-MM-DD` note, highlighting its folder and note row normally).
   - *Phone adaptation:* 48px touch rows with second-line hints (`"Due tasks and notes"`, `"Today's journal note"`).
   - *Badge state without polling leaks (Gotcha #15):* Hold `todayBadgeCount` in a dedicated store updated via `async fn` + `db_blocking` (SQLite-only) on app startup, task mutations, local note saves, `remote-changed`, and a local-midnight rollover timer — no `setInterval` tied to `Sidebar` mounting (which unmounts outside `folders` on phone).
4. **Views Fold** (shown when `viewsProperties` is ON; closed by default via `jodd.sidebar.viewsOpen`):
   - **4 built-in views** (standardized names from `viewName.ts` & `2026-11-12` §1): `Not linked`, `Untouched`, `Made with AI`, `Unreviewed`.
   - **Saved `__Views__` notes**:
     - *Single account in `For ⌄`:* lists that account's `__Views__` notes + **`+ New view`** (or `VIEWS_NEED_FOLDERS` notice on Microsoft where `writes.folders == false`).
     - ***Resolution of `For All accounts` + per-account `__Views__` tension*** (`2026-11-13` vs `2026-11-19` §8.7): when `For All accounts` is chosen, the Views fold lists saved views across all active accounts, each carrying its short opaque account badge (`--surface-badge`) so ownership is unambiguous; clicking one runs that view in its own account's scope. **`+ New view` is replaced by a one-line muted hint:** `"Pick an account in For to create a view."` (exact mirror of `2026-11-13` §3.5's tag rename/delete rule).
5. **Tags Fold** (always available; closed by default via `jodd.sidebar.tagsOpen`; capped cloud + 20-tag Thai-safe filter on Desktop/Tablet; single row opening `PhoneTagsPane` on Phone).
6. **Account Trees** (`#each $activeAccounts`):
   - Account header (chevron, look-specific key, short name, backend tag, state marks, lock icon if folders read-only, count).
   - Inline account notices (signed-out / blocked / duplicate review).
   - User folder tree (`Notes`, `Notes/Daily` if present, user subfolders). **Non-agent system workflow folders** (`__Views__`, `__Sources__`, `__Templates__`) stay out of **both** the user folder tree and the **Agents** group (`folderTree.ts::isAgentLeaf` & `Sidebar.svelte::splitRowsByAccount` must explicitly exclude `__Templates__` and `__Views__` — even when `viewsProperties` is OFF — alongside `RETIRED_WORKFLOW_FOLDERS` so they never leak into Agents).
   - **Agents group** (`__Agent__`, `__Claude__`, etc.) — shown only when `aiAgents` is ON **and** the account has agent workflow folders.
   - **Recently Deleted** — last row per account where `backend_capabilities.has_trash` is `true` (omitted on Microsoft).
7. **Footer**
   - Desktop/Tablet: Account chip (`AccountPanel`) + Footer row (`<Icon name="sparkle" /> AI` shown only when `aiAgents` is ON, Settings gear, Version label).
   - Phone `<PhoneBar>`: `New folder` · (`<Icon name="sparkle" /> AI` when `aiAgents` is ON) · `New note`.

**Invariants preserved:**
- Single Tab-stop keyboard navigation (`navRows.ts`) covers the Daily & Tasks strip (`.folder-item` / nav row), Views, Tags, and Account trees seamlessly.
- Lamp Mark 3px rail (`--accent-mark`) marks the single active item in the sidebar column (`Today`, an active View, an active Folder, or Recently Deleted — never two at once; `lampGuards.test.ts`).
- **Slate Ink Look parity:** Because `Sidebar.svelte`'s `:global([data-look='slate']) .folder-item.active` rule is component-scoped, `WorkspaceStrip.svelte` and `PhoneFolders.svelte` must include their own `:global([data-look='slate'])` active-row inversion rules (forcing badge/icon text to `--text-inverse` on inverted rows).
- Tablet `☰` danger dot rule (`2026-11-12` §7) remains unchanged.

---

## 3. Command Palette (`Cmd+K` / `Cmd+P`) — Phase 2a Contract

### 3.1 Keyboard Shortcut Contract (Owner Ruling A1)

| Action | Shortcut (macOS / Win·Linux) | Physical `e.code` | Scope & Yield Rule |
|---|---|---|---|
| **Open Command Palette** | `Cmd+K` / `Ctrl+K` *(primary)*<br>`Cmd+P` / `Ctrl+P` *(alias)* | `KeyK`, `KeyP` (`!e.altKey`, `!e.shiftKey`) | Global via `appHotkeys.ts` (`e.code`, Thai-layout safe). Active whenever `$isAuthenticated` and `!document.querySelector('dialog[open]')`. **Does NOT yield** to focused `NoteEditor` or inputs so navigation works in `< 1 s` from anywhere. While the palette modal itself is open, intercept `Mod+P` (prevent native WKWebView/WebView2 Print) and `Mod+K` (toggle close). |
| **Insert / Edit Link** *(moved)* | `Cmd+Shift+K` / `Ctrl+Shift+K` | `KeyK` + `Shift` | Scoped to `NoteEditor.svelte` (`isShortcutMod` + `e.shiftKey`). Updates `NoteEditor.svelte`, `appHotkeys.ts` doc header, Keyboard shortcuts cheatsheet, toolbar link button `title`, and unit tests. |
| **Toggle Left Sidebar** | `Cmd+\` / `Ctrl+\` | `Backslash` (`!e.altKey`, `!e.shiftKey`) | Global (desktop/wide tablet), yields when `dialog[open]`. |
| **Toggle Right Context Pane** | `Cmd+Shift+\` / `Ctrl+Shift+\` | `Backslash` + `Shift` (`!e.altKey`) | Global (when `rightPane` enabled), yields when `dialog[open]`. Avoids `Ctrl+Shift+I` (Windows WebView2 DevTools collision) and `Mod+I` (Italic). |

**`appHotkeys.ts` implementation requirements:**
- Extend key matching beyond `/^Key([A-Z])$/` to explicitly recognize `e.code === 'Backslash'` (so Thai-layout `ฃ`/`ฅ` matches reliably).
- Enforce `!e.altKey` on all `appHotkeys.ts` chords to prevent Windows `AltGr` (`Ctrl+Alt`) collisions.
- Add `!document.querySelector('dialog[open]')` check inside `runAppHotkey` so global shortcuts never fire behind an open top-layer `<Modal>`.
- Keep `Mod+Shift+J` exclusively inside `appHotkeys.ts` (wire context-aware docked `Ask` vs `AskJoddModal` inside `App.svelte`'s `ask:` callback so `appHotkeys.test.ts`'s `KeyJ` uniqueness scan stays green).
- `Mod+Shift+L` (Make a note with AI), `Mod+N` (New note), `Mod+F` (Find in note), and `Mod+A` (Select all in NoteList) remain untouched.

### 3.2 UI Shell, Accessibility & Interaction

- **Modal Ownership (`designGuards.test.ts`):** Command Palette **must render inside `<Modal>`** (the sole component permitted to call `showModal()` or declare `role="dialog"`). Add an explicit **`size="palette"`** variant to `Modal.svelte` that:
  - Suppresses `<header class="head">` (the palette search box is the top element, with an `aria-label="Command palette"` on the `<dialog>`).
  - Removes default `.body` padding and `.body` `overflow-y: auto` so **only** `#palette-results` scrolls (zero nested scrollbars; `Modal.svelte` still satisfies the `max-height` + `overflow-y` guard).
  - Positions top-aligned on desktop/tablet (`max-width: min(560px, calc(100vw - 32px))` — documented in `DESIGN.md` as the explicit Command Palette width exception alongside `480px` dialogs) and uses `phone="sheet"` on Android phone.
- **Surface & Tokens:** `--surface-panel`, `--shadow-modal`, `--radius-lg`, `--scrim`. Search input declares an explicit `background: var(--surface-panel)` in its base state (form-control theming guard) and uses `--ring-focus` (`--focus` blue).
- **ARIA & Keyboard:**
  - Input: `role="combobox"`, `aria-expanded="true"`, `aria-controls="palette-results"`, `aria-activedescendant`, `placeholder="Jump to note, view, folder, or command…"`.
  - List: `role="listbox"`, grouped with `role="group"` headers (`--size-xs`, uppercase Section Label).
  - Navigation: `ArrowDown` / `ArrowUp` (wraps cleanly), `Home` / `End`, `Enter` executes active row, `Escape` closes and restores focus to the exact prior element/caret.
  - Mouse hover highlights row without stealing keyboard focus until clicked.
- **Zero-query State (instant orientation):**
  1. **Recent notes** (up to 5 recently opened notes in this session, keyed by `(account_id, uuid)`, showing opaque account badge if 2+ active accounts).
  2. **Quick actions** (filtered by enabled Workspace Modules): `Open Today`, `Open Daily Note`, `New note`, `New note from template…`, `Toggle Context Pane`, `Ask Jodd…`, `Make a note with AI…`, `Open Settings`.
- **Search & Prefix Modes:**
  - **Default (no prefix):** searches across **Notes** (via `search_palette`), **Views** (built-in + saved `__Views__`), **Folders**, **Tags**, and **Commands** simultaneously, ranked: exact command/view/folder prefix match → note title match → note body FTS5 match.
  - **Optional prefixes:** `>` commands only · `#` tags only · `/` folders only.
  - **Thai safety:** `line-height: var(--leading)` (`1.5`) on every row; substring matching works from 1 Thai character upward without breaking tone marks.

### 3.3 Lightweight Backend Search Command (`search_palette`)

`Db::search_notes` today returns up to 200 full `body_html` payloads synchronously on the command thread and `< 3`-char queries `LIKE` over raw HTML markup. Phase 2a introduces a dedicated async command:

```rust
#[derive(Serialize, Clone, Debug)]
pub struct PaletteNoteHit {
    pub account_id: String,
    pub uuid: String,
    pub title: String,
    pub label: String,
    pub snippet: String,       // plain text <= 120 chars, HTML stripped
    pub modified_ms: i64,
    pub pinned: bool,
}
```

- **Command:** `async fn search_palette(query: String, limit: Option<usize>) -> Result<Vec<PaletteNoteHit>, String>` via `db_blocking` (non-blocking, satisfies `commands_the_ui_polls_do_their_database_work_off_the_main_thread`). Invoked with literal `'search_palette'` (`dynamic_invocations_are_the_known_ones_only`).
- **Scope:** All active accounts (excluding `hidden_account_ids`, `sync_state = 'deleted_pending'`, `IS_A_VIEW_SQL`, and `IS_A_TEMPLATE_SQL`).
- **Ranking:** Title exact/prefix match → title substring match → FTS5 `notes_fts` trigram body/folder match (for `>= 3` chars) or tag-stripped plain-text check (for `< 3` chars — never matching raw HTML attributes), capped at `limit.unwrap_or(25).min(50)`.
- **Context Handoff (Gotcha #28):** Opening a note from Command Palette runs the exact synchronous context-handoff path (`2026-11-13` §3.4) so `$currentAccount` and `$selectedNote` update in the same reactive turn.

---

## 4. Interactive Task Pane & Cross-Account Today View — Phase 2b Contract

### 4.1 Role, Pane Placement & Navigation State

When the user opens **Today** or any saved view with `Show: tasks`, the **middle pane** renders **`TaskPane.svelte`** instead of the note-grouped `NoteList.svelte`.
- **Desktop / Tablet:** Left = Sidebar · Middle = **TaskPane** (individual interactive task rows) · Right = `NoteEditor` showing the selected task's source note. Clicking a task's checkbox or due chip mutates the task inline **without switching away from the Task Pane**; clicking the task's text (or pressing `Enter`) selects and opens its source note in `NoteEditor`.
- **Phone (`< 700px`):** `TaskPane` renders inside the `list` pane. Checkboxes and due-date reschedule buttons have `>= 48px` touch targets and act in place; tapping the task label navigates forward to the `note` pane (Android Back returns to `TaskPane`).
- **Zero duplication with Right Pane (Owner Ruling A4):** Tasks live exclusively in the middle `TaskPane` (and inline inside notes in `NoteEditor`), never duplicated as a 3rd tab in the Right Context Pane.
- **Store & Selection Wiring:**
  - Add `'today'` to `SmartSelection` / `viewSnapshot()` (`stores/notes.ts`) and `listView.ts`.
  - Keep `Today`'s scope independent of `For ⌄`: `Today` opens with **`All accounts`** by default (with a compact header scope toggle to narrow to a single account when 2+ active accounts exist), matching `2026-11-13` §7's invariant that an all-accounts view snapshot excludes `account` so clicking a task from another account switches `$currentAccount` synchronously without cancelling/blanking `Today`.
  - Preserve raw `TaskRow[]` plus `viewErrors`, `viewNotices`, and `truncated` in `viewsStore.ts` (instead of discarding raw rows inside `viewListing()`), and render `NoteList`'s error, notice, and `Showing first 200+ tasks.` banners at the top of `TaskPane.svelte` for saved `Show: tasks` views.
- **Lamp Mark & Slate Ink Guard:**
  - Key `TaskPane`'s active row (`.active`) on **`(account_id, uuid, idx)`** — never on `$selectedNote.uuid` alone — so multiple tasks from the same note never light multiple Lamp Mark rails simultaneously (`DESIGN.md` Lamp Marks Here Rule).
  - Add `:global([data-look='slate'])` active-row inversion rules to `TaskPane.svelte` (and `NoteList.svelte:1210-1216`) forcing `.view-due[data-due='today']` and `[data-due='overdue']` to `color: var(--text-inverse)` on inverted rows so `--accent-action` (`#161616`) never disappears at 1:1 contrast on Slate Ink.

### 4.2 Cross-Account Today Composite (`Today`)

Resolves the 2026-11-19 owner decision (`2026-11-19` §8.2 L265–268: a note's own `Due:` stays out of `Show: tasks`, and Today combines both cleanly):

- **Account scope:** Defaults to **All active accounts** (`accounts_in_scope`: includes active/signed-out/blocked accounts whose notes live locally; excludes `Draining` / `Inactive`). Header includes a compact scope toggle (`All accounts` / single account) when 2+ active accounts exist.
- **Exclusions:** `deleted_pending` notes, `__Views__` notes (`NOT_A_VIEW_SQL`), and `__Templates__` notes (`NOT_A_TEMPLATE_SQL`).
- **Three sections (using `--size-xs` uppercase Section Label headers):**
  1. **Overdue** — open `task_items` (`done = 0 AND due < today`), sorted `due ASC, title ASC, idx ASC`.
  2. **Due today** — open `task_items` (`done = 0 AND due = today`), sorted `title ASC, idx ASC`.
  3. **Notes due today** — notes carrying property `Due:` (`note_props.key = 'due' AND value_date <= today`), sorted `value_date ASC, modified_ms DESC`. Rendered as note rows (no fake checkbox!), showing their `Due:` badge and opaque account badge; clicking opens the note.
- **Header filter chips:** `Today` (default: Overdue + Due today + Notes due today) · `Upcoming` (next 7 days tasks) · `Completed` (tasks checked off / `done = 1 AND due <= today` for quick undo).
- **Row anatomy (Task row):**
  - Left: accessible checkbox (`28px` desktop / `48px` phone hit area; if `!row.writable`, disabled with lock icon + accessible reason + secondary **"Copy to new note"** action mirroring `NoteEditor.svelte:3054-3067` so the user is never dead-ended on an unwritable iCloud note).
  - Center: task text (`--size` 13px, `line-height: 1.5` Thai-safe, struck-through + `--text-muted` when done), subtle metadata line beneath: source note title + folder + opaque account badge (`--surface-badge`, when cross-account).
  - Right: clickable **due date pill** (`Overdue` in `--danger`, `Today` in `--accent-action`, future in `--text-secondary`, done in `--text-muted` — matching `DESIGN.md` inline semantic highlights; disabled when `!row.writable`).

### 4.3 Inline Task Actions

1. **Toggle done (`toggle_task_item`):**
   - Optimistic flip in `TaskPane` store immediately; rolls back with an error toast if Rust refuses.
2. **Quick Reschedule Popover (`reschedule_task_item`):**
   - Triggered by clicking the due-date pill (or pressing `D` on a focused task row); rendered via `<Popover>` (anchored menu on desktop/tablet, bottom sheet on phone).
   - Presets (each shows its resolved date beside the English label):
     - **Today** (`today`)
     - **Tomorrow** (`today + 1d`)
     - **Next week** (next Monday; if today is Monday, `today + 7d`)
     - **Pick date…** (native `<input type="date">` / existing date picker)
     - **Clear date** (removes the due token from the task row)
   - Writes canonical `📅 YYYY-MM-DD` (replaces existing `📅 YYYY-MM-DD` or `due: YYYY-MM-DD` token in place if present, else appends ` 📅 YYYY-MM-DD` at the end of the task row's text; `Clear date` strips the token cleanly without leaving trailing double spaces).
3. **Open source note:** Clicking the task text or source-note link opens `(account_id, uuid)` in `NoteEditor` and sets `$currentAccount` synchronously (Gotcha #28).

### 4.4 Rust Shared Mutation Engine & Safety Invariants (App + MCP Parity)

Phase 2b closes the structural gaps identified during Stage 0 & audit:

1. **Hoist `set_checkbox_state` into `jodd_lib` (`src-tauri/src/tasks.rs`)** and implement **`set_task_due(body_html: &str, index: usize, due: Option<NaiveDate>) -> Result<String, TaskEditError>`** beside it using the exact same single-pass byte-surgical HTML scan:
   - Never re-serializes the full HTML DOM (preserving Apple Notes markup, entities, styles, attachments, and `list_tasks` / `set_task_state` indices byte-identically).
   - Both Tauri commands and `jodd-mcp` call the exact same `jodd_lib::tasks` functions.
2. **Non-negotiable write guards (enforced in Rust BEFORE SQLite):**
   - **Account active & capability:** `resolve_active_account` + `refuse_write(kind, Write::Notes)` (blocks `Inactive` accounts and any future read-only backend before dirtying SQLite, Gotcha #2/#14). Extend `lib.rs::every_guarded_command_declares_the_right_write_kind` (`lib.rs:3616-3708`) to include `view_commands.rs` (or place task mutation commands in `note_commands.rs`, already scanned!).
   - **Per-note remote writability lock (Gotcha #24):** Refuse before `apply_local_edit_versioned` whenever **`existing.push_blocked_by_remote || db.render_loss(&account_id, &uuid).is_some()`** (logical **OR**, since `apply_local_edit` clears `push_blocked_by_remote` and `reconcile_one_db` populates `note_render_loss` on pull for `Locked`, `DoesNotRoundTrip`, `InlineObjects`, `LayersDoNotRoundTrip`). *Explicit limitation:* `Unwritable::CarriesCrdtIdentity` and `Unwritable::RunsDoNotCoverText` have `render_loss == None` (`compose.rs:811-819`), so before a push attempt they behave identically to `NoteEditor` (allowed locally, then lazily locked by the sync worker via `push_blocked_by_remote = 1` if CloudKit refuses, preserving local-first non-blocking writes without parsing raw CloudKit blobs on UI read).
   - **Stale-index & concurrent-writer safety:** Require `expect_text: String` + run inside `apply_local_edit_versioned` CAS retry loop (`local_version`), re-parsing tasks on retry and refusing if the task row at `index` no longer matches `expect_text`.
   - **LocalFs push & NoteEditor sync without false conflict (Gotcha #6 & #41):**
     - Before mutating a task whose `(account_id, uuid)` is currently open in `NoteEditor`, **flush any pending `NoteEditor` edit (`hasPendingEdit`)** first so the DB carries the user's latest keystrokes.
     - After SQLite commit, run `push_localfs_now` on LocalFs accounts (matching `note_commands.rs:146`) and return the updated `SavedNote` (`body_html`, `local_version`).
     - Frontend patches `$selectedNote` **and** synchronizes `NoteEditor`'s `lastPushedBody` / `lastRemoteBody` (same-turn echo handshake) so `shouldRenderExternalBody` never triggers a false *"Edited on another device"* notice on the user's own checkbox click.
3. **Extended `TaskRow` & Cross-Account Queries:**
   - Extend `views::run::TaskRow` with `account_id: String`, `local_version: i64`, `depth: usize`, `writable: bool`, `unwritable_reason: Option<String>`.
   - Add `Db::run_today(account_ids: &[String], today: NaiveDate) -> SqlResult<TodayResult>` (returns `{ overdue: Vec<TaskRow>, due_today: Vec<TaskRow>, notes_due: Vec<TodayNoteRow>, upcoming_count: u32 }`).
   - Add `async fn` + `db_blocking` Tauri commands: `run_today_view`, `toggle_task_item`, `reschedule_task_item`.
4. **MCP Parity (`jodd-mcp`):**
   - `list_tasks` accepts optional `account_id` (omitted = all active accounts, enforcing each account's `hidden_folders` via `load_scope_for_read()` + `folder_scope::matches`, Gotcha #33).
   - `query_notes` accepts optional `account_id` for inline `lines` queries (when `view` is passed, `account_id` remains required to avoid ambiguous same-named views across accounts).
   - Add `today_summary(account_id?, include_upcoming?)` reading the same `Db::run_today` filtered by `hidden_folders` via `load_scope_for_read()`.
   - Add `set_task_due(account_id, uuid, index, due, expect_text)` (write-allowlist gated via `scope::folder_allowed`, calling shared `jodd_lib::tasks::set_task_due`).
   - Update `every_tool_is_classified_and_every_read_tool_filters_hidden_folders` (`jodd-mcp/src/main.rs:905-923`) and rebuild/atomically reinstall `~/.local/bin/jodd-mcp`.

---

## 5. Collapsible Right Context Pane — Phase 4 Contract

### 5.1 Responsive Layout & Unified Breakpoints

Desktop expands from 3 flat panes to **3 + 1 collapsible flat panes** using one unified **`1024px`** wide threshold (matching `ANDROID_TABLET_WIDE_BREAKPOINT = 1024` in `viewport.ts`):

| Viewport / Platform | Right Context Pane Behavior | Editor Protection & Overlay Rules |
|---|---|---|
| **Desktop (`>= 1024px`)** | 4th in-flow pane on the right of `NoteEditor`, default width `280px` (clamped `[240, 420]`, resizable via 5px `.resizer`). **Closed by default** (`jodd.rightPane.open = false`, width persisted in `jodd.rightPane.width`). | If `viewportWidth - sidebarWidth - noteListWidth - rightPaneWidth < 420`, clamp `rightPaneWidth` down to `240px` first; if editor would still be `< 420px`, open as right-side overlay drawer instead of squeezing `NoteEditor`. |
| **Wide Tablet (`$isAndroid && >= 1024px`)** | 4th in-flow pane inside `<TabletChrome>`'s `.tablet-panes` (`260px` fixed width), closed by default. | Auto-collapses the left sidebar column if having both open would leave editor `< 420px`. |
| **Narrow Desktop (`< 1024px`) & Portrait Tablet (`700–1023px`)** | Right-side overlay drawer (`280px`, `--z-drawer`, `--scrim`, `--shadow-menu`). Uses its own overlay ID (`'right-drawer'`) mutually exclusive with TabletChrome's left `'drawer'` (`pushOverlay` closes the opposite drawer first). `Escape` or Android Back closes. | Zero squeeze on `NoteEditor`. |
| **Phone (`< 700px`)** | `<Modal phone="sheet">` / `<Modal phone="page">` opened from Note header `⋯` menu (`Context & Ask`). | Preserves single-pane phone stack & hardware Back. |

### 5.2 Lamplit Desk Visual Contract (`DESIGN.md` Alignment)

- **Surface:** `--surface-list` (`#faf6ed` light / `#1f1b17` dark; follows each Look's `--surface-list` in Field Instrument, Midnight Line, Slate Ink). This preserves the Lamplit Desk rule: **Editor Paper (`--surface-editor`) stays the brightest surface on the desk**, framed gently by List Paper on both sides when the Context Pane is open.
- **Separation:** `1px solid var(--border-subtle)` left border when docked; **zero `box-shadow`** (The Floating-Only Shadow Rule). Overlay drawer mode uses `--shadow-menu` because it floats.
- **Motion:** Width/slide transition uses `var(--dur-move)` + `var(--ease-out)` (0ms under `prefers-reduced-motion`).
- **Trigger:** Icon button in `NoteEditor`'s `.toolbar-right` cluster (beside `⋯`, `min-height: var(--hit-target-desktop)` 28px, `aria-label="Toggle context pane"`, `aria-pressed={rightPaneOpen}`, title `"Context pane (Cmd+Shift+\\)"`). Hidden when `rightPane` module is OFF.
- **NoteEditor container safety (`editorChromeGuards.test.ts`):** Neither `.editor-pane` nor `.right-context-pane` sets `container-type`, preserving `position: fixed` caret overlays (`LinkChip`, `PropertyPicker`, etc.).

### 5.3 Two-Tab Structure (Owner Ruling A4)

Header of `RightContextPane.svelte` has a compact 2-tab segmented control (`role="tablist"`, `aria-label="Note context"`), persisted in `jodd.rightPane.tab` (`'context' | 'ask'`), plus a `Close` icon button:

1. **`Context` tab (default)** — everything structurally connected to the currently open note:
   - **Outline:** Live heading hierarchy (`H1`/`H2`/`H3`) extracted from the open note's DOM (`src/lib/editor/outline.ts`). Indented by heading level; clicking smoothly scrolls the heading into view and focuses the editor. Omitted cleanly (or collapsed) if the note has 0 headings.
   - **Connections:** Outgoing links (`→ Links to`) and backlinks (`← Linked from`) from `note_connections`, plus an **`Open graph…`** button opening the existing `600×400` SVG `<Modal>` radial graph (which requires wide horizontal space).
   - **Sources:** Cited URLs and `Derived from [[…]]` source notes (`SourceList.svelte`).
   - *Progressive disclosure fallback:* When `rightPane` module is OFF, the existing bottom `ConnectionsDisclosure.svelte` renders under `.editor-body` unchanged. When `rightPane` is ON, the bottom disclosure is suppressed so Connections/Sources are never shown twice (One Voice discipline).
2. **`Ask` tab** — synthesize without covering the note:
   - Docked version of `AskJoddModal`'s conversation pane, defaulting to **`This note`** scope (with quick scope pills: `This note` · `This folder` · `All notes`).
   - Reuses the exact same Rust Ask pipeline, outbound privacy masking, and clickable `.cite-chip` (`jodd:open-note`) navigation.
   - Header includes an **`Expand`** icon button (`aria-label="Open full Ask Jodd window"`) that hands the current thread directly into `AskJoddModal` (with the 220px `AskHistory` rail).
   - `Mod+Shift+J`: handled inside `App.svelte`'s existing `ask:` callback — when `rightPane` is ON and viewport is `>= 1024px` (docked mode), opens the Right Pane directly to the `Ask` tab and focuses the prompt input; otherwise opens `AskJoddModal` as today.

---

## 6. P5 Contract — Templates, Daily Note & Desktop Global Quick Capture (Phase 3)

### 6.1 Templates (`Notes/__Templates__`) — Owner Ruling A3

- **Storage:** Ordinary notes inside **`Notes/__Templates__`** (auto-classified `system_workflow` by `derive_workflow_kind`, Gotcha #4).
- **Query-time exclusion invariant (no stale rows on move/rename):**
  - Always derive `task_items` and `note_props` normally on every note (because `move_notes_batch` and `rename_subtree_tx` update `notes.label` without re-running `reconcile_props_and_tasks_conn`).
  - Enforce **`NOT_A_TEMPLATE_SQL`** (alongside **`NOT_A_VIEW_SQL`**) at **every** query surface: `views/run.rs` (`run_view`, `run_today`, `property_vocabulary`), `db/search.rs` (`list_notes_with_checkboxes` backing MCP `list_tasks`, `list_orphaned_notes`, `list_stale_notes`, `list_extract_notes`, `search_palette`), and `db/trust.rs` (`unreviewed_candidates_conn`). This simultaneously closes today's gap where `db/search.rs` & `db/trust.rs` lacked `NOT_A_VIEW_SQL` and guarantees unchecked tasks inside templates (`- [ ] Review agenda 📅 {{date}}`) never pollute Today, Views, or MCP `list_tasks` — even if a note is moved into or out of `__Templates__`.
  - Exclude `__Templates__` (and `__Views__`) from `folderTree.ts::isAgentLeaf` & `Sidebar.svelte::splitRowsByAccount` so they never appear in the **Agents** group.
- **Template Variables (plain text, expanded once at instantiation — never retroactively):**

| Token | Expanded Value | Notes |
|---|---|---|
| `{{date}}` | `YYYY-MM-DD` | Device local date (matches P1/P2 ISO date format) |
| `{{time}}` | `HH:MM` | Device local 24-hour time |
| `{{weekday}}` | `Monday` .. `Sunday` | English weekday name |
| `{{title}}` | Target note title | For Daily Note, equals `YYYY-MM-DD` |

- **Property block & round-trip rules:**
  - If the template's body starts with a `Key: value` property block (line 0 of cached body), expanding `{{date}}` / `{{title}}` inside property values produces a valid P1 property block immediately on creation.
  - **iCloud tags (Gotcha #38):** Templates must not assume plain `#word` text creates an Apple iCloud hashtag; prefer P1 properties (`Type: meeting`) or `Keywords:` lines when targeting iCloud accounts.
  - **Microsoft (`writes.folders = false`) degradation:** Cannot auto-create `Notes/__Templates__`. Creating/managing templates on a Microsoft account is disabled with the honest message `"Templates need an account that can create folders."` However, **applying** any existing template (from another writable account, or from a `Notes/__Templates__` folder created manually in Notes.app) to create a new note in Microsoft **works normally** (`writes.notes = true`).
- **Entry points:**
  - Command Palette (`Cmd+K` → `New note from template…` or directly typing a template name).
  - Note list `+` New note dropdown/long-press (`New blank note` / `From template…`).
  - `Settings › Workspace` → `Manage templates` (opens `Notes/__Templates__` or template list).

### 6.2 Daily Note (`Notes/Daily` + `YYYY-MM-DD`) — Owner Ruling A3

- **Storage:** User-visible folder **`Notes/Daily`** (NOT `__Daily__`, so Daily Notes remain browsable directly in Apple Notes on iPhone/Mac alongside regular folders).
- **Flat folder rule (Gotcha #48):** Notes sit directly under the configured Daily folder (e.g. `Notes/Daily`), titled strictly **`YYYY-MM-DD`** (e.g. `2026-11-30`). **Never** auto-create `YYYY/MM` or `YYYY-MM` subfolders (avoids Gmail `/` vs `-` label 409 clashes and unnecessary folder nesting).
- **Configuration (`Settings › Workspace`):**
  - **Account:** defaults to the first active account with `writes.folders = true` (falling back to the first active account with `writes.notes = true` if only Microsoft exists).
  - **Folder:** defaults to `Notes/Daily` on accounts with `writes.folders = true`, or `Notes` root (or any existing folder chosen by the user) on Microsoft (`writes.folders = false`).
  - **Daily template (optional):** pick any template from `Notes/__Templates__` (default: none — blank note titled `YYYY-MM-DD`).
- **Idempotent Open-or-Create (`open_or_create_daily_note`):**
  1. Enforce `resolve_active_account` + `refuse_write(kind, Write::Notes)` always.
  2. Compute device local `today = YYYY-MM-DD`.
  3. Query local SQLite in `(target_account_id, target_folder)` for any non-deleted note (`sync_state != 'deleted_pending'`) with trimmed `title == today`.
  4. **If found:** return that note immediately; UI switches `$currentAccount` synchronously (Gotcha #28) and opens it.
  5. **If not found:** if `db.get_folder(&target_account_id, &target_folder)` is `None`, enforce `refuse_write(kind, Write::Folders)` (matching `jodd-mcp/src/write.rs:130-134` so existing folders work on folder-restricted accounts) + Gmail `/` vs `-` clash check (Gotcha #48) and create `target_folder` locally via `create_folder_local_new`. Render optional Daily template with `{{date}}`/`{{time}}`/`{{weekday}}`/`{{title}}`, persist locally via SQLite (`sync_state = 'dirty'`), call `push_localfs_now` if LocalFs (`note_commands.rs:146`), and return the new note immediately. Background worker syncs it to Apple Notes/cloud.
  - **No duplicate race:** clicking Daily Note twice rapidly hits step 4 on the second click because step 5 commits synchronously to SQLite before returning.
  - **Rust CI guard:** Register `open_or_create_daily_note` (and `daily_commands.rs`, or place in `note_commands.rs`) in `lib.rs::every_guarded_command_declares_the_right_write_kind`.

### 6.3 Desktop Global Quick Capture (OS-Wide Hotkey → Inbox)

- **Platform & Cargo gating:** Desktop only (macOS & Windows). Add `tauri-plugin-global-shortcut` strictly under **`[target.'cfg(not(target_os = "android"))'.dependencies]`** in `src-tauri/Cargo.toml` so Android builds stay unaffected. Android continues using OS **Share to Jodd** (`CaptureSheet`).
- **Hotkey:** Configurable in `Settings › Workspace` (opt-in toggle, default chord `Cmd+Shift+Space` / `Ctrl+Shift+Space`). If the OS or another app already holds the shortcut, surface a clear inline error in Settings (never fail silently).
- **Flow:** Pressing the global hotkey brings up Jodd's lightweight capture sheet (reusing existing `CaptureSheet` + `save_text_note` / `append_text_note` in `capture_commands.rs`, adding `push_localfs_now` on LocalFs so local vaults flush promptly) pre-targeted to `Notes/Inbox` (or `Notes` root on Microsoft), lets the user jot text/link + `Cmd+Enter` to save locally to SQLite in `< 50 ms`, and returns focus cleanly.

---

## 7. Just-in-Time Refactor & Hot-File Ownership Map (Phase 2a–4)

Hot files today: `NoteEditor.svelte` (6,452 LOC), `Sidebar.svelte` (2,937 LOC), `App.svelte` (1,907 LOC), `NoteList.svelte` (1,329 LOC). To uphold the single-owner rule across Phases 2a–4 and avoid giant risky rewrites, refactors land **just-in-time** with each phase — aligned 1:1 with `master-roadmap.md`:

| Phase | New Modules / Files | Bounded Edits to Hot Files (1 owner each) | Guard & Doc Maintenance |
|---|---|---|---|
| **2a (Command Palette)** | `src/lib/components/CommandPalette.svelte`, `src/lib/palette/` (`actions.ts`, `search.ts`), Rust `search_palette` in `listing_commands.rs` + `db/search.rs` | `Modal.svelte` (`size="palette"`), `appHotkeys.ts` (`Mod+K`/`Mod+P`, `Backslash`, `!altKey`, `dialog[open]`), `App.svelte` (mount `<CommandPalette>`), `NoteEditor.svelte` (`Mod+K` → `Mod+Shift+K` only) | Update `appHotkeys.test.ts`, document `560px` palette exception in `DESIGN.md:311` |
| **2b (Task Pane + Today)** | `src/lib/components/TaskPane.svelte`, `src/lib/tasks/` (`today.ts`, `reschedule.ts`), Rust `tasks.rs` (`set_checkbox_state`, `set_task_due`), `views/run.rs` (`run_today`), `view_commands.rs` / `note_commands.rs`, `jodd-mcp` parity | `App.svelte` (middle pane switches between `NoteList` and `TaskPane`), `Sidebar.svelte` + `PhoneFolders.svelte` (`Today` entry), `NoteEditor.svelte` (flush + echo handshake on open-note task edit), `viewsStore.ts` (keep raw `TaskRow[]` + errors/notices/truncated) | Update `lib.rs:3616-3708` write-kind guard, `jodd-mcp` tool classification guard, `tokens.test.ts` (`--danger` badge/list), `NoteList` + `TaskPane` Slate Ink due-pill contrast, `set_task_state` index parity & `push_blocked_by_remote \|\| render_loss` tests |
| **3 (P5 Daily + Templates + Capture)** | `src/lib/components/settings/WorkspacePage.svelte` (P5 settings only — no inert toggles), `src/lib/components/sidebar/WorkspaceStrip.svelte`, Rust `src-tauri/src/templates.rs`, `daily_commands.rs` (or `note_commands.rs`) | `Settings.svelte` + `route.ts` (`workspace` route), `Sidebar.svelte` + `PhoneFolders.svelte` (delegate strip to `WorkspaceStrip.svelte`, exclude `__Templates__`/`__Views__` from Agents), `db.rs` / `db/search.rs` / `db/trust.rs` (`NOT_A_TEMPLATE_SQL` + `NOT_A_VIEW_SQL`), `Cargo.toml` (non-Android `tauri-plugin-global-shortcut`) | Update `lib.rs` write-kind guard, `designGuards.test.ts` (`<= 110` char `.help`), `explicitRule.test.ts`, Slate Ink active rules in `WorkspaceStrip.svelte` & `PhoneFolders.svelte` |
| **4 (Right Context Pane + Progressive Disclosure)** | `src/lib/components/RightContextPane.svelte`, `src/lib/components/context/` (`OutlinePanel.svelte`, `ContextPanel.svelte`, `AskDockedPanel.svelte`), `src/lib/editor/outline.ts`, `src/lib/stores/workspaceModules.ts` | `App.svelte` + `TabletChrome.svelte` (4th collapsible pane at `>= 1024px`, `'right-drawer'` overlay mutual exclusion), `NoteEditor.svelte` + `FormatBar.svelte` (toolbar toggle button, conditional `ConnectionsDisclosure`, `viewsProperties` gating), `Sidebar.svelte` + `PhoneFolders.svelte` + `WorkspacePage.svelte` (wire 4 Workspace Module toggles + disable fallback bounces) | Add `context/` to `designGuards.test.ts::COMPONENT_DIRS`; verify `tokens.test.ts`, `lampGuards.test.ts`, `motionGuards.test.ts`, `editorChromeGuards.test.ts` across all 4 Looks; update `DESIGN.md:394` Views copy |

---

## 8. Compliance Matrix (`DESIGN.md`, CI Guards & `GOTCHAS.md`)

| Constraint Source | Specific Rule | How Phase 1 Blueprint Satisfies It |
|---|---|---|
| `DESIGN.md` — Lamplit Desk | Editor is brightest surface; flat panes separated by tone & 1px border | Right Context Pane uses `--surface-list` + `1px solid var(--border-subtle)`, zero shadow when docked |
| `DESIGN.md` — Two Ambers / Meaningful Colour / Touched Amber | Lamp Amber never carries text; red for failures/overdue only; editor chrome amber only for agent/other-device touch | Today overdue badge uses `--danger` only when overdue > 0 (audited in `tokens.test.ts`); due pills reuse documented inline semantic colors; no new amber editor chrome states |
| `DESIGN.md` — All 4 Looks (incl. Slate Ink) | Every look holds contrast & selection semantics | Explicit `:global([data-look='slate'])` inversion rules in `WorkspaceStrip`, `PhoneFolders`, `TaskPane`, and `NoteList` due pills (`--text-inverse` on active rows) |
| `DESIGN.md` — Thai Floor / Seven Sizes / Loaded Weights | `line-height >= 1.5` for user text; 7 size tokens; 400/600/700 tokens only | Command Palette, TaskPane, Outline, and Workspace Strip use `--leading` (`1.5`), `--size-*`, `--weight-*` |
| `designGuards.test.ts` | Only `Modal.svelte` calls `showModal()` or uses `role="dialog"`; zero raw `rgba()`; explicit input `background`; English-only UI; `<Icon>` names valid; `COMPONENT_DIRS` coverage | Command Palette uses `<Modal size="palette">`; all popovers use `<Popover>`; valid `Icon.svelte` names only (`checkbox`, `note-plus`/`pencil`, `sparkle`, `search`); new subdirectories added to `COMPONENT_DIRS`; zero Thai strings in UI copy |
| `lampGuards.test.ts` | One 3px `--accent-mark` rail per column | Sidebar `Today` shares the single active-row rail (`Daily Note` is a one-shot button, never `.active`); `TaskPane` keys `.active` on `(account_id, uuid, idx)` |
| `editorChromeGuards.test.ts` | Desktop hit targets `>= 28px`; no `container-type` on editor pane | Toolbar toggle button `>= 28px`; neither editor nor right pane sets `container-type` |
| `lib.rs` & `jodd-mcp` source-scan guards | `every_guarded_command_declares_the_right_write_kind`; `commands_the_ui_polls_do_their_database_work_off_the_main_thread`; `dynamic_invocations_are_the_known_ones_only`; `every_tool_is_classified_and_every_read_tool_filters_hidden_folders` | Every new command uses literal `invoke`, `async fn` + `db_blocking` for read/polled queries, explicit `refuse_write` registered in `lib.rs`, and `load_scope_for_read()` in `jodd-mcp` |
| `GOTCHAS.md` #4, #9, #48 | `__name__` auto-derived `system_workflow`; avoid Gmail `/` vs `-` label clash | Templates in `Notes/__Templates__` (excluded from Agents & queries via `NOT_A_TEMPLATE_SQL`); Daily Notes in flat `Notes/Daily` titled `YYYY-MM-DD` (never `YYYY/MM`) |
| `GOTCHAS.md` #6, #15, #28, #41 | Worker/task updates reach UI; SQLite-only UI queries; synchronous account switch; no false conflict on own edit | Flush `NoteEditor` + echo-sync `lastPushedBody`/`lastRemoteBody` on task mutation; event + midnight-timer `todayBadgeCount` store; cross-account opens switch `$currentAccount` synchronously |
| `GOTCHAS.md` #24, #38 | iCloud per-note refusals (`Unwritable::*`); iCloud tags are `InlineObjects` | Rust checks `push_blocked_by_remote \|\| render_loss.is_some()` before task writes; UI disables unwritable checkboxes + offers "Copy to new note"; templates avoid assuming `#word` creates iCloud tags |
| `GOTCHAS.md` #33 | Ask, DB, and MCP folder scope parity (`folder_scope::matches`, deny-by-default) | Cross-account MCP `list_tasks` / `query_notes` (lines) / `today_summary` apply each account's `hidden_folders` via `load_scope_for_read()` + `folder_scope::matches`; `set_task_due` stays write-allowlist gated |

---

## 9. Exit Criteria & Phase Handoff

**Phase 1 Exit Criteria (Master Roadmap):**
- [x] All 4 owner IA rulings (A1–A4) resolved and encoded.
- [x] Audited against `DESIGN.md`, `PRODUCT.md`, `GOTCHAS.md`, prior specs (`2026-11-12`, `2026-11-13`, `2026-11-19`), and Rust/Frontend CI guard suites — all 13 findings resolved in-spec.
- [x] Approved by owner (`Kaiwan`, 2026-11-30) → committed on `phase1/ia-blueprint` and merged `--no-ff` into local `main`; Master Roadmap updated to mark Phase 1 **Done** and Phase 2a **Next**.

**Downstream Handoff:**
- **Phase 2a** implements §3 (Command Palette + `search_palette` + `Mod+K` / `Mod+Shift+K` rebind + `<Modal size="palette">`).
- **Phase 2b** implements §4 (Interactive Task Pane + Cross-Account Today + shared `jodd_lib::tasks` mutations + MCP parity).
- **Phase 3** implements §6 + `Settings › Workspace` P5 settings (Templates + Daily Note + Desktop Global Quick Capture + `WorkspaceStrip` extraction).
- **Phase 4** implements §5 + `Settings › Workspace` 4 Workspace Module toggles (§2.1–2.2) (Right Context Pane + Progressive Disclosure + responsive/4-Look verification).
