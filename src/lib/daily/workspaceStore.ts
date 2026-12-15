// Workspace P5 store: Templates (`Notes/__Templates__`), Daily Note
// (`Notes/Daily` + `YYYY-MM-DD`), and Desktop Global Quick Capture
// (spec 2026-11-30 §6).

import { invoke } from '@tauri-apps/api/core';
import { get, writable, type Writable } from 'svelte/store';
import {
  activeAccounts,
  currentAccount,
  error,
  markRecentlySaved,
  noteMutationRevision,
  notes,
  requestFolderRefresh,
  selectedFolder,
  selectedNote,
  selectedSmartFolder,
} from '../stores/notes';
import { sameNote } from '../noteIdentity';
import { isAndroid } from '../stores/platform';
import { androidLayoutMode } from '../stores/viewport';
import { navigateToPane } from '../stores/phoneNav';
import { failureText } from '../errorText';
import type { Note } from '../types';

export interface TemplateSummary {
  account_id: string;
  uuid: string;
  title: string;
  label: string;
  preview: string;
}

export interface WorkspaceSettings {
  daily_account_id: string | null;
  daily_folder: string;
  daily_template_account_id: string | null;
  daily_template_uuid: string | null;
  global_capture_enabled: boolean;
  global_capture_shortcut: string;
}

export interface DailyNoteDto {
  note: Note;
  created: boolean;
}

export const DEFAULT_WORKSPACE_SETTINGS: WorkspaceSettings = {
  daily_account_id: null,
  daily_folder: 'Notes/Daily',
  daily_template_account_id: null,
  daily_template_uuid: null,
  global_capture_enabled: false,
  global_capture_shortcut: 'CommandOrControl+Shift+Space',
};

export const workspaceSettings: Writable<WorkspaceSettings> = writable({
  ...DEFAULT_WORKSPACE_SETTINGS,
});
export const templates: Writable<TemplateSummary[]> = writable([]);
export const templatePickerOpen: Writable<boolean> = writable(false);
export const quickCaptureOpen: Writable<boolean> = writable(false);

let tmplSeq = 0;

/** Load P5 workspace settings from `app_workspace.json`. */
export async function loadWorkspaceSettings(): Promise<WorkspaceSettings> {
  try {
    const s = await invoke<WorkspaceSettings>('get_workspace_settings');
    workspaceSettings.set(s);
    return s;
  } catch (e) {
    console.warn('get_workspace_settings failed', e);
    return get(workspaceSettings);
  }
}

/** Save P5 workspace settings (also applies desktop global capture shortcut). */
export async function saveWorkspaceSettings(next: WorkspaceSettings): Promise<WorkspaceSettings> {
  const saved = await invoke<WorkspaceSettings>('save_workspace_settings', { settings: next });
  workspaceSettings.set(saved);
  return saved;
}

/** Re-read templates across all active accounts from SQLite. */
export async function refreshTemplates(): Promise<TemplateSummary[]> {
  const token = ++tmplSeq;
  if (get(activeAccounts).length === 0) {
    templates.set([]);
    return [];
  }
  try {
    const list = await invoke<TemplateSummary[]>('list_templates', { accountId: null });
    if (token !== tmplSeq) return list;
    templates.set(list);
    return list;
  } catch (e) {
    console.warn('list_templates failed', e);
    return get(templates);
  }
}

function focusReturnedNote(note: Note, openFolder: boolean): void {
  const acct = note.account_id ?? get(currentAccount);
  if (acct && get(currentAccount) !== acct) currentAccount.set(acct);
  if (openFolder && note.label) {
    selectedSmartFolder.set(null);
    selectedFolder.set(note.label);
  }
  notes.update((ns) => {
    const idx = ns.findIndex((n) => sameNote(n, note));
    if (idx >= 0) {
      const next = [...ns];
      next[idx] = note;
      return next;
    }
    return [note, ...ns];
  });
  if (acct) markRecentlySaved(acct, note.uuid);
  selectedNote.set(note);
  noteMutationRevision.update((n) => n + 1);
  requestFolderRefresh();
  if (get(isAndroid) && get(androidLayoutMode) === 'phone') {
    navigateToPane('note', note.title || 'Untitled');
  }
}

/** Open (or create) today's Daily Note and focus it in the editor. */
export async function openDailyNote(): Promise<DailyNoteDto | null> {
  try {
    const res = await invoke<DailyNoteDto>('open_or_create_daily_note', {
      accountId: null,
      folder: null,
      templateAccountId: null,
      templateUuid: null,
    });
    focusReturnedNote(res.note, true);
    return res;
  } catch (e) {
    error.set(failureText('open today’s daily note', e));
    return null;
  }
}

/** Create a starter template in `accountId`'s `Notes/__Templates__` and open it. */
export async function createStarterTemplate(
  accountId: string,
  title?: string,
): Promise<Note | null> {
  try {
    const note = await invoke<Note>('create_template', {
      accountId,
      title: title?.trim() || null,
    });
    focusReturnedNote(note, true);
    void refreshTemplates();
    return note;
  } catch (e) {
    error.set(e instanceof Error ? e.message : String(e));
    return null;
  }
}

/** Instantiate a new note from a template in `(accountId, folder)`. */
export async function createNoteFromTemplate(params: {
  accountId: string;
  folder: string;
  templateAccountId: string;
  templateUuid: string;
  title?: string;
}): Promise<Note | null> {
  try {
    const note = await invoke<Note>('create_note_from_template', {
      accountId: params.accountId,
      folder: params.folder,
      templateAccountId: params.templateAccountId,
      templateUuid: params.templateUuid,
      title: params.title?.trim() || null,
    });
    focusReturnedNote(note, true);
    return note;
  } catch (e) {
    error.set(failureText('create a note from the template', e));
    return null;
  }
}

/** Save a fast quick capture note locally to Inbox (or root on Microsoft). */
export async function saveQuickCapture(params: {
  accountId: string;
  text: string;
  title?: string;
}): Promise<Note> {
  const note = await invoke<Note>('quick_capture_note', {
    accountId: params.accountId,
    text: params.text,
    title: params.title?.trim() || null,
  });
  const acct = note.account_id ?? params.accountId;
  notes.update((ns) => {
    const idx = ns.findIndex((n) => sameNote(n, note));
    if (idx >= 0) {
      const next = [...ns];
      next[idx] = note;
      return next;
    }
    return [note, ...ns];
  });
  markRecentlySaved(acct, note.uuid);
  noteMutationRevision.update((n) => n + 1);
  requestFolderRefresh();
  return note;
}
