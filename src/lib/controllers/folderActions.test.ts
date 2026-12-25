import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import {
  createFolderUnder,
  renameFolder,
  moveFolderTo,
  deleteFolder,
  type FolderActionDeps,
} from './folderActions';
import {
  currentAccount,
  error,
  noteIndex,
  notes,
  selectedFolder,
  selectedNote,
  selectedSmartFolder,
  selectedTags,
} from '../stores/notes';

const ACCOUNT = 'gmail:a@b.com';

function makeHarness(initialFolders: string[] = ['Notes', 'Notes/Work', 'Notes/Home']) {
  let foldersByAccount: Record<string, string[]> = { [ACCOUNT]: [...initialFolders] };
  let expandedPaths: Record<string, boolean> = { Notes: true };
  let folderKinds: Record<string, string> = {};
  const closeMenu = vi.fn();
  const refreshFolders = vi.fn();
  const askName = vi.fn<(title: string, defaultValue?: string) => Promise<string | null>>();
  const askConfirm = vi.fn<FolderActionDeps['askConfirm']>();

  const deps: FolderActionDeps = {
    closeMenu,
    getFoldersByAccount: () => foldersByAccount,
    setFoldersByAccount: (next) => { foldersByAccount = next; },
    getFolderKinds: () => folderKinds,
    getExpandedPaths: () => expandedPaths,
    setExpandedPaths: (next) => { expandedPaths = next; },
    folderName: (_acct, path) => path.split('/').pop() ?? path,
    refreshFolders,
    askName,
    askConfirm,
  };

  return {
    deps,
    closeMenu,
    refreshFolders,
    askName,
    askConfirm,
    getFolders: () => foldersByAccount[ACCOUNT] ?? [],
    getExpanded: () => expandedPaths,
    setKinds: (k: Record<string, string>) => { folderKinds = k; },
  };
}

beforeEach(() => {
  invoke.mockReset();
  currentAccount.set(ACCOUNT);
  selectedFolder.set('Notes');
  selectedNote.set(null);
  selectedSmartFolder.set(null);
  selectedTags.set(new Set());
  notes.set([]);
  noteIndex.set(new Map());
  error.set(null);
});

describe('folderActions', () => {
  it('createFolderUnder applies optimistic state and rolls back on failure', async () => {
    const h = makeHarness();
    h.askName.mockResolvedValue('Q1');
    let rejectInvoke!: (e: unknown) => void;
    invoke.mockImplementation(() => new Promise((_res, rej) => { rejectInvoke = rej; }));

    const pending = createFolderUnder(ACCOUNT, 'Notes/Work', h.deps);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('create_folder', {
      accountId: ACCOUNT,
      name: 'Q1',
      parentPath: 'Notes/Work',
    }));

    // Optimistic state landed before backend replied.
    expect(h.closeMenu).toHaveBeenCalledOnce();
    expect(h.getFolders()).toContain('Notes/Work/Q1');
    expect(h.getExpanded()['Notes/Work']).toBe(true);
    expect(get(selectedFolder)).toBe('Notes/Work/Q1');

    rejectInvoke('already exists');
    await pending;

    // Rolled back cleanly.
    expect(h.getFolders()).not.toContain('Notes/Work/Q1');
    expect(h.getExpanded()['Notes/Work']).toBeUndefined();
    expect(get(selectedFolder)).toBe('Notes');
    expect(get(error)).toContain('Q1');
  });

  it('renameFolder rewrites subtree and selection, then refreshes', async () => {
    const h = makeHarness(['Notes', 'Notes/Work', 'Notes/Work/Q1']);
    selectedFolder.set('Notes/Work');
    h.askName.mockResolvedValue('Projects');
    invoke.mockResolvedValue({ id: 'l1', name: 'Notes/Projects' });

    await renameFolder(ACCOUNT, 'Notes/Work', h.deps);

    expect(h.getFolders()).toEqual(['Notes', 'Notes/Projects', 'Notes/Projects/Q1']);
    expect(get(selectedFolder)).toBe('Notes/Projects');
    expect(h.refreshFolders).toHaveBeenCalledOnce();
  });

  it('moveFolderTo rejects agent targets and moves valid targets optimistically', async () => {
    const h = makeHarness(['Notes', 'Notes/Work', 'Notes/Home', 'Notes/__Agent__']);
    h.setKinds({ 'Notes/__Agent__': 'system_workflow' });

    await moveFolderTo(ACCOUNT, 'Notes/Work', 'Notes/__Agent__', h.deps);
    expect(invoke).not.toHaveBeenCalled();

    selectedFolder.set('Notes/Work');
    invoke.mockResolvedValue('Notes/Home/Work');
    await moveFolderTo(ACCOUNT, 'Notes/Work', 'Notes/Home', h.deps);
    expect(invoke).toHaveBeenCalledWith('move_folder', {
      accountId: ACCOUNT,
      fromPath: 'Notes/Work',
      toParentPath: 'Notes/Home',
    });
    expect(h.getFolders()).toContain('Notes/Home/Work');
    expect(get(selectedFolder)).toBe('Notes/Home/Work');
  });

  it('deleteFolder refuses folders with subfolders and bounces selection on delete', async () => {
    const h = makeHarness(['Notes', 'Notes/Work', 'Notes/Work/Q1', 'Notes/Empty']);
    await deleteFolder(ACCOUNT, 'Notes/Work', h.deps);
    expect(h.askConfirm).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();

    selectedFolder.set('Notes/Empty');
    h.askConfirm.mockResolvedValue(true);
    invoke.mockResolvedValue(undefined);
    await deleteFolder(ACCOUNT, 'Notes/Empty', h.deps);
    expect(invoke).toHaveBeenCalledWith('delete_folder', { accountId: ACCOUNT, path: 'Notes/Empty' });
    expect(h.getFolders()).not.toContain('Notes/Empty');
    expect(get(selectedFolder)).toBe('Notes');
  });
});
