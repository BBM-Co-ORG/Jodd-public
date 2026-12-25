import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import { openCreatedNote, openFinishedNote, paintCreatedNote } from './openCreatedNote';
import { notes, selectedNote, selectedFolder, currentAccount } from './stores/notes';
import type { Note } from './types';

const ACCT = 'gmail:a@example.com';
const row = (uuid: string, label: string, body: string) => ({ uuid, account_id: ACCT, id: '', title: uuid, body_html: body, label, date: '' }) as unknown as Note;

describe('openCreatedNote', () => {
  beforeEach(() => {
    invoke.mockReset();
    notes.set([]);
  });

  // Gotcha #6: a link ingest that rewrote a saved copy in place must reach
  // the list too, or the source note shows its old text until a refresh.
  it('repaints the folder of every source note the ingest updated in place', async () => {
    notes.set([row('src-1', 'Notes/__Sources__', 'old copy')]);
    invoke.mockImplementation(async (cmd: string, args: { path?: string }) => {
      if (cmd === 'list_cached_notes_in_folder') {
        return args.path === 'Notes/__Sources__' ? [row('src-1', 'Notes/__Sources__', 'new copy')] : [row('derived', 'Notes/Inbox', 'points')];
      }
      return [];
    });
    await openCreatedNote(ACCT, {
      uuid: 'derived',
      label: 'Notes/Inbox',
      copies: [
        { url: 'https://a.example/', outcome: 'updated', saved_on: '2026-11-18', updated_label: 'Notes/__Sources__' },
        { url: 'https://b.example/', outcome: 'unchanged', saved_on: '2026-11-18', updated_label: null },
      ],
    });
    const painted = invoke.mock.calls.filter(([c]) => c === 'list_cached_notes_in_folder').map(([, a]) => (a as { path: string }).path);
    expect(painted).toEqual(['Notes/Inbox', 'Notes/__Sources__']);
    expect(get(notes).find((n) => n.uuid === 'src-1')?.body_html).toBe('new copy');
  });
});

describe('paintCreatedNote', () => {
  beforeEach(() => {
    invoke.mockReset();
    notes.set([]);
    selectedNote.set(null);
    selectedFolder.set('Notes');
  });

  it('paintCreatedNote_never_navigates_or_selects', async () => {
    const kept = row('open', 'Notes/Work', 'what I am reading');
    selectedNote.set(kept);
    selectedFolder.set('Notes/Work');
    invoke.mockImplementation(async (cmd: string) => (cmd === 'list_cached_notes_in_folder' ? [row('made', 'Notes/Inbox', 'fresh')] : []));
    const found = await paintCreatedNote(ACCT, { uuid: 'made', label: 'Notes/Inbox' });
    expect(found?.uuid).toBe('made');
    expect(get(notes).some((n) => n.uuid === 'made')).toBe(true);
    expect(get(selectedFolder)).toBe('Notes/Work');
    expect(get(selectedNote)).toBe(kept);
  });
});

describe('openFinishedNote', () => {
  it('a_note_of_another_account_switches_account_folder_and_note_in_one_step', async () => {
    const OTHER = 'gmail:b@example.com';
    currentAccount.set(ACCT);
    selectedFolder.set('Notes');
    selectedNote.set(null);
    const made = { ...row('made', 'Notes/Inbox', 'fresh'), account_id: OTHER } as Note;
    invoke.mockImplementation(async (cmd: string) => (cmd === 'list_cached_notes_in_folder' ? [made] : []));
    // Every store change, in order, and whether a microtask could have run between them.
    const seen: string[] = [];
    let armed = false;
    let yielded = false;
    let yieldedAtNote: boolean | null = null;
    const mark = (what: string) => () => {
      if (!armed) return; // the initial emission on subscribe
      if (!seen.length) queueMicrotask(() => (yielded = true));
      seen.push(what);
    };
    const subs = [
      currentAccount.subscribe(mark('account')),
      selectedFolder.subscribe(mark('folder')),
      selectedNote.subscribe(mark('note')),
    ];
    armed = true;
    let atNote: [string | null, string] | null = null;
    const un = selectedNote.subscribe((n) => {
      if (n) {
        atNote = [get(currentAccount), get(selectedFolder)];
        yieldedAtNote = yielded;
      }
    });
    await openFinishedNote(OTHER, { uuid: 'made', label: 'Notes/Inbox' });
    un();
    subs.forEach((u) => u());
    expect(seen).toEqual(['account', 'folder', 'note']);
    expect(yieldedAtNote).toBe(false); // no microtask ran between the three writes
    expect(atNote).toEqual([OTHER, 'Notes/Inbox']);
    expect(get(selectedNote)?.account_id).toBe(OTHER);
  });
});
