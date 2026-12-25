// Background AI jobs, as the frontend sees them (spec 2026-12-14 §5, §6).
// The jobs list lives in SQLite; this store is a cache of `list_ai_jobs`
// kept current by the `ai-jobs-changed` event.
//
// The event is a nudge with a state and nothing else — no label, no result,
// no message (job input never leaves the database through it). So whenever
// a job ends, the store reads the list again before it announces anything,
// and an event for a job it does not know triggers a read too (gotcha #6:
// state the worker changes needs a route to the screen).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { derived, get, writable, type Readable } from 'svelte/store';
import { openFinishedNote, paintCreatedNote } from '../openCreatedNote';
import { sameNote } from '../noteIdentity';
import { refreshSelection } from '../selectionRefresh';
import { runPostAppendLinks, runPostExtractSuggestions } from '../extract/postSuggestions';
import { selectedNote } from './notes';
import { showToastAction } from './toast';
import { showLinkSuggestions } from './ui';
import type { CopyNotice, ModalWorkflow, Note } from '../types';
import type { SourceMode } from '../extract/helpers';
import type { StudioOutput } from '../studio';

export type AiJobKind = 'extract' | 'workflow' | 'append_extract' | 'append_workflow' | 'ingest' | 'studio';
export type AiJobState = 'queued' | 'running' | 'needs_user' | 'done' | 'failed' | 'stopped' | 'interrupted';

/** `JobInput` on the wire: the tag plus that command's arguments (snake_case,
 *  as the Rust `*Args` structs serialize). */
export type JobInput = { kind: AiJobKind } & Record<string, unknown>;
/** Make a note with AI's form, as the dialog showed it. */
export interface ExtractJobForm {
  sourceText: string;
  title: string;
  workflow: ModalWorkflow;
  destination: { accountId: string; targetUuid?: string };
  selectedUrls: string[];
  linkTicked: boolean;
  sourceMode: SourceMode;
  sourceNoteUuid?: string;
}

/** Studio's form, as the dialog showed it. */
export interface StudioJobForm {
  accountId: string;
  label: string;
  output: StudioOutput;
  focus: string;
  uuids: string[];
}

/** What the dialog showed; stored as JSON (`form_json`) beside the input and
 *  read back (`get_ai_job_form`) to refill it. */
export type JobForm = ExtractJobForm | StudioJobForm;

/** `jobs::SETTINGS_CHANGED`: a run cancelled by anything but the user's Stop. */
export const SETTINGS_CHANGED = 'Stopped because AI or account settings changed';

/** `jobs::Progress`: counts and a host, never content. */
export interface AiJobProgress {
  kind: 'ingest' | 'studio';
  progress: Record<string, unknown>;
}

/** `JobDto`: the list row, without the input or the form. */
export interface AiJob {
  id: string;
  request_id: string;
  account_id: string;
  kind: AiJobKind;
  state: AiJobState;
  label: string;
  result_uuid: string | null;
  result_label: string | null;
  result_json: string | null;
  message: string | null;
  created_at: number;
  finished_at: number | null;
  has_user_text: boolean;
  /** The dialog's "link after extract" tick, kept with the job (Open reads it). */
  suggest_links: boolean;
  progress: AiJobProgress | null;
}

/** The `ai-jobs-changed` payload (`JobEvent`, camelCase). */
export interface AiJobEvent {
  id: string;
  accountId: string;
  state: AiJobState;
  progress: AiJobProgress | null;
  removed: boolean;
}

const jobsStore = writable<Map<string, AiJob>>(new Map());
export const aiJobs: Readable<Map<string, AiJob>> = { subscribe: jobsStore.subscribe };

/** Whether the AI jobs page is open (Task 7 renders it). */
export const aiJobsOpen = writable(false);

const ATTENTION: ReadonlySet<AiJobState> = new Set(['needs_user', 'failed', 'interrupted']);
const ENDED: ReadonlySet<AiJobState> = new Set(['done', 'failed', 'stopped', 'interrupted', 'needs_user']);

/** `running` counts what is in flight, queued or running; `attention` what is waiting on the person. */
export const aiJobsBadge: Readable<{ running: number; attention: number }> = derived(jobsStore, ($jobs) => {
  let running = 0;
  let attention = 0;
  for (const j of $jobs.values()) {
    if (j.state === 'queued' || j.state === 'running') running++;
    else if (ATTENTION.has(j.state)) attention++;
  }
  return { running, attention };
});

/** What the ✦ badge says to a screen reader: the count is running plus waiting-on-you. */
export function badgeLabel(b: { running: number; attention: number }): string {
  const n = b.running + b.attention;
  const jobs = `${n} AI ${n === 1 ? 'job' : 'jobs'}`;
  if (b.running === 0) return `${jobs} ${n === 1 ? 'needs' : 'need'} you`;
  if (b.attention === 0) return `${jobs} running`;
  return `${jobs}: ${b.running} running, ${b.attention} ${b.attention === 1 ? 'needs' : 'need'} you`;
}

function put(job: AiJob): void {
  jobsStore.update((m) => new Map(m).set(job.id, job));
}

function drop(id: string): void {
  jobsStore.update((m) => {
    if (!m.has(id)) return m;
    const next = new Map(m);
    next.delete(id);
    return next;
  });
}

// ── commands ────────────────────────────────────────────────────────────

/** Record a job and return its id at once; the queue runs it. The row reaches
 *  the store through the event the backend sends. */
export function startAiJob(input: JobInput, form: JobForm, label: string, opts: { suggestLinks?: boolean } = {}): Promise<string> {
  return invoke<string>('start_ai_job', { input, formJson: JSON.stringify(form), label, suggestLinks: opts.suggestLinks === true });
}

export async function stopAiJob(id: string): Promise<void> {
  await invoke('stop_ai_job', { id });
}

/** Back of the queue under a new request. Shown queued at once; a refusal puts the real state back. */
export async function retryAiJob(id: string): Promise<void> {
  const row = get(jobsStore).get(id);
  if (row) put({ ...row, state: 'queued', message: null, result_json: null, finished_at: null });
  try {
    await invoke('retry_ai_job', { id });
  } catch (e) {
    relist();
    throw e;
  }
}

/** Gone from the list at once; a refusal (it is running) puts the row back. */
export async function removeAiJob(id: string): Promise<void> {
  drop(id);
  try {
    await invoke('remove_ai_job', { id });
  } catch (e) {
    relist();
    throw e;
  }
}

// ── claims and waiters ──────────────────────────────────────────────────

const claimed = new Set<string>();
/** Jobs that finished while claimed: not announced, in case the dialog shows them itself. */
const unannounced = new Map<string, AiJob>();

/** While a dialog has claimed a job it shows the outcome itself: the store neither paints nor toasts. */
export function claimJob(id: string): void {
  claimed.add(id);
}

/** The dialog lets go of a job. `shown`: it showed the finished note itself.
 *  Otherwise (it closed while the job ran), a job that finished while it was
 *  claimed is announced now — once, never twice. True when this call
 *  announced it. */
export function releaseJob(id: string, opts: { shown?: boolean } = {}): boolean {
  claimed.delete(id);
  const row = unannounced.get(id);
  unannounced.delete(id);
  if (!row || opts.shown) return false;
  void announceDone(row);
  return true;
}

const waiters = new Map<string, { resolve: (j: AiJob) => void; reject: (e: Error) => void }[]>();

/** Resolves at the job's first ended or `needs_user` state, with the row as the list reads it.
 *  A job not yet ended starts a read of its own (ruling R24): an earlier read
 *  that failed must not leave a waiting dialog hanging until the next event. */
export function waitForJob(id: string): Promise<AiJob> {
  const row = get(jobsStore).get(id);
  // An end an event announced is final only once a list row shows it (the row
  // in the map may be the stale snapshot with the event's state on top).
  if (row && ENDED.has(row.state) && !endedByEvent.has(id)) return Promise.resolve(row);
  const waiting = new Promise<AiJob>((resolve, reject) => {
    const list = waiters.get(id) ?? [];
    list.push({ resolve, reject });
    waiters.set(id, list);
  });
  relist();
  return waiting;
}

function settleWaiters(id: string, row: AiJob | undefined): void {
  const list = waiters.get(id);
  if (!list) return;
  waiters.delete(id);
  for (const w of list) {
    if (row) w.resolve(row);
    else w.reject(new Error('The job was removed.'));
  }
}

// ── reading the list ────────────────────────────────────────────────────

let listing: Promise<void> | null = null;
let listAgain = false;
/** Events that arrived while a list was in flight: the list may predate them. */
let sinceListStarted = new Map<string, AiJobEvent>();
/** Jobs that ended by event and are announced once the list has their result. */
const endedByEvent = new Set<string>();
const announced = new Set<string>();

/** `loadAiJobs` from a place that cannot await it. A failed read leaves
 *  waiters pending until the next list; nothing here is a reason to throw. */
function relist(): void {
  loadAiJobs().catch((e) => console.warn('ai jobs: list failed', e));
}

/** The (new) list replaces the map. A list read before the first event is
 *  merged, not duplicated: the map is keyed by id, and an event newer than the
 *  list's snapshot shows its state meanwhile. But the snapshot is what the
 *  list READ: whether a job ended is decided from the list's own row (it
 *  carries the result and the message), never from an event overlaid on a row
 *  read before the job ended. Such a job stays pending, and the re-list the
 *  event asked for settles it. */
export function loadAiJobs(): Promise<void> {
  if (listing) {
    listAgain = true;
    return listing;
  }
  listing = (async () => {
    try {
      do {
        listAgain = false;
        sinceListStarted = new Map();
        let rows: AiJob[];
        try {
          rows = await invoke<AiJob[]>('list_ai_jobs');
        } catch (e) {
          // Someone asked for a read while this one was in flight: theirs
          // has not happened yet, so it is still owed.
          if (listAgain) continue;
          throw e;
        }
        const next = new Map<string, AiJob>();
        for (const row of rows) {
          const ev = sinceListStarted.get(row.id);
          next.set(row.id, ev && !ev.removed ? { ...row, state: ev.state, progress: ev.progress } : row);
        }
        for (const ev of sinceListStarted.values()) if (ev.removed) next.delete(ev.id);
        jobsStore.set(next);
        afterList(new Map(rows.map((r) => [r.id, r])));
      } while (listAgain);
    } finally {
      listing = null;
    }
  })();
  return listing;
}

/** `read`: the rows exactly as the list returned them. */
function afterList(read: Map<string, AiJob>): void {
  for (const id of [...endedByEvent]) {
    const row = read.get(id);
    if (!row || !ENDED.has(row.state)) continue; // not ended as of this read: stays pending
    endedByEvent.delete(id);
    if (row.state === 'done' && !announced.has(id)) {
      announced.add(id);
      notifyIfAway();
      void announceDone(row);
    }
  }
  // A waiter whose job the list itself shows ended (it began waiting after the event).
  for (const id of [...waiters.keys()]) {
    const row = read.get(id);
    if (row && ENDED.has(row.state)) settleWaiters(id, row);
  }
}

// ── events ──────────────────────────────────────────────────────────────

export function applyJobEvent(ev: AiJobEvent): void {
  if (listing) sinceListStarted.set(ev.id, ev);
  if (ev.removed) {
    drop(ev.id);
    endedByEvent.delete(ev.id);
    announced.delete(ev.id);
    settleWaiters(ev.id, undefined);
    return;
  }
  const row = get(jobsStore).get(ev.id);
  if (!row) {
    // Not in the map: the list does not know it yet, or this event beat the
    // first list. The event has no label or result; read the list.
    if (ENDED.has(ev.state)) endedByEvent.add(ev.id);
    relist();
    return;
  }
  const changed = row.state !== ev.state;
  const next: AiJob = { ...row, state: ev.state, progress: ev.progress };
  if (ev.state === 'queued' && changed) Object.assign(next, { message: null, result_json: null, finished_at: null });
  put(next);
  if (changed && ENDED.has(ev.state)) {
    endedByEvent.add(ev.id);
    relist();
  } else if (endedByEvent.has(ev.id)) {
    // Still waiting for a list that shows the end (the last read failed or predated it).
    relist();
  }
}

// ── a finished note ─────────────────────────────────────────────────────

/** The folders a finished ingest wrote or rewrote source copies in: `result_json`
 *  is `{"copies":[{uuid,label}]}` for an ingest job and empty for the rest. */
export function copiesOf(job: AiJob): { updated_label: string }[] {
  if (job.kind !== 'ingest' || !job.result_json) return [];
  try {
    const parsed = JSON.parse(job.result_json) as { copies?: { label?: unknown }[] };
    return (parsed.copies ?? []).filter((c): c is { label: string } => typeof c.label === 'string').map((c) => ({ updated_label: c.label }));
  } catch {
    return [];
  }
}

/** The per-link notices a finished ingest recorded (ruling R25): what the
 *  `ingest_sources` command returned as `copies`, for `copyNoticeLines`.
 *  Empty for every other job, and for a row recorded before notices were. */
export function noticesOf(job: AiJob): CopyNotice[] {
  if (job.kind !== 'ingest' || !job.result_json) return [];
  try {
    const parsed = JSON.parse(job.result_json) as { notices?: unknown };
    return Array.isArray(parsed.notices)
      ? (parsed.notices as CopyNotice[]).filter((n) => n && typeof n.url === 'string' && typeof n.outcome === 'string')
      : [];
  } catch {
    return [];
  }
}

/** A job finished while Jodd is not in front: the system says "Your note is
 *  ready" (Android; never the title). Once per job, whether or not a dialog
 *  holds it: a dialog in a hidden app tells no one. In front, the toast does. */
function notifyIfAway(): void {
  if (typeof document === 'undefined' || document.visibilityState !== 'hidden') return;
  invoke('ai_jobs_notify_ready').catch((e) => console.warn('ai jobs: ready notice failed', e));
}

/** Paint a finished job's note into its own account's cache, refresh the open
 *  note when an append changed it, and tell the person with an Open button.
 *  Never navigates and never selects: the user may be anywhere. */
async function announceDone(job: AiJob): Promise<void> {
  if (claimed.has(job.id)) {
    unannounced.set(job.id, job);
    return;
  }
  if (!job.result_uuid || !job.result_label) return;
  let found: Note | undefined;
  try {
    found = await paintCreatedNote(job.account_id, { uuid: job.result_uuid, label: job.result_label, copies: copiesOf(job) });
  } catch (e) {
    console.warn('painting a finished job failed', e);
  }
  const isAppend = job.kind === 'append_extract' || job.kind === 'append_workflow';
  if (isAppend && found && sameNote(found, get(selectedNote))) refreshSelection(found);
  showToastAction(`Note ready: ${found?.title || job.label}`, {
    label: 'Open',
    run: () => void openFinished(job.id),
  });
}

/** Open reads the job as the store has it NOW: the note may have been given
 *  its real identity since the toast was made (gotcha #16, `rekey_note_uuid`
 *  rewrites the job's `result_uuid`), so nothing is captured in the closure. */
export async function openFinished(id: string): Promise<void> {
  try {
    await loadAiJobs();
  } catch (e) {
    console.warn('ai jobs: list before Open failed', e);
  }
  const job = get(jobsStore).get(id);
  if (!job?.result_uuid || !job.result_label) return;
  const created = { uuid: job.result_uuid, label: job.result_label, copies: copiesOf(job) };
  const found = await openFinishedNote(job.account_id, created);
  // Nothing opened (the cache did not list it): nothing to suggest on.
  if (!found || job.kind === 'studio' || savedWithoutAi(job)) return;
  // Spec §6.7 (ruling R22): a ticked "Link into wiki" is a request of its own
  // — the tick and the Open are both the user's tap. Unticked, suggestions
  // join the job's own run, so they run only while automatic enrichment is
  // on and that run's reservation is still open, as in the dialog.
  const parent = job.suggest_links ? null : job.request_id;
  const opts = {
    linkTicked: job.suggest_links,
    ownRequest: job.suggest_links,
    onProposedAppends: (p: { uuid: string; title: string; addition_text: string }[]) => showLinkSuggestions(job.account_id, p),
  };
  if (job.kind === 'append_extract' || job.kind === 'append_workflow') {
    await runPostAppendLinks(job.account_id, created, parent, opts);
  } else {
    await runPostExtractSuggestions(job.account_id, created, parent, opts);
  }
}

/** "Save the text without AI" finished it (ruling R23): it started no AI
 *  call, and Open starts none either. */
function savedWithoutAi(job: AiJob): boolean {
  if (!job.result_json) return false;
  try {
    return (JSON.parse(job.result_json) as { savedWithoutAi?: unknown }).savedWithoutAi === true;
  } catch {
    return false;
  }
}

/** Listen first, then read: an event between the two is merged by `loadAiJobs`. */
export async function startAiJobsListener(): Promise<() => void> {
  const unlisten = await listen<AiJobEvent>('ai-jobs-changed', (e) => applyJobEvent(e.payload));
  relist();
  return unlisten;
}

/** Test seam: forget everything. */
export function resetAiJobsForTest(): void {
  jobsStore.set(new Map());
  claimed.clear();
  unannounced.clear();
  waiters.clear();
  endedByEvent.clear();
  announced.clear();
  sinceListStarted = new Map();
  listing = null;
  listAgain = false;
}
