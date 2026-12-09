// Interactive Task Pane & Cross-Account Today store (spec 2026-11-30 §4).
//
// Reads SQLite via `run_today_view` and `today_badge_count`, and mutates task
// rows directly via `toggle_task_item` / `reschedule_task_item` (optimistic
// UI with rollback on refusal). Coordinates with NoteEditor through
// `registerEditorTaskBridge` so toggling/rescheduling a task from the currently
// open note flushes pending edits first and updates editor baselines cleanly
// without raising a false "Edited on another device" notice (gotcha #6 & #41).

import { invoke } from '@tauri-apps/api/core';
import { get, writable, type Writable } from 'svelte/store';
import {
  activeAccounts,
  error,
  markRecentlySaved,
  noteMutationRevision,
  notes,
  recentlySavedUuids,
  selectedNote,
  selectedSmartFolder,
  smartFolderNotes,
} from '../stores/notes';
import { sameNote } from '../noteIdentity';
import { failureText } from '../errorText';
import {
  openViewState,
  runSelectedView,
  type OpenViewState,
  type ViewTaskRow,
} from '../views/viewsStore';
import { msUntilNextLocalMidnight } from './reschedule';

/** `views::run::TodayNoteRow`. */
export interface TodayNoteRow {
  account_id: string;
  uuid: string;
  title: string;
  label: string;
  modified_ms: number;
  due: string;
}

/** `views::run::TodayBadge`. */
export interface TodayBadge {
  total: number;
  overdue: number;
}

/** `views::run::TodayResult`. */
export interface TodayResult {
  today: string;
  overdue: ViewTaskRow[];
  due_today: ViewTaskRow[];
  notes_due: TodayNoteRow[];
  upcoming: ViewTaskRow[];
  completed_today: ViewTaskRow[];
  badge?: TodayBadge;
}

export type TodayFilter = 'today' | 'upcoming' | 'completed';

/** Echo returned by `toggle_task_item` and `reschedule_task_item` (`gmail::SavedNote`). */
export interface SavedNoteEcho {
  id: string;
  version: string;
  uuid: string;
  date: string;
  created_date?: string | null;
  body_html: string;
  local_version: number;
}

export interface EditorTaskBridge {
  flushIfOpen: (accountId: string, uuid: string) => Promise<void>;
  applySavedNote: (accountId: string, saved: SavedNoteEcho) => void;
}

export const todayResult: Writable<TodayResult | null> = writable(null);
export const todayLoading: Writable<boolean> = writable(false);
export const todayError: Writable<string | null> = writable(null);
export const todayFilter: Writable<TodayFilter> = writable('today');
export const todayBadge: Writable<TodayBadge> = writable({ total: 0, overdue: 0 });
export const activeTaskKey: Writable<string | null> = writable(null);

/** Stable per-row identity for Lamp Marks Here and optimistic patching. */
export function taskRowKey(row: Pick<ViewTaskRow, 'account_id' | 'uuid' | 'idx'>): string {
  return `${row.account_id}|${row.uuid}|${row.idx}`;
}

let editorBridge: EditorTaskBridge | null = null;

/** NoteEditor registers on mount and unregisters on destroy. */
export function registerEditorTaskBridge(bridge: EditorTaskBridge): () => void {
  editorBridge = bridge;
  return () => {
    if (editorBridge === bridge) editorBridge = null;
  };
}

let todaySeq = 0;
let badgeSeq = 0;

/** Re-read Today composite from SQLite (`accountId: null` = All accounts). */
export async function refreshToday(accountId: string | null): Promise<void> {
  const token = ++todaySeq;
  todayLoading.set(true);
  try {
    const res = await invoke<TodayResult>('run_today_view', { accountId });
    if (token !== todaySeq) return;
    todayResult.set(res);
    todayError.set(null);
  } catch (e) {
    if (token !== todaySeq) return;
    todayError.set(e instanceof Error ? e.message : String(e));
  } finally {
    if (token === todaySeq) todayLoading.set(false);
  }
}

/** Re-read cross-account Today badge counts for Sidebar. */
export async function refreshTodayBadge(): Promise<void> {
  const token = ++badgeSeq;
  if (get(activeAccounts).length === 0) {
    todayBadge.set({ total: 0, overdue: 0 });
    return;
  }
  try {
    const res = await invoke<TodayBadge>('today_badge_count');
    if (token !== badgeSeq) return;
    todayBadge.set(res);
  } catch (e) {
    console.warn('today_badge_count failed', e);
  }
}

function patchTaskList(
  list: ViewTaskRow[],
  targetKey: string,
  patch: Partial<ViewTaskRow>,
): ViewTaskRow[] {
  let changed = false;
  const next = list.map((r) => {
    if (taskRowKey(r) !== targetKey) return r;
    changed = true;
    return { ...r, ...patch };
  });
  return changed ? next : list;
}

function patchTodayResult(
  cur: TodayResult | null,
  targetKey: string,
  patch: Partial<ViewTaskRow>,
): TodayResult | null {
  if (!cur) return cur;
  return {
    ...cur,
    overdue: patchTaskList(cur.overdue, targetKey, patch),
    due_today: patchTaskList(cur.due_today, targetKey, patch),
    upcoming: patchTaskList(cur.upcoming, targetKey, patch),
    completed_today: patchTaskList(cur.completed_today, targetKey, patch),
  };
}

function patchOpenView(
  cur: OpenViewState | null,
  targetKey: string,
  patch: Partial<ViewTaskRow>,
): OpenViewState | null {
  if (!cur || cur.show !== 'tasks' || !cur.tasks?.length) return cur;
  const tasks = patchTaskList(cur.tasks, targetKey, patch);
  return tasks === cur.tasks ? cur : { ...cur, tasks };
}

function applyEchoToNoteStores(accountId: string, saved: SavedNoteEcho): void {
  markRecentlySaved(accountId, saved.uuid);
  const patchList = <T extends { account_id?: string | null; uuid: string; body_html: string; date: string; id: string; local_version?: number }>(list: T[]): T[] => {
    let hit = false;
    const next = list.map((n) => {
      if (!sameNote(n, { account_id: accountId, uuid: saved.uuid })) return n;
      hit = true;
      return {
        ...n,
        id: saved.id || n.id,
        date: saved.date || n.date,
        body_html: saved.body_html,
        local_version: saved.local_version,
      };
    });
    return hit ? next : list;
  };
  notes.update(patchList);
  smartFolderNotes.update(patchList);
  if (editorBridge) {
    editorBridge.applySavedNote(accountId, saved);
  } else {
    selectedNote.update((cur) => {
      if (!cur || !sameNote(cur, { account_id: accountId, uuid: saved.uuid })) return cur;
      return {
        ...cur,
        id: saved.id || cur.id,
        date: saved.date || cur.date,
        body_html: saved.body_html,
        local_version: saved.local_version,
      };
    });
  }
  noteMutationRevision.update((n) => n + 1);
}

async function refreshActiveTaskSurface(): Promise<void> {
  const sf = get(selectedSmartFolder);
  const tasks: Promise<unknown>[] = [refreshTodayBadge()];
  if (sf?.kind === 'today') tasks.push(refreshToday(sf.account));
  else if (sf?.kind === 'view') tasks.push(runSelectedView());
  await Promise.allSettled(tasks);
}

/** Toggle one task row's checkbox directly against its source note. */
export async function toggleTask(row: ViewTaskRow, checked: boolean): Promise<boolean> {
  if (!row.writable) return false;
  const key = taskRowKey(row);
  const prevToday = get(todayResult);
  const prevView = get(openViewState);

  todayResult.set(patchTodayResult(prevToday, key, { done: checked }));
  openViewState.set(patchOpenView(prevView, key, { done: checked }));

  try {
    if (editorBridge) {
      await editorBridge.flushIfOpen(row.account_id, row.uuid);
    }
    const saved = await invoke<SavedNoteEcho>('toggle_task_item', {
      accountId: row.account_id,
      uuid: row.uuid,
      index: row.idx,
      checked,
      expectText: row.text,
    });
    applyEchoToNoteStores(row.account_id, saved);
    await refreshActiveTaskSurface();
    return true;
  } catch (e) {
    todayResult.set(prevToday);
    openViewState.set(prevView);
    error.set(failureText('update the task', e));
    void refreshActiveTaskSurface();
    return false;
  }
}

/** Set, reschedule, or clear (`dueIso: null`) one task row's due date. */
export async function rescheduleTask(row: ViewTaskRow, dueIso: string | null): Promise<boolean> {
  if (!row.writable) return false;
  const key = taskRowKey(row);
  const prevToday = get(todayResult);
  const prevView = get(openViewState);

  todayResult.set(patchTodayResult(prevToday, key, { due: dueIso }));
  openViewState.set(patchOpenView(prevView, key, { due: dueIso }));

  try {
    if (editorBridge) {
      await editorBridge.flushIfOpen(row.account_id, row.uuid);
    }
    const saved = await invoke<SavedNoteEcho>('reschedule_task_item', {
      accountId: row.account_id,
      uuid: row.uuid,
      index: row.idx,
      due: dueIso,
      expectText: row.text,
    });
    applyEchoToNoteStores(row.account_id, saved);
    await refreshActiveTaskSurface();
    return true;
  } catch (e) {
    todayResult.set(prevToday);
    openViewState.set(prevView);
    error.set(failureText('reschedule the task', e));
    void refreshActiveTaskSurface();
    return false;
  }
}

/** Called from App.svelte's `remote-changed` listener (gotcha #6). */
export function onTodayRemoteChanged(): void {
  void refreshTodayBadge();
  const sf = get(selectedSmartFolder);
  if (sf?.kind === 'today') void refreshToday(sf.account);
}

/**
 * Subscribe Today badge + open Today view to local note mutations, account
 * list changes, and local midnight rollover. Returns cleanup function.
 */
export function startTodayRefreshRoutes(): () => void {
  let seenSaves: Map<string, number> | null = null;
  const unsubSaves = recentlySavedUuids.subscribe((m) => {
    let anyNew = false;
    const now = new Map<string, number>();
    for (const [account, inner] of m) {
      for (const [uuid, t] of inner) {
        const key = `${account}|${uuid}`;
        now.set(key, t);
        if (seenSaves && seenSaves.get(key) !== t) anyNew = true;
      }
    }
    seenSaves = now;
    if (!anyNew) return;
    void refreshTodayBadge();
    const sf = get(selectedSmartFolder);
    if (sf?.kind === 'today') void refreshToday(sf.account);
  });

  let firstRev = true;
  const unsubRev = noteMutationRevision.subscribe(() => {
    if (firstRev) {
      firstRev = false;
      return;
    }
    void refreshTodayBadge();
    const sf = get(selectedSmartFolder);
    if (sf?.kind === 'today') void refreshToday(sf.account);
  });

  let prevAcctKey = '';
  const unsubAccts = activeAccounts.subscribe((list) => {
    const key = list.map((a) => a.id).sort().join('|');
    if (key === prevAcctKey) return;
    prevAcctKey = key;
    if (list.length === 0) {
      todayBadge.set({ total: 0, overdue: 0 });
      todayResult.set(null);
      return;
    }
    void refreshTodayBadge();
    const sf = get(selectedSmartFolder);
    if (sf?.kind === 'today') void refreshToday(sf.account);
  });

  let midnightTimer: ReturnType<typeof setTimeout> | null = null;
  const armMidnight = () => {
    midnightTimer = setTimeout(() => {
      void refreshTodayBadge();
      const sf = get(selectedSmartFolder);
      if (sf?.kind === 'today') void refreshToday(sf.account);
      armMidnight();
    }, msUntilNextLocalMidnight());
  };
  armMidnight();

  return () => {
    unsubSaves();
    unsubRev();
    unsubAccts();
    if (midnightTimer !== null) {
      clearTimeout(midnightTimer);
      midnightTimer = null;
    }
  };
}
