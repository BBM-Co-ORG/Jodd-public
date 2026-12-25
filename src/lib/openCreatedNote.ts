// After an AI run created a note (Extract, Ingest, Research Studio): go to
// where the backend filed it, paint it from cache, refresh tags and select
// it. Shared by LessonExtractModal, StudioModal and Ask Jodd's Save as note; what else a caller does
// with the note (post-extract suggestions, retiring a capture) stays with it.
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { notes, selectedNote, currentAccount, navigateToFolder, setAccountNoteTags, indexUpsertOnSave } from './stores/notes';
import { refreshUnreviewed } from './unreviewed';
import type { CopyNotice, Note } from './types';

/** Merge the cached rows of the folder a note was just filed in, so a list
 *  already showing that folder shows the new note too. Cache only. */
export async function paintCreatedFolder(accountId: string, label: string): Promise<void> {
  try {
    const cached = await invoke<Note[]>('list_cached_notes_in_folder', { accountId, path: label });
    notes.update((ns) => {
      const others = ns.filter((n) => !(n.account_id === accountId && n.label === label));
      return [...others, ...cached];
    });
  } catch (e) {
    console.warn('post-extract cache paint failed', e);
  }
}

/** `copies` needs only the folders it rewrote: that is all this reads. */
type Created = { uuid: string; label: string; copies?: Partial<CopyNotice>[] };

/** Everything `openCreatedNote` does to the cache and stores EXCEPT moving
 *  the user: no `navigateToFolder`, no `selectedNote.set`. A background job
 *  that finishes while the user is somewhere else calls this, so the note
 *  appears in its folder without taking the screen. Returns the note's row,
 *  or undefined when the cache did not list it. */
export async function paintCreatedNote(accountId: string, created: Created): Promise<Note | undefined> {
  const acct = accountId;
  await paintCreatedFolder(acct, created.label);
  // A link ingest that rewrote a saved copy in place: that row changed in
  // SQLite with no `remote-changed` behind it (gotcha #6), so the list would
  // keep its old text — repaint its folder from cache too.
  const updated = new Set((created.copies ?? []).map((c) => c.updated_label).filter((l): l is string => !!l && l !== created.label));
  for (const label of updated) await paintCreatedFolder(acct, label);
  // Refresh the tag store so the LLM-suggested tags appear in the
  // sidebar tag cloud and editor chip row without waiting for the next
  // app startup or unrelated tag change.
  try {
    const rows = await invoke<{ uuid: string; tag: string }[]>(
      'list_note_tags',
      { accountId: acct },
    );
    setAccountNoteTags(acct, rows);
  } catch (e) {
    console.warn('post-extract tag refresh failed', e);
  }
  const found = get(notes).find((n: Note) => n.account_id === acct && n.uuid === created.uuid);
  if (found) {
    // Bump $noteIndex via indexUpsertOnSave. Sidebar's reactive
    // refreshFolders block fires on $noteIndex changes, which is how it
    // discovers a freshly-created Notes/Inbox. Inbox is an ordinary
    // `user`-kind folder, so it stays under Folders — the bump only makes
    // it appear. Without it, the new folder is missing from the sidebar
    // until the next unrelated note save or app restart.
    indexUpsertOnSave(acct, null, found.id, found.label);
  }
  // An AI write makes a note unreviewed with no remote-changed behind it.
  void refreshUnreviewed([acct]);
  return found;
}

/** Returns the selected note's row, or undefined when the cache did not list it. */
export async function openCreatedNote(accountId: string, created: Created): Promise<Note | undefined> {
  // Navigate to the folder the backend actually filed the note into —
  // Notes/Inbox, or the root when the backend cannot create folders.
  // The backend already wrote the row synchronously to SQLite; setting
  // selectedFolder triggers App.svelte's paintFolderFromCache watcher
  // (doctrine: cache-only, no Gmail touch on a normal navigation/write
  // path). Then merge the new note row explicitly so we can select it
  // without racing the watcher.
  navigateToFolder(created.label);
  const found = await paintCreatedNote(accountId, created);
  if (found) selectedNote.set(found);
  return found;
}

/** Open a note a background job made, which may belong to another account
 *  than the one on screen. Account, folder and note change in ONE synchronous
 *  step, after the cache paint (gotcha #28; selection.ts `openNote`): moving
 *  the folder alone would show account A's list with account B's note, and
 *  an `await` between the writes would let the editor render that mix. */
export async function openFinishedNote(accountId: string, created: Created): Promise<Note | undefined> {
  const found = await paintCreatedNote(accountId, created);
  showAccountAt(accountId, created.label, found);
  return found;
}

/** Account, folder and note in ONE synchronous step (ruling R21): a job's
 *  Open, and a dialog refilled from another account's job. `label` null
 *  keeps the folder; `note` undefined keeps the selection, null clears it. */
export function showAccountAt(accountId: string, label: string | null, note?: Note | null): void {
  if (accountId !== get(currentAccount)) currentAccount.set(accountId);
  if (label !== null) navigateToFolder(label);
  if (note !== undefined) selectedNote.set(note);
}
