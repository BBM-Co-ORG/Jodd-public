import { writable } from 'svelte/store';

/** Lightweight account-scoped reference to a recently opened note (spec 2026-11-30 §3.2). */
export interface RecentNoteRef {
  account_id: string;
  uuid: string;
  title: string;
  label: string;
}

const MAX_RECENT = 5;

export const recentNotes = writable<RecentNoteRef[]>([]);

export function recordRecentNote(note: {
  account_id?: string | null;
  uuid: string;
  title: string;
  label: string;
}): void {
  const account_id = note.account_id ?? '';
  if (!account_id || !note.uuid || note.uuid.startsWith('tmp:')) return;
  recentNotes.update((list) => {
    const next: RecentNoteRef = {
      account_id,
      uuid: note.uuid,
      title: note.title || 'Untitled',
      label: note.label,
    };
    const filtered = list.filter(
      (item) => !(item.account_id === account_id && item.uuid === note.uuid),
    );
    return [next, ...filtered].slice(0, MAX_RECENT);
  });
}

export function pruneRecentNotes(activeAccountIds: Set<string>): void {
  recentNotes.update((list) => list.filter((item) => activeAccountIds.has(item.account_id)));
}

export function clearRecentNotes(): void {
  recentNotes.set([]);
}
