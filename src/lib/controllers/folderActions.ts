// Optimistic folder CRUD — create, rename, move and delete — shared out of
// Sidebar.svelte, mirroring accountActions.ts and tagActions.ts.
//
// All operations take an explicit `accountId` (each account has its own label
// namespace) and mutate local state optimistically BEFORE invoking Rust,
// rolling back on failure.
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import {
  notes,
  selectedFolder,
  selectedNote,
  currentAccount,
  noteIndex,
  indexRewriteOnFolderRename,
  notesRewriteOnFolderRename,
  restoreOpenNoteFolder,
  selectedTags,
  selectedSmartFolder,
  navigateToFolder,
  viewSnapshot,
  viewUnchanged,
  error,
} from '../stores/notes';
import { failureText } from '../errorText';
import { forgetFolderBlocks } from '../syncBlocks';
import type { ConfirmOptions } from './confirmGate';
import { ancestorPaths, isValidDropTarget } from '../components/sidebar/folderTree';

export interface FolderActionDeps {
  closeMenu?: () => void;
  getFoldersByAccount: () => Record<string, string[]>;
  setFoldersByAccount: (next: Record<string, string[]>) => void;
  getFolderKinds: (accountId: string) => Record<string, string>;
  getExpandedPaths: () => Record<string, boolean>;
  setExpandedPaths: (next: Record<string, boolean>) => void;
  folderName: (accountId: string, path: string) => string;
  refreshFolders: () => void;
  askName: (title: string, defaultValue?: string) => Promise<string | null>;
  askConfirm: (
    title: string,
    message: string,
    checkboxLabel?: string | null,
    options?: ConfirmOptions,
  ) => Promise<boolean>;
}

function rewriteSubtreeLabel(label: string, from: string, to: string): string {
  if (label === from) return to;
  if (label.startsWith(`${from}/`)) return to + label.slice(from.length);
  return label;
}

// Doctrine-compliant: optimistic write to the store FIRST, then invoke,
// then rollback on failure. Backend `create_folder` is local-first (it
// commits to SQLite synchronously and the worker pushes to Gmail in the
// background), so the only way the await can fail is a validation error
// (duplicate name, empty name, etc.) — quick + deterministic. We do the
// ancestor-expand and selection move BEFORE awaiting so the user sees
// the new folder land instantly.
//
// The predicted path matches what `create_folder` constructs internally
// (`{parent}/{segment}` or `Notes/{segment}`). If the backend disagrees
// we log and let refreshFolders() sort it out — that's a code-version
// skew situation, not a user-visible issue.
// `title` overrides the prompt's title (the phone Folders bar names the
// account when more than one is active).
export async function createFolderUnder(
  accountId: string,
  parentPath: string | null,
  deps: Pick<
    FolderActionDeps,
    | 'closeMenu'
    | 'getFoldersByAccount'
    | 'setFoldersByAccount'
    | 'getExpandedPaths'
    | 'setExpandedPaths'
    | 'folderName'
    | 'refreshFolders'
    | 'askName'
  >,
  title?: string,
): Promise<void> {
  deps.closeMenu?.();
  const name = await deps.askName(
    title ?? (parentPath ? `New folder in "${deps.folderName(accountId, parentPath)}"` : 'New folder name'),
  );
  if (!name) return;

  const segment = name.trim();
  if (!segment) return;
  const predicted = parentPath ? `${parentPath}/${segment}` : `Notes/${segment}`;

  const prevByAccount = deps.getFoldersByAccount();
  const prevExpanded = deps.getExpandedPaths();
  const prevSelectedFolder = get(selectedFolder);
  const prevSmartFolder = get(selectedSmartFolder);
  const prevTags = get(selectedTags);
  const prevCurrentAccount = get(currentAccount);

  // Optimistic store mutation: folder list, expanded ancestors, focus.
  deps.setFoldersByAccount({
    ...prevByAccount,
    [accountId]: [...(prevByAccount[accountId] ?? []), predicted],
  });
  const ancestorUpdates: Record<string, boolean> = {};
  for (const ancestor of ancestorPaths(predicted)) {
    ancestorUpdates[ancestor] = true;
  }
  deps.setExpandedPaths({ ...prevExpanded, ...ancestorUpdates });
  if (get(currentAccount) !== accountId) currentAccount.set(accountId);
  navigateToFolder(predicted);
  // The rollback restores the old view only if the user is still on this one.
  const optimisticView = viewSnapshot();

  try {
    const result = await invoke<{ id: string; name: string }>('create_folder', {
      accountId,
      name,
      parentPath,
    });
    if (result.name !== predicted) {
      console.warn('[jodd] create_folder: predicted', predicted, 'returned', result.name);
      // Reconcile the store with the actual path. Cheap — the row count
      // doesn't change, just the string.
      const currentByAccount = deps.getFoldersByAccount();
      deps.setFoldersByAccount({
        ...currentByAccount,
        [accountId]: (currentByAccount[accountId] ?? []).map((p) =>
          p === predicted ? result.name : p,
        ),
      });
      if (get(selectedFolder) === predicted) selectedFolder.set(result.name);
    }
    deps.refreshFolders();
  } catch (e) {
    deps.setFoldersByAccount(prevByAccount);
    deps.setExpandedPaths(prevExpanded);
    if (viewUnchanged(optimisticView)) {
      selectedFolder.set(prevSelectedFolder);
      selectedSmartFolder.set(prevSmartFolder);
      selectedTags.set(prevTags);
      if (prevCurrentAccount && get(currentAccount) !== prevCurrentAccount) {
        currentAccount.set(prevCurrentAccount);
      }
    }
    error.set(failureText(`create the folder "${segment}"`, e));
  }
}

// Doctrine-compliant: optimistic rename + selection-fix BEFORE the
// await. Backend rename_folder runs a single SQLite transaction
// (rename_subtree) and returns; failure modes are validation errors
// surfaced from validate_folder_segment / sibling-collision check.
export async function renameFolder(
  accountId: string,
  path: string,
  deps: Pick<
    FolderActionDeps,
    'closeMenu' | 'getFoldersByAccount' | 'setFoldersByAccount' | 'folderName' | 'refreshFolders' | 'askName'
  >,
): Promise<void> {
  deps.closeMenu?.();
  // The menu offers no Rename for the Notes root; this only guards a caller.
  if (path === 'Notes') return;
  const currentName = path.split('/').pop() ?? '';
  const shown = deps.folderName(accountId, path);
  const next = await deps.askName(`Rename "${shown}"`, currentName);
  if (!next || next === currentName) return;

  const parentPath = path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '';
  const predicted = parentPath ? `${parentPath}/${next}` : next;

  const prevByAccount = deps.getFoldersByAccount();
  const prevNotes = get(notes);
  const prevIndex = get(noteIndex);
  const prevSelected = get(selectedFolder);
  const prevOpen = get(selectedNote);

  deps.setFoldersByAccount({
    ...prevByAccount,
    [accountId]: (prevByAccount[accountId] ?? []).map((label) =>
      rewriteSubtreeLabel(label, path, predicted),
    ),
  });
  notesRewriteOnFolderRename(accountId, path, predicted);
  indexRewriteOnFolderRename(accountId, path, predicted);
  if (get(selectedFolder) === path && get(currentAccount) === accountId) {
    selectedFolder.set(predicted);
  }

  // `rename_subtree` re-arms every row it moves.
  forgetFolderBlocks(accountId, path);
  try {
    const result = await invoke<{ id: string; name: string }>('rename_folder', {
      accountId,
      path,
      newName: next,
    });
    if (result.name !== predicted) {
      console.warn('[jodd] rename_folder: predicted', predicted, 'returned', result.name);
    }
    deps.refreshFolders();
  } catch (e) {
    deps.setFoldersByAccount(prevByAccount);
    notes.set(prevNotes);
    restoreOpenNoteFolder(prevOpen);
    noteIndex.set(prevIndex);
    selectedFolder.set(prevSelected);
    deps.refreshFolders();
    error.set(failureText(`rename "${shown}"`, e));
  }
}

// Re-home a folder under a new parent within one account. Cross-account
// moves aren't supported (each Gmail account has its own label namespace).
// Optimistic update on the local store; rollback on backend failure.
export async function moveFolderTo(
  accountId: string,
  src: string,
  newParent: string,
  deps: Pick<
    FolderActionDeps,
    | 'closeMenu'
    | 'getFoldersByAccount'
    | 'setFoldersByAccount'
    | 'getFolderKinds'
    | 'folderName'
    | 'refreshFolders'
  >,
): Promise<void> {
  deps.closeMenu?.();
  if (!isValidDropTarget(src, newParent, deps.getFolderKinds(accountId))) return;

  const leaf = src.split('/').pop()!;
  const predicted = `${newParent}/${leaf}`;
  const shown = deps.folderName(accountId, src);

  const prevByAccount = deps.getFoldersByAccount();
  const prevNotes = get(notes);
  const prevIndex = get(noteIndex);
  const prevSelected = get(selectedFolder);
  const prevOpen = get(selectedNote);

  deps.setFoldersByAccount({
    ...prevByAccount,
    [accountId]: (prevByAccount[accountId] ?? []).map((label) =>
      rewriteSubtreeLabel(label, src, predicted),
    ),
  });
  notesRewriteOnFolderRename(accountId, src, predicted);
  indexRewriteOnFolderRename(accountId, src, predicted);
  const currentSelected = get(selectedFolder);
  if (
    get(currentAccount) === accountId &&
    (currentSelected === src || currentSelected.startsWith(`${src}/`))
  ) {
    selectedFolder.set(rewriteSubtreeLabel(currentSelected, src, predicted));
  }

  forgetFolderBlocks(accountId, src);
  try {
    const actualNewPath = await invoke<string>('move_folder', {
      accountId,
      fromPath: src,
      toParentPath: newParent,
    });
    if (actualNewPath !== predicted) {
      console.warn('[jodd] move_folder: predicted', predicted, 'returned', actualNewPath);
    }
    deps.refreshFolders();
  } catch (err) {
    deps.setFoldersByAccount(prevByAccount);
    notes.set(prevNotes);
    restoreOpenNoteFolder(prevOpen);
    noteIndex.set(prevIndex);
    selectedFolder.set(prevSelected);
    deps.refreshFolders();
    error.set(failureText(`move "${shown}"`, err));
  }
}

// Doctrine-compliant: optimistic removal + selection-bounce BEFORE the
// await. Backend delete_folder enforces empty-folder + no-children
// invariants against the cache — if either check fails the catch
// restores the folder. Worker propagates the trash to Gmail in the
// background.
export async function deleteFolder(
  accountId: string,
  path: string,
  deps: Pick<
    FolderActionDeps,
    'closeMenu' | 'getFoldersByAccount' | 'setFoldersByAccount' | 'folderName' | 'refreshFolders' | 'askConfirm'
  >,
): Promise<void> {
  deps.closeMenu?.();
  // The menu offers no Delete for the Notes root; this only guards a caller.
  if (path === 'Notes') return;
  // Sub-folders are a structural fact the sidebar already renders from
  // this same foldersByAccount array — no staleness risk the way note
  // counts have (those are synthesized from $notes/$noteIndex, which can
  // drift — see the ghost-folder bug). If we already know for certain
  // this will fail, say so immediately instead of asking "are you sure?"
  // and then failing right after — that trains users to distrust the
  // confirm dialog. Note-count emptiness stays deferred to the backend
  // (the optimistic-attempt-then-rollback below), since that signal
  // genuinely can be stale.
  const prevByAccount = deps.getFoldersByAccount();
  const hasSubfolders = (prevByAccount[accountId] ?? []).some((p) => p.startsWith(`${path}/`));
  // The menu shows Delete disabled with its reason (menuHasSubfolders).
  if (hasSubfolders) return;
  const shown = deps.folderName(accountId, path);
  const ok = await deps.askConfirm(
    `Delete "${shown}"?`,
    'Only an empty folder can be deleted. If it still has notes, Jodd keeps it and tells you.',
    null,
    { destructive: true, confirmLabel: 'Delete' },
  );
  if (!ok) return;

  const prevSelected = get(selectedFolder);

  deps.setFoldersByAccount({
    ...prevByAccount,
    [accountId]: (prevByAccount[accountId] ?? []).filter((p) => p !== path),
  });
  if (get(selectedFolder) === path && get(currentAccount) === accountId) {
    selectedFolder.set('Notes');
  }

  forgetFolderBlocks(accountId, path);
  try {
    await invoke('delete_folder', { accountId, path });
    deps.refreshFolders();
  } catch (e) {
    deps.setFoldersByAccount(prevByAccount);
    deps.refreshFolders();
    selectedFolder.set(prevSelected);
    error.set(failureText(`delete "${shown}"`, e));
  }
}
