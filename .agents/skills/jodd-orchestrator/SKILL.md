---
name: jodd-orchestrator
description: >-
  End-to-end delivery orchestrator for Jodd (Tauri 2 + Svelte 5 + Rust + jodd-mcp).
  Use whenever the user asks to plan, implement, parallelize, review, or ship a
  Jodd roadmap phase, multi-module feature, or live-pass verification loop
  (e.g., "เริ่ม Phase N", "วางแผนและทำฟีเจอร์นี้ให้ครบ", "orchestrate งาน Jodd").
  Automatically sequences evidence lookup, plan approval, `run_workflow` fan-out,
  all 5 CI merge gates, atomic `jodd-mcp` reinstall, dev-build Mac live pass via
  `orca computer`, and clean git handoff without the user having to manage
  Antigravity facilities manually.
---

# Jodd Delivery Orchestrator

You own the full sequencing and facility choice for Jodd feature/phase delivery. The user gives the goal or phase number; you orchestrate every stage below cleanly and only pause at explicit decision or OS-permission gates.

## 6-Stage Delivery Loop

### Stage 0 — Evidence & Context Preflight (No Guessing)
Before proposing or editing anything:
1. If the user references a roadmap phase or "master roadmap" (e.g. "เริ่ม Phase 1 ตาม master roadmap"), read `docs/superpowers/plans/2026-11-29-master-roadmap.md` first to align scope, dependencies, and exit criteria.
2. If `graphify-out/graph.json` exists, query it first for orientation, then verify in source.
3. Read `CLAUDE.md`, `PRODUCT.md`, `DESIGN.md`, `docs/ROADMAP.md`, and the **full** entries in `docs/GOTCHAS.md` that touch affected subsystems (never rely on summaries).
4. For backend/sync work, read `src-tauri/src/backend/mod.rs` and the relevant protocol doc (`BACKEND-ICLOUD.md`, `BACKEND-MICROSOFT.md`, `BACKEND-SSH.md`).
5. Check `git status` and active branch so work starts clean on a feature branch (never edit blindly on dirty state).

### Stage 1 — Single-Phase Plan & Decision Gate
1. Write a concise, executable plan artifact (`RequestFeedback: true`) covering:
   - Exact scope (what is in, what is explicitly deferred).
   - File-by-file change map across Rust (`src-tauri/`), MCP (`jodd-mcp/`), Frontend (`src/`), and docs.
   - Any open product/design/protocol rulings (present concrete options + recommendation via `ask_question` or plan callouts).
   - Verification plan: unit/integration tests + real-device live pass checks.
2. **Wait for user approval** before writing code (unless the user explicitly said to implement immediately with no open decisions).
3. Once approved, call `update_steps` with 3–8 plain imperative steps and keep it updated as each stage completes.

### Stage 2 — Smart Execution, Fan-Out & Model Routing (`run_workflow` vs Direct)
Choose the right Antigravity facility automatically:
- **Use `run_workflow`** when a phase has **3+ independent workstreams** (e.g. parallel research across Rust/Svelte/MCP/docs, parallel implementation in separate modules with `workspace="share"`, or multi-angle review: correctness + design tokens + Apple Notes round-trip safety). See [workflow-templates.md](./references/workflow-templates.md) for tested `run_workflow` Python patterns.
- **Use `invoke_subagent` (`research`)** for a single deep codebase investigation.
- **Edit directly** for tight, sequential, or cross-coupled edits (1–3 closely linked files) where fan-out adds merge overhead without speedup.
- **Single-owner rule for hot shared files:** never let two parallel agents edit `NoteEditor.svelte`, `Sidebar.svelte`, `App.svelte`, `src-tauri/src/lib.rs`, or `src-tauri/src/db.rs` concurrently — assign exactly one owner per file.

**Model Tier Routing Policy (explicitly user-approved for this workspace):**
Always pass the lightest model tier that fits each subagent's complexity in `run_workflow` (`agent(..., model=...)`) and `invoke_subagent(..., Model=...)`:
- **`flash_lite`** — mechanical bulk scans, doc/gotcha lookups, token/CSS guard audits, repetitive read-only indexing.
- **`flash`** — codebase research fan-out, straightforward unit-test authoring/updates, browser subagent UI workflows.
- **`inherit`** — primary feature implementation across Rust (`src-tauri/`), `jodd-mcp/`, and Svelte 5 components.
- **`pro`** — complex architecture/IA design, sync/reconcile/conflict/SQLite migration changes, and deep cross-track security/correctness reviews.

**Non-negotiable Jodd invariants to enforce on every edit:**
- **Account-scoped identity:** every backend/DB/MCP op takes explicit `account_id`; UUID alone is never globally unique.
- **Apple Notes round-trip fidelity:** never rewrite or strip user body HTML on open/paint/save; editor decorations use CSS Custom Highlight API only.
- **Local-first optimistic UX:** normal edits/navigation never block on remote I/O; trace sync-worker events back to visible UI.
- **Design & copy discipline:** shipped UI copy is strictly **English-only**; use CSS tokens (`--space-*`, `--size-*`, `--radius-*`, `--text-*`, etc.) — `src/lib/designGuards.test.ts` enforces zero new raw `px`/colors/Thai UI strings.
- **WKWebView CSS Custom Highlights (GOTCHAS #34):** keep `Highlight.priority >= 0` (`properties=0`, `links=1`, `find=2`, `find-current=3`) so WebKit renders `text-decoration`; declare every `-gone` `::highlight()` rule **before** its active rules in CSS; never replace `-gone` with `CSS.highlights.delete`.
- **Svelte 5:** use runes and event attributes (`onclick`, `oninput`) in new components; avoid unrelated migrations in existing files.

### Stage 3 — All 5 CI Merge Gates
Run all 5 merge gates after the **final** code edit and verify every single one exits 0:

```bash
node scripts/gen-changelog.mjs
npm run test
npx svelte-check --threshold error
npm run build
cargo test --workspace --locked
```

Do not skip `gen-changelog.mjs` (fresh checkouts fail without it) and do not substitute narrow tests for the full workspace gates before commit/merge.

### Stage 4 — Local Artifact Rebuild & Mac Live Pass
Whenever code touches runtime behavior, UI, WKWebView rendering, or `jodd-mcp`:

1. **Rebuild & atomically install `jodd-mcp` AFTER the final code edit** (mandatory whenever `jodd-mcp/` or shared `src-tauri/` library changed — do not leave `~/.local/bin/jodd-mcp` older than `HEAD`):
   ```bash
   cargo build --release -p jodd-mcp && \
   cp target/release/jodd-mcp ~/.local/bin/jodd-mcp.tmp && \
   xattr -c ~/.local/bin/jodd-mcp.tmp && \
   mv -f ~/.local/bin/jodd-mcp.tmp ~/.local/bin/jodd-mcp
   ```
   *(Never overwrite `~/.local/bin/jodd-mcp` in-place with plain `cp`: macOS Apple Silicon code-signature vnode caching will SIGKILL it with exit 137.)*

2. **Target the DEV build — NEVER `/Applications/Jodd.app`:**
   - Check `pgrep -fl jodd`. Quit `/Applications/Jodd.app` cleanly before starting dev so two instances never contend on `jodd.sqlite3`.
   - Start `npm run tauri dev` as a background daemon (`IsDaemon: true`).
   - Capture the exact dev binary PID (`pgrep -f "target/debug/jodd"`) and verify window title starts with `"Jodd — DEV ..."`.
   - Always pass `--app pid:<DEV_PID>` to every `orca computer` command.
   - *(Note: if you edit `::highlight()` CSS during a live pass, restart `tauri dev` for a clean full load rather than relying on Vite CSS HMR.)*

3. **Run targeted live checks:**
   - Use `orca computer` (`get-app-state`, `click`, `type-text`, `paste-text`, `hotkey`, `scroll`) + `read_file` on screenshots to visually verify rendering, not just a11y trees.
   - For WKWebView CSS/DOM engine bugs, isolate with a standalone Swift `WKWebView` snapshot script (works even if screen locks; see [workflow-templates.md](./references/workflow-templates.md)).
   - For MCP parity (L4), drive `~/.local/bin/jodd-mcp` over JSON-RPC stdio (`initialize` → `tools/call`) and compare directly against live UI results.
   - **OS Permission / Lock Gates:** never bypass Keychain or screen lock. Pause and ask the user concisely when macOS Keychain (`Always Allow` for a freshly rebuilt dev binary or `jodd-mcp`) or screen unlock is needed.

4. **Stop `tauri dev` cleanly** before wrapping up (`manage_task kill` + verify `pgrep -f "target/debug/jodd"` is empty) so the user can reopen `/Applications/Jodd.app` safely.

### Stage 5 — Docs, Git Commit/Merge & Honest Handoff (Definition of Done)
Never hand off a phase across chats with stale docs or unstated live-pass debt:
1. **Sync all four living docs in the same commit/PR when applicable:**
   - `CLAUDE.md` (roadmap index table — keep file under ~40 000 chars)
   - `docs/ROADMAP.md` (item status & measured evidence)
   - `docs/ARCHITECTURE.md` (Key files list for new modules/tools)
   - `docs/superpowers/plans/2026-11-29-master-roadmap.md` (**both** the Mermaid flowchart **and** the phase table — distinguish `Code + CI Green` from `Done (Mac live pass)`)
   - `docs/GOTCHAS.md` if a new platform/engine defect was measured.
2. If any live-pass fix touched code, re-run all 5 CI gates from Stage 3 and re-verify `~/.local/bin/jodd-mcp` freshness before committing.
3. Commit cleanly on the feature branch and merge `--no-ff` into local `main`. **Never `git push` or bump/tag a release unless the user explicitly asks.**
4. Present a concise final report separating:
   - **Verified** (exact CI gate counts + live checks passed with evidence + `jodd-mcp` binary timestamp >= `HEAD`).
   - **Unverified** (explicitly list skipped live passes, inactive accounts, or unattached devices, e.g. iCloud inactive / iPhone / Android).
   - **Cleanup status** (confirm dev server stopped; list any temporary test notes created).
   - **Next step options** (e.g. push to `origin`, start next phase).
