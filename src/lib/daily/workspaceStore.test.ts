// @vitest-environment jsdom
//
// Workspace P5 store (spec 2026-11-30 §6): which commands the actions send,
// and how a returned note lands in the list/selection.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => null);
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
}));

import {
  DEFAULT_WORKSPACE_SETTINGS,
  createNoteFromTemplate,
  loadWorkspaceSettings,
  openDailyNote,
  refreshTemplates,
  saveQuickCapture,
  saveWorkspaceSettings,
  templates,
  workspaceSettings,
} from './workspaceStore';
import { accounts, currentAccount, notes, selectedFolder, selectedNote, error } from '../stores/notes';
import type { Note } from '../types';

const ACCT = 'localfs:/tmp/jodd';

function note(over: Partial<Note> = {}): Note {
  return {
    account_id: ACCT,
    uuid: 'n-1',
    title: '2026-11-30',
    label: 'Notes/Daily',
    body: '',
    ...over,
  } as unknown as Note;
}

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue(null);
  notes.set([]);
  selectedNote.set(null);
  selectedFolder.set(null as unknown as string);
  currentAccount.set(ACCT);
  error.set(null as unknown as string);
  templates.set([]);
  workspaceSettings.set({ ...DEFAULT_WORKSPACE_SETTINGS });
  accounts.set([{ id: ACCT, email: 'jodd', active: true } as never]);
});

describe('workspaceStore', () => {
  it('defaults match the spec: flat Notes/Daily and an opt-in shortcut', () => {
    expect(DEFAULT_WORKSPACE_SETTINGS.daily_folder).toBe('Notes/Daily');
    expect(DEFAULT_WORKSPACE_SETTINGS.global_capture_enabled).toBe(false);
    expect(DEFAULT_WORKSPACE_SETTINGS.global_capture_shortcut).toBe('CommandOrControl+Shift+Space');
  });

  it('loads and saves workspace settings through Rust', async () => {
    const s = { ...DEFAULT_WORKSPACE_SETTINGS, daily_folder: 'Notes/Journal' };
    invoke.mockResolvedValueOnce(s);
    await loadWorkspaceSettings();
    expect(get(workspaceSettings).daily_folder).toBe('Notes/Journal');

    invoke.mockImplementationOnce(async (_c, args) => (args as { settings: unknown }).settings);
    await saveWorkspaceSettings({ ...s, global_capture_enabled: true });
    expect(calls('save_workspace_settings')).toHaveLength(1);
    expect(get(workspaceSettings).global_capture_enabled).toBe(true);
  });

  it('a refused shortcut keeps the store on the saved settings', async () => {
    invoke.mockRejectedValueOnce('Could not register shortcut');
    await expect(
      saveWorkspaceSettings({ ...DEFAULT_WORKSPACE_SETTINGS, global_capture_enabled: true }),
    ).rejects.toBeTruthy();
    expect(get(workspaceSettings).global_capture_enabled).toBe(false);
  });

  it('refreshTemplates lists across all accounts', async () => {
    const list = [{ account_id: ACCT, uuid: 't1', title: 'Meeting', label: 'Notes/__Templates__', preview: '' }];
    invoke.mockResolvedValueOnce(list);
    await refreshTemplates();
    expect(calls('list_templates')[0][1]).toEqual({ accountId: null });
    expect(get(templates)).toEqual(list);
  });

  it('openDailyNote opens the returned note in its folder', async () => {
    const n = note();
    invoke.mockResolvedValueOnce({ note: n, created: true });
    const res = await openDailyNote();
    expect(res?.created).toBe(true);
    expect(get(selectedNote)?.uuid).toBe('n-1');
    expect(get(selectedFolder)).toBe('Notes/Daily');
    expect(get(notes).map((x) => x.uuid)).toEqual(['n-1']);
  });

  it('openDailyNote reports a failure instead of throwing', async () => {
    invoke.mockRejectedValueOnce('This account is read-only.');
    expect(await openDailyNote()).toBeNull();
    expect(get(error)).toBeTruthy();
  });

  it('createNoteFromTemplate sends account-scoped template identity', async () => {
    invoke.mockResolvedValueOnce(note({ uuid: 'n-2', label: 'Notes' }));
    await createNoteFromTemplate({
      accountId: ACCT,
      folder: 'Notes',
      templateAccountId: 'gmail:a@x.com',
      templateUuid: 't1',
      title: '  Standup  ',
    });
    expect(calls('create_note_from_template')[0][1]).toEqual({
      accountId: ACCT,
      folder: 'Notes',
      templateAccountId: 'gmail:a@x.com',
      templateUuid: 't1',
      title: 'Standup',
    });
  });

  it('saveQuickCapture adds the note without changing the selection', async () => {
    invoke.mockResolvedValueOnce(note({ uuid: 'cap', label: 'Notes/Inbox' }));
    await saveQuickCapture({ accountId: ACCT, text: 'idea', title: '' });
    expect(calls('quick_capture_note')[0][1]).toEqual({ accountId: ACCT, text: 'idea', title: null });
    expect(get(notes).map((x) => x.uuid)).toEqual(['cap']);
    expect(get(selectedNote)).toBeNull();
  });
});
